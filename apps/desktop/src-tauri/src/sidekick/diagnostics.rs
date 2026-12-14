//! Scrubbed Diagnostics Report exporter for GuideLens.

use crate::brain::BrainState;
use crate::db::DbState;
use crate::memory::graph_md::local_now_components;
use crate::types::DiagnosticsResultDto;
use std::fs;
use std::path::PathBuf;

/// Scrubs API keys, tokens, emails, home folder paths, and OS username from text.
pub fn redact_sensitive_text(input: &str, home_dir: &str, username: &str) -> (String, usize) {
    let mut out = input.to_string();
    let mut count = 0usize;

    let home_trimmed = home_dir.trim();
    if home_trimmed.len() > 3 {
        let variants = [
            home_trimmed.to_string(),
            home_trimmed.replace('\\', "/"),
            home_trimmed.replace('\\', "\\\\"),
        ];
        for v in variants {
            if !v.is_empty() && out.contains(&v) {
                count += out.matches(&v).count();
                out = out.replace(&v, "~");
            }
        }
    }

    let prefixes = [
        "sk-ant-",
        "sk-proj-",
        "sk-or-",
        "sk-",
        "rk-",
        "pk-",
        "xai-",
        "AIza",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "gsk_",
        "eyJ",
    ];
    for prefix in prefixes {
        out = redact_prefixed_tokens(&out, prefix, &mut count);
    }

    out = redact_bearer_headers(&out, &mut count);
    out = redact_emails(&out, &mut count);

    let user_trimmed = username.trim();
    if user_trimmed.len() > 2 {
        out = redact_word_case_insensitive(&out, user_trimmed, "<user>", &mut count);
    }

    (out, count)
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+' | b'/' | b'=')
}

fn redact_prefixed_tokens(text: &str, prefix: &str, count: &mut usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut idx = 0usize;
    while let Some(pos) = text[idx..].find(prefix) {
        let abs = idx + pos;
        let left_ok = abs == 0 || !text.as_bytes()[abs - 1].is_ascii_alphanumeric();
        if !left_ok {
            out.push_str(&text[idx..abs + prefix.len()]);
            idx = abs + prefix.len();
            continue;
        }
        let mut end = abs + prefix.len();
        let bytes = text.as_bytes();
        while end < bytes.len() && is_token_char(bytes[end]) {
            end += 1;
        }
        if end - abs >= prefix.len() + 10 {
            out.push_str(&text[idx..abs]);
            out.push_str("<redacted-key>");
            *count += 1;
            idx = end;
        } else {
            out.push_str(&text[idx..abs + prefix.len()]);
            idx = abs + prefix.len();
        }
    }
    out.push_str(&text[idx..]);
    out
}

fn redact_bearer_headers(text: &str, count: &mut usize) -> String {
    let mut out = String::with_capacity(text.len());
    let lower = text.to_ascii_lowercase();
    let mut idx = 0usize;
    while let Some(pos) = lower[idx..].find("bearer ") {
        let abs = idx + pos;
        let val_start = abs + "bearer ".len();
        let mut end = val_start;
        let bytes = text.as_bytes();
        while end < bytes.len() && is_token_char(bytes[end]) {
            end += 1;
        }
        if end - val_start >= 10 {
            out.push_str(&text[idx..val_start]);
            out.push_str("<token>");
            *count += 1;
            idx = end;
        } else {
            out.push_str(&text[idx..val_start]);
            idx = val_start;
        }
    }
    out.push_str(&text[idx..]);
    out
}

fn redact_emails(text: &str, count: &mut usize) -> String {
    let mut result = Vec::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'@' && i > 0 && i + 1 < bytes.len() {
            let mut l = i;
            while l > 0
                && (bytes[l - 1].is_ascii_alphanumeric()
                    || matches!(bytes[l - 1], b'.' | b'_' | b'-' | b'+'))
            {
                l -= 1;
            }
            let mut r = i + 1;
            while r < bytes.len()
                && (bytes[r].is_ascii_alphanumeric() || matches!(bytes[r], b'.' | b'-'))
            {
                r += 1;
            }
            let domain = &text[i + 1..r];
            if l < i && domain.contains('.') && domain.len() >= 3 {
                let trim_len = i - l;
                let new_len = result.len().saturating_sub(trim_len);
                result.truncate(new_len);
                result.extend_from_slice(b"<email>");
                *count += 1;
                i = r;
                continue;
            }
        }
        result.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&result).into_owned()
}

fn redact_word_case_insensitive(
    text: &str,
    word: &str,
    replacement: &str,
    count: &mut usize,
) -> String {
    let lower_text = text.to_ascii_lowercase();
    let lower_word = word.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut idx = 0usize;
    let bytes = text.as_bytes();
    while let Some(pos) = lower_text[idx..].find(&lower_word) {
        let abs = idx + pos;
        let end = abs + lower_word.len();
        let left_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let right_ok = end >= bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            out.push_str(&text[idx..abs]);
            out.push_str(replacement);
            *count += 1;
            idx = end;
        } else {
            out.push_str(&text[idx..end]);
            idx = end;
        }
    }
    out.push_str(&text[idx..]);
    out
}

fn diagnostics_output_dir() -> PathBuf {
    if let Some(dl) = dirs::download_dir().filter(|p| p.is_dir()) {
        return dl;
    }
    if let Some(desk) = dirs::desktop_dir().filter(|p| p.is_dir()) {
        return desk;
    }
    dirs::home_dir().unwrap_or_else(std::env::temp_dir)
}

pub fn generate_diagnostics_report(
    db: &DbState,
    brain_state: &BrainState,
) -> Result<DiagnosticsResultDto, String> {
    let dt = local_now_components();
    let filename = format!(
        "guidelens-diagnostics-{:04}-{:02}-{:02}_{:02}-{:02}-{:02}.log",
        dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second
    );
    let out_path = diagnostics_output_dir().join(filename);

    let mut settings = db.get_settings().unwrap_or_default();
    settings.custom_api_base_url = settings
        .custom_api_base_url
        .map(|u| if u.trim().is_empty() { u } else { "<configured>".to_string() });
    settings.sync_folder_path = settings
        .sync_folder_path
        .map(|p| if p.trim().is_empty() { p } else { "<sync-folder>".to_string() });

    let latency = brain_state.latency_stats(15);
    let cooldowns = brain_state.list_cooldowns();
    let configured_providers = brain_state.secrets.list_api_key_providers().unwrap_or_default();
    let playbooks = db.list_all_playbooks(None).unwrap_or_default();
    let items = db.list_sidekick_items(None).unwrap_or_default();
    let facts = db.list_sidekick_facts().unwrap_or_default();
    let routines = db.list_sidekick_routines().unwrap_or_default();
    let days = db.list_screenday_days(7).unwrap_or_default();

    let raw = format!(
        "GuideLens Diagnostics Report\n\
         Version: {}\n\
         OS: {} ({})\n\
         Generated: {:04}-{:02}-{:02} {:02}:{:02}:{:02}\n\n\
         --- Settings (Scrubbed) ---\n{}\n\n\
         --- Configured Providers ---\n{:?}\n\n\
         --- Active Cooldowns ---\n{}\n\n\
         --- Latency Stats (samples={}) ---\n{}\n\n\
         --- Memory & Sidekick Counts ---\n\
         playbooks={} sidekick_items={} sidekick_facts={} routines={} screenday_days={}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        dt.year,
        dt.month,
        dt.day,
        dt.hour,
        dt.minute,
        dt.second,
        serde_json::to_string_pretty(&settings).unwrap_or_default(),
        configured_providers,
        serde_json::to_string_pretty(&cooldowns).unwrap_or_default(),
        latency.count,
        serde_json::to_string_pretty(&latency.average).unwrap_or_default(),
        playbooks.len(),
        items.len(),
        facts.len(),
        routines.len(),
        days.len(),
    );

    let home = dirs::home_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let username = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default();

    let (scrubbed, redacted_items) = redact_sensitive_text(&raw, &home, &username);
    fs::write(&out_path, scrubbed.as_bytes())
        .map_err(|e| format!("Failed to write diagnostics report: {}", e))?;

    #[cfg(windows)]
    {
        let arg = format!("/select,\"{}\"", out_path.to_string_lossy());
        let _ = std::process::Command::new("explorer.exe").arg(arg).spawn();
    }

    Ok(DiagnosticsResultDto {
        file_path: out_path.to_string_lossy().into_owned(),
        bytes: scrubbed.len(),
        redacted_items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubs_keys_tokens_emails_home_and_username() {
        let sample = "User alice at C:\\Users\\alice\\docs used sk-proj-1234567890abcdef12345 and Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.aaa.bbb email alice@example.com";
        let (clean, count) = redact_sensitive_text(sample, "C:\\Users\\alice", "alice");
        assert!(!clean.contains("sk-proj-"));
        assert!(!clean.contains("eyJhbGciOi"));
        assert!(!clean.contains("alice@example.com"));
        assert!(!clean.contains("C:\\Users\\alice"));
        assert!(clean.contains("~\\docs"));
        assert!(clean.contains("<redacted-key>"));
        assert!(clean.contains("<email>"));
        assert!(count >= 4);
    }
}
