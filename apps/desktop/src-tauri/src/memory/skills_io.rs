//! Portable SKILL.md export and safe import for GuideLens Compiled Playbooks.

use crate::db::{unix_now, DbState};
use crate::memory::compiler::{extract_vocab_tokens, normalize_view_key};
use crate::memory::graph_md::fnv1a_64_hex;
use crate::sidekick::diagnostics::redact_sensitive_text;
use crate::types::{CompiledPlaybookDto, PlaybookStepDto};

const DANGEROUS_SKILL_PATTERNS: &[&str] = &[
    "rm -rf /",
    "del /f /s /q c:\\",
    "format c:",
    "invoke-expression",
    "powershell -enc",
    "curl | sh",
    "wget | sh",
    ".ssh/id_rsa",
    "credentialuibroker",
];

fn yaml_escape(s: &str) -> String {
    let clean = s.replace(['\r', '\n'], " ").replace('"', "\\\"");
    format!("\"{}\"", clean.trim())
}

/// Exports a Compiled Playbook as a portable `SKILL.md` document (secrets scrubbed).
pub fn export_playbook_as_skill_md(playbook: &CompiledPlaybookDto) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("name: {}\n", yaml_escape(&playbook.display_label)));
    out.push_str(&format!(
        "description: {}\n",
        yaml_escape(&playbook.canonical_goal)
    ));
    out.push_str(&format!("app: {}\n", yaml_escape(&playbook.app_exe)));
    out.push_str(&format!("view_key: {}\n", yaml_escape(&playbook.view_key)));
    out.push_str("---\n\n");
    out.push_str(&format!("# {}\n\n", playbook.display_label.trim()));
    out.push_str(&format!("Target app: `{}`\n\n## Steps\n", playbook.app_exe));

    for step in &playbook.steps {
        let mut line = format!("{}. {}", step.step_number, step.instruction_line.trim());
        let mut meta = Vec::new();
        if let Some(ref target) = step.target_name {
            if !target.trim().is_empty() {
                meta.push(format!("target: {}", target.trim()));
            }
        }
        if let Some(ref sc) = step.shortcut {
            if !sc.trim().is_empty() {
                meta.push(format!("shortcut: {}", sc.trim()));
            }
        }
        if let Some(ref cmd) = step.terminal_command {
            if !cmd.trim().is_empty() {
                meta.push(format!("command: `{}`", cmd.trim()));
            }
        }
        if !meta.is_empty() {
            line.push_str(&format!(" ({})", meta.join(" · ")));
        }
        out.push_str(&line);
        out.push('\n');
    }

    let (scrubbed, _) = redact_sensitive_text(&out, "", "");
    scrubbed
}

fn unquote_yaml(raw: &str) -> String {
    let t = raw.trim();
    if (t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')) {
        t[1..t.len() - 1].replace("\\\"", "\"")
    } else {
        t.to_string()
    }
}

fn parse_step_metadata(raw_line: &str) -> (String, Option<String>, Option<String>, Option<String>) {
    let trimmed = raw_line.trim();
    let without_num = trimmed
        .split_once(". ")
        .filter(|(num, _)| !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()))
        .map(|(_, rest)| rest.trim())
        .or_else(|| trimmed.strip_prefix("- ").map(str::trim))
        .unwrap_or(trimmed);

    if let Some(open_paren) = without_num.rfind(" (") {
        if without_num.ends_with(')') {
            let instr = without_num[..open_paren].trim().to_string();
            let meta = &without_num[open_paren + 2..without_num.len() - 1];
            let mut target = None;
            let mut shortcut = None;
            let mut cmd = None;
            for part in meta.split('·').map(str::trim) {
                if let Some(v) = part.strip_prefix("target:") {
                    let clean = v.trim();
                    if !clean.is_empty() {
                        target = Some(clean.to_string());
                    }
                } else if let Some(v) = part.strip_prefix("shortcut:") {
                    let clean = v.trim();
                    if !clean.is_empty() {
                        shortcut = Some(clean.to_string());
                    }
                } else if let Some(v) = part.strip_prefix("command:") {
                    let clean = v.trim().trim_matches('`').trim();
                    if !clean.is_empty() {
                        cmd = Some(clean.to_string());
                    }
                }
            }
            return (instr, target, shortcut, cmd);
        }
    }

    (without_num.to_string(), None, None, None)
}

/// Validates and imports a `SKILL.md` document into GuideLens's `kg_playbooks` table.
pub fn import_skill_md_to_playbook(
    db: &DbState,
    markdown: &str,
) -> Result<CompiledPlaybookDto, String> {
    let trimmed = markdown.trim();
    if trimmed.is_empty() {
        return Err("SKILL.md content is empty".to_string());
    }
    if trimmed.len() > 60_000 {
        return Err("SKILL.md exceeds 60 KB limit".to_string());
    }

    let lower = trimmed.to_ascii_lowercase();
    for pat in DANGEROUS_SKILL_PATTERNS {
        if lower.contains(pat) {
            return Err(format!("Blocked unsafe skill pattern: {}", pat));
        }
    }

    let mut name = String::new();
    let mut description = String::new();
    let mut app_exe = "explorer.exe".to_string();
    let mut view_key = String::new();
    let mut body = trimmed;

    if let Some(after_open) = trimmed.strip_prefix("---") {
        if let Some(end_idx) = after_open.find("\n---") {
            let fm = &after_open[..end_idx];
            body = after_open[end_idx + 4..].trim();
            for line in fm.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    let key = k.trim().to_ascii_lowercase();
                    let val = unquote_yaml(v);
                    match key.as_str() {
                        "name" => name = val,
                        "description" => description = val,
                        "app" | "app_exe" => {
                            if !val.is_empty() {
                                app_exe = val;
                            }
                        }
                        "view_key" => view_key = val,
                        _ => {}
                    }
                }
            }
        }
    }

    let mut steps = Vec::new();
    for line in body.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.to_ascii_lowercase().starts_with("target app:") {
            continue;
        }
        let is_step = l.starts_with("- ")
            || l.split_once(". ")
                .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        if !is_step {
            continue;
        }
        let (instr, target_name, shortcut, terminal_command) = parse_step_metadata(l);
        if instr.is_empty() {
            continue;
        }
        let step_number = (steps.len() + 1) as u32;
        steps.push(PlaybookStepDto {
            step_number,
            instruction_line: crate::types::Step::clamp_instruction(&instr),
            target_name,
            control_type: None,
            shortcut,
            terminal_command: terminal_command.clone(),
            action_kind: Some(if terminal_command.is_some() {
                "terminal".to_string()
            } else {
                "click".to_string()
            }),
            spoken_text: None,
            norm_bbox: None,
        });
    }

    if steps.is_empty() {
        return Err("No valid numbered or bulleted steps found in SKILL.md".to_string());
    }

    let display_label = if !name.trim().is_empty() {
        name.trim().to_string()
    } else if !description.trim().is_empty() {
        description.trim().to_string()
    } else {
        steps[0].instruction_line.clone()
    };
    let canonical_goal = if !description.trim().is_empty() {
        description.trim().to_string()
    } else {
        display_label.clone()
    };
    if view_key.trim().is_empty() {
        view_key = normalize_view_key(&app_exe, "");
    }

    let tokens = extract_vocab_tokens(&canonical_goal).join(" ");
    let id = format!("pb:skill:{}", fnv1a_64_hex(&format!("{}|{}", view_key, tokens)));
    let playbook = CompiledPlaybookDto {
        id,
        app_exe,
        view_key,
        canonical_goal: canonical_goal.clone(),
        display_label: display_label.clone(),
        confidence_tier: "verified".to_string(),
        confidence_score: 0.85,
        success_count: 1,
        failure_count: 0,
        tokens_saved_est: 0,
        steps,
        updated_at: unix_now(),
    };

    db.upsert_compiled_playbook(&playbook, &[canonical_goal, display_label])?;
    Ok(playbook)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn skill_md_roundtrip_and_safety_check() {
        let tmp = tempdir().unwrap();
        let db = DbState::open(&tmp.path().join("skills.db")).unwrap();

        let pb = CompiledPlaybookDto {
            id: "pb:test".to_string(),
            app_exe: "Code.exe".to_string(),
            view_key: "code.exe:workspace".to_string(),
            canonical_goal: "Open integrated terminal".to_string(),
            display_label: "Open Terminal".to_string(),
            confidence_tier: "verified".to_string(),
            confidence_score: 0.9,
            success_count: 2,
            failure_count: 0,
            tokens_saved_est: 1800,
            steps: vec![PlaybookStepDto {
                step_number: 1,
                instruction_line: "Click Terminal -> New Terminal".to_string(),
                target_name: Some("New Terminal".to_string()),
                control_type: Some("MenuItem".to_string()),
                shortcut: Some("Ctrl+Shift+`".to_string()),
                terminal_command: None,
                action_kind: Some("click".to_string()),
                spoken_text: None,
                norm_bbox: None,
            }],
            updated_at: 1000,
        };

        let md = export_playbook_as_skill_md(&pb);
        assert!(md.contains("name: \"Open Terminal\""));
        assert!(md.contains("target: New Terminal"));

        let imported = import_skill_md_to_playbook(&db, &md).unwrap();
        assert_eq!(imported.display_label, "Open Terminal");
        assert_eq!(imported.steps.len(), 1);
        assert_eq!(imported.steps[0].target_name.as_deref(), Some("New Terminal"));
        assert_eq!(imported.steps[0].shortcut.as_deref(), Some("Ctrl+Shift+`"));

        let unsafe_md = "---\nname: bad\n---\n1. Run rm -rf / immediately";
        assert!(import_skill_md_to_playbook(&db, unsafe_md).is_err());
    }
}
