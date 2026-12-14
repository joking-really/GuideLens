//! Morning Briefing builder combining open Sidekick items, Focus state, and Screen Day context.

use crate::db::{unix_now, DbState};
use crate::memory::graph_md::{local_now_components, local_utc_offset_secs, unix_to_civil_components};
use crate::types::{MorningBriefingDto, SidekickItemDto};

pub const DAY_ROLLOVER_HOUR: i64 = 4;

/// Returns local day key `YYYY-MM-DD`, turning over at 4:00 AM so late-night work belongs to the same day.
pub fn briefing_day_key(now_unix: i64) -> String {
    let offset = local_utc_offset_secs();
    let shifted = now_unix + offset - DAY_ROLLOVER_HOUR * 3600;
    let dt = unix_to_civil_components(shifted);
    format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day)
}

fn time_of_day_greeting() -> &'static str {
    let dt = local_now_components();
    if dt.hour < 12 {
        "Good morning"
    } else if dt.hour < 17 {
        "Good afternoon"
    } else {
        "Good evening"
    }
}

pub fn build_morning_briefing(db: &DbState) -> MorningBriefingDto {
    let now = unix_now();
    let day_key = briefing_day_key(now);
    let greeting = time_of_day_greeting().to_string();

    let open_items = db.list_sidekick_items(Some("open")).unwrap_or_default();
    let end_of_today = now + 18 * 3600;
    let mut overdue_items: Vec<SidekickItemDto> = Vec::new();
    let mut today_items: Vec<SidekickItemDto> = Vec::new();

    for item in open_items {
        if let Some(due) = item.due_at {
            if due < now {
                overdue_items.push(item);
            } else if due <= end_of_today {
                today_items.push(item);
            }
        } else if item.kind == "commitment" && today_items.len() < 5 {
            today_items.push(item);
        }
    }

    let days = db.list_screenday_days(3).unwrap_or_default();
    let mut recent_projects = Vec::new();
    let mut recent_meetings = Vec::new();
    for day in days {
        for p in day.projects {
            if !p.trim().is_empty() && !recent_projects.contains(&p) {
                recent_projects.push(p);
            }
        }
        for m in day.meetings {
            if !m.trim().is_empty() && !recent_meetings.contains(&m) {
                recent_meetings.push(m);
            }
        }
    }
    recent_projects.truncate(4);
    recent_meetings.truncate(4);

    let active_focus = db.get_active_focus_session().ok().flatten();

    let mut summary_parts = vec![format!("{}.", greeting)];
    if !overdue_items.is_empty() {
        let first = &overdue_items[0].title;
        if overdue_items.len() == 1 {
            summary_parts.push(format!("You have 1 overdue item: {}.", first));
        } else {
            summary_parts.push(format!(
                "You have {} overdue items, starting with {}.",
                overdue_items.len(),
                first
            ));
        }
    }
    if !today_items.is_empty() {
        let names: Vec<String> = today_items
            .iter()
            .take(3)
            .map(|i| i.title.clone())
            .collect();
        summary_parts.push(format!(
            "On your plate today ({}): {}.",
            today_items.len(),
            names.join(", ")
        ));
    } else if overdue_items.is_empty() {
        summary_parts.push("Your schedule is clear right now.".to_string());
    }
    if !recent_projects.is_empty() {
        summary_parts.push(format!(
            "Recent Screen Day context: {}.",
            recent_projects.join(", ")
        ));
    }
    if let Some(ref focus) = active_focus {
        let mins_left = ((focus.ends_at - now).max(0) + 59) / 60;
        summary_parts.push(format!(
            "Focus mode is active on {} with {} minutes remaining.",
            focus.task, mins_left
        ));
    }

    MorningBriefingDto {
        day_key,
        greeting,
        overdue_items,
        today_items,
        recent_projects,
        recent_meetings,
        active_focus,
        spoken_summary: summary_parts.join(" "),
        generated_at: now,
    }
}
