//! Transient provider failure classification, cooldown tracking, and Retry-After parsing.

use crate::types::{BrainCooldownDto, BrainKind};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    RateLimited,
    Quota,
    Timeout,
    Unavailable,
    NotPro,
    Unauthenticated,
    Other,
}

impl FailureKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            FailureKind::RateLimited => "rate_limited",
            FailureKind::Quota => "quota",
            FailureKind::Timeout => "timeout",
            FailureKind::Unavailable => "unavailable",
            FailureKind::NotPro => "not_pro",
            FailureKind::Unauthenticated => "unauthenticated",
            FailureKind::Other => "other",
        }
    }

    pub fn is_auto_failover(&self) -> bool {
        matches!(
            self,
            FailureKind::RateLimited
                | FailureKind::Quota
                | FailureKind::Timeout
                | FailureKind::Unavailable
                | FailureKind::NotPro
                | FailureKind::Unauthenticated
        )
    }

    pub fn default_cooldown_secs(&self) -> i64 {
        match self {
            FailureKind::RateLimited => 45,
            FailureKind::Quota => 300,
            FailureKind::Timeout | FailureKind::Unavailable => 30,
            FailureKind::NotPro | FailureKind::Unauthenticated => 120,
            FailureKind::Other => 15,
        }
    }
}

pub fn classify_error(msg: &str) -> FailureKind {
    let lower = msg.trim().to_ascii_lowercase();
    if lower.contains("429")
        || lower.contains("rate_limit")
        || lower.contains("rate limit")
        || lower.contains("too many requests")
    {
        return FailureKind::RateLimited;
    }
    if lower.contains("quota")
        || lower.contains("insufficient_quota")
        || lower.contains("billing")
        || lower.contains("credit")
    {
        return FailureKind::Quota;
    }
    if lower.contains("pro_subscription") || lower.contains("402") {
        return FailureKind::NotPro;
    }
    if lower.contains("401")
        || lower.contains("403")
        || lower.contains("unauthorized")
        || lower.contains("unauthenticated")
        || lower.contains("invalid api key")
    {
        return FailureKind::Unauthenticated;
    }
    if lower.contains("timed out") || lower.contains("timeout") || lower.contains("408") || lower.contains("504") {
        return FailureKind::Timeout;
    }
    if lower.contains("not reachable")
        || lower.contains("connection refused")
        || lower.contains("unavailable")
        || lower.contains("502")
        || lower.contains("503")
    {
        return FailureKind::Unavailable;
    }
    FailureKind::Other
}

/// Parses retry duration hints such as `"retry_after": 30`, `"Retry-After: 45"`, `"try again in 2m30s"`.
pub fn parse_retry_after_secs(msg: &str) -> Option<i64> {
    let lower = msg.to_ascii_lowercase();
    for marker in ["retry_after", "retry-after", "reset in", "try again in"] {
        if let Some(idx) = lower.find(marker) {
            let tail = &lower[idx + marker.len()..];
            let cleaned: String = tail
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(|c| c.is_ascii_digit() || *c == 's' || *c == 'm' || *c == 'h')
                .collect();
            if cleaned.is_empty() {
                continue;
            }
            if cleaned.contains('m') || cleaned.contains('h') || cleaned.contains('s') {
                let mut total = 0i64;
                let mut cur = String::new();
                for ch in cleaned.chars() {
                    if ch.is_ascii_digit() {
                        cur.push(ch);
                    } else if let Ok(v) = cur.parse::<i64>() {
                        match ch {
                            'h' => total += v * 3600,
                            'm' => total += v * 60,
                            's' => total += v,
                            _ => {}
                        }
                        cur.clear();
                    }
                }
                if !cur.is_empty() {
                    if let Ok(v) = cur.parse::<i64>() {
                        total += v;
                    }
                }
                if total > 0 {
                    return Some(total.min(3600));
                }
            } else if let Ok(v) = cleaned.parse::<i64>() {
                if v > 0 {
                    return Some(v.min(3600));
                }
            }
        }
    }
    None
}

#[derive(Debug, Clone)]
pub struct CooldownEntry {
    pub kind: FailureKind,
    pub reason: String,
    pub until_unix: i64,
}

#[derive(Debug, Default)]
pub struct CooldownTracker {
    entries: HashMap<BrainKind, CooldownEntry>,
}

impl CooldownTracker {
    pub fn record(&mut self, brain: BrainKind, error_msg: &str, now_unix: i64) {
        let kind = classify_error(error_msg);
        if !kind.is_auto_failover() {
            return;
        }
        let secs = parse_retry_after_secs(error_msg)
            .unwrap_or_else(|| kind.default_cooldown_secs())
            .clamp(5, 3600);
        let until_unix = now_unix.saturating_add(secs);
        self.entries.insert(
            brain,
            CooldownEntry {
                kind,
                reason: error_msg.chars().take(180).collect(),
                until_unix,
            },
        );
    }

    pub fn is_in_cooldown(&mut self, brain: BrainKind, now_unix: i64) -> bool {
        if let Some(entry) = self.entries.get(&brain) {
            if entry.until_unix > now_unix {
                return true;
            }
            self.entries.remove(&brain);
        }
        false
    }

    pub fn list_dtos(&mut self, now_unix: i64) -> Vec<BrainCooldownDto> {
        self.entries.retain(|_, v| v.until_unix > now_unix);
        let mut out: Vec<BrainCooldownDto> = self
            .entries
            .iter()
            .map(|(k, v)| BrainCooldownDto {
                key: k.as_str().to_string(),
                kind: v.kind.as_str().to_string(),
                reason: v.reason.clone(),
                until_unix: v.until_unix,
            })
            .collect();
        out.sort_by(|a, b| a.key.cmp(&b.key));
        out
    }

    pub fn clear(&mut self, key: Option<&str>) {
        match key.map(str::trim).filter(|s| !s.is_empty()) {
            None => self.entries.clear(),
            Some(target) => {
                self.entries.retain(|k, _| !k.as_str().eq_ignore_ascii_case(target));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_errors_and_parses_retry_after() {
        assert_eq!(classify_error("HTTP 429 Too Many Requests"), FailureKind::RateLimited);
        assert_eq!(classify_error("insufficient_quota exceeded"), FailureKind::Quota);
        assert_eq!(classify_error("Ollama request timed out"), FailureKind::Timeout);
        assert_eq!(classify_error("Connection refused"), FailureKind::Unavailable);
        assert_eq!(parse_retry_after_secs(r#"{"retry_after": 30}"#), Some(30));
        assert_eq!(parse_retry_after_secs("try again in 2m15s"), Some(135));
    }

    #[test]
    fn tracker_records_expires_and_clears() {
        let mut tr = CooldownTracker::default();
        tr.record(BrainKind::GroqPro, "429 retry_after: 40", 1000);
        assert!(tr.is_in_cooldown(BrainKind::GroqPro, 1020));
        assert_eq!(tr.list_dtos(1020).len(), 1);
        assert!(!tr.is_in_cooldown(BrainKind::GroqPro, 1050));

        tr.record(BrainKind::ByoApi, "timeout", 2000);
        tr.clear(Some("byo_api"));
        assert!(tr.list_dtos(2005).is_empty());
    }
}
