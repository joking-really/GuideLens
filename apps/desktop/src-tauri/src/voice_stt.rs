//! Native Windows Speech-to-Text (`System.Speech.Recognition.SpeechRecognitionEngine`) backend
//! for offline, continuous dictation inside Tauri WebView2 without 2-second `webkitSpeechRecognition` drops.

use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State};

#[cfg(windows)]
use std::io::{BufRead, BufReader, Write};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use std::process::{Child, ChildStdin, Command, Stdio};
#[cfg(windows)]
use tauri::Emitter;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NativeSttTranscriptPayload {
    pub text: String,
    pub is_final: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NativeSttStatusPayload {
    pub listening: bool,
    pub level: f64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NativeSttLine {
    Ready,
    Paused,
    Level(f64),
    Interim(String),
    Final(String),
    Error(String),
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn parse_native_stt_line(line: &str) -> Option<NativeSttLine> {
    let trimmed = line.trim();
    if trimmed.is_empty() || !trimmed.starts_with('{') {
        return None;
    }
    let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let kind = val.get("type")?.as_str()?;
    match kind {
        "ready" => Some(NativeSttLine::Ready),
        "paused" => Some(NativeSttLine::Paused),
        "level" => {
            let level = val.get("level").and_then(|v| v.as_f64()).unwrap_or(0.0);
            Some(NativeSttLine::Level(level.clamp(0.0, 1.0)))
        }
        "interim" => {
            let text = val.get("text")?.as_str()?.trim().to_string();
            (!text.is_empty()).then_some(NativeSttLine::Interim(text))
        }
        "final" => {
            let text = val.get("text")?.as_str()?.trim().to_string();
            (!text.is_empty()).then_some(NativeSttLine::Final(text))
        }
        "error" => {
            let msg = val
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("Native Windows speech error")
                .to_string();
            Some(NativeSttLine::Error(msg))
        }
        _ => None,
    }
}

#[cfg(windows)]
const NATIVE_STT_PS_SCRIPT: &str = r#"
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false)
$src = @'
using System;
using System.Globalization;
using System.Speech.Recognition;
using System.Text;
using System.Threading;

public static class GuideLensNativeStt {
    private static readonly object OutLock = new object();
    private static readonly object EngLock = new object();
    private static volatile bool _paused = false;
    private static volatile bool _quitting = false;
    private static long _lastLevelTick = 0;
    private static float _lastLevel = -1f;

    private static string EscapeJson(string s) {
        if (string.IsNullOrEmpty(s)) return "";
        var sb = new StringBuilder(s.Length + 8);
        foreach (char c in s) {
            switch (c) {
                case '\\': sb.Append("\\\\"); break;
                case '"': sb.Append("\\\""); break;
                case '\r': sb.Append("\\r"); break;
                case '\n': sb.Append("\\n"); break;
                case '\t': sb.Append("\\t"); break;
                default:
                    if (c < 0x20) sb.AppendFormat("\\u{0:X4}", (int)c);
                    else sb.Append(c);
                    break;
            }
        }
        return sb.ToString();
    }

    private static void Emit(string json) {
        lock (OutLock) {
            Console.Out.WriteLine(json);
            Console.Out.Flush();
        }
    }

    public static int Run() {
        SpeechRecognitionEngine eng = null;
        try {
            var installed = SpeechRecognitionEngine.InstalledRecognizers();
            if (installed == null || installed.Count == 0) {
                Emit("{\"type\":\"error\",\"message\":\"No Windows Speech recognizer installed\"}");
                return 1;
            }

            RecognizerInfo chosen = null;
            foreach (var info in installed) {
                if (info.Culture != null && string.Equals(info.Culture.Name, "en-US", StringComparison.OrdinalIgnoreCase)) {
                    chosen = info;
                    break;
                }
            }
            if (chosen == null) {
                chosen = installed[0];
            }

            eng = new SpeechRecognitionEngine(chosen);
            eng.LoadGrammar(new DictationGrammar());
            eng.SetInputToDefaultAudioDevice();
            eng.InitialSilenceTimeout = TimeSpan.Zero;
            eng.BabbleTimeout = TimeSpan.Zero;
            eng.EndSilenceTimeout = TimeSpan.FromMilliseconds(650);
            eng.EndSilenceTimeoutAmbiguous = TimeSpan.FromMilliseconds(850);

            eng.SpeechHypothesized += (s, e) => {
                if (_paused || _quitting || e.Result == null) return;
                var txt = (e.Result.Text ?? "").Trim();
                if (txt.Length > 0) {
                    Emit("{\"type\":\"interim\",\"text\":\"" + EscapeJson(txt) + "\"}");
                }
            };

            eng.SpeechRecognized += (s, e) => {
                if (_paused || _quitting || e.Result == null) return;
                if (e.Result.Confidence < 0.30f) return;
                var txt = (e.Result.Text ?? "").Trim();
                if (txt.Length > 0) {
                    Emit("{\"type\":\"final\",\"text\":\"" + EscapeJson(txt) + "\"}");
                }
            };

            eng.AudioLevelUpdated += (s, e) => {
                if (_paused || _quitting) return;
                long now = Environment.TickCount;
                float norm = Math.Max(0f, Math.Min(1f, e.AudioLevel / 100.0f));
                if (now - _lastLevelTick >= 80 && Math.Abs(norm - _lastLevel) >= 0.05f) {
                    _lastLevelTick = now;
                    _lastLevel = norm;
                    Emit("{\"type\":\"level\",\"level\":" + norm.ToString("0.00", CultureInfo.InvariantCulture) + "}");
                }
            };

            eng.RecognizeCompleted += (s, e) => {
                if (_paused || _quitting) return;
                if (e.Error != null) {
                    Emit("{\"type\":\"error\",\"message\":\"" + EscapeJson(e.Error.Message) + "\"}");
                    return;
                }
                Thread.Sleep(150);
                if (_paused || _quitting) return;
                lock (EngLock) {
                    if (!_paused && !_quitting) {
                        try {
                            eng.RecognizeAsync(RecognizeMode.Multiple);
                        } catch (Exception ex) {
                            Emit("{\"type\":\"error\",\"message\":\"" + EscapeJson(ex.Message) + "\"}");
                        }
                    }
                }
            };

            lock (EngLock) {
                eng.RecognizeAsync(RecognizeMode.Multiple);
            }
            Emit("{\"type\":\"ready\"}");

            string cmd;
            while ((cmd = Console.In.ReadLine()) != null) {
                string clean = cmd.Trim().ToLowerInvariant();
                if (clean == "quit") {
                    break;
                } else if (clean == "pause") {
                    _paused = true;
                    lock (EngLock) {
                        try { eng.RecognizeAsyncCancel(); } catch {}
                    }
                    Emit("{\"type\":\"paused\"}");
                } else if (clean == "resume") {
                    if (_paused) {
                        _paused = false;
                        lock (EngLock) {
                            try { eng.RecognizeAsync(RecognizeMode.Multiple); } catch {}
                        }
                        Emit("{\"type\":\"ready\"}");
                    }
                }
            }
            return 0;
        } catch (Exception ex) {
            Emit("{\"type\":\"error\",\"message\":\"" + EscapeJson(ex.Message) + "\"}");
            return 1;
        } finally {
            _quitting = true;
            if (eng != null) {
                try { eng.RecognizeAsyncCancel(); } catch {}
                try { eng.Dispose(); } catch {}
            }
        }
    }
}
'@
Add-Type -TypeDefinition $src -ReferencedAssemblies System.Speech | Out-Null
$code = [GuideLensNativeStt]::Run()
exit $code
"#;

#[cfg(windows)]
struct NativeSttSession {
    child: Child,
    stdin: Option<ChildStdin>,
    generation: u64,
    paused: bool,
}

#[cfg(windows)]
impl Drop for NativeSttSession {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = writeln!(stdin, "quit");
            let _ = stdin.flush();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
struct NativeSttInner {
    #[cfg(windows)]
    session: Option<NativeSttSession>,
    next_generation: u64,
}

#[derive(Clone, Default)]
pub struct NativeSttState {
    inner: Arc<Mutex<NativeSttInner>>,
}

impl NativeSttState {
    pub fn new() -> Self {
        Self::default()
    }
}

#[cfg(windows)]
fn emit_status(app: &AppHandle, listening: bool, level: f64, error: Option<String>) {
    let _ = app.emit(
        "native-stt-status",
        NativeSttStatusPayload {
            listening,
            level,
            error,
        },
    );
}

#[cfg(windows)]
fn emit_transcript(app: &AppHandle, text: String, is_final: bool) {
    let _ = app.emit(
        "native-stt-transcript",
        NativeSttTranscriptPayload { text, is_final },
    );
}

#[cfg(windows)]
fn stop_session_inner(inner: &Arc<Mutex<NativeSttInner>>) {
    let old = inner.lock().ok().and_then(|mut g| g.session.take());
    drop(old);
}

pub fn stop_native_stt_handle(app: &AppHandle) {
    #[cfg(windows)]
    {
        if let Some(state) = app.try_state::<NativeSttState>() {
            stop_session_inner(&state.inner);
            emit_status(app, false, 0.0, None);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = app;
    }
}

#[tauri::command]
pub fn start_native_stt(app: AppHandle, stt: State<'_, NativeSttState>) -> Result<(), String> {
    #[cfg(windows)]
    {
        {
            let mut guard = stt
                .inner
                .lock()
                .map_err(|_| "NativeSttState mutex poisoned".to_string())?;

            if let Some(ref mut sess) = guard.session {
                let alive = sess.child.try_wait().ok().flatten().is_none();
                if alive {
                    if sess.paused {
                        if let Some(ref mut stdin) = sess.stdin {
                            if writeln!(stdin, "resume").is_ok() && stdin.flush().is_ok() {
                                sess.paused = false;
                            }
                        }
                    }
                    emit_status(&app, !sess.paused, 0.0, None);
                    return Ok(());
                }
                guard.session = None;
            }
        }

        let mut child = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                NATIVE_STT_PS_SCRIPT,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to start Windows Speech recognizer: {}", e))?;

        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let gen = {
            let mut guard = stt
                .inner
                .lock()
                .map_err(|_| "NativeSttState mutex poisoned".to_string())?;
            guard.next_generation = guard.next_generation.wrapping_add(1);
            let gen = guard.next_generation;
            guard.session = Some(NativeSttSession {
                child,
                stdin,
                generation: gen,
                paused: false,
            });
            gen
        };

        if let Some(err_stream) = stderr {
            std::thread::spawn(move || {
                let reader = BufReader::new(err_stream);
                for line in reader.lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        log::warn!("Native STT stderr: {}", trimmed);
                    }
                }
            });
        }

        if let Some(out_stream) = stdout {
            let app_clone = app.clone();
            let inner_arc = Arc::clone(&stt.inner);
            std::thread::spawn(move || {
                let reader = BufReader::new(out_stream);
                for line in reader.lines().map_while(Result::ok) {
                    if let Some(parsed) = parse_native_stt_line(&line) {
                        match parsed {
                            NativeSttLine::Ready => emit_status(&app_clone, true, 0.0, None),
                            NativeSttLine::Paused => emit_status(&app_clone, false, 0.0, None),
                            NativeSttLine::Level(lvl) => emit_status(&app_clone, true, lvl, None),
                            NativeSttLine::Interim(text) => {
                                emit_transcript(&app_clone, text, false)
                            }
                            NativeSttLine::Final(text) => emit_transcript(&app_clone, text, true),
                            NativeSttLine::Error(msg) => {
                                emit_status(&app_clone, false, 0.0, Some(msg))
                            }
                        }
                    }
                }

                let is_current_gen = if let Ok(mut guard) = inner_arc.lock() {
                    if guard.session.as_ref().is_some_and(|s| s.generation == gen) {
                        guard.session = None;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if is_current_gen {
                    emit_status(&app_clone, false, 0.0, None);
                }
            });
        }

        Ok(())
    }

    #[cfg(not(windows))]
    {
        let _ = (app, stt);
        Err("Native Windows Speech is only available on Windows".to_string())
    }
}

#[tauri::command]
pub fn pause_native_stt(
    app: AppHandle,
    stt: State<'_, NativeSttState>,
    paused: bool,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut guard = stt
            .inner
            .lock()
            .map_err(|_| "NativeSttState mutex poisoned".to_string())?;
        if let Some(ref mut sess) = guard.session {
            let cmd = if paused { "pause" } else { "resume" };
            if let Some(ref mut stdin) = sess.stdin {
                writeln!(stdin, "{}", cmd)
                    .and_then(|_| stdin.flush())
                    .map_err(|e| format!("Failed to {} native STT: {}", cmd, e))?;
            }
            sess.paused = paused;
            emit_status(&app, !paused, 0.0, None);
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        let _ = (app, stt, paused);
        Err("Native Windows Speech is only available on Windows".to_string())
    }
}

#[tauri::command]
pub fn stop_native_stt(app: AppHandle, stt: State<'_, NativeSttState>) -> Result<(), String> {
    #[cfg(windows)]
    {
        stop_session_inner(&stt.inner);
        emit_status(&app, false, 0.0, None);
        Ok(())
    }

    #[cfg(not(windows))]
    {
        let _ = (app, stt);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_native_stt_json_lines() {
        assert_eq!(parse_native_stt_line("{\"type\":\"ready\"}"), Some(NativeSttLine::Ready));
        assert_eq!(parse_native_stt_line("{\"type\":\"paused\"}"), Some(NativeSttLine::Paused));
        assert_eq!(
            parse_native_stt_line("{\"type\":\"level\",\"level\":0.42}"),
            Some(NativeSttLine::Level(0.42))
        );
        assert_eq!(
            parse_native_stt_line("{\"type\":\"interim\",\"text\":\"  open settings  \"}"),
            Some(NativeSttLine::Interim("open settings".to_string()))
        );
        assert_eq!(
            parse_native_stt_line("{\"type\":\"final\",\"text\":\"Click Export\"}"),
            Some(NativeSttLine::Final("Click Export".to_string()))
        );
        assert_eq!(
            parse_native_stt_line("{\"type\":\"error\",\"message\":\"No mic\"}"),
            Some(NativeSttLine::Error("No mic".to_string()))
        );
        assert_eq!(parse_native_stt_line("   "), None);
        assert_eq!(parse_native_stt_line("{\"type\":\"interim\",\"text\":\"   \"}"), None);
    }
}
