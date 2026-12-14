//! Opt-in automation safety guardrails: default-OFF toggle, hard `HANDS_OFF_EXES` blocklist,
//! and explicit confirmation gates for destructive/financial/send actions.

use std::path::Path;

pub const HANDS_OFF_EXES: &[&str] = &[
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "windowsterminal.exe",
    "wt.exe",
    "regedit.exe",
    "taskmgr.exe",
    "mmc.exe",
    "systemsettings.exe",
    "consent.exe",
    "credentialuibroker.exe",
    "1password.exe",
    "bitwarden.exe",
    "keepass.exe",
    "keepassxc.exe",
];

pub const RISKY_ACTION_KEYWORDS: &[&str] = &[
    "delete",
    "remove",
    "erase",
    "uninstall",
    "format",
    "factory reset",
    "wipe",
    "send",
    "submit",
    "publish",
    "pay",
    "purchase",
    "checkout",
    "transfer",
    "confirm payment",
    "buy now",
    "authorize",
    "grant permission",
    "allow access",
    "install",
    "run as administrator",
    "shutdown",
    "restart",
    "sign out",
    "revoke",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandsSafetyDecision {
    Allowed,
    Disabled(String),
    Blocked { app_name: String, reason: String },
    NeedsConfirmation { target_label: String, reason: String, risk_kind: String },
}

pub fn normalize_exe_basename(exe_or_path: &str) -> String {
    let trimmed = exe_or_path.trim().trim_matches('"');
    Path::new(trimmed)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(trimmed)
        .to_ascii_lowercase()
}

pub fn is_hands_off_exe(active_app: &str) -> bool {
    let base = normalize_exe_basename(active_app);
    HANDS_OFF_EXES.iter().any(|p| *p == base)
}

pub fn classify_risk_keyword(label: &str) -> Option<&'static str> {
    let lower = label.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    for kw in RISKY_ACTION_KEYWORDS {
        if lower == *kw
            || lower.contains(&format!("{} ", kw))
            || lower.contains(&format!(" {}", kw))
            || lower.ends_with(kw)
        {
            return Some(*kw);
        }
    }
    None
}

pub fn is_risky_click_label(label: &str) -> bool {
    classify_risk_keyword(label).is_some()
}

pub fn evaluate_hands_safety(
    hands_enabled: bool,
    active_app: &str,
    target_label: &str,
    instruction_line: &str,
    action_kind: &str,
    confirmed: bool,
) -> HandsSafetyDecision {
    if !hands_enabled {
        return HandsSafetyDecision::Disabled(
            "Safe Hands automation is disabled by default. Enable it in Control Center -> Sidekick.".to_string(),
        );
    }

    if is_hands_off_exe(active_app) {
        let clean = normalize_exe_basename(active_app);
        return HandsSafetyDecision::Blocked {
            app_name: clean.clone(),
            reason: format!(
                "Blocked for safety: '{}' is a protected terminal, admin, or password manager app.",
                clean
            ),
        };
    }

    if !confirmed {
        let combined = if target_label.trim().is_empty() {
            instruction_line
        } else {
            target_label
        };
        if let Some(kw) = classify_risk_keyword(combined)
            .or_else(|| classify_risk_keyword(instruction_line))
        {
            let shown_label = if !target_label.trim().is_empty() {
                target_label.trim().to_string()
            } else {
                instruction_line.trim().to_string()
            };
            return HandsSafetyDecision::NeedsConfirmation {
                target_label: shown_label,
                reason: format!(
                    "Action '{}' matches safety keyword '{}' and requires explicit confirmation.",
                    action_kind, kw
                ),
                risk_kind: kw.to_string(),
            };
        }
    }

    HandsSafetyDecision::Allowed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_by_default_blocks_everything() {
        let d = evaluate_hands_safety(false, "notepad.exe", "File", "Click File", "click", false);
        assert!(matches!(d, HandsSafetyDecision::Disabled(_)));
    }

    #[test]
    fn hands_off_exes_blocked_even_if_confirmed() {
        for exe in HANDS_OFF_EXES {
            let d = evaluate_hands_safety(true, exe, "Run", "Click Run", "click", true);
            assert!(
                matches!(d, HandsSafetyDecision::Blocked { .. }),
                "{} must be blocked",
                exe
            );
            let upper = format!(r"C:\Windows\System32\{}", exe.to_ascii_uppercase());
            assert!(is_hands_off_exe(&upper));
        }
    }

    #[test]
    fn risky_clicks_require_confirmation_until_confirmed() {
        let pending = evaluate_hands_safety(
            true,
            "chrome.exe",
            "Delete Account",
            "Click Delete Account",
            "click",
            false,
        );
        assert!(matches!(pending, HandsSafetyDecision::NeedsConfirmation { .. }));

        let allowed = evaluate_hands_safety(
            true,
            "chrome.exe",
            "Delete Account",
            "Click Delete Account",
            "click",
            true,
        );
        assert_eq!(allowed, HandsSafetyDecision::Allowed);
    }

    #[test]
    fn safe_click_is_allowed() {
        let d = evaluate_hands_safety(
            true,
            "notepad.exe",
            "Export PNG",
            "Click Export PNG",
            "click",
            false,
        );
        assert_eq!(d, HandsSafetyDecision::Allowed);
    }
}
