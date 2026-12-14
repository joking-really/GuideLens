//! Inline natural-language model handoff (`use ollama`, `ask groq`, etc.) and query intent classification.

use crate::types::BrainKind;

const HANDOFF_TRIGGERS: &[(&[&str], BrainKind)] = &[
    (&["use ollama", "ask ollama", "switch to ollama", "use local", "ask local"], BrainKind::LocalVlm),
    (&["use groq", "ask groq", "use cloud", "ask cloud", "use pro"], BrainKind::GroqPro),
    (&["use byo", "ask byo", "use openai", "ask openai", "use gemini", "ask gemini", "use api"], BrainKind::ByoApi),
    (&["use agent", "ask agent", "use claude", "ask claude", "use codex", "ask codex"], BrainKind::AgentCli),
];

/// Detects an inline model-switch trigger phrase in `query`, returning `(target_brain, cleaned_query)`.
pub fn detect_model_handoff(query: &str) -> Option<(BrainKind, String)> {
    let trimmed = query.trim();
    let lower = trimmed.to_ascii_lowercase();
    for &(phrases, brain) in HANDOFF_TRIGGERS {
        for &phrase in phrases {
            if let Some(pos) = lower.find(phrase) {
                let end = pos + phrase.len();
                let before_ok = pos == 0 || !lower.as_bytes()[pos - 1].is_ascii_alphanumeric();
                let after_ok = end == lower.len() || !lower.as_bytes()[end].is_ascii_alphanumeric();
                if before_ok && after_ok {
                    let before = trimmed[..pos].trim();
                    let after = trimmed[end..].trim_start_matches(|c: char| {
                        c.is_whitespace() || matches!(c, ',' | ':' | '-' | ';')
                    }).trim();
                    let cleaned = match (before.is_empty(), after.is_empty()) {
                        (true, true) => String::new(),
                        (false, true) => before.to_string(),
                        (true, false) => after.to_string(),
                        (false, false) => format!("{} {}", before, after),
                    };
                    if !cleaned.is_empty() {
                        return Some((brain, cleaned));
                    }
                }
            }
        }
    }
    None
}

pub fn classify_query_intent(query: &str) -> &'static str {
    let lower = query.trim().to_ascii_lowercase();
    if lower.starts_with("remind ")
        || lower.starts_with("remember ")
        || lower.starts_with("start focus")
        || lower.starts_with("focus mode")
        || lower.starts_with("stop focus")
        || lower.contains("morning brief")
        || lower.contains("what are my tasks")
        || lower.contains("what do i need to do")
    {
        return "sidekick";
    }
    if lower.starts_with("explain ")
        || lower.starts_with("what is ")
        || lower.starts_with("what does ")
        || lower.contains("annotate")
        || lower.contains("diagram")
    {
        return "explain";
    }
    "guide"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handoff_extracts_target_brain_and_cleans_query() {
        let (brain, q) = detect_model_handoff("use ollama, explain this error dialog")
            .expect("handoff matched");
        assert_eq!(brain, BrainKind::LocalVlm);
        assert_eq!(q, "explain this error dialog");

        let (b2, q2) = detect_model_handoff("where is export? ask groq")
            .expect("trailing handoff matched");
        assert_eq!(b2, BrainKind::GroqPro);
        assert_eq!(q2, "where is export?");

        assert!(detect_model_handoff("how do I export PNG").is_none());
    }

    #[test]
    fn query_intent_classification() {
        assert_eq!(classify_query_intent("remind me to email Alex in 20m"), "sidekick");
        assert_eq!(classify_query_intent("explain this chart"), "explain");
        assert_eq!(classify_query_intent("how do I blur background"), "guide");
    }
}
