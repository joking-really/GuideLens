//! Clean-room modifier chord state machines (`Ctrl+Shift` tap, `Ctrl+Alt` hold PTT)
//! with AltGr (`VK_RMENU`) guard and monitor-clamped cursor positioning.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeySnapshot {
    pub ctrl: bool,
    pub shift: bool,
    pub left_alt: bool,
    pub right_alt: bool,
    pub any_other_key: bool,
    pub lbutton: bool,
}

impl KeySnapshot {
    pub fn matches_chord(&self, chord: &[String]) -> bool {
        if chord.is_empty() || self.right_alt || self.any_other_key {
            return false;
        }
        let want_ctrl = chord.iter().any(|k| k.eq_ignore_ascii_case("ctrl") || k.eq_ignore_ascii_case("control"));
        let want_shift = chord.iter().any(|k| k.eq_ignore_ascii_case("shift"));
        let want_alt = chord.iter().any(|k| k.eq_ignore_ascii_case("alt"));
        (!want_ctrl || self.ctrl)
            && (!want_shift || self.shift)
            && (!want_alt || self.left_alt)
            && (self.ctrl == want_ctrl)
            && (self.shift == want_shift)
            && (self.left_alt == want_alt)
    }

    pub fn any_modifier_down(&self) -> bool {
        self.ctrl || self.shift || self.left_alt || self.right_alt
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TapState {
    Idle,
    Arming { started_ms: u64 },
    Spoiled,
}

#[derive(Debug, Clone)]
pub struct ModifierTapMachine {
    state: TapState,
    last_trigger_ms: Option<u64>,
    pub tap_max_ms: u64,
    pub debounce_ms: u64,
}

impl Default for ModifierTapMachine {
    fn default() -> Self {
        Self {
            state: TapState::Idle,
            last_trigger_ms: None,
            tap_max_ms: 450,
            debounce_ms: 300,
        }
    }
}

impl ModifierTapMachine {
    pub fn update(&mut self, snap: KeySnapshot, chord: &[String], now_ms: u64) -> bool {
        if chord.is_empty() {
            self.state = TapState::Idle;
            return false;
        }

        let matched = snap.matches_chord(chord) && !snap.lbutton;
        let all_released = !snap.any_modifier_down() && !snap.any_other_key;

        match self.state {
            TapState::Idle => {
                if matched {
                    self.state = TapState::Arming { started_ms: now_ms };
                } else if snap.any_other_key || snap.right_alt {
                    self.state = TapState::Spoiled;
                }
                false
            }
            TapState::Arming { started_ms } => {
                if all_released {
                    self.state = TapState::Idle;
                    let held = now_ms.saturating_sub(started_ms);
                    let debounced = self
                        .last_trigger_ms
                        .is_some_and(|prev| now_ms.saturating_sub(prev) < self.debounce_ms);
                    if held <= self.tap_max_ms && !debounced {
                        self.last_trigger_ms = Some(now_ms);
                        return true;
                    }
                    return false;
                }
                if snap.any_other_key || snap.right_alt || snap.lbutton {
                    self.state = TapState::Spoiled;
                    return false;
                }
                if now_ms.saturating_sub(started_ms) > self.tap_max_ms {
                    self.state = TapState::Spoiled;
                }
                false
            }
            TapState::Spoiled => {
                if all_released {
                    self.state = TapState::Idle;
                }
                false
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PttEvent {
    None,
    Started,
    Released,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PttState {
    Idle,
    Arming { started_ms: u64 },
    Active,
    Spoiled,
}

#[derive(Debug, Clone)]
pub struct PushToTalkChordMachine {
    state: PttState,
    pub hold_threshold_ms: u64,
}

impl Default for PushToTalkChordMachine {
    fn default() -> Self {
        Self {
            state: PttState::Idle,
            hold_threshold_ms: 180,
        }
    }
}

impl PushToTalkChordMachine {
    pub fn is_active(&self) -> bool {
        matches!(self.state, PttState::Active)
    }

    pub fn update(&mut self, snap: KeySnapshot, chord: &[String], now_ms: u64) -> PttEvent {
        if chord.is_empty() {
            if matches!(self.state, PttState::Active) {
                self.state = PttState::Idle;
                return PttEvent::Released;
            }
            self.state = PttState::Idle;
            return PttEvent::None;
        }

        let matched = snap.matches_chord(chord);
        let all_released = !snap.any_modifier_down();

        match self.state {
            PttState::Idle => {
                if matched {
                    self.state = PttState::Arming { started_ms: now_ms };
                } else if snap.right_alt {
                    self.state = PttState::Spoiled;
                }
                PttEvent::None
            }
            PttState::Arming { started_ms } => {
                if snap.any_other_key || snap.right_alt {
                    self.state = PttState::Spoiled;
                    return PttEvent::Cancelled;
                }
                if !matched {
                    self.state = if all_released {
                        PttState::Idle
                    } else {
                        PttState::Spoiled
                    };
                    return PttEvent::Cancelled;
                }
                if now_ms.saturating_sub(started_ms) >= self.hold_threshold_ms {
                    self.state = PttState::Active;
                    return PttEvent::Started;
                }
                PttEvent::None
            }
            PttState::Active => {
                if !matched {
                    self.state = if all_released {
                        PttState::Idle
                    } else {
                        PttState::Spoiled
                    };
                    return PttEvent::Released;
                }
                PttEvent::None
            }
            PttState::Spoiled => {
                if all_released {
                    self.state = PttState::Idle;
                }
                PttEvent::None
            }
        }
    }
}

/// Computes a screen-clamped position near `(cursor_x, cursor_y)` inside the given monitor bounds.
#[allow(clippy::too_many_arguments)]
pub fn compute_quick_ask_position(
    cursor_x: i32,
    cursor_y: i32,
    mon_x: i32,
    mon_y: i32,
    mon_w: i32,
    mon_h: i32,
    popup_w: i32,
    popup_h: i32,
) -> (i32, i32) {
    let margin = 12;
    let max_x = (mon_x + mon_w - popup_w - margin).max(mon_x + margin);
    let max_y = (mon_y + mon_h - popup_h - margin).max(mon_y + margin);

    let mut x = cursor_x + 14;
    if x + popup_w + margin > mon_x + mon_w {
        x = cursor_x - popup_w - 14;
    }
    let mut y = cursor_y + 18;
    if y + popup_h + margin > mon_y + mon_h {
        y = cursor_y - popup_h - 18;
    }

    (x.clamp(mon_x + margin, max_x), y.clamp(mon_y + margin, max_y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_shift_tap_triggers_cleanly_and_blocks_spoils() {
        let chord = vec!["ctrl".to_string(), "shift".to_string()];
        let mut tap = ModifierTapMachine::default();

        // Clean press -> release in 120ms -> triggers
        assert!(!tap.update(
            KeySnapshot {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            &chord,
            1000
        ));
        assert!(tap.update(KeySnapshot::default(), &chord, 1120));

        // Debounced inside 300ms
        assert!(!tap.update(
            KeySnapshot {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            &chord,
            1200
        ));
        assert!(!tap.update(KeySnapshot::default(), &chord, 1260));

        // Extra key spoils Ctrl+Shift+P
        assert!(!tap.update(
            KeySnapshot {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            &chord,
            2000
        ));
        assert!(!tap.update(
            KeySnapshot {
                ctrl: true,
                shift: true,
                any_other_key: true,
                ..Default::default()
            },
            &chord,
            2050
        ));
        assert!(!tap.update(KeySnapshot::default(), &chord, 2100));

        // Held longer than 450ms does not trigger tap
        assert!(!tap.update(
            KeySnapshot {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            &chord,
            3000
        ));
        assert!(!tap.update(KeySnapshot::default(), &chord, 3600));
    }

    #[test]
    fn ctrl_alt_ptt_hold_and_altgr_guard() {
        let chord = vec!["ctrl".to_string(), "alt".to_string()];
        let mut ptt = PushToTalkChordMachine::default();

        // AltGr (`right_alt`) is ignored cleanly
        assert_eq!(
            ptt.update(
                KeySnapshot {
                    ctrl: true,
                    right_alt: true,
                    ..Default::default()
                },
                &chord,
                100
            ),
            PttEvent::None
        );
        assert_eq!(ptt.update(KeySnapshot::default(), &chord, 150), PttEvent::None);

        // Quick tap (<180ms) cancels without starting PTT
        assert_eq!(
            ptt.update(
                KeySnapshot {
                    ctrl: true,
                    left_alt: true,
                    ..Default::default()
                },
                &chord,
                500
            ),
            PttEvent::None
        );
        assert_eq!(ptt.update(KeySnapshot::default(), &chord, 590), PttEvent::Cancelled);

        // Hold >= 180ms starts PTT and release stops it
        assert_eq!(
            ptt.update(
                KeySnapshot {
                    ctrl: true,
                    left_alt: true,
                    ..Default::default()
                },
                &chord,
                1000
            ),
            PttEvent::None
        );
        assert_eq!(
            ptt.update(
                KeySnapshot {
                    ctrl: true,
                    left_alt: true,
                    ..Default::default()
                },
                &chord,
                1200
            ),
            PttEvent::Started
        );
        assert!(ptt.is_active());
        assert_eq!(ptt.update(KeySnapshot::default(), &chord, 2200), PttEvent::Released);
        assert!(!ptt.is_active());
    }

    #[test]
    fn quick_ask_position_clamps_to_monitor_bounds() {
        let (x, y) = compute_quick_ask_position(1900, 1060, 0, 0, 1920, 1080, 440, 76);
        assert!((12..=1920 - 440 - 12).contains(&x));
        assert!((12..=1080 - 76 - 12).contains(&y));

        let (nx, ny) = compute_quick_ask_position(-10, -5, -1920, 0, 1920, 1080, 440, 76);
        assert!((-1920 + 12..=-440 - 12).contains(&nx));
        assert!((12..=1080 - 76 - 12).contains(&ny));
    }
}
