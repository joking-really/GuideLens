//! Wake-word matcher and live voice conversation intent helpers.

use strsim::levenshtein;

const GREETINGS: &[&str] = &["hey", "hi", "hay", "heya", "hiya", "ok", "okay"];
const COMPANION_NAMES: &[&str] = &["guidelens", "mochi", "byte", "sora", "flow", "pulse"];

#[derive(Debug, Clone)]
pub struct WakeWordMatcher {
    targets: Vec<String>,
    custom: Option<String>,
}

impl Default for WakeWordMatcher {
    fn default() -> Self {
        Self::new(None)
    }
}

impl WakeWordMatcher {
    pub fn new(custom_name: Option<&str>) -> Self {
        let mut targets: Vec<String> = COMPANION_NAMES.iter().map(|s| (*s).to_string()).collect();
        let mut custom = None;
        if let Some(raw) = custom_name {
            let clean: String = raw
                .to_ascii_lowercase()
                .chars()
                .filter(|c| c.is_ascii_alphabetic())
                .collect();
            if (4..=20).contains(&clean.len()) {
                if !targets.contains(&clean) {
                    targets.push(clean.clone());
                }
                custom = Some(clean);
            }
        }
        Self { targets, custom }
    }

    pub fn custom_name(&self) -> Option<&str> {
        self.custom.as_deref()
    }

    fn allowed_edits(target: &str) -> usize {
        match target.len() {
            0..=5 => 0,
            6..=7 => 1,
            _ => 2,
        }
    }

    fn matches_name(&self, word: &str) -> bool {
        if word.len() < 4 {
            return false;
        }
        for target in &self.targets {
            let allowed = Self::allowed_edits(target);
            if levenshtein(word, target) <= allowed {
                // First char guard prevents unrelated short words from matching
                if word.as_bytes().first() == target.as_bytes().first() || target == "guidelens" {
                    return true;
                }
            }
        }
        false
    }

    /// Scans `text` for `<greeting> <wake-name>` near the start or right after sentence punctuation.
    /// Returns `Some(remainder)` when matched (empty string if user only spoke the wake phrase).
    pub fn match_rest(&self, text: &str) -> Option<String> {
        let tokens = tokenize_with_spans(text);
        if tokens.len() < 2 {
            return None;
        }

        for i in 0..tokens.len() - 1 {
            let w = &tokens[i];
            if !GREETINGS.contains(&w.word.as_str()) {
                continue;
            }
            let before = if i == 0 {
                ""
            } else {
                &text[tokens[i - 1].end..w.start]
            };
            let at_boundary = i <= 2 || before.contains(['.', '?', '!']);
            if !at_boundary {
                continue;
            }
            let between = &text[w.end..tokens[i + 1].start];
            if !between.chars().all(|c| c == ' ' || c == ',') {
                continue;
            }

            if self.matches_name(&tokens[i + 1].word) {
                let rest = text[tokens[i + 1].end..]
                    .trim_start_matches(|c: char| !c.is_alphanumeric())
                    .trim()
                    .to_string();
                return Some(rest);
            }

            if i + 2 < tokens.len() {
                let joined = format!("{}{}", tokens[i + 1].word, tokens[i + 2].word);
                if self.matches_name(&joined) {
                    let rest = text[tokens[i + 2].end..]
                        .trim_start_matches(|c: char| !c.is_alphanumeric())
                        .trim()
                        .to_string();
                    return Some(rest);
                }
            }
        }
        None
    }
}

struct Tok {
    word: String,
    start: usize,
    end: usize,
}

fn tokenize_with_spans(text: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        let in_word = ch.is_alphanumeric() || ((ch == '\'' || ch == '\u{2019}') && start.is_some());
        if in_word {
            start.get_or_insert(idx);
        } else if let Some(s) = start.take() {
            let word: String = text[s..idx]
                .to_ascii_lowercase()
                .chars()
                .filter(|c| *c != '\'' && *c != '\u{2019}')
                .collect();
            if !word.is_empty() {
                out.push(Tok {
                    word,
                    start: s,
                    end: idx,
                });
            }
        }
    }
    if let Some(s) = start {
        let word: String = text[s..]
            .to_ascii_lowercase()
            .chars()
            .filter(|c| *c != '\'' && *c != '\u{2019}')
            .collect();
        if !word.is_empty() {
            out.push(Tok {
                word,
                start: s,
                end: text.len(),
            });
        }
    }
    out
}

fn clean_phrase(text: &str) -> String {
    text.to_ascii_lowercase()
        .replace('\u{2019}', "'")
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '\'' || c == ' ' {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Detects spoken triggers to open a continuous live voice session.
pub fn wants_live_conversation(text: &str) -> bool {
    let c = clean_phrase(text);
    let trimmed = c
        .strip_prefix("hey ")
        .or_else(|| c.strip_prefix("ok "))
        .or_else(|| c.strip_prefix("okay "))
        .unwrap_or(&c);
    matches!(
        trimmed,
        "lets talk"
            | "let's talk"
            | "lets chat"
            | "let's chat"
            | "live mode"
            | "talk to me"
            | "start live mode"
            | "start a conversation"
            | "can we talk"
    )
}

/// Detects spoken goodbyes to end a continuous live voice session cleanly.
pub fn says_goodbye(text: &str) -> bool {
    let c = clean_phrase(text);
    let mut stripped = c.as_str();
    loop {
        let next = stripped
            .strip_prefix("ok ")
            .or_else(|| stripped.strip_prefix("okay "))
            .or_else(|| stripped.strip_prefix("alright "))
            .or_else(|| stripped.strip_prefix("all right "))
            .or_else(|| stripped.strip_prefix("thanks "))
            .or_else(|| stripped.strip_prefix("thank you "))
            .or_else(|| stripped.strip_prefix("hey "))
            .or_else(|| stripped.strip_prefix("well "));
        match next {
            Some(rest) => stripped = rest.trim_start(),
            None => break,
        }
    }
    matches!(
        stripped.trim(),
        "bye"
            | "goodbye"
            | "good bye"
            | "bye bye"
            | "see you"
            | "see ya"
            | "thats all"
            | "that's all"
            | "thats all for now"
            | "that's all for now"
            | "im done"
            | "i'm done"
            | "were done"
            | "we're done"
            | "done for now"
            | "stop talking"
            | "stop listening"
            | "exit live mode"
            | "end conversation"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_wake_word_variants_and_rejects_false_positives() {
        let matcher = WakeWordMatcher::new(Some("Jarvis"));
        assert_eq!(matcher.match_rest("Hey GuideLens"), Some(String::new()));
        assert_eq!(
            matcher.match_rest("Hey guide lens, how do I export?"),
            Some("how do I export?".to_string())
        );
        assert_eq!(
            matcher.match_rest("Hey Mochi open Settings"),
            Some("open Settings".to_string())
        );
        assert_eq!(
            matcher.match_rest("Hi Jarvis, what's on today?"),
            Some("what's on today?".to_string())
        );
        assert_eq!(matcher.match_rest("I told him hey GuideLens"), None);
        assert_eq!(matcher.match_rest("Hey there"), None);
    }

    #[test]
    fn detects_live_start_and_goodbye() {
        assert!(wants_live_conversation("Hey, let's talk!"));
        assert!(wants_live_conversation("live mode"));
        assert!(says_goodbye("Okay thanks, bye"));
        assert!(says_goodbye("I'm done"));
        assert!(!says_goodbye("How do I say bye in Spanish?"));
    }
}
