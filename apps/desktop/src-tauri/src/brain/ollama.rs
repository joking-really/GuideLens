//! Local Ollama VLM provider (`localhost:11434/api/chat`), status detection, and model pull with progress events.

use crate::brain::http_client::shared_http_client;
use crate::brain::json_repair::parse_and_repair_step_plan;
use crate::brain::provider::{BrainError, BrainErrorCode, BrainProvider, BrainRequest};
use crate::types::{
    BrainKind, LocalModelDescriptor, LocalServerInfo, OllamaPullProgressPayload, Settings,
    StepPlan,
};
use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OllamaStatus {
    pub running: bool,
    pub models: Vec<String>,
    pub install_url: String,
}

pub const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";
pub const DEFAULT_OLLAMA_MODEL: &str = "qwen2.5vl:3b";
pub const SUPPORTED_OLLAMA_MODELS: &[&str] = &[
    "qwen2.5vl:3b",
    "qwen2.5vl:7b",
    "qwen3-vl:8b",
    "qwen3-vl:30b-a3b",
    "llama3.2-vision",
];
pub const OLLAMA_INSTALL_URL: &str = "https://ollama.com/download";

pub fn resolve_ollama_base_url() -> String {
    std::env::var("OLLAMA_HOST")
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())
        .map(|v| {
            if v.starts_with("http://") || v.starts_with("https://") {
                v
            } else {
                format!("http://{}", v)
            }
        })
        .unwrap_or_else(|| DEFAULT_OLLAMA_URL.to_string())
}

#[derive(Debug, Clone)]
pub struct OllamaProvider {
    pub base_url: String,
    pub model: String,
    client: Client,
}

impl OllamaProvider {
    pub fn new(model: impl Into<String>) -> Self {
        Self::with_base_url(resolve_ollama_base_url(), model)
    }

    pub fn with_base_url(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        let model_str = model.into();
        let effective_model = if model_str.trim().is_empty() {
            DEFAULT_OLLAMA_MODEL.to_string()
        } else {
            model_str.trim().to_string()
        };

        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            model: effective_model,
            client: shared_http_client().clone(),
        }
    }

    async fn send_chat(
        &self,
        payload: &Value,
        timeout: Duration,
    ) -> Result<String, BrainError> {
        let url = format!("{}/api/chat", self.base_url);
        let resp = self
            .client
            .post(&url)
            .timeout(timeout)
            .json(payload)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    BrainError::new(
                        BrainErrorCode::Timeout,
                        BrainKind::LocalVlm,
                        format!("Ollama request timed out ({})", self.model),
                    )
                } else {
                    BrainError::new(
                        BrainErrorCode::Unavailable,
                        BrainKind::LocalVlm,
                        format!(
                            "Ollama is not reachable at {}. Start Ollama or pull {}.",
                            self.base_url, self.model
                        ),
                    )
                }
            })?;

        let status = resp.status();
        let body_text = resp.text().await.map_err(|e| {
            BrainError::new(
                BrainErrorCode::InvalidResponse,
                BrainKind::LocalVlm,
                format!("Failed to read Ollama response body: {}", e),
            )
        })?;

        if !status.is_success() {
            let code = if status.as_u16() == 404 {
                BrainErrorCode::Unavailable
            } else if status.as_u16() == 408 || status.as_u16() == 504 {
                BrainErrorCode::Timeout
            } else {
                BrainErrorCode::Unknown
            };
            return Err(BrainError::new(
                code,
                BrainKind::LocalVlm,
                format!(
                    "Ollama returned HTTP {} for model '{}': {}",
                    status.as_u16(),
                    self.model,
                    body_text
                ),
            ));
        }

        let json_body: Value = serde_json::from_str(&body_text).map_err(|e| {
            BrainError::new(
                BrainErrorCode::InvalidResponse,
                BrainKind::LocalVlm,
                format!("Ollama returned invalid JSON envelope: {}", e),
            )
        })?;

        if let Some(err_msg) = json_body.get("error").and_then(|v| v.as_str()) {
            return Err(BrainError::new(
                BrainErrorCode::Unavailable,
                BrainKind::LocalVlm,
                format!("Ollama error: {}", err_msg),
            ));
        }

        json_body
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(|c| c.as_str())
            .or_else(|| json_body.get("response").and_then(|r| r.as_str()))
            .map(|s| s.to_string())
            .ok_or_else(|| {
                BrainError::new(
                    BrainErrorCode::InvalidResponse,
                    BrainKind::LocalVlm,
                    "Ollama response missing 'message.content' field",
                )
            })
    }

    /// Plain-text generation via Ollama (used for Nightly Screen Day summaries).
    pub async fn generate_text(
        &self,
        system_prompt: &str,
        user_prompt: &str,
    ) -> Result<String, BrainError> {
        let payload = json!({
            "model": self.model,
            "stream": false,
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_prompt }
            ],
            "options": {
                "temperature": 0.3,
                "num_predict": 900
            }
        });
        self.send_chat(&payload, Duration::from_secs(45)).await
    }
}

#[async_trait]
impl BrainProvider for OllamaProvider {
    fn kind(&self) -> BrainKind {
        BrainKind::LocalVlm
    }

    async fn generate_plan(&self, req: &BrainRequest) -> Result<StepPlan, BrainError> {
        let user_msg = if req.image_base64.trim().is_empty() {
            json!({
                "role": "user",
                "content": req.user_prompt
            })
        } else {
            json!({
                "role": "user",
                "content": req.user_prompt,
                "images": [req.image_base64]
            })
        };

        let mut options = json!({ "temperature": 0.1 });
        if let Some(max_tok) = req.max_tokens {
            options["num_predict"] = json!(max_tok);
        }

        let payload = json!({
            "model": self.model,
            "stream": false,
            "format": "json",
            "messages": [
                {
                    "role": "system",
                    "content": req.system_prompt
                },
                user_msg
            ],
            "options": options
        });

        let content = self.send_chat(&payload, Duration::from_secs(45)).await?;

        parse_and_repair_step_plan(&content).map_err(|e| {
            BrainError::new(
                BrainErrorCode::InvalidResponse,
                BrainKind::LocalVlm,
                format!("Failed to parse StepPlan from Ollama output: {}", e),
            )
        })
    }
}

#[derive(Debug, Deserialize)]
struct OllamaTagsResponse {
    #[serde(default)]
    models: Vec<OllamaTagModel>,
}

#[derive(Debug, Deserialize)]
struct OllamaTagModel {
    name: String,
}

/// Checks if Ollama is running on `base_url` and lists installed model tags.
pub async fn check_ollama_status(base_url: &str) -> OllamaStatus {
    let client = shared_http_client();
    let url = format!("{}/api/tags", base_url.trim_end_matches('/'));
    match client
        .get(&url)
        .timeout(Duration::from_millis(2500))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            let models = resp
                .json::<OllamaTagsResponse>()
                .await
                .map(|t| t.models.into_iter().map(|m| m.name).collect())
                .unwrap_or_default();
            OllamaStatus {
                running: true,
                models,
                install_url: OLLAMA_INSTALL_URL.to_string(),
            }
        }
        _ => OllamaStatus {
            running: false,
            models: Vec::new(),
            install_url: OLLAMA_INSTALL_URL.to_string(),
        },
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct PullStreamLine {
    #[serde(default)]
    status: String,
    #[serde(default)]
    completed: Option<u64>,
    #[serde(default)]
    total: Option<u64>,
    #[serde(default)]
    error: Option<String>,
}

/// Pulls an Ollama model with streaming progress callbacks (`0.0..=100.0`).
pub async fn pull_ollama_model<F>(
    base_url: &str,
    model: &str,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(OllamaPullProgressPayload) + Send,
{
    let trimmed_model = model.trim();
    if trimmed_model.is_empty() {
        return Err("Model name must not be empty".to_string());
    }

    let client = shared_http_client();
    let url = format!("{}/api/pull", base_url.trim_end_matches('/'));
    let resp = client
        .post(&url)
        .timeout(Duration::from_secs(60 * 30))
        .json(&json!({
            "name": trimmed_model,
            "stream": true
        }))
        .send()
        .await
        .map_err(|e| format!("Failed to connect to Ollama at {}: {}", base_url, e))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let err_body = resp.text().await.unwrap_or_default();
        return Err(format!(
            "Ollama pull failed with HTTP {}: {}",
            status.as_u16(),
            err_body
        ));
    }

    on_progress(OllamaPullProgressPayload {
        model: trimmed_model.to_string(),
        pct: 0.0,
        status: Some("starting".to_string()),
    });

    let mut stream = resp.bytes_stream();
    let mut buffer = String::new();
    let mut last_pct = 0.0f64;

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("Error reading Ollama pull stream: {}", e))?;
        buffer.push_str(&String::from_utf8_lossy(&chunk));

        while let Some(newline_pos) = buffer.find('\n') {
            let line = buffer[..newline_pos].trim().to_string();
            buffer.drain(..=newline_pos);
            if line.is_empty() {
                continue;
            }
            if let Ok(parsed) = serde_json::from_str::<PullStreamLine>(&line) {
                if let Some(err) = parsed.error {
                    return Err(format!("Ollama pull error: {}", err));
                }
                let pct = match (parsed.completed, parsed.total) {
                    (Some(done), Some(total)) if total > 0 => {
                        ((done as f64 / total as f64) * 100.0).clamp(0.0, 100.0).round()
                    }
                    _ if parsed.status.eq_ignore_ascii_case("success") => 100.0,
                    _ => last_pct,
                };
                last_pct = pct;
                on_progress(OllamaPullProgressPayload {
                    model: trimmed_model.to_string(),
                    pct,
                    status: if parsed.status.is_empty() {
                        None
                    } else {
                        Some(parsed.status)
                    },
                });
            }
        }
    }

    // Flush any remaining trailing line
    let rem = buffer.trim();
    if !rem.is_empty() {
        if let Ok(parsed) = serde_json::from_str::<PullStreamLine>(rem) {
            if let Some(err) = parsed.error {
                return Err(format!("Ollama pull error: {}", err));
            }
        }
    }

    on_progress(OllamaPullProgressPayload {
        model: trimmed_model.to_string(),
        pct: 100.0,
        status: Some("success".to_string()),
    });

    Ok(())
}

pub fn model_looks_vision_capable(id: &str) -> bool {
    let lower = id.trim().to_ascii_lowercase();
    [
        "vl",
        "vision",
        "llava",
        "minicpm",
        "gemma3",
        "gemma-3",
        "pixtral",
        "moondream",
        "qwen2.5vl",
        "qwen3-vl",
    ]
    .iter()
    .any(|tok| lower.contains(tok))
}

fn build_context_warning(ctx: Option<u32>) -> Option<String> {
    match ctx {
        Some(n) if n > 0 && n < 32_768 => Some(format!(
            "Context length ({} tokens) is below 32K; large screenshots + memory may truncate.",
            n
        )),
        _ => None,
    }
}

async fn probe_ollama_context(client: &Client, base_url: &str, model: &str) -> Option<u32> {
    let url = format!("{}/api/show", base_url.trim_end_matches('/'));
    let resp = client
        .post(&url)
        .timeout(Duration::from_millis(800))
        .json(&json!({ "name": model }))
        .send()
        .await
        .ok()?;
    let body: Value = resp.json().await.ok()?;
    if let Some(info) = body.get("model_info").and_then(|v| v.as_object()) {
        for (k, v) in info {
            if k.ends_with(".context_length") {
                if let Some(n) = v.as_u64() {
                    return Some(n as u32);
                }
            }
        }
    }
    None
}

async fn probe_openai_local_server(
    client: &Client,
    id: &str,
    label: &str,
    kind: &str,
    base_url: &str,
) -> LocalServerInfo {
    let clean = base_url.trim().trim_end_matches('/').to_string();
    let models_url = if clean.ends_with("/v1") {
        format!("{}/models", clean)
    } else {
        format!("{}/v1/models", clean)
    };

    match client
        .get(&models_url)
        .timeout(Duration::from_millis(1200))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            let mut models = Vec::new();
            if let Ok(json_body) = resp.json::<Value>().await {
                if let Some(arr) = json_body.get("data").and_then(|v| v.as_array()) {
                    for entry in arr {
                        let Some(mid) = entry.get("id").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let ctx = entry
                            .get("context_length")
                            .or_else(|| entry.get("max_context_length"))
                            .and_then(|v| v.as_u64())
                            .map(|n| n as u32);
                        models.push(LocalModelDescriptor {
                            id: mid.to_string(),
                            name: mid.to_string(),
                            supports_vision: model_looks_vision_capable(mid),
                            context_length: ctx,
                            context_warning: build_context_warning(ctx),
                        });
                    }
                }
            }
            LocalServerInfo {
                id: id.to_string(),
                label: label.to_string(),
                kind: kind.to_string(),
                base_url: clean,
                reachable: true,
                models,
                error: None,
            }
        }
        Ok(resp) => LocalServerInfo {
            id: id.to_string(),
            label: label.to_string(),
            kind: kind.to_string(),
            base_url: clean,
            reachable: false,
            models: Vec::new(),
            error: Some(format!("HTTP {}", resp.status().as_u16())),
        },
        Err(_) => LocalServerInfo {
            id: id.to_string(),
            label: label.to_string(),
            kind: kind.to_string(),
            base_url: clean,
            reachable: false,
            models: Vec::new(),
            error: None,
        },
    }
}

/// Discovers running local VLM/LLM servers (Ollama, LM Studio, and optional local OpenAI endpoint).
pub async fn discover_local_servers(settings: &Settings) -> Vec<LocalServerInfo> {
    let client = shared_http_client();
    let ollama_url = resolve_ollama_base_url();
    let ollama_status = check_ollama_status(&ollama_url).await;

    let mut ollama_models = Vec::new();
    if ollama_status.running {
        for mid in ollama_status.models.into_iter().take(12) {
            let ctx = probe_ollama_context(client, &ollama_url, &mid).await;
            ollama_models.push(LocalModelDescriptor {
                id: mid.clone(),
                name: mid.clone(),
                supports_vision: model_looks_vision_capable(&mid),
                context_length: ctx,
                context_warning: build_context_warning(ctx),
            });
        }
    }

    let mut servers = vec![
        LocalServerInfo {
            id: "ollama".to_string(),
            label: "Ollama".to_string(),
            kind: "ollama".to_string(),
            base_url: ollama_url,
            reachable: ollama_status.running,
            models: ollama_models,
            error: None,
        },
        probe_openai_local_server(
            client,
            "lm_studio",
            "LM Studio (localhost:1234)",
            "openai_compatible",
            "http://127.0.0.1:1234/v1",
        )
        .await,
    ];

    if let Some(ref custom_url) = settings.custom_api_base_url {
        let lower = custom_url.trim().to_ascii_lowercase();
        if (lower.contains("127.0.0.1") || lower.contains("localhost")) && !lower.contains(":1234") {
            servers.push(
                probe_openai_local_server(
                    client,
                    "custom_local",
                    "Custom Local OpenAI Endpoint",
                    "openai_compatible",
                    custom_url,
                )
                .await,
            );
        }
    }

    servers
}

#[tauri::command]
pub async fn discover_local_models(
    db: tauri::State<'_, crate::db::DbState>,
) -> Result<Vec<LocalServerInfo>, String> {
    let settings = db.get_settings().unwrap_or_default();
    Ok(discover_local_servers(&settings).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn sample_request() -> BrainRequest {
        BrainRequest {
            query: "How do I select the brush tool?".to_string(),
            image_base64: "aGVsbG8=".to_string(),
            image_path: "C:\\temp\\cap.jpg".to_string(),
            active_app: "Photoshop.exe".to_string(),
            window_title: "Adobe Photoshop".to_string(),
            screen_resolution: (1920, 1080),
            system_prompt: "Return StepPlan JSON".to_string(),
            user_prompt: "How do I select the brush tool?".to_string(),
            conversation_history: vec![],
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn ollama_chat_parses_step_plan() {
        let server = MockServer::start().await;
        let step_plan_str = r#"{
            "mode": "guide",
            "total_steps": 1,
            "steps": [{
                "step_number": 1,
                "instruction_line": "Click the Brush Tool in the left toolbar, or press B.",
                "target_name": "Brush Tool",
                "control_type": "Button",
                "bbox": [18, 290, 28, 28],
                "confidence": 0.91,
                "shortcut": "B"
            }]
        }"#;

        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "model": "qwen2.5vl:3b",
                "message": {
                    "role": "assistant",
                    "content": step_plan_str
                },
                "done": true
            })))
            .mount(&server)
            .await;

        let provider = OllamaProvider::with_base_url(server.uri(), "qwen2.5vl:3b");
        let plan = provider
            .generate_plan(&sample_request())
            .await
            .expect("Ollama StepPlan");

        assert_eq!(plan.total_steps, 1);
        assert_eq!(plan.steps[0].shortcut.as_deref(), Some("B"));
        assert_eq!(plan.steps[0].target_name.as_deref(), Some("Brush Tool"));
    }

    #[tokio::test]
    async fn ollama_status_and_pull_progress_work() {
        let server = MockServer::start().await;

        Mock::given(method("GET"))
            .and(path("/api/tags"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "models": [
                    { "name": "qwen2.5vl:3b" },
                    { "name": "llama3.2-vision:latest" }
                ]
            })))
            .mount(&server)
            .await;

        let status = check_ollama_status(&server.uri()).await;
        assert!(status.running);
        assert_eq!(status.models, vec!["qwen2.5vl:3b", "llama3.2-vision:latest"]);

        let ndjson = concat!(
            r#"{"status":"pulling manifest"}"#, "\n",
            r#"{"status":"downloading","completed":500,"total":1000}"#, "\n",
            r#"{"status":"downloading","completed":1000,"total":1000}"#, "\n",
            r#"{"status":"success"}"#, "\n"
        );

        Mock::given(method("POST"))
            .and(path("/api/pull"))
            .respond_with(ResponseTemplate::new(200).set_body_string(ndjson))
            .mount(&server)
            .await;

        let mut events = Vec::new();
        pull_ollama_model(&server.uri(), "qwen2.5vl:3b", |ev| {
            events.push(ev);
        })
        .await
        .expect("pull should succeed");

        assert!(events.iter().any(|e| (e.pct - 50.0).abs() < 1e-6));
        assert_eq!(events.last().map(|e| e.pct), Some(100.0));
    }

    #[tokio::test]
    async fn ollama_text_only_request_omits_images_field() {
        let server = MockServer::start().await;
        let step_plan_str = r#"{
            "mode": "guide",
            "total_steps": 1,
            "steps": [{
                "step_number": 1,
                "instruction_line": "Click New Terminal.",
                "target_id": 5,
                "target_name": "New Terminal",
                "control_type": "MenuItem",
                "confidence": 0.92
            }]
        }"#;

        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "model": "qwen2.5vl:3b",
                "message": { "role": "assistant", "content": step_plan_str },
                "done": true
            })))
            .mount(&server)
            .await;

        let mut req = sample_request();
        req.image_base64 = "   ".to_string();
        req.max_tokens = Some(260);

        let provider = OllamaProvider::with_base_url(server.uri(), "qwen2.5vl:3b");
        let plan = provider.generate_plan(&req).await.expect("text-only plan");
        assert_eq!(plan.steps[0].target_id, Some(5));

        let recorded = server.received_requests().await.unwrap();
        assert_eq!(recorded.len(), 1);
        let body: Value = serde_json::from_slice(&recorded[0].body).unwrap();
        assert!(body["messages"][1].get("images").is_none());
        assert_eq!(body["options"]["num_predict"], json!(260));
    }
}
