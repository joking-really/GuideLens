//! Next-Gen Voice Pipeline: native Windows PCM capture, AdaptiveVad, WakeWord,
//! 4-tier Smart Auto-Cascade STT, and Whisper GGML model manager.

pub mod capture;
pub mod stt;
pub mod wake;
pub mod wav;

use crate::brain::BrainState;
use crate::db::DbState;
use crate::types::WhisperStatusDto;
use crate::voice::capture::{is_windows_mic_allowed, AudioCaptureController, CaptureMode};
use crate::voice::wake::WakeWordMatcher;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeVoiceTranscriptPayload {
    pub text: String,
    pub backend: String,
    pub mode: String,
}

#[derive(Clone, Default)]
pub struct VoicePipelineState {
    pub controller: std::sync::Arc<AudioCaptureController>,
}

impl VoicePipelineState {
    pub fn new() -> Self {
        Self::default()
    }
}

pub fn build_context_vocab_prompt(app: &AppHandle) -> String {
    let win = crate::capture::detect_active_window();
    let playbooks = app
        .try_state::<DbState>()
        .and_then(|db| db.list_playbooks_for_app(&win.active_app).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.display_label)
        .collect::<Vec<_>>();
    stt::build_vocabulary_prompt(&win.active_app, &win.window_title, &playbooks)
}

#[tauri::command]
pub fn voice_start_capture(
    app: AppHandle,
    voice_state: State<'_, VoicePipelineState>,
    mode: String,
) -> Result<(), String> {
    let cap_mode = CaptureMode::from_str_mode(&mode);
    let app_clone = app.clone();
    voice_state.controller.start(app, cap_mode, move |wav_bytes, active_mode| {
        let app_inner = app_clone.clone();
        tauri::async_runtime::spawn(async move {
            let Some(db) = app_inner.try_state::<DbState>() else {
                return;
            };
            let Some(brain_state) = app_inner.try_state::<BrainState>() else {
                return;
            };
            let settings = db.get_settings().unwrap_or_default();
            let vocab = build_context_vocab_prompt(&app_inner);
            let engine = if settings.stt_engine == "web_speech" {
                "auto"
            } else {
                settings.stt_engine.as_str()
            };
            if let Ok((raw_text, backend)) = stt::transcribe_audio_smart(
                &wav_bytes,
                "wav",
                engine,
                &settings,
                &brain_state.secrets,
                &vocab,
            )
            .await
            {
                let clean = raw_text.trim().to_string();
                if clean.is_empty() {
                    return;
                }
                if active_mode == CaptureMode::Wake {
                    let matcher = WakeWordMatcher::new(Some(&settings.wake_word_name));
                    if let Some(rest) = matcher.match_rest(&clean) {
                        let _ = app_inner.emit(
                            "voice-wake-triggered",
                            serde_json::json!({ "text": rest, "backend": backend }),
                        );
                    }
                    return;
                }
                let _ = app_inner.emit(
                    "native-stt-transcript",
                    serde_json::json!({
                        "text": clean,
                        "is_final": true,
                        "backend": backend,
                    }),
                );
            }
        });
    })
}

#[tauri::command]
pub fn voice_stop_capture(voice_state: State<'_, VoicePipelineState>) -> Result<(), String> {
    voice_state.controller.stop();
    Ok(())
}

#[tauri::command]
pub fn voice_pause_capture(
    voice_state: State<'_, VoicePipelineState>,
    paused: bool,
) -> Result<(), String> {
    voice_state.controller.set_paused(paused);
    Ok(())
}

#[tauri::command]
pub async fn whisper_status(
    db: State<'_, DbState>,
    brain_state: State<'_, BrainState>,
) -> Result<WhisperStatusDto, String> {
    let settings = db.get_settings().unwrap_or_default();
    let mic_ok = tokio::task::spawn_blocking(is_windows_mic_allowed)
        .await
        .unwrap_or(true);
    Ok(stt::get_whisper_status(&settings, &brain_state.secrets, mic_ok).await)
}

#[tauri::command]
pub async fn whisper_download_model(app: AppHandle, model: String) -> Result<String, String> {
    stt::download_whisper_model(&app, &model).await
}
