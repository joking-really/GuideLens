//! Native Windows `winmm` 16 kHz mono PCM microphone capture with rotating ring buffers,
//! AdaptiveVad, PTT capture, and Windows microphone privacy check.

use crate::types::VoiceAudioLevelPayload;
use crate::voice::wav::{encode_pcm16_wav, AdaptiveVad, SAMPLE_RATE_HZ};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaptureMode {
    #[default]
    Off,
    Vad,
    Ptt,
    Wake,
}

impl CaptureMode {
    pub fn as_str(self) -> &'static str {
        match self {
            CaptureMode::Off => "off",
            CaptureMode::Vad => "vad",
            CaptureMode::Ptt => "ptt",
            CaptureMode::Wake => "wake",
        }
    }

    pub fn from_str_mode(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "vad" => CaptureMode::Vad,
            "ptt" => CaptureMode::Ptt,
            "wake" => CaptureMode::Wake,
            _ => CaptureMode::Off,
        }
    }
}

#[cfg(windows)]
pub fn is_windows_mic_allowed() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
    };

    const SUBKEY: &str =
        r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
    const SUBKEY_NONPACKAGED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged";

    let is_denied = |root: HKEY, sub: &str| -> bool {
        let sub_w: Vec<u16> = sub.encode_utf16().chain(Some(0)).collect();
        let val_w: Vec<u16> = "Value".encode_utf16().chain(Some(0)).collect();
        let mut buf = [0u16; 16];
        let mut size = (buf.len() * 2) as u32;
        let status = unsafe {
            RegGetValueW(
                root,
                PCWSTR(sub_w.as_ptr()),
                PCWSTR(val_w.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if status.is_err() {
            return false;
        }
        let words = (size as usize / 2).saturating_sub(1).min(buf.len());
        String::from_utf16_lossy(&buf[..words]).eq_ignore_ascii_case("Deny")
    };

    !(is_denied(HKEY_LOCAL_MACHINE, SUBKEY)
        || is_denied(HKEY_CURRENT_USER, SUBKEY)
        || is_denied(HKEY_CURRENT_USER, SUBKEY_NONPACKAGED))
}

#[cfg(not(windows))]
pub fn is_windows_mic_allowed() -> bool {
    true
}

type UtteranceCallback = Box<dyn Fn(Vec<u8>, CaptureMode) + Send + Sync>;

#[derive(Default)]
pub struct AudioCaptureController {
    running: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    mode: Arc<Mutex<CaptureMode>>,
    vad: Arc<Mutex<AdaptiveVad>>,
    on_utterance: Arc<Mutex<Option<UtteranceCallback>>>,
}

impl AudioCaptureController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn current_mode(&self) -> CaptureMode {
        self.mode.lock().map(|g| *g).unwrap_or(CaptureMode::Off)
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
        if paused {
            if let Ok(mut v) = self.vad.lock() {
                v.reset_vad();
            }
        }
    }

    pub fn start<F>(&self, app: AppHandle, mode: CaptureMode, callback: F) -> Result<(), String>
    where
        F: Fn(Vec<u8>, CaptureMode) + Send + Sync + 'static,
    {
        if mode == CaptureMode::Off {
            self.stop();
            return Ok(());
        }
        if !is_windows_mic_allowed() {
            return Err("Windows microphone access is disabled in Settings -> Privacy & security -> Microphone.".to_string());
        }

        if let Ok(mut cb) = self.on_utterance.lock() {
            *cb = Some(Box::new(callback));
        }
        if let Ok(mut m) = self.mode.lock() {
            *m = mode;
        }
        if let Ok(mut v) = self.vad.lock() {
            v.reset_vad();
            if mode == CaptureMode::Ptt {
                v.start_ptt();
            }
        }
        self.paused.store(false, Ordering::SeqCst);

        if self.running.swap(true, Ordering::SeqCst) {
            return Ok(());
        }

        self.spawn_capture_thread(app);
        Ok(())
    }

    pub fn finish_ptt(&self) -> Option<Vec<u8>> {
        let mut v = self.vad.lock().ok()?;
        let samples = v.finish_ptt()?;
        Some(encode_pcm16_wav(&samples, SAMPLE_RATE_HZ))
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
        if let Ok(mut m) = self.mode.lock() {
            *m = CaptureMode::Off;
        }
        if let Ok(mut v) = self.vad.lock() {
            v.reset_vad();
            let _ = v.finish_ptt();
        }
    }

    #[cfg(windows)]
    fn spawn_capture_thread(&self, app: AppHandle) {
        let running = Arc::clone(&self.running);
        let paused = Arc::clone(&self.paused);
        let mode_arc = Arc::clone(&self.mode);
        let vad_arc = Arc::clone(&self.vad);
        let cb_arc = Arc::clone(&self.on_utterance);

        std::thread::Builder::new()
            .name("guidelens-winmm-capture".to_string())
            .spawn(move || unsafe {
                use windows::Win32::Media::Audio::{
                    waveInAddBuffer, waveInClose, waveInOpen, waveInPrepareHeader, waveInReset,
                    waveInStart, waveInStop, waveInUnprepareHeader, HWAVEIN, WAVEFORMATEX,
                    WAVEHDR, WAVE_MAPPER,
                };

                const WAVE_FORMAT_PCM: u16 = 1;
                const FRAME_SAMPLES: usize = 480; // 30ms @ 16kHz
                const NUM_BUFS: usize = 4;

                let fmt = WAVEFORMATEX {
                    wFormatTag: WAVE_FORMAT_PCM,
                    nChannels: 1,
                    nSamplesPerSec: SAMPLE_RATE_HZ,
                    nAvgBytesPerSec: SAMPLE_RATE_HZ * 2,
                    nBlockAlign: 2,
                    wBitsPerSample: 16,
                    cbSize: 0,
                };

                let mut hwi = HWAVEIN::default();
                if waveInOpen(
                    Some(&mut hwi),
                    WAVE_MAPPER,
                    &fmt,
                    0,
                    0,
                    windows::Win32::Media::Audio::CALLBACK_NULL,
                ) != 0
                {
                    running.store(false, Ordering::SeqCst);
                    return;
                }

                let mut buffers: Vec<Vec<i16>> = vec![vec![0i16; FRAME_SAMPLES]; NUM_BUFS];
                let mut headers: Vec<Box<WAVEHDR>> = buffers
                    .iter_mut()
                    .map(|buf| {
                        Box::new(WAVEHDR {
                            lpData: windows::core::PSTR(buf.as_mut_ptr().cast()),
                            dwBufferLength: (FRAME_SAMPLES * 2) as u32,
                            ..Default::default()
                        })
                    })
                    .collect();

                let hdr_size = std::mem::size_of::<WAVEHDR>() as u32;
                for hdr in &mut headers {
                    let _ = waveInPrepareHeader(hwi, hdr.as_mut(), hdr_size);
                    let _ = waveInAddBuffer(hwi, hdr.as_mut(), hdr_size);
                }

                if waveInStart(hwi) != 0 {
                    for hdr in &mut headers {
                        let _ = waveInUnprepareHeader(hwi, hdr.as_mut(), hdr_size);
                    }
                    let _ = waveInClose(hwi);
                    running.store(false, Ordering::SeqCst);
                    return;
                }

                let mut idx = 0usize;
                let mut emit_tick = 0u64;
                while running.load(Ordering::SeqCst) {
                    let hdr = &mut headers[idx];
                    if (hdr.dwFlags & 0x0000_0001) != 0 {
                        // WHDR_DONE
                        let bytes_rec = hdr.dwBytesRecorded as usize;
                        let sample_count = (bytes_rec / 2).min(FRAME_SAMPLES);
                        if !paused.load(Ordering::SeqCst) && sample_count > 0 {
                            let mode_now = mode_arc.lock().map(|g| *g).unwrap_or(CaptureMode::Off);
                            let slice = &buffers[idx][..sample_count];
                            let (level, completed_utt, is_speaking) = if let Ok(mut vad) = vad_arc.lock() {
                                let (lvl, out) = vad.feed(slice, 30);
                                (lvl, out, vad.is_speaking())
                            } else {
                                (0.0, None, false)
                            };

                            emit_tick = emit_tick.wrapping_add(1);
                            if emit_tick.is_multiple_of(2) {
                                let _ = app.emit(
                                    "voice-audio-level",
                                    VoiceAudioLevelPayload {
                                        level,
                                        speaking: is_speaking,
                                        mode: mode_now.as_str().to_string(),
                                    },
                                );
                            }

                            if let Some(utt_samples) = completed_utt {
                                let wav = encode_pcm16_wav(&utt_samples, SAMPLE_RATE_HZ);
                                if let Ok(cb_guard) = cb_arc.lock() {
                                    if let Some(ref cb) = *cb_guard {
                                        cb(wav, mode_now);
                                    }
                                }
                            }
                        }

                        hdr.dwBytesRecorded = 0;
                        let _ = waveInAddBuffer(hwi, hdr.as_mut(), hdr_size);
                        idx = (idx + 1) % NUM_BUFS;
                    } else {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                }

                let _ = waveInStop(hwi);
                let _ = waveInReset(hwi);
                for hdr in &mut headers {
                    let _ = waveInUnprepareHeader(hwi, hdr.as_mut(), hdr_size);
                }
                let _ = waveInClose(hwi);
            })
            .ok();
    }

    #[cfg(not(windows))]
    fn spawn_capture_thread(&self, _app: AppHandle) {
        self.running.store(false, Ordering::SeqCst);
    }
}
