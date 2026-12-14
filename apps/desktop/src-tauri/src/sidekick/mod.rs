//! Personal AI Sidekick module: reminders, commitments, memory facts, Focus Mode,
//! Morning Briefing, Scheduled Routines, E2E Encrypted Folder Sync, and Scrubbed Diagnostics.

pub mod briefing;
pub mod diagnostics;
pub mod focus;
pub mod parser;
pub mod sync;
pub mod worker;

use crate::brain::BrainState;
use crate::db::{unix_now, DbState};
use crate::overlay;
use crate::sidekick::briefing::build_morning_briefing;
use crate::sidekick::focus::FocusTracker;
use crate::sidekick::parser::{compute_next_occurrence, parse_due_time, parse_repeat_rule};
use crate::types::{
    DiagnosticsResultDto, FocusSessionDto, MorningBriefingDto, SidekickFactDto, SidekickItemDto,
    SidekickRoutineDto, SyncStatusDto,
};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

#[derive(Clone, Default)]
pub struct SidekickState {
    pub focus: Arc<Mutex<FocusTracker>>,
    pub last_sync: Arc<Mutex<Option<SyncStatusDto>>>,
}

impl SidekickState {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Builds a concise prompt context block with pinned facts, open commitments, and active focus.
pub fn build_sidekick_prompt_context(db: &DbState) -> String {
    let mut sections = Vec::new();

    if let Ok(facts) = db.list_sidekick_facts() {
        let top_facts: Vec<String> = facts
            .into_iter()
            .take(6)
            .map(|f| format!("- [{}] {}", f.category, f.content))
            .collect();
        if !top_facts.is_empty() {
            sections.push(format!("USER MEMORY FACTS:\n{}", top_facts.join("\n")));
        }
    }

    if let Ok(items) = db.list_sidekick_items(Some("open")) {
        let top_items: Vec<String> = items
            .into_iter()
            .take(5)
            .map(|i| format!("- [{}] {}", i.kind, i.title))
            .collect();
        if !top_items.is_empty() {
            sections.push(format!(
                "OPEN COMMITMENTS & REMINDERS:\n{}",
                top_items.join("\n")
            ));
        }
    }

    if let Ok(Some(focus)) = db.get_active_focus_session() {
        sections.push(format!(
            "ACTIVE FOCUS BLOCK: \"{}\" ({} min planned)",
            focus.task, focus.planned_minutes
        ));
    }

    sections.join("\n\n")
}

#[tauri::command]
pub fn sidekick_list_items(
    db: State<'_, DbState>,
    status: Option<String>,
) -> Result<Vec<SidekickItemDto>, String> {
    db.list_sidekick_items(status.as_deref())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn sidekick_upsert_item(
    db: State<'_, DbState>,
    id: Option<String>,
    kind: Option<String>,
    title: String,
    notes: Option<String>,
    due_expr: Option<String>,
    due_at: Option<i64>,
    repeat_rule: Option<String>,
    priority: Option<i32>,
) -> Result<SidekickItemDto, String> {
    let clean_title = title.trim().to_string();
    if clean_title.is_empty() {
        return Err("Item title must not be empty".to_string());
    }
    let now = unix_now();
    let existing = id.as_deref().and_then(|eid| db.get_sidekick_item(eid).ok().flatten());
    let parsed_due = due_at.or_else(|| {
        due_expr
            .as_deref()
            .and_then(|expr| parse_due_time(expr, now))
    });
    let norm_repeat = repeat_rule
        .as_deref()
        .and_then(parse_repeat_rule)
        .or_else(|| existing.as_ref().and_then(|e| e.repeat_rule.clone()));

    let item = SidekickItemDto {
        id: existing
            .as_ref()
            .map(|e| e.id.clone())
            .unwrap_or_else(|| format!("sk_{}", Uuid::new_v4().simple())),
        kind: kind
            .map(|k| k.trim().to_ascii_lowercase())
            .filter(|k| !k.is_empty())
            .unwrap_or_else(|| {
                existing
                    .as_ref()
                    .map(|e| e.kind.clone())
                    .unwrap_or_else(|| "reminder".to_string())
            }),
        title: clean_title,
        notes: notes.or_else(|| existing.as_ref().and_then(|e| e.notes.clone())),
        status: existing
            .as_ref()
            .map(|e| e.status.clone())
            .unwrap_or_else(|| "open".to_string()),
        due_at: parsed_due.or_else(|| existing.as_ref().and_then(|e| e.due_at)),
        repeat_rule: norm_repeat,
        snoozed_until: existing.as_ref().and_then(|e| e.snoozed_until),
        priority: priority.unwrap_or_else(|| existing.as_ref().map(|e| e.priority).unwrap_or(1)),
        source: existing
            .as_ref()
            .map(|e| e.source.clone())
            .unwrap_or_else(|| "user".to_string()),
        created_at: existing.as_ref().map(|e| e.created_at).unwrap_or(now),
        updated_at: now,
        completed_at: existing.as_ref().and_then(|e| e.completed_at),
        last_reminded_at: existing.as_ref().and_then(|e| e.last_reminded_at),
    };
    db.upsert_sidekick_item(&item)?;
    Ok(item)
}

#[tauri::command]
pub fn sidekick_complete_item(
    db: State<'_, DbState>,
    id: String,
) -> Result<Option<SidekickItemDto>, String> {
    let Some(mut item) = db.get_sidekick_item(&id)? else {
        return Ok(None);
    };
    let now = unix_now();
    if let Some(ref rule) = item.repeat_rule {
        if let Some(next_due) = compute_next_occurrence(rule, item.due_at.unwrap_or(now), now) {
            item.due_at = Some(next_due);
            item.snoozed_until = None;
            item.last_reminded_at = None;
            item.status = "open".to_string();
            item.updated_at = now;
            db.upsert_sidekick_item(&item)?;
            return Ok(Some(item));
        }
    }
    item.status = "done".to_string();
    item.completed_at = Some(now);
    item.snoozed_until = None;
    item.updated_at = now;
    db.upsert_sidekick_item(&item)?;
    Ok(Some(item))
}

#[tauri::command]
pub fn sidekick_snooze_item(
    db: State<'_, DbState>,
    id: String,
    minutes: u32,
) -> Result<Option<SidekickItemDto>, String> {
    let Some(mut item) = db.get_sidekick_item(&id)? else {
        return Ok(None);
    };
    let now = unix_now();
    let mins = i64::from(minutes.clamp(1, 10_080));
    item.snoozed_until = Some(now + mins * 60);
    item.last_reminded_at = Some(now);
    item.updated_at = now;
    db.upsert_sidekick_item(&item)?;
    Ok(Some(item))
}

#[tauri::command]
pub fn sidekick_delete_item(db: State<'_, DbState>, id: String) -> Result<bool, String> {
    db.delete_sidekick_item(&id, unix_now())
}

#[tauri::command]
pub fn sidekick_list_facts(db: State<'_, DbState>) -> Result<Vec<SidekickFactDto>, String> {
    db.list_sidekick_facts()
}

#[tauri::command]
pub fn sidekick_add_fact(
    db: State<'_, DbState>,
    category: Option<String>,
    content: String,
    pinned: Option<bool>,
) -> Result<SidekickFactDto, String> {
    let clean = content.trim().to_string();
    if clean.is_empty() {
        return Err("Fact content must not be empty".to_string());
    }
    let now = unix_now();
    let fact = SidekickFactDto {
        id: format!("sf_{}", Uuid::new_v4().simple()),
        category: category
            .map(|c| c.trim().to_ascii_lowercase())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "general".to_string()),
        content: clean,
        pinned: pinned.unwrap_or(false),
        created_at: now,
        updated_at: now,
        used_at: None,
    };
    db.upsert_sidekick_fact(&fact)?;
    Ok(fact)
}

#[tauri::command]
pub fn sidekick_toggle_pin_fact(
    db: State<'_, DbState>,
    id: String,
) -> Result<Option<SidekickFactDto>, String> {
    db.toggle_sidekick_fact_pin(&id, unix_now())
}

#[tauri::command]
pub fn sidekick_delete_fact(db: State<'_, DbState>, id: String) -> Result<bool, String> {
    db.delete_sidekick_fact(&id, unix_now())
}

#[tauri::command]
pub fn sidekick_list_routines(db: State<'_, DbState>) -> Result<Vec<SidekickRoutineDto>, String> {
    db.list_sidekick_routines()
}

#[tauri::command]
pub fn sidekick_add_routine(
    db: State<'_, DbState>,
    title: String,
    kind: Option<String>,
    prompt_or_target: String,
    repeat_rule: String,
    first_due_expr: Option<String>,
) -> Result<SidekickRoutineDto, String> {
    let clean_title = title.trim().to_string();
    if clean_title.is_empty() {
        return Err("Routine title must not be empty".to_string());
    }
    let clean_prompt = prompt_or_target.trim().to_string();
    if clean_prompt.is_empty() {
        return Err("Routine prompt/target must not be empty".to_string());
    }
    let norm_rule = parse_repeat_rule(&repeat_rule)
        .ok_or_else(|| format!("Unsupported repeat rule: {}", repeat_rule))?;
    let now = unix_now();
    let base_due = first_due_expr
        .as_deref()
        .and_then(|e| parse_due_time(e, now))
        .unwrap_or(now + 60);
    let next_run_at = compute_next_occurrence(&norm_rule, base_due, now).or(Some(base_due));

    let routine = SidekickRoutineDto {
        id: format!("rt_{}", Uuid::new_v4().simple()),
        title: clean_title,
        kind: kind
            .map(|k| k.trim().to_ascii_lowercase())
            .filter(|k| !k.is_empty())
            .unwrap_or_else(|| "brief".to_string()),
        prompt_or_target: clean_prompt,
        repeat_rule: norm_rule,
        next_run_at,
        paused: false,
        last_run_at: None,
        last_result: None,
        last_error: None,
        run_count: 0,
        created_at: now,
        updated_at: now,
    };
    db.upsert_sidekick_routine(&routine)?;
    Ok(routine)
}

#[tauri::command]
pub fn sidekick_toggle_routine(
    db: State<'_, DbState>,
    id: String,
    paused: bool,
) -> Result<Option<SidekickRoutineDto>, String> {
    let Some(mut rt) = db.get_sidekick_routine(&id)? else {
        return Ok(None);
    };
    let now = unix_now();
    rt.paused = paused;
    if !paused && rt.next_run_at.is_none_or(|t| t <= now) {
        rt.next_run_at = compute_next_occurrence(&rt.repeat_rule, now, now);
    }
    rt.updated_at = now;
    db.upsert_sidekick_routine(&rt)?;
    Ok(Some(rt))
}

#[tauri::command]
pub fn sidekick_run_routine_now(
    app: AppHandle,
    db: State<'_, DbState>,
    id: String,
) -> Result<Option<SidekickRoutineDto>, String> {
    let Some(mut rt) = db.get_sidekick_routine(&id)? else {
        return Ok(None);
    };
    let now = unix_now();
    let result_text = match rt.kind.as_str() {
        "morning_brief" | "brief" => build_morning_briefing(&db).spoken_summary,
        "screenday_summary" => {
            let days = db.list_screenday_days(1).unwrap_or_default();
            if let Some(d) = days.first() {
                format!(
                    "Screen Day ({}): {} frames · projects: {}",
                    d.day_key,
                    d.frame_count,
                    if d.projects.is_empty() {
                        "General".to_string()
                    } else {
                        d.projects.join(", ")
                    }
                )
            } else {
                "No Screen Day frames captured today.".to_string()
            }
        }
        _ => format!("Completed '{}': {}", rt.title, rt.prompt_or_target),
    };
    rt.last_run_at = Some(now);
    rt.last_result = Some(result_text);
    rt.last_error = None;
    rt.run_count = rt.run_count.saturating_add(1);
    rt.updated_at = now;
    db.upsert_sidekick_routine(&rt)?;
    let _ = app.emit("sidekick-routine-ran", &rt);
    Ok(Some(rt))
}

#[tauri::command]
pub fn sidekick_delete_routine(db: State<'_, DbState>, id: String) -> Result<bool, String> {
    db.delete_sidekick_routine(&id)
}

#[tauri::command]
pub fn sidekick_start_focus(
    app: AppHandle,
    db: State<'_, DbState>,
    sk: State<'_, SidekickState>,
    minutes: u32,
    task: String,
) -> Result<FocusSessionDto, String> {
    let mins = minutes.clamp(5, 240);
    let clean_task = if task.trim().is_empty() {
        "Focused work block".to_string()
    } else {
        task.trim().to_string()
    };
    let now = unix_now();

    if let Ok(Some(mut prev)) = db.get_active_focus_session() {
        prev.status = "stopped".to_string();
        prev.ended_at = Some(now);
        let _ = db.upsert_focus_session(&prev);
    }

    let sess = FocusSessionDto {
        id: format!("foc_{}", Uuid::new_v4().simple()),
        task: clean_task.clone(),
        planned_minutes: mins,
        started_at: now,
        ends_at: now + i64::from(mins) * 60,
        ended_at: None,
        status: "active".to_string(),
        drift_count: 0,
        nudges_sent: 0,
    };
    db.upsert_focus_session(&sess)?;
    if let Ok(mut guard) = sk.focus.lock() {
        guard.start(sess.clone());
    }
    let _ = app.emit("sidekick-focus-event", &sess);
    overlay::show_companion_cue(&app, &format!("Focus started ({}m): {}", mins, clean_task));
    Ok(sess)
}

#[tauri::command]
pub fn sidekick_stop_focus(
    app: AppHandle,
    db: State<'_, DbState>,
    sk: State<'_, SidekickState>,
) -> Result<Option<FocusSessionDto>, String> {
    let now = unix_now();
    let current = {
        let mut guard = sk
            .focus
            .lock()
            .map_err(|_| "FocusState mutex poisoned".to_string())?;
        let taken = guard.active.take();
        guard.stop();
        taken
    }
    .or_else(|| db.get_active_focus_session().ok().flatten());

    let Some(mut sess) = current else {
        return Ok(None);
    };
    sess.status = "stopped".to_string();
    sess.ended_at = Some(now);
    db.upsert_focus_session(&sess)?;
    let _ = app.emit("sidekick-focus-event", &sess);
    Ok(Some(sess))
}

#[tauri::command]
pub fn sidekick_get_focus(
    db: State<'_, DbState>,
    sk: State<'_, SidekickState>,
) -> Result<Option<FocusSessionDto>, String> {
    if let Ok(guard) = sk.focus.lock() {
        if let Some(ref active) = guard.active {
            return Ok(Some(active.clone()));
        }
    }
    let from_db = db.get_active_focus_session()?;
    if let Some(ref active) = from_db {
        if let Ok(mut guard) = sk.focus.lock() {
            if guard.active.is_none() {
                guard.start(active.clone());
            }
        }
    }
    Ok(from_db)
}

#[tauri::command]
pub fn sidekick_get_briefing(db: State<'_, DbState>) -> Result<MorningBriefingDto, String> {
    Ok(build_morning_briefing(&db))
}

#[tauri::command]
pub fn sidekick_sync_setup(
    app: AppHandle,
    db: State<'_, DbState>,
    brain_state: State<'_, BrainState>,
    sk: State<'_, SidekickState>,
    folder_path: String,
    passphrase: String,
) -> Result<SyncStatusDto, String> {
    sync::setup_sync_folder(&folder_path, &passphrase, &brain_state.secrets)?;

    let mut settings = db.get_settings().unwrap_or_default();
    let device_id = settings
        .sync_device_id
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(sync::generate_device_id);
    settings.sync_enabled = true;
    settings.sync_folder_path = Some(folder_path.trim().to_string());
    settings.sync_device_id = Some(device_id.clone());
    db.set_settings(&settings)?;
    let _ = app.emit("settings-changed", &settings);

    let status = sync::run_sync_now(&db, &brain_state.secrets, folder_path.trim(), &device_id)?;
    if let Ok(mut guard) = sk.last_sync.lock() {
        *guard = Some(status.clone());
    }
    Ok(status)
}

#[tauri::command]
pub fn sidekick_sync_now(
    db: State<'_, DbState>,
    brain_state: State<'_, BrainState>,
    sk: State<'_, SidekickState>,
) -> Result<SyncStatusDto, String> {
    let settings = db.get_settings().unwrap_or_default();
    let folder = settings
        .sync_folder_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Sync folder is not configured".to_string())?;
    let device_id = settings
        .sync_device_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Sync device ID is not configured".to_string())?;

    let status = sync::run_sync_now(&db, &brain_state.secrets, folder, device_id)?;
    if let Ok(mut guard) = sk.last_sync.lock() {
        *guard = Some(status.clone());
    }
    Ok(status)
}

#[tauri::command]
pub fn sidekick_sync_status(
    db: State<'_, DbState>,
    brain_state: State<'_, BrainState>,
    sk: State<'_, SidekickState>,
) -> Result<SyncStatusDto, String> {
    let settings = db.get_settings().unwrap_or_default();
    let configured = settings
        .sync_folder_path
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        && brain_state.secrets.get_sync_key().ok().flatten().is_some();

    let last = sk.last_sync.lock().ok().and_then(|g| g.clone());
    Ok(SyncStatusDto {
        enabled: settings.sync_enabled,
        configured,
        folder_path: settings.sync_folder_path,
        device_id: settings.sync_device_id,
        last_sync_at: last.as_ref().and_then(|s| s.last_sync_at),
        peer_devices: last.as_ref().map(|s| s.peer_devices).unwrap_or(0),
        items_merged: last.as_ref().map(|s| s.items_merged).unwrap_or(0),
        error: last.and_then(|s| s.error),
    })
}

#[tauri::command]
pub fn export_diagnostics_report(
    db: State<'_, DbState>,
    brain_state: State<'_, BrainState>,
) -> Result<DiagnosticsResultDto, String> {
    diagnostics::generate_diagnostics_report(&db, &brain_state)
}
