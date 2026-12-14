//! 4-tier Smart Auto-Cascade STT (`local_whisper` -> `cloud` Groq/OpenAI/Gemini/Custom -> `windows_native` fallback)
//! with active-app vocabulary biasing and Hugging Face GGML model downloads.

use crate::brain::http_client::shared_http_client;
use crate::brain::secrets::SecretStore;
use crate::types::{Settings, WhisperStatusDto};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use futures_util::StreamExt;
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const DEFAULT_WHISPER_SERVER_URL: &str = "http://127.0.0.1:8178/inference";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhisperDownloadProgressPayload {
    pub model: String,
    pub pct: f64,
    pub status: String,
}

pub fn whisper_models_dir() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
    let dir = base.join("GuideLens").join("models").join("whisper");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn find_whisper_cli() -> Option<PathBuf> {
    for name in ["whisper-cli", "whisper-cpp", "whisper"] {
        if let Ok(p) = which::which(name) {
            return Some(p);
        }
    }
    let local_bin = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("GuideLens")
        .join("bin")
        .join(if cfg!(windows) {
            "whisper-cli.exe"
        } else {
            "whisper-cli"
        });
    if local_bin.is_file() {
        return Some(local_bin);
    }
    None
}

pub fn list_installed_whisper_models() -> Vec<String> {
    let dir = whisper_models_dir();
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.ends_with(".bin") || name.ends_with(".gguf") {
                    out.push(name.to_string());
                }
            }
        }
    }
    out.sort();
    out
}

/// Builds a concise <=220-char vocabulary hint from active app, window title, and learned playbooks.
pub fn build_vocabulary_prompt(
    active_app: &str,
    window_title: &str,
    playbook_labels: &[String],
) -> String {
    let mut parts = vec!["GuideLens".to_string()];
    let app_clean = active_app
        .trim()
        .strip_suffix(".exe")
        .unwrap_or(active_app.trim());
    if !app_clean.is_empty() && app_clean != "unknown" {
        parts.push(app_clean.to_string());
    }
    let title_words: Vec<&str> = window_title
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .filter(|w| w.len() >= 3)
        .take(5)
        .collect();
    for w in title_words {
        if !parts.iter().any(|p| p.eq_ignore_ascii_case(w)) {
            parts.push(w.to_string());
        }
    }
    for pb in playbook_labels.iter().take(4) {
        let t = pb.trim();
        if !t.is_empty() {
            parts.push(t.to_string());
        }
    }
    let mut prompt = parts.join(", ");
    if prompt.chars().count() > 220 {
        prompt = prompt.chars().take(220).collect();
    }
    prompt
}

async fn check_whisper_server(url: &str) -> bool {
    let health_url = url.trim_end_matches("/inference");
    let client = shared_http_client();
    client
        .get(health_url)
        .timeout(Duration::from_millis(600))
        .send()
        .await
        .is_ok()
}

pub async fn get_whisper_status(
    settings: &Settings,
    secrets: &SecretStore,
    mic_allowed: bool,
) -> WhisperStatusDto {
    let cli_path = find_whisper_cli();
    let cli_available = cli_path.is_some();
    let server_url_str = settings
        .local_whisper_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_WHISPER_SERVER_URL);
    let server_reachable = check_whisper_server(server_url_str).await;
    let installed_models = list_installed_whisper_models();

    let mut cloud_providers = Vec::new();
    for p in ["groq", "openai", "gemini", "custom_openai"] {
        if secrets.get_api_key(p).ok().flatten().is_some() {
            cloud_providers.push(p.to_string());
        }
    }

    WhisperStatusDto {
        cli_available,
        cli_path: cli_path.map(|p| p.to_string_lossy().into_owned()),
        server_reachable,
        server_url: Some(server_url_str.to_string()),
        models_dir: whisper_models_dir().to_string_lossy().into_owned(),
        installed_models,
        mic_allowed,
        cloud_providers,
    }
}

pub fn model_download_url(model: &str) -> Option<&'static str> {
    match model.trim() {
        "ggml-base.en.bin" => {
            Some("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin")
        }
        "ggml-small.en.bin" => {
            Some("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.en.bin")
        }
        "ggml-large-v3-turbo-q5_0.bin" => {
            Some("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin")
        }
        _ => None,
    }
}

pub async fn download_whisper_model(app: &AppHandle, model: &str) -> Result<String, String> {
    let clean = model.trim();
    let url = model_download_url(clean).ok_or_else(|| {
        format!(
            "Unsupported Whisper model '{}'. Choose ggml-base.en.bin, ggml-small.en.bin, or ggml-large-v3-turbo-q5_0.bin.",
            clean
        )
    })?;

    let dest = whisper_models_dir().join(clean);
    let tmp = whisper_models_dir().join(format!("{}.part", clean));
    let client = shared_http_client();

    let _ = app.emit(
        "whisper-download-progress",
        WhisperDownloadProgressPayload {
            model: clean.to_string(),
            pct: 0.0,
            status: "downloading".to_string(),
        },
    );

    let resp = client
        .get(url)
        .timeout(Duration::from_secs(600))
        .send()
        .await
        .map_err(|e| format!("Failed to download {}: {}", clean, e))?;

    if !resp.status().is_success() {
        return Err(format!("Model server returned HTTP {}", resp.status().as_u16()));
    }

    let total = resp.content_length().unwrap_or(0);
    let mut downloaded: u64 = 0;
    let mut file = tokio::fs::File::create(&tmp)
        .await
        .map_err(|e| format!("Failed to create temp model file: {}", e))?;

    let mut stream = resp.bytes_stream();
    let mut last_pct: i64 = -1;
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("Download stream error: {}", e))?;
        tokio::io::AsyncWriteExt::write_all(&mut file, &chunk)
            .await
            .map_err(|e| format!("Failed writing model chunk: {}", e))?;
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if total > 0 {
            let pct = ((downloaded as f64 / total as f64) * 100.0).min(99.9);
            let pct_i = pct.floor() as i64;
            if pct_i > last_pct {
                last_pct = pct_i;
                let _ = app.emit(
                    "whisper-download-progress",
                    WhisperDownloadProgressPayload {
                        model: clean.to_string(),
                        pct,
                        status: "downloading".to_string(),
                    },
                );
            }
        }
    }
    tokio::io::AsyncWriteExt::flush(&mut file)
        .await
        .map_err(|e| format!("Failed flushing model file: {}", e))?;
    drop(file);

    tokio::fs::rename(&tmp, &dest)
        .await
        .map_err(|e| format!("Failed saving Whisper model: {}", e))?;

    let _ = app.emit(
        "whisper-download-progress",
        WhisperDownloadProgressPayload {
            model: clean.to_string(),
            pct: 100.0,
            status: "ready".to_string(),
        },
    );
    Ok(dest.to_string_lossy().into_owned())
}

async fn transcribe_via_whisper_server(
    server_url: &str,
    audio_bytes: &[u8],
    ext: &str,
    vocab_prompt: &str,
) -> Result<String, String> {
    let client = shared_http_client();
    let mime = if ext == "wav" { "audio/wav" } else { "audio/webm" };
    let file_part = Part::bytes(audio_bytes.to_vec())
        .file_name(format!("audio.{}", ext))
        .mime_str(mime)
        .map_err(|e| format!("Invalid multipart audio part: {}", e))?;

    let mut form = Form::new()
        .part("file", file_part)
        .text("response_format", "json");
    if !vocab_prompt.trim().is_empty() {
        form = form.text("prompt", vocab_prompt.to_string());
    }

    let resp = client
        .post(server_url)
        .timeout(Duration::from_secs(25))
        .multipart(form)
        .send()
        .await
        .map_err(|e| format!("Local whisper server error: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("Local whisper server HTTP {}", resp.status().as_u16()));
    }
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid local whisper response: {}", e))?;
    Ok(val
        .get("text")
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .trim()
        .to_string())
}

async fn transcribe_via_whisper_cli(
    audio_bytes: &[u8],
    model_name: &str,
    vocab_prompt: &str,
) -> Result<String, String> {
    let cli = find_whisper_cli().ok_or_else(|| "whisper-cli not found".to_string())?;
    let model_path = whisper_models_dir().join(model_name);
    if !model_path.is_file() {
        return Err(format!("Whisper model '{}' not downloaded", model_name));
    }

    let tmp_wav = std::env::temp_dir().join(format!("gl_stt_{}.wav", uuid::Uuid::new_v4().simple()));
    fs::write(&tmp_wav, audio_bytes).map_err(|e| format!("Failed writing temp WAV: {}", e))?;

    let tmp_wav_clone = tmp_wav.clone();
    let vocab_owned = vocab_prompt.to_string();
    let res = tokio::task::spawn_blocking(move || -> Result<String, String> {
        let mut cmd = Command::new(&cli);
        cmd.args([
            "-m",
            &model_path.to_string_lossy(),
            "-f",
            &tmp_wav_clone.to_string_lossy(),
            "-nt",
            "-np",
        ]);
        if !vocab_owned.trim().is_empty() {
            cmd.args(["--prompt", &vocab_owned]);
        }
        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd
            .output()
            .map_err(|e| format!("Failed to invoke whisper-cli: {}", e))?;
        let _ = fs::remove_file(&tmp_wav_clone);
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("whisper-cli exited {}: {}", out.status, err.trim()));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    })
    .await
    .map_err(|e| format!("whisper-cli task panicked: {}", e))??;

    Ok(res)
}

async fn transcribe_via_openai_compatible(
    base_url: &str,
    api_key: &str,
    model: &str,
    audio_bytes: &[u8],
    ext: &str,
    vocab_prompt: &str,
) -> Result<String, String> {
    let client = shared_http_client();
    let url = format!("{}/audio/transcriptions", base_url.trim_end_matches('/'));
    let mime = if ext == "wav" { "audio/wav" } else { "audio/webm" };
    let file_part = Part::bytes(audio_bytes.to_vec())
        .file_name(format!("speech.{}", ext))
        .mime_str(mime)
        .map_err(|e| format!("Invalid audio part: {}", e))?;

    let mut form = Form::new()
        .part("file", file_part)
        .text("model", model.to_string());
    if !vocab_prompt.trim().is_empty() {
        form = form.text("prompt", vocab_prompt.to_string());
    }

    let mut req = client
        .post(&url)
        .header("User-Agent", "GuideLens/3.0")
        .timeout(Duration::from_secs(25))
        .multipart(form);
    if !api_key.trim().is_empty() {
        req = req.bearer_auth(api_key.trim());
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("Cloud STT request failed: {}", e))?;
    if !resp.status().is_success() {
        let st = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Cloud STT HTTP {}: {}", st, body.trim()));
    }
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid Cloud STT JSON: {}", e))?;
    Ok(val
        .get("text")
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .trim()
        .to_string())
}

async fn transcribe_via_gemini(
    api_key: &str,
    audio_bytes: &[u8],
    ext: &str,
    vocab_prompt: &str,
) -> Result<String, String> {
    let client = shared_http_client();
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent?key={}",
        api_key.trim()
    );
    let mime = if ext == "wav" { "audio/wav" } else { "audio/webm" };
    let b64 = BASE64.encode(audio_bytes);
    let prompt = if vocab_prompt.trim().is_empty() {
        "Transcribe this spoken audio verbatim. Output ONLY the transcribed words, with no commentary.".to_string()
    } else {
        format!(
            "Transcribe this spoken audio verbatim. Useful domain terms: {}. Output ONLY the transcribed words, with no commentary.",
            vocab_prompt
        )
    };

    let body = json!({
        "contents": [{
            "parts": [
                { "text": prompt },
                { "inline_data": { "mime_type": mime, "data": b64 } }
            ]
        }],
        "generationConfig": { "temperature": 0.0, "maxOutputTokens": 256 }
    });

    let resp = client
        .post(&url)
        .timeout(Duration::from_secs(25))
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Gemini STT failed: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Gemini STT HTTP {}", resp.status().as_u16()));
    }
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid Gemini STT JSON: {}", e))?;
    let text = val["candidates"][0]["content"]["parts"][0]["text"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();
    Ok(text)
}

async fn try_local_whisper(
    audio_bytes: &[u8],
    ext: &str,
    settings: &Settings,
    vocab_prompt: &str,
) -> Result<String, String> {
    let server_url = settings
        .local_whisper_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_WHISPER_SERVER_URL);

    if check_whisper_server(server_url).await {
        if let Ok(txt) = transcribe_via_whisper_server(server_url, audio_bytes, ext, vocab_prompt).await {
            if !txt.is_empty() {
                return Ok(txt);
            }
        }
    }

    if ext == "wav" {
        return transcribe_via_whisper_cli(audio_bytes, &settings.local_whisper_model, vocab_prompt)
            .await;
    }

    Err("Local whisper requires WAV audio or a running whisper.cpp HTTP server".to_string())
}

async fn try_cloud_stt(
    audio_bytes: &[u8],
    ext: &str,
    settings: &Settings,
    secrets: &SecretStore,
    vocab_prompt: &str,
) -> Result<(String, String), String> {
    if let Ok(Some(groq_key)) = secrets.get_api_key("groq") {
        let txt = transcribe_via_openai_compatible(
            "https://api.groq.com/openai/v1",
            &groq_key,
            "whisper-large-v3-turbo",
            audio_bytes,
            ext,
            vocab_prompt,
        )
        .await?;
        return Ok((txt, "cloud:groq".to_string()));
    }

    if let Ok(Some(openai_key)) = secrets.get_api_key("openai") {
        let res = transcribe_via_openai_compatible(
            "https://api.openai.com/v1",
            &openai_key,
            "gpt-4o-mini-transcribe",
            audio_bytes,
            ext,
            vocab_prompt,
        )
        .await;
        let txt = match res {
            Ok(t) => t,
            Err(_) => {
                transcribe_via_openai_compatible(
                    "https://api.openai.com/v1",
                    &openai_key,
                    "whisper-1",
                    audio_bytes,
                    ext,
                    vocab_prompt,
                )
                .await?
            }
        };
        return Ok((txt, "cloud:openai".to_string()));
    }

    if let Ok(Some(gemini_key)) = secrets.get_api_key("gemini") {
        let txt = transcribe_via_gemini(&gemini_key, audio_bytes, ext, vocab_prompt).await?;
        return Ok((txt, "cloud:gemini".to_string()));
    }

    if let Some(custom_base) = settings
        .custom_api_base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let custom_key = secrets.get_api_key("custom_openai").ok().flatten().unwrap_or_default();
        let txt = transcribe_via_openai_compatible(
            custom_base,
            &custom_key,
            "whisper-1",
            audio_bytes,
            ext,
            vocab_prompt,
        )
        .await?;
        return Ok((txt, "cloud:custom".to_string()));
    }

    Err("Add a Groq, OpenAI, Gemini, or Custom API key in Settings -> Models & Agents to use Cloud STT.".to_string())
}

/// Smart 4-tier STT router returning `(transcript, backend_used)`.
pub async fn transcribe_audio_smart(
    audio_bytes: &[u8],
    ext: &str,
    engine: &str,
    settings: &Settings,
    secrets: &SecretStore,
    vocab_prompt: &str,
) -> Result<(String, String), String> {
    let clean = engine.trim().to_ascii_lowercase();
    match clean.as_str() {
        "local_whisper" | "whisper_cpp" => {
            let txt = try_local_whisper(audio_bytes, ext, settings, vocab_prompt).await?;
            Ok((txt, "local_whisper".to_string()))
        }
        "cloud" => try_cloud_stt(audio_bytes, ext, settings, secrets, vocab_prompt).await,
        "auto" => {
            if let Ok(txt) = try_local_whisper(audio_bytes, ext, settings, vocab_prompt).await {
                if !txt.trim().is_empty() {
                    return Ok((txt, "local_whisper".to_string()));
                }
            }
            if let Ok((txt, backend)) =
                try_cloud_stt(audio_bytes, ext, settings, secrets, vocab_prompt).await
            {
                if !txt.trim().is_empty() {
                    return Ok((txt, backend));
                }
            }
            Err("No local whisper model or cloud STT key configured; use Windows Native Speech fallback.".to_string())
        }
        _ => Err(
            "Use 'auto', 'local_whisper', or 'cloud' for audio transcription, or Windows Native Speech."
                .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_concise_vocabulary_bias_prompt() {
        let prompt = build_vocabulary_prompt(
            "Photoshop.exe",
            "banner.psd - Adobe Photoshop",
            &["Select Subject".to_string(), "Export PNG".to_string()],
        );
        assert!(prompt.contains("GuideLens"));
        assert!(prompt.contains("Photoshop"));
        assert!(prompt.contains("Select Subject"));
        assert!(prompt.len() <= 220);
    }

    #[test]
    fn maps_supported_whisper_download_urls() {
        assert!(model_download_url("ggml-base.en.bin").is_some());
        assert!(model_download_url("ggml-small.en.bin").is_some());
        assert!(model_download_url("ggml-large-v3-turbo-q5_0.bin").is_some());
        assert!(model_download_url("unknown.bin").is_none());
    }
}
