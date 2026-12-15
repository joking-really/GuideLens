//! Built-in local vision & compact step-planning engine powered by `cactus-compute/cactus`
//! (`Apache-2.0`): Mirage (`mirage.cact`, ~21.6 MB) for pixel-level UI perception + OCR,
//! optionally paired with Needle 3 (`needle3.cact`, ~35.3 MB) on `libcactus.dll` (`~2 MB`).
//!
//! Runs 100% locally in-process on Windows x86_64 via Win32 dynamic loading (`LoadLibraryW`)
//! with zero external Python or Ollama daemon required.

use crate::brain::http_client::shared_http_client;
use crate::brain::provider::{BrainError, BrainErrorCode, BrainProvider, BrainRequest};
use crate::locator::fuzzy_name_score;
use crate::types::{
    AnnotationMark, AnnotationScene, AnnotationTone, BrainKind, ExplainCard, Step, StepMode,
    StepPlan, MAX_INSTRUCTION_CHARS,
};
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::raw::{c_char, c_int};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter};

pub const CACTUS_VERSION: &str = "4.2.2";
pub const CACTUS_WIN_WHEEL_URL: &str = "https://huggingface.co/Cactus-Compute/cactus/resolve/main/releases/4.2.2/python/cactus_runtime-4.2.2-py3-none-win_amd64.whl";
pub const MIRAGE_MODEL_URL: &str = "https://huggingface.co/Cactus-Compute/mirage/resolve/76c1e9e53381aca8fc3843c636216c96ff220122/mirage.cact";
pub const MIRAGE_SHA256: &str = "4249a0f7515272ff76b9414bec17d7e7daf84b15b66c7fb4f17fce1e66f9f237";
pub const NEEDLE3_MODEL_URL: &str = "https://huggingface.co/Cactus-Compute/needle3/resolve/d6c7d6a2e9655505e0f8e23339356dd1705900eb/needle3.cact";
pub const NEEDLE3_SHA256: &str = "c9d915eca282ed42d1a09b143b592adb4cc6744ffe2d294adf5cfc5548170c38";

const CACTUS_MASK_TEXT: c_int = 1;
const CACTUS_MASK_VISION: c_int = 4;
const DESCRIBE_BUF_CAP: usize = 2 * 1024 * 1024;
const COMPLETE_BUF_CAP: usize = 128 * 1024;
const MAX_VISION_EDGE_PX: u32 = 1280;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CactusStatusDto {
    pub installed: bool,
    pub dll_exists: bool,
    pub mirage_exists: bool,
    pub needle_exists: bool,
    pub loaded_models_mask: i32,
    pub mirage_bytes: u64,
    pub needle_bytes: u64,
    pub install_dir: String,
    pub version: String,
    pub model_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CactusInstallProgressPayload {
    pub stage: String,
    pub pct: u8,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct CactusPaths {
    pub install_dir: PathBuf,
    pub dll_path: PathBuf,
    pub mirage_path: PathBuf,
    pub needle_path: PathBuf,
}

impl CactusPaths {
    pub fn resolve() -> Result<Self, String> {
        let base = if let Ok(custom) = std::env::var("GUIDELENS_CACTUS_DIR") {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                PathBuf::from(trimmed)
            } else {
                default_cactus_dir()?
            }
        } else {
            default_cactus_dir()?
        };
        Ok(Self::from_dir(base))
    }

    pub fn from_dir(dir: PathBuf) -> Self {
        Self {
            dll_path: dir.join("libcactus.dll"),
            mirage_path: dir.join("mirage.cact"),
            needle_path: dir.join("needle3.cact"),
            install_dir: dir,
        }
    }
}

fn default_cactus_dir() -> Result<PathBuf, String> {
    let base = dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .ok_or_else(|| "Unable to resolve local AppData directory for Cactus models".to_string())?;
    Ok(base.join("GuideLens").join("cactus"))
}

pub fn check_cactus_status() -> CactusStatusDto {
    let Ok(paths) = CactusPaths::resolve() else {
        return CactusStatusDto {
            installed: false,
            dll_exists: false,
            mirage_exists: false,
            needle_exists: false,
            loaded_models_mask: 0,
            mirage_bytes: 0,
            needle_bytes: 0,
            install_dir: String::new(),
            version: CACTUS_VERSION.to_string(),
            model_id: "cactus:mirage".to_string(),
        };
    };
    status_for_paths(&paths)
}

pub fn status_for_paths(paths: &CactusPaths) -> CactusStatusDto {
    let dll_exists = paths.dll_path.is_file();
    let mirage_bytes = fs::metadata(&paths.mirage_path).map(|m| m.len()).unwrap_or(0);
    let needle_bytes = fs::metadata(&paths.needle_path).map(|m| m.len()).unwrap_or(0);
    let mirage_exists = mirage_bytes > 1_000_000;
    let needle_exists = needle_bytes > 1_000_000;
    let loaded_mask = ENGINE_STATE
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.as_ref().map(|e| e.models_mask()))
        .unwrap_or(0);

    CactusStatusDto {
        installed: dll_exists && mirage_exists,
        dll_exists,
        mirage_exists,
        needle_exists,
        loaded_models_mask: loaded_mask,
        mirage_bytes,
        needle_bytes,
        install_dir: paths.install_dir.to_string_lossy().into_owned(),
        version: CACTUS_VERSION.to_string(),
        model_id: "cactus:mirage".to_string(),
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct MirageSceneInfo {
    #[serde(default)]
    pub setting: Option<String>,
    #[serde(default)]
    pub background: Option<String>,
    #[serde(default)]
    pub style: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct MirageObject {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub bbox: Option<Vec<i64>>,
    #[serde(default)]
    pub score: Option<f32>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct MirageTextLine {
    #[serde(default)]
    pub string: Option<String>,
    #[serde(default)]
    pub bbox: Option<Vec<i64>>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct MiragePerception {
    #[serde(default)]
    pub scene: Option<MirageSceneInfo>,
    #[serde(default)]
    pub objects: Vec<MirageObject>,
    #[serde(default)]
    pub text: Vec<MirageTextLine>,
}

fn normalize_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone)]
pub struct UiCandidate {
    pub label: String,
    pub control_type: String,
    pub bbox_xywh: [f64; 4],
    pub target_id: Option<u32>,
    pub priority_bonus: f64,
}

/// Converts Mirage's `[x1, y1, x2, y2]` (`0..1000`) box into GuideLens `[x, y, w, h]` (`0..1000`).
pub fn mirage_xyxy_to_xywh(raw: &[i64]) -> Option<[f64; 4]> {
    if raw.len() != 4 {
        return None;
    }
    let x1 = raw[0].clamp(0, 999);
    let y1 = raw[1].clamp(0, 999);
    let x2 = raw[2].clamp(x1 + 1, 1000);
    let y2 = raw[3].clamp(y1 + 1, 1000);
    let w = (x2 - x1).max(1);
    let h = (y2 - y1).max(1);
    Some([
        (x1 as f64).clamp(0.0, 999.0),
        (y1 as f64).clamp(0.0, 999.0),
        (w as f64).clamp(1.0, 1000.0),
        (h as f64).clamp(1.0, 1000.0),
    ])
}

pub fn parse_mirage_perception(raw_json: &str) -> Result<MiragePerception, String> {
    serde_json::from_str::<MiragePerception>(raw_json.trim())
        .map_err(|e| format!("Invalid Mirage JSON output: {}", e))
}

#[cfg(windows)]
mod ffi {
    use super::*;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    type FnLoad = unsafe extern "C" fn(cact: *const u8, n: u64) -> c_int;
    type FnModels = unsafe extern "C" fn() -> c_int;
    type FnLastError = unsafe extern "C" fn() -> *const c_char;
    type FnInit = unsafe extern "C" fn(
        system_prompt: *const c_char,
        tools_json: *const c_char,
        tool_index_path: *const c_char,
    ) -> c_int;
    type FnComplete = unsafe extern "C" fn(
        input: *const c_char,
        pcm: *const f32,
        samples: c_int,
        max_new_tokens: c_int,
        out: *mut c_char,
        out_capacity: c_int,
    ) -> c_int;
    type FnSetThreads = unsafe extern "C" fn(threads: c_int);
    type FnReset = unsafe extern "C" fn();
    type FnDescribe = unsafe extern "C" fn(
        rgb: *const u8,
        width: c_int,
        height: c_int,
        options: *const c_char,
        language: *const c_char,
        keywords: *const c_char,
        out: *mut c_char,
        out_capacity: c_int,
    ) -> c_int;

    pub struct CactusLibrary {
        module: HMODULE,
        pub load: FnLoad,
        pub models: FnModels,
        pub last_error: FnLastError,
        pub init: FnInit,
        pub complete: FnComplete,
        pub set_threads: FnSetThreads,
        pub reset: FnReset,
        pub describe: FnDescribe,
    }

    // Safety: Cactus FFI handle is guarded inside an application-wide Mutex and never shared across concurrent calls.
    unsafe impl Send for CactusLibrary {}
    unsafe impl Sync for CactusLibrary {}

    impl Drop for CactusLibrary {
        fn drop(&mut self) {
            if !self.module.is_invalid() {
                unsafe {
                    let _ = FreeLibrary(self.module);
                }
            }
        }
    }

    unsafe fn resolve_symbol<T: Copy>(module: HMODULE, name: &[u8]) -> Result<T, String> {
        let proc = GetProcAddress(module, windows::core::PCSTR(name.as_ptr())).ok_or_else(|| {
            format!(
                "Missing symbol {} in libcactus.dll",
                String::from_utf8_lossy(name).trim_end_matches('\0')
            )
        })?;
        Ok(std::mem::transmute_copy(&proc))
    }

    impl CactusLibrary {
        pub fn open(dll_path: &Path) -> Result<Self, String> {
            use std::os::windows::ffi::OsStrExt;
            let wide: Vec<u16> = dll_path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let module = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }
                .map_err(|e| format!("Failed to load libcactus.dll: {}", e))?;

            let lib = unsafe {
                Self {
                    module,
                    load: resolve_symbol(module, b"cactus_load\0")?,
                    models: resolve_symbol(module, b"cactus_models\0")?,
                    last_error: resolve_symbol(module, b"cactus_last_error\0")?,
                    init: resolve_symbol(module, b"cactus_init\0")?,
                    complete: resolve_symbol(module, b"cactus_complete\0")?,
                    set_threads: resolve_symbol(module, b"cactus_set_threads\0")?,
                    reset: resolve_symbol(module, b"cactus_reset\0")?,
                    describe: resolve_symbol(module, b"cactus_describe\0")?,
                }
            };
            Ok(lib)
        }

        pub fn err_string(&self) -> String {
            unsafe {
                let ptr = (self.last_error)();
                if ptr.is_null() {
                    "Unknown Cactus engine error".to_string()
                } else {
                    CStr::from_ptr(ptr).to_string_lossy().into_owned()
                }
            }
        }
    }
}

#[cfg(windows)]
pub struct CactusRuntime {
    lib: ffi::CactusLibrary,
    mirage_path: Option<PathBuf>,
    needle_path: Option<PathBuf>,
    models_mask: i32,
}

#[cfg(not(windows))]
pub struct CactusRuntime;

static ENGINE_STATE: OnceLock<Mutex<Option<CactusRuntime>>> = OnceLock::new();

#[cfg(windows)]
impl CactusRuntime {
    pub fn ensure_models_loaded(&mut self, paths: &CactusPaths) -> Result<i32, String> {
        let current = unsafe { (self.lib.models)() };
        if (current & CACTUS_MASK_VISION) == 0 || self.mirage_path.as_ref() != Some(&paths.mirage_path)
        {
            if !paths.mirage_path.is_file() {
                return Err("Cactus Mirage weights (mirage.cact) not found.".to_string());
            }
            let bytes = fs::read(&paths.mirage_path)
                .map_err(|e| format!("Failed to read mirage.cact: {}", e))?;
            let rc = unsafe { (self.lib.load)(bytes.as_ptr(), bytes.len() as u64) };
            if rc < 0 {
                return Err(format!("cactus_load(mirage) failed: {}", self.lib.err_string()));
            }
            self.mirage_path = Some(paths.mirage_path.clone());
        }

        if paths.needle_path.is_file()
            && ((unsafe { (self.lib.models)() } & CACTUS_MASK_TEXT) == 0
                || self.needle_path.as_ref() != Some(&paths.needle_path))
        {
            if let Ok(bytes) = fs::read(&paths.needle_path) {
                let rc = unsafe { (self.lib.load)(bytes.as_ptr(), bytes.len() as u64) };
                if rc >= 0 {
                    self.needle_path = Some(paths.needle_path.clone());
                }
            }
        }

        self.models_mask = unsafe { (self.lib.models)() };
        Ok(self.models_mask)
    }

    pub fn models_mask(&self) -> i32 {
        self.models_mask
    }

    pub fn describe_rgb(&self, rgb: &[u8], width: u32, height: u32) -> Result<MiragePerception, String> {
        let opts = CString::new(
            r#"{"sections":["scene","objects","text"],"fields":["bbox","score"],"max_objects":24,"max_text_lines":32}"#,
        )
        .map_err(|e| e.to_string())?;
        let lang = CString::new("en").map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; DESCRIBE_BUF_CAP];
        let rc = unsafe {
            (self.lib.describe)(
                rgb.as_ptr(),
                width as c_int,
                height as c_int,
                opts.as_ptr(),
                lang.as_ptr(),
                std::ptr::null(),
                buf.as_mut_ptr() as *mut c_char,
                buf.len() as c_int,
            )
        };
        if rc < 0 {
            return Err(format!("cactus_describe failed: {}", self.lib.err_string()));
        }
        let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let raw_json = std::str::from_utf8(&buf[..nul])
            .map_err(|e| format!("Invalid UTF-8 from cactus_describe: {}", e))?;
        parse_mirage_perception(raw_json)
    }

    pub fn complete_step_with_needle(
        &self,
        query: &str,
        active_app: &str,
        candidates: &[UiCandidate],
    ) -> Option<(String, Option<String>, Option<String>)> {
        if (self.models_mask & CACTUS_MASK_TEXT) == 0 {
            return None;
        }
        let mut candidate_lines = Vec::new();
        for (i, c) in candidates.iter().take(8).enumerate() {
            candidate_lines.push(format!("[{}] {} ({})", i + 1, c.label, c.control_type));
        }
        let sys_str = format!(
            "You are GuideLens in {}. Available screen elements: {}. Pick one target and short instruction.",
            active_app,
            if candidate_lines.is_empty() {
                "none".to_string()
            } else {
                candidate_lines.join("; ")
            }
        );
        let tools_str = serde_json::to_string(&json!([{
            "name": "guide_step",
            "description": "Show the user the next single UI action on screen",
            "parameters": {
                "type": "object",
                "properties": {
                    "instruction_line": { "type": "string" },
                    "target_name": { "type": "string" },
                    "action_kind": { "type": "string", "enum": ["click", "type", "shortcut", "inspect"] }
                },
                "required": ["instruction_line", "target_name"]
            }
        }]))
        .ok()?;

        let c_sys = CString::new(sys_str).ok()?;
        let c_tools = CString::new(tools_str).ok()?;
        let c_query = CString::new(query.trim()).ok()?;
        unsafe {
            (self.lib.reset)();
            if (self.lib.init)(c_sys.as_ptr(), c_tools.as_ptr(), std::ptr::null()) < 0 {
                return None;
            }
        }

        let mut buf = vec![0u8; COMPLETE_BUF_CAP];
        let rc = unsafe {
            (self.lib.complete)(
                c_query.as_ptr(),
                std::ptr::null(),
                0,
                192,
                buf.as_mut_ptr() as *mut c_char,
                buf.len() as c_int,
            )
        };
        if rc < 0 {
            return None;
        }
        let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let parsed: Value = serde_json::from_slice(&buf[..nul]).ok()?;
        let call = parsed
            .get("function_calls")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .or_else(|| {
                parsed
                    .get("suppressed_calls")
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.first())
            });

        if let Some(c) = call {
            let args = c.get("arguments")?;
            let inst = args
                .get("instruction_line")
                .and_then(|v| v.as_str())
                .map(normalize_whitespace)
                .filter(|s| !s.is_empty())?;
            let target = args
                .get("target_name")
                .and_then(|v| v.as_str())
                .map(normalize_whitespace)
                .filter(|s| !s.is_empty());
            let action = args
                .get("action_kind")
                .and_then(|v| v.as_str())
                .map(String::from);
            return Some((inst, target, action));
        }

        parsed
            .get("response")
            .and_then(|v| v.as_str())
            .map(normalize_whitespace)
            .filter(|s| !s.is_empty())
            .map(|r| (r, None, None))
    }
}

#[cfg(not(windows))]
impl CactusRuntime {
    pub fn models_mask(&self) -> i32 {
        0
    }
}

fn emit_progress(app: Option<&AppHandle>, stage: &str, pct: u8, message: impl Into<String>) {
    if let Some(handle) = app {
        let _ = handle.emit(
            "cactus-install-progress",
            CactusInstallProgressPayload {
                stage: stage.to_string(),
                pct,
                message: message.into(),
            },
        );
    }
}

async fn download_verified_file(
    url: &str,
    dest: &Path,
    expected_sha256: Option<&str>,
    app: Option<&AppHandle>,
    stage: &str,
    pct_start: u8,
    pct_end: u8,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating {}: {}", parent.display(), e))?;
    }
    let tmp = dest.with_extension("download.tmp");
    let client = shared_http_client();
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Failed downloading {}: {}", stage, e))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Download failed for {} (HTTP {})",
            stage,
            resp.status()
        ));
    }
    let total = resp.content_length().unwrap_or(0);
    let mut stream = resp.bytes_stream();
    let mut file = File::create(&tmp).map_err(|e| format!("Failed creating temp file: {}", e))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_pct = pct_start;

    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("Download stream error: {}", e))?;
        file.write_all(&bytes)
            .map_err(|e| format!("Failed writing temp file: {}", e))?;
        hasher.update(&bytes);
        downloaded += bytes.len() as u64;
        let span = (pct_end.saturating_sub(pct_start)) as u64;
        if let Some(ratio) = downloaded.saturating_mul(span).checked_div(total) {
            let pct = pct_start.saturating_add(ratio.min(span) as u8);
            if pct >= last_pct + 4 || pct == pct_end {
                last_pct = pct;
                emit_progress(
                    app,
                    stage,
                    pct,
                    format!(
                        "Downloading {} ({:.1} / {:.1} MB)…",
                        stage,
                        downloaded as f64 / 1_048_576.0,
                        total as f64 / 1_048_576.0
                    ),
                );
            }
        }
    }
    file.flush().map_err(|e| format!("Flush error: {}", e))?;
    drop(file);

    if let Some(expected) = expected_sha256 {
        let actual = hex::encode(hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "SHA-256 mismatch for {}: expected {}, got {}",
                stage, expected, actual
            ));
        }
    }

    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&tmp, dest).map_err(|e| format!("Failed placing {}: {}", dest.display(), e))?;
    Ok(())
}

fn extract_dll_from_wheel(whl_path: &Path, dll_dest: &Path) -> Result<(), String> {
    let f = File::open(whl_path).map_err(|e| format!("Failed opening Cactus wheel: {}", e))?;
    let mut archive =
        zip::ZipArchive::new(f).map_err(|e| format!("Failed reading Cactus wheel zip: {}", e))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Failed reading zip entry: {}", e))?;
        let name = entry
            .name()
            .map_err(|e| format!("Invalid zip entry name: {}", e))?
            .replace('\\', "/");
        if name.ends_with("/libcactus.dll") || name == "libcactus.dll" {
            let tmp = dll_dest.with_extension("dll.tmp");
            let mut out =
                File::create(&tmp).map_err(|e| format!("Failed creating libcactus.dll: {}", e))?;
            let mut buf = Vec::new();
            entry
                .read_to_end(&mut buf)
                .map_err(|e| format!("Failed reading DLL from wheel: {}", e))?;
            out.write_all(&buf)
                .map_err(|e| format!("Failed writing libcactus.dll: {}", e))?;
            out.flush().map_err(|e| format!("Flush DLL failed: {}", e))?;
            drop(out);
            if dll_dest.exists() {
                let _ = fs::remove_file(dll_dest);
            }
            fs::rename(&tmp, dll_dest)
                .map_err(|e| format!("Failed moving libcactus.dll: {}", e))?;
            return Ok(());
        }
    }
    Err("libcactus.dll was not found inside downloaded Windows wheel".to_string())
}

/// Ensures `libcactus.dll`, `mirage.cact`, and optionally `needle3.cact` are installed & SHA-verified.
pub async fn ensure_cactus_installed(
    app: Option<&AppHandle>,
    include_needle: bool,
) -> Result<CactusStatusDto, String> {
    let paths = CactusPaths::resolve()?;
    fs::create_dir_all(&paths.install_dir)
        .map_err(|e| format!("Failed creating Cactus directory: {}", e))?;

    if !paths.dll_path.is_file() {
        emit_progress(app, "runtime", 5, "Downloading Cactus runtime (2 MB)…");
        let whl_tmp = paths.install_dir.join("cactus_runtime.whl.tmp");
        download_verified_file(
            CACTUS_WIN_WHEEL_URL,
            &whl_tmp,
            None,
            app,
            "runtime",
            5,
            25,
        )
        .await?;
        extract_dll_from_wheel(&whl_tmp, &paths.dll_path)?;
        let _ = fs::remove_file(&whl_tmp);
    }

    if !paths.mirage_path.is_file() {
        emit_progress(app, "mirage", 30, "Downloading Cactus Mirage Vision (21.6 MB)…");
        download_verified_file(
            MIRAGE_MODEL_URL,
            &paths.mirage_path,
            Some(MIRAGE_SHA256),
            app,
            "mirage",
            30,
            if include_needle { 65 } else { 95 },
        )
        .await?;
    }

    if include_needle && !paths.needle_path.is_file() {
        emit_progress(app, "needle3", 68, "Downloading Cactus Needle 3 (35.3 MB)…");
        download_verified_file(
            NEEDLE3_MODEL_URL,
            &paths.needle_path,
            Some(NEEDLE3_SHA256),
            app,
            "needle3",
            68,
            96,
        )
        .await?;
    }

    #[cfg(windows)]
    {
        let p = paths.clone();
        let _ = tokio::task::spawn_blocking(move || with_loaded_runtime(&p, |rt| Ok(rt.models_mask())))
            .await
            .map_err(|e| format!("Cactus load task panicked: {}", e))??;
    }

    emit_progress(app, "ready", 100, "Cactus built-in vision ready.");
    Ok(status_for_paths(&paths))
}

#[cfg(windows)]
fn with_loaded_runtime<F, T>(paths: &CactusPaths, f: F) -> Result<T, String>
where
    F: FnOnce(&mut CactusRuntime) -> Result<T, String>,
{
    let lock = ENGINE_STATE.get_or_init(|| Mutex::new(None));
    let mut guard = lock
        .lock()
        .map_err(|_| "Cactus engine mutex poisoned".to_string())?;
    if guard.is_none() {
        let lib = ffi::CactusLibrary::open(&paths.dll_path)?;
        unsafe {
            (lib.set_threads)(0);
        }
        *guard = Some(CactusRuntime {
            lib,
            mirage_path: None,
            needle_path: None,
            models_mask: 0,
        });
    }
    let rt = guard
        .as_mut()
        .ok_or_else(|| "Cactus runtime uninitialized".to_string())?;
    rt.ensure_models_loaded(paths)?;
    f(rt)
}

fn decode_base64_to_packed_rgb(image_base64: &str) -> Result<(Vec<u8>, u32, u32), String> {
    let clean = image_base64
        .trim()
        .strip_prefix("data:image/jpeg;base64,")
        .or_else(|| image_base64.trim().strip_prefix("data:image/png;base64,"))
        .or_else(|| image_base64.trim().strip_prefix("data:image/webp;base64,"))
        .unwrap_or_else(|| image_base64.trim());
    let raw = BASE64_STANDARD
        .decode(clean)
        .map_err(|e| format!("Invalid screenshot base64 for Cactus Mirage: {}", e))?;
    let mut dyn_img = image::load_from_memory(&raw)
        .map_err(|e| format!("Failed decoding screenshot bytes: {}", e))?;
    let max_dim = dyn_img.width().max(dyn_img.height());
    if max_dim > MAX_VISION_EDGE_PX {
        let scale = MAX_VISION_EDGE_PX as f32 / max_dim as f32;
        let nw = ((dyn_img.width() as f32) * scale).round().max(64.0) as u32;
        let nh = ((dyn_img.height() as f32) * scale).round().max(64.0) as u32;
        dyn_img = dyn_img.resize_exact(nw, nh, image::imageops::FilterType::Triangle);
    }
    let rgb = dyn_img.to_rgb8();
    let (w, h) = rgb.dimensions();
    Ok((rgb.into_raw(), w, h))
}

/// Parses grounded `[id] label (type)` lines injected by `build_grounded_user_prompt` when available.
fn parse_som_prompt_candidates(user_prompt: &str) -> Vec<UiCandidate> {
    let mut out = Vec::new();
    for line in user_prompt.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix('[') else {
            continue;
        };
        let Some((id_str, after_id)) = rest.split_once(']') else {
            continue;
        };
        let Ok(id) = id_str.trim().parse::<u32>() else {
            continue;
        };
        let after = after_id.trim();
        let (label, ctype) = if let Some((l, r)) = after.rsplit_once('(') {
            (
                normalize_whitespace(l),
                r.trim_end_matches(')').trim().to_string(),
            )
        } else {
            (normalize_whitespace(after), "Control".to_string())
        };
        if label.is_empty() {
            continue;
        }
        out.push(UiCandidate {
            label,
            control_type: ctype,
            bbox_xywh: [0.0, 0.0, 0.0, 0.0],
            target_id: Some(id),
            priority_bonus: 0.15,
        });
    }
    out
}

fn query_keywords(query: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "the", "a", "an", "to", "in", "on", "of", "for", "my", "this", "that", "is", "are", "can",
        "how", "do", "i", "what", "where", "click", "open", "show", "me", "please", "with",
    ];
    query
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| w.len() >= 2 && !STOP.contains(&w.as_str()))
        .collect()
}

fn score_ui_candidate(query: &str, kws: &[String], cand: &UiCandidate) -> f64 {
    let norm_label = cand.label.to_ascii_lowercase();
    let fuzzy = fuzzy_name_score(query, &cand.label);
    let mut token_hits = 0usize;
    for k in kws {
        if norm_label.contains(k.as_str()) {
            token_hits += 1;
        }
    }
    let kw_score = if kws.is_empty() {
        0.0
    } else {
        (token_hits as f64 / kws.len() as f64) * 0.75
    };
    let len_bonus = if cand.label.split_whitespace().count() <= 4 {
        0.08
    } else {
        0.0
    };
    (fuzzy * 0.65 + kw_score + len_bonus + cand.priority_bonus).min(1.0)
}

pub fn merge_perception_candidates(
    perception: &MiragePerception,
    user_prompt: &str,
) -> Vec<UiCandidate> {
    let mut cands = Vec::new();
    let mut seen = HashSet::new();

    for t in &perception.text {
        let Some(ref raw_s) = t.string else {
            continue;
        };
        let label = normalize_whitespace(raw_s);
        if label.len() < 2 {
            continue;
        }
        let bbox = t
            .bbox
            .as_deref()
            .and_then(mirage_xyxy_to_xywh)
            .unwrap_or([0.0, 0.0, 0.0, 0.0]);
        if seen.insert(label.to_ascii_lowercase()) {
            cands.push(UiCandidate {
                label,
                control_type: "Text".to_string(),
                bbox_xywh: bbox,
                target_id: None,
                priority_bonus: 0.12,
            });
        }
    }

    for obj in &perception.objects {
        let Some(ref raw_name) = obj.name else {
            continue;
        };
        let label = normalize_whitespace(raw_name);
        if label.is_empty() || label.eq_ignore_ascii_case("software interface") {
            continue;
        }
        let bbox = obj
            .bbox
            .as_deref()
            .and_then(mirage_xyxy_to_xywh)
            .unwrap_or([0.0, 0.0, 0.0, 0.0]);
        if bbox[2] <= 0.0 || bbox[3] <= 0.0 {
            continue;
        }
        cands.push(UiCandidate {
            label,
            control_type: "Element".to_string(),
            bbox_xywh: bbox,
            target_id: None,
            priority_bonus: f64::from(obj.score.unwrap_or(0.3)) * 0.15,
        });
    }

    for som in parse_som_prompt_candidates(user_prompt) {
        if !seen.contains(&som.label.to_ascii_lowercase()) {
            cands.push(som);
        }
    }

    cands
}

/// Converts Cactus Mirage visual perception (+ optional Needle 3 wording) into a valid `StepPlan`.
pub fn build_plan_from_perception(
    req: &BrainRequest,
    perception: &MiragePerception,
    needle_hint: Option<(String, Option<String>, Option<String>)>,
) -> StepPlan {
    let kws = query_keywords(&req.query);
    let mut candidates = merge_perception_candidates(perception, &req.user_prompt);
    candidates.sort_by(|a, b| {
        let sa = score_ui_candidate(&req.query, &kws, a);
        let sb = score_ui_candidate(&req.query, &kws, b);
        sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
    });

    let q_lower = req.query.to_ascii_lowercase();
    let wants_explain = q_lower.starts_with("explain")
        || q_lower.contains("what is on")
        || q_lower.contains("what's on")
        || q_lower.contains("summarize this screen");
    let wants_terminal = q_lower.contains("terminal")
        || q_lower.contains("powershell")
        || q_lower.contains("command line")
        || q_lower.contains("run command");

    let top = candidates.first();
    let top_score = top
        .map(|c| score_ui_candidate(&req.query, &kws, c))
        .unwrap_or(0.0);

    let scene_desc = perception
        .scene
        .as_ref()
        .and_then(|s| s.setting.as_deref())
        .unwrap_or("active screen");

    if wants_explain {
        let visible_labels: Vec<String> = perception
            .text
            .iter()
            .filter_map(|t| t.string.as_deref())
            .map(normalize_whitespace)
            .filter(|s| s.len() >= 2)
            .take(6)
            .collect();

        let marks: Vec<AnnotationMark> = candidates
            .iter()
            .filter(|c| c.bbox_xywh[2] > 0.0 && c.bbox_xywh[3] > 0.0)
            .take(5)
            .enumerate()
            .map(|(i, c)| AnnotationMark {
                id: format!("cactus-m{}", i + 1),
                kind: "box".to_string(),
                rect: Some(c.bbox_xywh),
                from: None,
                to: None,
                label: Some(c.label.chars().take(28).collect()),
                tone: Some(if i == 0 {
                    AnnotationTone::Accent
                } else {
                    AnnotationTone::Sky
                }),
                number: Some((i + 1) as u32),
            })
            .collect();

        let body_text = if visible_labels.is_empty() {
            format!("Cactus Mirage scanned {} ({}).", req.active_app, scene_desc)
        } else {
            format!(
                "Visible in {}: {}",
                req.active_app,
                visible_labels.join(" · ")
            )
        };
        let card = ExplainCard {
            id: "cactus-overview".to_string(),
            kind: "note".to_string(),
            title: format!("Cactus Mirage · {}", req.active_app),
            tone: Some(AnnotationTone::Accent),
            anchor: Some("auto".to_string()),
            body: Some(body_text.clone()),
            items: visible_labels,
            ..Default::default()
        };

        let mut plan = StepPlan {
            mode: StepMode::Explain,
            total_steps: 1,
            steps: vec![Step {
                step_number: 1,
                instruction_line: body_text.chars().take(MAX_INSTRUCTION_CHARS).collect(),
                target_name: top.map(|c| c.label.clone()),
                control_type: top.map(|c| c.control_type.clone()),
                bbox: top.and_then(|c| (c.bbox_xywh[2] > 0.0).then_some(c.bbox_xywh)),
                confidence: top_score.max(0.68),
                shortcut: None,
                terminal_command: None,
                explanation: Some("Grounded locally with built-in Cactus Mirage.".to_string()),
                spoken_text: Some(format!("Here is what I see in {}.", req.active_app)),
                target_id: top.and_then(|c| c.target_id),
                action_kind: Some("inspect".to_string()),
                companion_emotion: Some("curious".to_string()),
                goal_complete: true,
            }],
            annotations: Some(AnnotationScene {
                title: Some("Screen Analysis (Cactus Mirage)".to_string()),
                marks,
                cards: vec![card],
                dim_background: false,
            }),
        };
        plan.enforce_limits();
        return plan;
    }

    let matched_cand = needle_hint
        .as_ref()
        .and_then(|(_, tname, _)| tname.as_deref())
        .and_then(|tn| {
            candidates
                .iter()
                .max_by(|a, b| {
                    fuzzy_name_score(tn, &a.label)
                        .partial_cmp(&fuzzy_name_score(tn, &b.label))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .filter(|c| fuzzy_name_score(tn, &c.label) >= 0.45)
        })
        .or(top);

    let (inst, target_name, bbox, target_id, action_kind, conf) = if let Some(c) = matched_cand {
        let bbox_opt = (c.bbox_xywh[2] > 0.0 && c.bbox_xywh[3] > 0.0).then_some(c.bbox_xywh);
        let default_inst = if bbox_opt.is_some() || c.target_id.is_some() {
            format!("Select '{}' in {}.", c.label, req.active_app)
        } else {
            format!("Look for '{}' on screen.", c.label)
        };
        let inst = needle_hint
            .as_ref()
            .map(|(i, _, _)| i.clone())
            .filter(|i| !i.is_empty() && top_score < 0.75)
            .unwrap_or(default_inst);
        let action = needle_hint
            .as_ref()
            .and_then(|(_, _, a)| a.clone())
            .or_else(|| Some("click".to_string()));
        (
            inst,
            Some(c.label.clone()),
            bbox_opt,
            c.target_id,
            action,
            top_score.max(0.62),
        )
    } else {
        let needle_fallback = needle_hint
            .as_ref()
            .map(|(i, _, _)| i.clone())
            .unwrap_or_else(|| format!("Review {} controls on your active {}.", req.active_app, scene_desc));
        (
            needle_fallback,
            None,
            None,
            None,
            Some("inspect".to_string()),
            0.45,
        )
    };

    let mut plan = StepPlan {
        mode: if wants_terminal {
            StepMode::Terminal
        } else {
            StepMode::Guide
        },
        total_steps: 1,
        steps: vec![Step {
            step_number: 1,
            instruction_line: inst.chars().take(MAX_INSTRUCTION_CHARS).collect(),
            target_name,
            control_type: matched_cand.map(|c| c.control_type.clone()),
            bbox,
            confidence: conf,
            shortcut: None,
            terminal_command: None,
            explanation: Some(format!(
                "Identified locally via built-in Cactus Mirage ({} OCR lines, {} objects).",
                perception.text.len(),
                perception.objects.len()
            )),
            spoken_text: Some(inst.chars().take(MAX_INSTRUCTION_CHARS).collect()),
            target_id,
            action_kind,
            companion_emotion: Some("pointing".to_string()),
            goal_complete: false,
        }],
        annotations: None,
    };
    plan.enforce_limits();
    plan
}

pub struct CactusProvider {
    pub include_needle: bool,
    pub auto_download: bool,
}

impl Default for CactusProvider {
    fn default() -> Self {
        Self {
            include_needle: true,
            auto_download: true,
        }
    }
}

#[async_trait]
impl BrainProvider for CactusProvider {
    fn kind(&self) -> BrainKind {
        BrainKind::LocalVlm
    }

    async fn generate_plan(&self, req: &BrainRequest) -> Result<StepPlan, BrainError> {
        #[cfg(not(windows))]
        {
            let _ = req;
            return Err(BrainError::new(
                BrainErrorCode::Unavailable,
                BrainKind::LocalVlm,
                "Built-in Cactus FFI runtime is only active on Windows builds.",
            ));
        }

        #[cfg(windows)]
        {
            if self.auto_download {
                let status = check_cactus_status();
                if !status.installed {
                    ensure_cactus_installed(None, self.include_needle)
                        .await
                        .map_err(|e| {
                            BrainError::new(BrainErrorCode::Unavailable, BrainKind::LocalVlm, e)
                        })?;
                }
            }

            let paths = CactusPaths::resolve().map_err(|e| {
                BrainError::new(BrainErrorCode::Unavailable, BrainKind::LocalVlm, e)
            })?;
            if !paths.dll_path.is_file() || !paths.mirage_path.is_file() {
                return Err(BrainError::new(
                    BrainErrorCode::Unavailable,
                    BrainKind::LocalVlm,
                    "Built-in Cactus Mirage weights are not installed yet.",
                ));
            }

            let req_cloned = req.clone();
            let (perception, needle_hint) = tokio::task::spawn_blocking(move || {
                let (rgb, w, h) = if req_cloned.image_base64.trim().is_empty() {
                    (vec![240u8; 64 * 64 * 3], 64, 64)
                } else {
                    decode_base64_to_packed_rgb(&req_cloned.image_base64)?
                };
                with_loaded_runtime(&paths, |rt| {
                    let perception = rt.describe_rgb(&rgb, w, h)?;
                    let merged = merge_perception_candidates(&perception, &req_cloned.user_prompt);
                    let needle_hint = if !req_cloned.image_base64.trim().is_empty() {
                        rt.complete_step_with_needle(
                            &req_cloned.query,
                            &req_cloned.active_app,
                            &merged,
                        )
                    } else {
                        None
                    };
                    Ok((perception, needle_hint))
                })
            })
            .await
            .map_err(|e| {
                BrainError::new(
                    BrainErrorCode::Unknown,
                    BrainKind::LocalVlm,
                    format!("Cactus inference task failed: {}", e),
                )
            })?
            .map_err(|e| BrainError::new(BrainErrorCode::Unavailable, BrainKind::LocalVlm, e))?;

            Ok(build_plan_from_perception(req, &perception, needle_hint))
        }
    }
}

#[tauri::command]
pub async fn cactus_status() -> Result<CactusStatusDto, String> {
    Ok(check_cactus_status())
}

#[tauri::command]
pub async fn cactus_install(
    app: AppHandle,
    include_needle: Option<bool>,
) -> Result<CactusStatusDto, String> {
    ensure_cactus_installed(Some(&app), include_needle.unwrap_or(true)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn mirage_xyxy_to_xywh_converts_and_clamps_normalized_boxes() {
        let b = mirage_xyxy_to_xywh(&[23, 16, 83, 39]).unwrap();
        assert_eq!(b, [23.0, 16.0, 60.0, 23.0]);

        let clamped = mirage_xyxy_to_xywh(&[-10, 995, 1050, 1200]).unwrap();
        assert_eq!(clamped, [0.0, 995.0, 1000.0, 5.0]);
        assert!(mirage_xyxy_to_xywh(&[1, 2, 3]).is_none());
    }

    #[test]
    fn mirage_perception_parses_and_synthesizes_guide_and_explain_plans() {
        let sample = r#"{
            "scene": {"setting": "computer screen", "background": "dark gray"},
            "objects": [{"id": 1, "name": "button", "bbox": [590, 478, 604, 503], "score": 0.48}],
            "text": [
                {"string": "Companion & Voice", "bbox": [182, 19, 277, 43]},
                {"string": "Celebrate", "bbox": [657, 470, 701, 497]}
            ]
        }"#;
        let perception = parse_mirage_perception(sample).unwrap();
        assert_eq!(perception.text.len(), 2);
        assert_eq!(perception.objects.len(), 1);

        let guide_req = BrainRequest {
            query: "Click Celebrate".to_string(),
            active_app: "GuideLens.exe".to_string(),
            ..Default::default()
        };
        let plan = build_plan_from_perception(&guide_req, &perception, None);
        assert_eq!(plan.mode, StepMode::Guide);
        assert_eq!(plan.steps[0].target_name.as_deref(), Some("Celebrate"));
        assert_eq!(plan.steps[0].bbox, Some([657.0, 470.0, 44.0, 27.0]));

        let explain_req = BrainRequest {
            query: "Explain what's on this screen".to_string(),
            active_app: "GuideLens.exe".to_string(),
            ..Default::default()
        };
        let exp_plan = build_plan_from_perception(&explain_req, &perception, None);
        assert_eq!(exp_plan.mode, StepMode::Explain);
        assert!(exp_plan.annotations.is_some());
        assert!(!exp_plan.annotations.unwrap().marks.is_empty());
    }

    #[test]
    fn status_for_paths_tracks_dll_and_weight_presence() {
        let tmp = tempdir().unwrap();
        let paths = CactusPaths::from_dir(tmp.path().to_path_buf());
        let st0 = status_for_paths(&paths);
        assert!(!st0.installed);
        assert!(!st0.dll_exists);

        fs::write(&paths.dll_path, b"mz").unwrap();
        fs::write(&paths.mirage_path, vec![0u8; 1_200_000]).unwrap();
        let st1 = status_for_paths(&paths);
        assert!(st1.installed);
        assert!(st1.dll_exists);
        assert!(st1.mirage_exists);
        assert!(!st1.needle_exists);
    }
}
