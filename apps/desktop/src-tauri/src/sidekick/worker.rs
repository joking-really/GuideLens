//! Background Sidekick scheduler loop: due reminders, Focus Mode drift checks, and routines.

use crate::capture;
use crate::db::{unix_now, DbState};
use crate::overlay;
use crate::sidekick::briefing::build_morning_briefing;
use crate::sidekick::focus::FocusTickOutcome;
use crate::sidekick::parser::compute_next_occurrence;
use crate::sidekick::SidekickState;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

static WORKER_STARTED: AtomicBool = AtomicBool::new(false);

pub fn start_sidekick_worker(app: AppHandle) {
    if WORKER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }

    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(10));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut tick_count: u64 = 0;

        loop {
            ticker.tick().await;
            tick_count = tick_count.wrapping_add(1);

            let Some(db) = app.try_state::<DbState>() else {
                continue;
            };
            let Some(sk) = app.try_state::<SidekickState>() else {
                continue;
            };

            let now = unix_now();
            let settings = db.get_settings().unwrap_or_default();
            let overlay_busy = app
                .try_state::<overlay::OverlayState>()
                .is_some_and(|o| o.is_active());
            let live_busy = app
                .try_state::<crate::session::LiveSessionManager>()
                .is_some_and(|l| l.is_active());
            let game_busy = overlay::fullscreen::is_game_mode();

            // 1. Check due reminders
            if let Ok(items) = db.list_sidekick_items(Some("open")) {
                for mut item in items {
                    let Some(due) = item.due_at else {
                        continue;
                    };
                    let effective_due = item.snoozed_until.unwrap_or(due);
                    if effective_due > now {
                        continue;
                    }
                    let recently_reminded = item
                        .last_reminded_at
                        .is_some_and(|t| now.saturating_sub(t) < 300);
                    if recently_reminded {
                        continue;
                    }

                    item.last_reminded_at = Some(now);
                    item.updated_at = now;
                    let _ = db.upsert_sidekick_item(&item);

                    let _ = app.emit("sidekick-reminder-due", &item);
                    if !overlay_busy && !live_busy && !game_busy {
                        overlay::show_companion_cue(&app, &format!("Reminder: {}", item.title));
                    }
                    break;
                }
            }

            // 2. Focus Mode tick every 20s (every 2nd 10s tick)
            if tick_count.is_multiple_of(2) {
                let has_focus = sk
                    .focus
                    .lock()
                    .ok()
                    .is_some_and(|f| f.active.is_some());
                if has_focus {
                    let win = tokio::task::spawn_blocking(capture::detect_active_window)
                        .await
                        .unwrap_or(capture::ActiveWindowInfo {
                            active_app: String::new(),
                            window_title: String::new(),
                            hwnd: 0,
                            center_x: 0,
                            center_y: 0,
                        });

                    let (outcome, updated_sess) = {
                        let Ok(mut guard) = sk.focus.lock() else {
                            continue;
                        };
                        let outcome = guard.evaluate_tick(
                            now,
                            &win.active_app,
                            &win.window_title,
                            &settings.focus_distractions,
                        );
                        let sess_copy = guard.active.clone();
                        if matches!(outcome, FocusTickOutcome::Completed { .. }) {
                            guard.stop();
                        }
                        (outcome, sess_copy)
                    };

                    if let Some(ref sess) = updated_sess {
                        let _ = db.upsert_focus_session(sess);
                        let _ = app.emit("sidekick-focus-event", sess);
                    }

                    match outcome {
                        FocusTickOutcome::Nudge { distraction, task } => {
                            if !overlay_busy && !live_busy && !game_busy {
                                overlay::show_companion_cue(
                                    &app,
                                    &format!("Drifted to {} — back to {}?", distraction, task),
                                );
                            }
                        }
                        FocusTickOutcome::Completed { task, .. } => {
                            if !overlay_busy && !live_busy && !game_busy {
                                overlay::show_companion_cue(
                                    &app,
                                    &format!("Focus complete: {}!", task),
                                );
                            }
                        }
                        FocusTickOutcome::None => {}
                    }
                }
            }

            // 3. Scheduled Routines (run due routines with catch-up coalescing)
            if let Ok(routines) = db.list_sidekick_routines() {
                for mut rt in routines {
                    if rt.paused {
                        continue;
                    }
                    let Some(next_at) = rt.next_run_at else {
                        continue;
                    };
                    if next_at > now {
                        continue;
                    }

                    rt.next_run_at = compute_next_occurrence(&rt.repeat_rule, next_at, now);
                    rt.last_run_at = Some(now);
                    rt.run_count = rt.run_count.saturating_add(1);
                    rt.updated_at = now;

                    let result_text = match rt.kind.as_str() {
                        "morning_brief" | "brief" => build_morning_briefing(&db).spoken_summary,
                        "screenday_summary" => {
                            let days = db.list_screenday_days(1).unwrap_or_default();
                            if let Some(d) = days.first() {
                                format!(
                                    "Screen Day ({}): {} frames across projects: {}",
                                    d.day_key,
                                    d.frame_count,
                                    if d.projects.is_empty() {
                                        "General".to_string()
                                    } else {
                                        d.projects.join(", ")
                                    }
                                )
                            } else {
                                "No Screen Day activity captured yet today.".to_string()
                            }
                        }
                        _ => format!("Routine '{}' executed: {}", rt.title, rt.prompt_or_target),
                    };

                    rt.last_result = Some(result_text.clone());
                    rt.last_error = None;
                    let _ = db.upsert_sidekick_routine(&rt);
                    let _ = app.emit("sidekick-routine-ran", &rt);
                    if !overlay_busy && !live_busy && !game_busy {
                        overlay::show_companion_cue(&app, &format!("{}: {}", rt.title, result_text));
                    }
                    break;
                }
            }
        }
    });
}
