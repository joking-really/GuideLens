//! Native UIA-first + cursor-borrowing SendInput executor for Opt-In Safe Hands.

use crate::types::{HandsActionRequest, HandsActionResult, RectPx};

#[cfg(windows)]
pub fn is_user_actively_moving_input(within_ms: u32) -> bool {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    unsafe {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut info).as_bool() {
            let now = GetTickCount();
            return now.saturating_sub(info.dwTime) <= within_ms;
        }
    }
    false
}

#[cfg(not(windows))]
pub fn is_user_actively_moving_input(_within_ms: u32) -> bool {
    false
}

#[cfg(windows)]
fn try_uia_pattern_at_rect(rect: RectPx, action_kind: &str, text: Option<&str>) -> Option<(String, String)> {
    use windows::core::BSTR;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationInvokePattern, IUIAutomationTogglePattern,
        IUIAutomationValuePattern, UIA_InvokePatternId, UIA_TogglePatternId, UIA_ValuePatternId,
    };

    let cx = rect.x + rect.w / 2;
    let cy = rect.y + rect.h / 2;

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr.is_ok();
        let res = (|| -> Option<(String, String)> {
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            let el = uia.ElementFromPoint(POINT { x: cx, y: cy }).ok()?;

            let kind = action_kind.trim().to_ascii_lowercase();
            if kind == "type" {
                if let Some(txt) = text {
                    if let Ok(vp) = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
                        if vp.SetValue(&BSTR::from(txt)).is_ok() {
                            return Some((
                                "uia_value".to_string(),
                                format!("Set value via UIA ValuePattern ({} chars)", txt.chars().count()),
                            ));
                        }
                    }
                }
                return None;
            }

            if let Ok(inv) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                if inv.Invoke().is_ok() {
                    return Some((
                        "uia_invoke".to_string(),
                        format!("Invoked UIA control at ({}, {})", cx, cy),
                    ));
                }
            }

            if let Ok(tog) = el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
                if tog.Toggle().is_ok() {
                    return Some((
                        "uia_toggle".to_string(),
                        format!("Toggled UIA control at ({}, {})", cx, cy),
                    ));
                }
            }
            None
        })();
        if should_uninit {
            CoUninitialize();
        }
        res
    }
}

#[cfg(windows)]
fn send_unicode_text(text: &str) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
        VIRTUAL_KEY,
    };

    let mut inputs = Vec::with_capacity(text.len() * 2);
    for unit in text.encode_utf16() {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    if inputs.is_empty() {
        return Ok(());
    }
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err("SendInput failed to inject full text".to_string());
    }
    Ok(())
}

#[cfg(windows)]
fn send_shortcut_keys(shortcut: &str) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
        VK_CONTROL, VK_ESCAPE, VK_MENU, VK_RETURN, VK_SHIFT, VK_SPACE, VK_TAB,
    };

    let mut mods: Vec<VIRTUAL_KEY> = Vec::new();
    let mut main_vk: Option<VIRTUAL_KEY> = None;

    for raw in shortcut.split('+') {
        let tok = raw.trim().to_ascii_lowercase();
        match tok.as_str() {
            "ctrl" | "control" => mods.push(VK_CONTROL),
            "alt" => mods.push(VK_MENU),
            "shift" => mods.push(VK_SHIFT),
            "enter" | "return" => main_vk = Some(VK_RETURN),
            "esc" | "escape" => main_vk = Some(VK_ESCAPE),
            "tab" => main_vk = Some(VK_TAB),
            "space" => main_vk = Some(VK_SPACE),
            other if other.len() == 1 => {
                let ch = other.as_bytes()[0].to_ascii_uppercase();
                main_vk = Some(VIRTUAL_KEY(u16::from(ch)));
            }
            _ => {}
        }
    }

    let mut inputs = Vec::new();
    for &vk in &mods {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    ..Default::default()
                },
            },
        });
    }
    if let Some(vk) = main_vk {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    ..Default::default()
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        });
    }
    for &vk in mods.iter().rev() {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        });
    }

    if inputs.is_empty() {
        return Err(format!("Unsupported shortcut: {}", shortcut));
    }
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
    Ok(())
}

#[cfg(windows)]
fn send_borrowed_click_at(rect: RectPx, double_click: bool) -> Result<(), String> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEINPUT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

    if is_user_actively_moving_input(140) {
        return Err("Paused Safe Hands click because user is actively moving the cursor.".to_string());
    }

    let cx = rect.x + rect.w / 2;
    let cy = rect.y + rect.h / 2;
    unsafe {
        let mut saved = POINT::default();
        let has_saved = GetCursorPos(&mut saved).is_ok();
        let _ = SetCursorPos(cx, cy);
        std::thread::sleep(std::time::Duration::from_millis(12));

        let click_inputs = [
            INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dwFlags: MOUSEEVENTF_LEFTDOWN,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dwFlags: MOUSEEVENTF_LEFTUP,
                        ..Default::default()
                    },
                },
            },
        ];
        SendInput(&click_inputs, std::mem::size_of::<INPUT>() as i32);
        if double_click {
            std::thread::sleep(std::time::Duration::from_millis(30));
            SendInput(&click_inputs, std::mem::size_of::<INPUT>() as i32);
        }

        if has_saved {
            std::thread::sleep(std::time::Duration::from_millis(10));
            let _ = SetCursorPos(saved.x, saved.y);
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn execute_action_native(req: &HandsActionRequest) -> HandsActionResult {
    let kind = req.action_kind.trim().to_ascii_lowercase();

    if kind == "shortcut" || (req.shortcut.is_some() && req.rect_px.is_none() && req.text.is_none()) {
        if let Some(ref sc) = req.shortcut {
            return match send_shortcut_keys(sc) {
                Ok(()) => HandsActionResult::Executed {
                    method: "sendinput_shortcut".to_string(),
                    detail: format!("Pressed {}", sc),
                },
                Err(message) => HandsActionResult::Error { message },
            };
        }
    }

    if let Some(rect) = req.rect_px {
        if let Some((method, detail)) =
            try_uia_pattern_at_rect(rect, &kind, req.text.as_deref())
        {
            return HandsActionResult::Executed { method, detail };
        }

        let double_click = kind == "double_click";
        if let Err(message) = send_borrowed_click_at(rect, double_click) {
            return HandsActionResult::Error { message };
        }

        if kind == "type" {
            if let Some(ref txt) = req.text {
                if let Err(message) = send_unicode_text(txt) {
                    return HandsActionResult::Error { message };
                }
                return HandsActionResult::Executed {
                    method: "sendinput_click_type".to_string(),
                    detail: format!("Focused control and typed {} chars", txt.chars().count()),
                };
            }
        }

        return HandsActionResult::Executed {
            method: "sendinput_click".to_string(),
            detail: format!("Clicked target at ({}, {})", rect.x + rect.w / 2, rect.y + rect.h / 2),
        };
    }

    if kind == "type" {
        if let Some(ref txt) = req.text {
            return match send_unicode_text(txt) {
                Ok(()) => HandsActionResult::Executed {
                    method: "sendinput_type".to_string(),
                    detail: format!("Typed {} chars", txt.chars().count()),
                },
                Err(message) => HandsActionResult::Error { message },
            };
        }
    }

    HandsActionResult::Error {
        message: "No target coordinates, text, or shortcut supplied for Safe Hands execution.".to_string(),
    }
}

#[cfg(not(windows))]
pub fn execute_action_native(_req: &HandsActionRequest) -> HandsActionResult {
    HandsActionResult::Error {
        message: "Safe Hands UI automation is only supported on Windows.".to_string(),
    }
}
