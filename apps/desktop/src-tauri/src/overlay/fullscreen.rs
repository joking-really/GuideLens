//! Fullscreen game/presentation auto-park detection using Win32 `SHQueryUserNotificationState`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

static GAME_MODE_ACTIVE: AtomicBool = AtomicBool::new(false);
static WATCHER_STARTED: AtomicBool = AtomicBool::new(false);

pub fn is_game_mode() -> bool {
    GAME_MODE_ACTIVE.load(Ordering::Relaxed)
}

#[cfg(windows)]
pub fn detect_fullscreen_game_mode() -> bool {
    use windows::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    };

    unsafe {
        if let Ok(state) = SHQueryUserNotificationState() {
            return state == QUNS_RUNNING_D3D_FULL_SCREEN
                || state == QUNS_BUSY
                || state == QUNS_PRESENTATION_MODE;
        }
    }
    false
}

#[cfg(not(windows))]
pub fn detect_fullscreen_game_mode() -> bool {
    false
}

pub fn evaluate_game_mode_transition(prev: bool, now_active: bool) -> Option<bool> {
    if prev != now_active {
        Some(now_active)
    } else {
        None
    }
}

pub fn start_fullscreen_watcher(app: AppHandle) {
    if WATCHER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }

    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_millis(500));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            ticker.tick().await;
            let now_active = detect_fullscreen_game_mode();
            let prev = GAME_MODE_ACTIVE.swap(now_active, Ordering::SeqCst);
            if let Some(transition) = evaluate_game_mode_transition(prev, now_active) {
                let _ = app.emit(
                    "overlay-game-mode",
                    serde_json::json!({ "active": transition }),
                );
                if let Some(db) = app.try_state::<crate::db::DbState>() {
                    if let Ok(settings) = db.get_settings() {
                        crate::overlay::sync_companion_with_settings(&app, &settings);
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_mode_transition_detection() {
        assert_eq!(evaluate_game_mode_transition(false, false), None);
        assert_eq!(evaluate_game_mode_transition(false, true), Some(true));
        assert_eq!(evaluate_game_mode_transition(true, true), None);
        assert_eq!(evaluate_game_mode_transition(true, false), Some(false));
    }
}
