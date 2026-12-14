//! Natural-language time, repeat-rule, and direct zero-token Sidekick intent parser.

use crate::memory::graph_md::{
    days_from_civil, local_utc_offset_secs, unix_to_civil_components,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidekickDirectIntent {
    AddReminder {
        title: String,
        due_at: Option<i64>,
        repeat_rule: Option<String>,
    },
    AddCommitment {
        title: String,
        due_at: Option<i64>,
    },
    RememberFact {
        category: String,
        content: String,
    },
    StartFocus {
        minutes: u32,
        task: String,
    },
    StopFocus,
    ShowBriefing,
    ScheduleRoutine {
        title: String,
        repeat_rule: String,
        next_run_at: i64,
        prompt: String,
    },
}

fn trim_outer_punct(s: &str) -> String {
    s.trim()
        .trim_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?'))
        .trim()
        .to_string()
}

fn day_of_week_from_unix(local_unix: i64) -> u32 {
    // 1970-01-01 was Thursday (4, where 0=Sun, 1=Mon, ..., 6=Sat)
    let days = local_unix.div_euclid(86_400);
    ((days + 4).rem_euclid(7)) as u32
}

fn parse_clock_hm(text: &str) -> Option<(u32, u32)> {
    let lower = text.trim().to_ascii_lowercase();
    let lower = lower.strip_prefix("at ").unwrap_or(&lower).trim();

    let (is_am, is_pm, core) = if let Some(s) = lower.strip_suffix("am") {
        (true, false, s.trim())
    } else if let Some(s) = lower.strip_suffix("pm") {
        (false, true, s.trim())
    } else {
        (false, false, lower)
    };

    let (hour_str, min_str) = if let Some((h, m)) = core.split_once(':') {
        (h.trim(), m.trim())
    } else if is_am || is_pm {
        (core, "0")
    } else {
        return None;
    };

    let mut hour: u32 = hour_str.parse().ok()?;
    let min: u32 = min_str.parse().ok()?;
    if min >= 60 {
        return None;
    }
    if is_am || is_pm {
        if hour == 0 || hour > 12 {
            return None;
        }
        if is_pm && hour < 12 {
            hour += 12;
        } else if is_am && hour == 12 {
            hour = 0;
        }
    } else if hour >= 24 {
        return None;
    }
    Some((hour, min))
}

fn parse_iso_local_datetime(expr: &str, offset: i64) -> Option<i64> {
    let clean = expr.trim();
    let (date_part, time_part) = if let Some((d, t)) = clean.split_once(['T', 't']) {
        (d, Some(t))
    } else if let Some((d, t)) = clean.split_once(' ') {
        (d, Some(t))
    } else {
        (clean, None)
    };
    let mut parts = date_part.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (hour, min) = match time_part {
        Some(t) => parse_clock_hm(t)?,
        None => (9, 0),
    };
    let days = days_from_civil(year, month, day);
    let local_secs = days * 86_400 + i64::from(hour) * 3600 + i64::from(min) * 60;
    Some(local_secs - offset)
}

/// Parses natural-language due times into Unix epoch seconds.
/// Supports: `"in 15m"`, `"in 2 hours"`, `"in 45s"`, `"tomorrow at 9am"`, `"at 4:30pm"`, `"YYYY-MM-DDTHH:MM"`.
pub fn parse_due_time(expr: &str, now_unix: i64) -> Option<i64> {
    let lower = expr.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }

    if let Some(rest) = lower.strip_prefix("in ") {
        let tokens: Vec<&str> = rest.split_whitespace().collect();
        if let Some(first) = tokens.first() {
            let digits_len = first.bytes().take_while(|b| b.is_ascii_digit()).count();
            if digits_len > 0 {
                let qty: i64 = first[..digits_len].parse().ok()?;
                let unit = if digits_len < first.len() {
                    &first[digits_len..]
                } else {
                    tokens.get(1).copied().unwrap_or("")
                };
                let mult = match unit {
                    "s" | "sec" | "secs" | "second" | "seconds" => 1,
                    "m" | "min" | "mins" | "minute" | "minutes" => 60,
                    "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
                    "d" | "day" | "days" => 86_400,
                    _ => return None,
                };
                return Some(now_unix + qty.saturating_mul(mult));
            }
        }
    }

    let offset = local_utc_offset_secs();
    if let Some(iso) = parse_iso_local_datetime(&lower, offset) {
        return Some(iso);
    }

    let local_now = now_unix + offset;
    let dt = unix_to_civil_components(local_now);
    let today_days = days_from_civil(i64::from(dt.year), dt.month, dt.day);

    if let Some(rest) = lower.strip_prefix("tomorrow") {
        let rest = rest.trim();
        let (hour, min) = if rest.is_empty() {
            (9, 0)
        } else {
            parse_clock_hm(rest)?
        };
        let target_local = (today_days + 1) * 86_400 + i64::from(hour) * 3600 + i64::from(min) * 60;
        return Some(target_local - offset);
    }

    if let Some((hour, min)) = parse_clock_hm(&lower) {
        let mut target_local = today_days * 86_400 + i64::from(hour) * 3600 + i64::from(min) * 60;
        if target_local <= local_now {
            target_local += 86_400;
        }
        return Some(target_local - offset);
    }

    None
}

/// Normalizes repeat expressions (`daily`, `weekdays`, `weekly`, `monthly`, `every 2 hours`, `mon,wed,fri`).
pub fn parse_repeat_rule(expr: &str) -> Option<String> {
    let lower = expr.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "none" {
        return None;
    }
    match lower.as_str() {
        "daily" | "every day" => return Some("daily".to_string()),
        "weekdays" | "every weekday" | "every weekdays" => return Some("weekdays".to_string()),
        "weekly" | "every week" => return Some("weekly".to_string()),
        "monthly" | "every month" => return Some("monthly".to_string()),
        _ => {}
    }

    if let Some(rest) = lower.strip_prefix("every ") {
        let parts: Vec<&str> = rest.split_whitespace().collect();
        if let Some(first) = parts.first() {
            let digits_len = first.bytes().take_while(|b| b.is_ascii_digit()).count();
            if digits_len > 0 {
                let qty: u32 = first[..digits_len].parse().ok()?;
                let unit = if digits_len < first.len() {
                    &first[digits_len..]
                } else {
                    parts.get(1).copied().unwrap_or("")
                };
                if qty == 0 {
                    return None;
                }
                if unit.starts_with('h') {
                    return Some(format!("every_{}h", qty));
                }
                if unit.starts_with('m') {
                    return Some(format!("every_{}m", qty.max(5)));
                }
            }
        }
    }

    if let Some(rest) = lower.strip_prefix("every_") {
        if rest.ends_with('h') || rest.ends_with('m') {
            return Some(format!("every_{}", rest));
        }
    }

    let days: Vec<&str> = lower
        .split(',')
        .map(str::trim)
        .filter(|d| matches!(*d, "sun" | "mon" | "tue" | "wed" | "thu" | "fri" | "sat"))
        .collect();
    if !days.is_empty() {
        return Some(days.join(","));
    }

    None
}

fn day_name_to_num(name: &str) -> Option<u32> {
    match name {
        "sun" => Some(0),
        "mon" => Some(1),
        "tue" => Some(2),
        "wed" => Some(3),
        "thu" => Some(4),
        "fri" => Some(5),
        "sat" => Some(6),
        _ => None,
    }
}

/// Computes the next occurrence strictly after `now_unix` while preserving the clock time of `base_unix`.
/// Missed runs during sleep collapse into a single next future occurrence (never a backlog burst).
pub fn compute_next_occurrence(rule: &str, base_unix: i64, now_unix: i64) -> Option<i64> {
    let norm = parse_repeat_rule(rule)?;
    if let Some(rest) = norm.strip_prefix("every_") {
        let step_secs: i64 = if let Some(h) = rest.strip_suffix('h') {
            h.parse::<i64>().ok()? * 3600
        } else {
            let m = rest.strip_suffix('m')?;
            m.parse::<i64>().ok()?.max(5) * 60
        };
        if step_secs <= 0 {
            return None;
        }
        let mut next = base_unix;
        if next <= now_unix {
            let behind = (now_unix - next) / step_secs + 1;
            next += behind * step_secs;
        }
        return Some(next);
    }

    let step_days: Option<i64> = match norm.as_str() {
        "daily" => Some(1),
        "weekly" => Some(7),
        "monthly" => Some(30),
        _ => None,
    };
    if let Some(d) = step_days {
        let step_secs = d * 86_400;
        let mut next = base_unix;
        if next <= now_unix {
            let behind = (now_unix - next) / step_secs + 1;
            next += behind * step_secs;
        }
        return Some(next);
    }

    let allowed_days: Vec<u32> = if norm == "weekdays" {
        vec![1, 2, 3, 4, 5]
    } else {
        norm.split(',').filter_map(day_name_to_num).collect()
    };
    if allowed_days.is_empty() {
        return None;
    }

    let offset = local_utc_offset_secs();
    let mut candidate = base_unix;
    if candidate <= now_unix {
        let behind = (now_unix - candidate) / 86_400 + 1;
        candidate += behind * 86_400;
    }
    for _ in 0..14 {
        let dow = day_of_week_from_unix(candidate + offset);
        if candidate > now_unix && allowed_days.contains(&dow) {
            return Some(candidate);
        }
        candidate += 86_400;
    }
    None
}

/// Extracts a zero-token Sidekick intent from user text when clearly phrased as a sidekick command.
pub fn parse_sidekick_command(query: &str, now_unix: i64) -> Option<SidekickDirectIntent> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();

    if matches!(
        lower.as_str(),
        "morning briefing"
            | "morning brief"
            | "what's on today"
            | "whats on today"
            | "what is on today"
            | "brief me"
            | "daily briefing"
    ) {
        return Some(SidekickDirectIntent::ShowBriefing);
    }

    if matches!(
        lower.as_str(),
        "stop focus" | "stop focus mode" | "end focus" | "end focus mode"
    ) {
        return Some(SidekickDirectIntent::StopFocus);
    }

    if lower.starts_with("focus for ") || lower.starts_with("start focus") {
        let mut minutes = 25u32;
        for tok in lower.split_whitespace() {
            let digits_len = tok.bytes().take_while(|b| b.is_ascii_digit()).count();
            if digits_len > 0 {
                if let Ok(val) = tok[..digits_len].parse::<u32>() {
                    minutes = val.clamp(5, 240);
                    break;
                }
            }
        }
        let task = trimmed
            .split_once(" on ")
            .map(|(_, t)| trim_outer_punct(t))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Deep focus session".to_string());
        return Some(SidekickDirectIntent::StartFocus { minutes, task });
    }

    for prefix in ["remember that ", "note that "] {
        if lower.starts_with(prefix) {
            let content = trim_outer_punct(&trimmed[prefix.len()..]);
            if !content.is_empty() {
                let category = if content.to_ascii_lowercase().contains("prefer")
                    || content.to_ascii_lowercase().contains("like")
                {
                    "preference"
                } else {
                    "personal"
                };
                return Some(SidekickDirectIntent::RememberFact {
                    category: category.to_string(),
                    content,
                });
            }
        }
    }

    if lower.starts_with("remind me ") {
        let rest = &trimmed["remind me ".len()..];
        let rest_lower = rest.to_ascii_lowercase();

        if let Some((head, task_part)) = rest.split_once(" to ") {
            let head_lower = head.to_ascii_lowercase();
            let (repeat_rule, due_at) = if head_lower.contains("every weekday") {
                let time_part = head_lower
                    .split("every weekday")
                    .nth(1)
                    .unwrap_or("at 9am")
                    .trim();
                let due = parse_due_time(if time_part.is_empty() { "at 9am" } else { time_part }, now_unix)
                    .unwrap_or(now_unix + 3600);
                (Some("weekdays".to_string()), Some(due))
            } else if head_lower.contains("every day") || head_lower.contains("daily") {
                let time_part = head_lower
                    .split("every day")
                    .nth(1)
                    .or_else(|| head_lower.split("daily").nth(1))
                    .unwrap_or("at 9am")
                    .trim();
                let due = parse_due_time(if time_part.is_empty() { "at 9am" } else { time_part }, now_unix)
                    .unwrap_or(now_unix + 3600);
                (Some("daily".to_string()), Some(due))
            } else {
                (None, parse_due_time(head, now_unix))
            };

            let title = trim_outer_punct(task_part);
            if !title.is_empty() {
                return Some(SidekickDirectIntent::AddReminder {
                    title,
                    due_at: due_at.or(Some(now_unix + 1800)),
                    repeat_rule,
                });
            }
        }

        if let Some(in_idx) = rest_lower.find(" in ") {
            let title = trim_outer_punct(&rest[..in_idx]);
            let due_expr = rest[in_idx + 1..].trim();
            if !title.is_empty() {
                return Some(SidekickDirectIntent::AddReminder {
                    title,
                    due_at: parse_due_time(due_expr, now_unix).or(Some(now_unix + 1800)),
                    repeat_rule: None,
                });
            }
        }
    }

    for prefix in ["add task ", "add todo ", "i need to "] {
        if lower.starts_with(prefix) && trimmed.len() <= 120 {
            let title = trim_outer_punct(&trimmed[prefix.len()..]);
            if !title.is_empty() {
                return Some(SidekickDirectIntent::AddCommitment {
                    title,
                    due_at: None,
                });
            }
        }
    }

    if lower.starts_with("every weekday at ") || lower.starts_with("every day at ") {
        let is_weekdays = lower.starts_with("every weekday at ");
        let prefix_len = if is_weekdays {
            "every weekday at ".len()
        } else {
            "every day at ".len()
        };
        let rest = &trimmed[prefix_len..];
        let mut parts = rest.splitn(2, [' ', ',']);
        let time_tok = parts.next().unwrap_or("9am").trim();
        let prompt = trim_outer_punct(parts.next().unwrap_or(""));
        if !prompt.is_empty() {
            let rule = if is_weekdays { "weekdays" } else { "daily" }.to_string();
            let base = parse_due_time(&format!("at {}", time_tok), now_unix).unwrap_or(now_unix + 3600);
            let next_run_at = compute_next_occurrence(&rule, base, now_unix).unwrap_or(base);
            let title: String = prompt.split_whitespace().take(5).collect::<Vec<_>>().join(" ");
            return Some(SidekickDirectIntent::ScheduleRoutine {
                title,
                repeat_rule: rule,
                next_run_at,
                prompt,
            });
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_due_times_and_repeats() {
        let now = 1_764_000_000;
        assert_eq!(parse_due_time("in 15m", now), Some(now + 900));
        assert_eq!(parse_due_time("in 2 hours", now), Some(now + 7200));
        assert_eq!(parse_due_time("in 45s", now), Some(now + 45));
        assert!(parse_due_time("tomorrow at 9:30am", now).is_some());
        assert!(parse_due_time("2026-12-20T09:00", now).is_some());

        assert_eq!(parse_repeat_rule("every weekday"), Some("weekdays".to_string()));
        assert_eq!(parse_repeat_rule("every 2 hours"), Some("every_2h".to_string()));
        assert_eq!(parse_repeat_rule("mon, wed, fri"), Some("mon,wed,fri".to_string()));

        let next = compute_next_occurrence("every_2h", now - 10_000, now).unwrap();
        assert!(next > now);
        assert!(next <= now + 7200);
    }

    #[test]
    fn parses_zero_token_sidekick_commands() {
        let now = 1_764_000_000;
        assert_eq!(
            parse_sidekick_command("Morning briefing", now),
            Some(SidekickDirectIntent::ShowBriefing)
        );
        assert_eq!(
            parse_sidekick_command("focus for 45m on Rust refactoring", now),
            Some(SidekickDirectIntent::StartFocus {
                minutes: 45,
                task: "Rust refactoring".to_string(),
            })
        );
        assert_eq!(
            parse_sidekick_command("remember that I prefer concise steps.", now),
            Some(SidekickDirectIntent::RememberFact {
                category: "preference".to_string(),
                content: "I prefer concise steps".to_string(),
            })
        );
        assert_eq!(
            parse_sidekick_command("remind me in 20m to check the build", now),
            Some(SidekickDirectIntent::AddReminder {
                title: "check the build".to_string(),
                due_at: Some(now + 1200),
                repeat_rule: None,
            })
        );
    }
}
