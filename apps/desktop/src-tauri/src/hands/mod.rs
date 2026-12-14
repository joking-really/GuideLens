//! Opt-in Safe Hands module and Tauri IPC commands.

pub mod executor;
pub mod safety;

use crate::capture;
use crate::db::DbState;
use crate::types::{HandsActionRequest, HandsActionResult};
use safety::{evaluate_hands_safety, HandsSafetyDecision, HANDS_OFF_EXES};
use tauri::State;

pub fn execute_request_checked(
    db: &DbState,
    request: &HandsActionRequest,
) -> HandsActionResult {
    let settings = db.get_settings().unwrap_or_default();
    let win = capture::detect_active_window();
    let target_label = request.target_name.as_deref().unwrap_or("");
    let instr = request.instruction_line.as_deref().unwrap_or("");

    match evaluate_hands_safety(
        settings.hands_enabled,
        &win.active_app,
        target_label,
        instr,
        &request.action_kind,
        request.confirmed,
    ) {
        HandsSafetyDecision::Disabled(reason) => HandsActionResult::Disabled { reason },
        HandsSafetyDecision::Blocked { app_name, reason } => {
            HandsActionResult::Blocked { app_name, reason }
        }
        HandsSafetyDecision::NeedsConfirmation {
            target_label,
            reason,
            risk_kind,
        } => HandsActionResult::NeedsConfirmation {
            reason,
            target_label,
            risk_kind,
        },
        HandsSafetyDecision::Allowed => executor::execute_action_native(request),
    }
}

#[tauri::command]
pub async fn execute_step_action(
    db: State<'_, DbState>,
    request: HandsActionRequest,
) -> Result<HandsActionResult, String> {
    let db_ref = db.inner().clone();
    tokio::task::spawn_blocking(move || execute_request_checked(&db_ref, &request))
        .await
        .map_err(|e| format!("Hands task join failed: {}", e))
}

#[tauri::command]
pub async fn run_playbook_with_hands(
    db: State<'_, DbState>,
    playbook_id: String,
    confirmed: bool,
) -> Result<Vec<HandsActionResult>, String> {
    let settings = db.get_settings().unwrap_or_default();
    if !settings.hands_enabled {
        return Ok(vec![HandsActionResult::Disabled {
            reason: "Safe Hands automation is disabled by default.".to_string(),
        }]);
    }

    let playbooks = db.list_all_playbooks(None)?;
    let pb = playbooks
        .into_iter()
        .find(|p| p.id == playbook_id)
        .ok_or_else(|| format!("Playbook '{}' not found", playbook_id))?;

    let mut results = Vec::new();
    for step in pb.steps {
        let req = HandsActionRequest {
            action_kind: step
                .action_kind
                .clone()
                .unwrap_or_else(|| "click".to_string()),
            target_name: step.target_name.clone(),
            rect_px: None,
            text: None,
            shortcut: step.shortcut.clone(),
            instruction_line: Some(step.instruction_line.clone()),
            confirmed,
        };
        let db_ref = db.inner().clone();
        let res = tokio::task::spawn_blocking(move || execute_request_checked(&db_ref, &req))
            .await
            .map_err(|e| format!("Playbook step task failed: {}", e))?;
        let stop_loop = matches!(
            res,
            HandsActionResult::Blocked { .. }
                | HandsActionResult::NeedsConfirmation { .. }
                | HandsActionResult::Disabled { .. }
                | HandsActionResult::Error { .. }
        );
        results.push(res);
        if stop_loop {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(220)).await;
    }

    Ok(results)
}

#[tauri::command]
pub fn get_hands_protected_apps() -> Vec<String> {
    HANDS_OFF_EXES.iter().map(|s| s.to_string()).collect()
}
