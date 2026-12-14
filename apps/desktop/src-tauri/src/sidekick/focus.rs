//! Focus Mode drift-detection state machine.

use crate::types::FocusSessionDto;

pub const FOCUS_DRIFT_STREAK_REQUIRED: u32 = 2;
pub const FOCUS_NUDGE_COOLDOWN_SECS: i64 = 180;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FocusTickOutcome {
    None,
    Nudge {
        distraction: String,
        task: String,
    },
    Completed {
        task: String,
        planned_minutes: u32,
        drift_count: u32,
    },
}

#[derive(Debug, Default)]
pub struct FocusTracker {
    pub active: Option<FocusSessionDto>,
    pub drift_streak: u32,
    pub last_distraction: Option<String>,
    pub last_nudge_unix: i64,
}

fn contains_word_boundary(haystack: &str, needle: &str) -> bool {
    let h = haystack.to_ascii_lowercase();
    let n = needle.to_ascii_lowercase();
    if n.is_empty() {
        return false;
    }
    let bytes = h.as_bytes();
    let n_bytes = n.as_bytes();
    let mut idx = 0usize;
    while let Some(pos) = h[idx..].find(&n) {
        let abs = idx + pos;
        let left_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let right_idx = abs + n_bytes.len();
        let right_ok = right_idx >= bytes.len() || !bytes[right_idx].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        idx = abs + 1;
    }
    false
}

/// Checks if the foreground window matches a configured distraction entry.
/// GuideLens itself is never flagged as a distraction.
pub fn matches_distraction(active_app: &str, window_title: &str, list: &[String]) -> Option<String> {
    let exe_l = active_app.trim().to_ascii_lowercase();
    if exe_l.contains("guidelens") {
        return None;
    }
    let exe_stem = exe_l.strip_suffix(".exe").unwrap_or(&exe_l);
    let title_l = window_title.trim().to_ascii_lowercase();

    for entry in list {
        let clean = entry
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("www.")
            .split('/')
            .next()
            .unwrap_or("")
            .trim();
        if clean.len() < 2 {
            continue;
        }
        let clean_l = clean.to_ascii_lowercase();
        let clean_stem = clean_l.strip_suffix(".exe").unwrap_or(&clean_l);

        if !exe_stem.is_empty() && (exe_stem == clean_stem || exe_l == clean_l) {
            return Some(entry.clone());
        }
        if clean_l.contains('.') {
            let domain_stem = clean_l.split('.').next().unwrap_or(&clean_l);
            if contains_word_boundary(&title_l, &clean_l)
                || (domain_stem.len() >= 4 && contains_word_boundary(&title_l, domain_stem))
            {
                return Some(entry.clone());
            }
        } else if contains_word_boundary(&title_l, &clean_l) {
            return Some(entry.clone());
        }
    }

    None
}

impl FocusTracker {
    pub fn start(&mut self, session: FocusSessionDto) {
        self.active = Some(session);
        self.drift_streak = 0;
        self.last_distraction = None;
        self.last_nudge_unix = 0;
    }

    pub fn stop(&mut self) {
        self.active = None;
        self.drift_streak = 0;
        self.last_distraction = None;
    }

    pub fn evaluate_tick(
        &mut self,
        now_unix: i64,
        active_app: &str,
        window_title: &str,
        distractions: &[String],
    ) -> FocusTickOutcome {
        let Some(ref mut sess) = self.active else {
            return FocusTickOutcome::None;
        };

        if now_unix >= sess.ends_at {
            let task = sess.task.clone();
            let planned_minutes = sess.planned_minutes;
            let drift_count = sess.drift_count;
            sess.status = "completed".to_string();
            sess.ended_at = Some(now_unix);
            return FocusTickOutcome::Completed {
                task,
                planned_minutes,
                drift_count,
            };
        }

        match matches_distraction(active_app, window_title, distractions) {
            None => {
                self.drift_streak = 0;
                self.last_distraction = None;
                FocusTickOutcome::None
            }
            Some(hit) => {
                if self.last_distraction.as_deref() != Some(hit.as_str()) {
                    sess.drift_count = sess.drift_count.saturating_add(1);
                }
                self.last_distraction = Some(hit.clone());
                self.drift_streak = self.drift_streak.saturating_add(1);

                if self.drift_streak >= FOCUS_DRIFT_STREAK_REQUIRED
                    && now_unix.saturating_sub(self.last_nudge_unix) >= FOCUS_NUDGE_COOLDOWN_SECS
                {
                    self.last_nudge_unix = now_unix;
                    sess.nudges_sent = sess.nudges_sent.saturating_add(1);
                    return FocusTickOutcome::Nudge {
                        distraction: hit,
                        task: sess.task.clone(),
                    };
                }
                FocusTickOutcome::None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_two_consecutive_distraction_ticks_and_respects_cooldown() {
        let list = vec!["youtube.com".to_string(), "Steam".to_string()];
        assert_eq!(
            matches_distraction("chrome.exe", "YouTube - Music", &list).as_deref(),
            Some("youtube.com")
        );
        assert_eq!(
            matches_distraction("guidelens.exe", "YouTube Guide", &list),
            None
        );

        let mut tracker = FocusTracker::default();
        tracker.start(FocusSessionDto {
            id: "f1".to_string(),
            task: "Finish PR".to_string(),
            planned_minutes: 25,
            started_at: 1000,
            ends_at: 2500,
            ended_at: None,
            status: "active".to_string(),
            drift_count: 0,
            nudges_sent: 0,
        });

        // Tick 1 on YouTube: quick glance does not nudge yet
        assert_eq!(
            tracker.evaluate_tick(1020, "chrome.exe", "YouTube - Video", &list),
            FocusTickOutcome::None
        );
        // Tick 2 on YouTube: nudges
        assert_eq!(
            tracker.evaluate_tick(1040, "chrome.exe", "YouTube - Video", &list),
            FocusTickOutcome::Nudge {
                distraction: "youtube.com".to_string(),
                task: "Finish PR".to_string(),
            }
        );
        // Tick 3 within 180s cooldown: no spam
        assert_eq!(
            tracker.evaluate_tick(1100, "chrome.exe", "YouTube - Video", &list),
            FocusTickOutcome::None
        );
        // Timer completion
        assert_eq!(
            tracker.evaluate_tick(2505, "Code.exe", "main.rs", &list),
            FocusTickOutcome::Completed {
                task: "Finish PR".to_string(),
                planned_minutes: 25,
                drift_count: 1,
            }
        );
    }
}
