//! Local, on-device voice message transcription powered by `whisper.cpp`
//! (`whisper-rs`). Audio never leaves the device, and transcripts stay only
//! in memory (never written to unencrypted files on disk).
//!
//! No model is bundled or downloaded automatically. When the user opts in,
//! the compact multilingual quantized model (`ggml-tiny-q5_1.bin`, ~31 MB) is
//! fetched once into `<data>/models/` and reused offline forever.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::model::ChatId;

/// Default compact multilingual quantized Whisper model.
pub const DEFAULT_MODEL_FILE: &str = "ggml-tiny-q5_1.bin";
pub const DEFAULT_MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny-q5_1.bin";
const MIN_MODEL_BYTES: u64 = 10 * 1024 * 1024;
const WHISPER_RATE: u32 = 16_000;

/// Per-message local transcription state, kept in memory only.
#[derive(Clone, Debug, PartialEq)]
pub enum TranscriptState {
    NeedsModel,
    DownloadingModel { progress: f32 },
    Running,
    Done(String),
    Failed(String),
}

/// Completion/progress event sent from a transcription background thread.
#[derive(Clone, Debug)]
pub struct Update {
    pub chat: ChatId,
    pub message: String,
    pub state: TranscriptState,
}

static CACHED_CTX: OnceLock<Mutex<Option<(PathBuf, whisper_rs::WhisperContext)>>> = OnceLock::new();

/// Folder holding optional user-installed Whisper GGML models.
pub fn models_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("models")
}

/// Returns the first usable local GGML Whisper model found in `data_dir/models`.
pub fn find_model(data_dir: &Path) -> Option<PathBuf> {
    let dir = models_dir(data_dir);
    let preferred = dir.join(DEFAULT_MODEL_FILE);
    if is_valid_model(&preferred) {
        return Some(preferred);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.extension().and_then(|e| e.to_str()) == Some("bin") && is_valid_model(path)
        })
}

fn is_valid_model(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.len() >= MIN_MODEL_BYTES)
        .unwrap_or(false)
}

/// Starts local transcription of `audio_path` using `model_path` on a background thread.
pub fn spawn_transcribe(
    chat: ChatId,
    message: String,
    audio_path: PathBuf,
    model_path: PathBuf,
    tx: std::sync::mpsc::Sender<Update>,
    wake: impl Fn() + Send + 'static,
) {
    let _ = std::thread::Builder::new()
        .name("zapfast-transcribe".to_owned())
        .spawn(move || {
            let result = transcribe_file(&audio_path, &model_path);
            let state = match result {
                Ok(text) if text.trim().is_empty() => {
                    TranscriptState::Done("(No speech detected)".to_owned())
                }
                Ok(text) => TranscriptState::Done(text.trim().to_owned()),
                Err(err) => TranscriptState::Failed(err),
            };
            let _ = tx.send(Update {
                chat,
                message,
                state,
            });
            wake();
        });
}

/// Downloads the optional quantized Whisper model once (only after user opt-in),
/// then immediately transcribes `audio_path`.
pub fn spawn_download_and_transcribe(
    chat: ChatId,
    message: String,
    audio_path: PathBuf,
    data_dir: PathBuf,
    tx: std::sync::mpsc::Sender<Update>,
    wake: impl Fn() + Send + 'static,
) {
    let _ = std::thread::Builder::new()
        .name("zapfast-whisper-dl".to_owned())
        .spawn(move || {
            let model_path = match download_model(&data_dir, &chat, &message, &tx, &wake) {
                Ok(path) => path,
                Err(err) => {
                    let _ = tx.send(Update {
                        chat,
                        message,
                        state: TranscriptState::Failed(err),
                    });
                    wake();
                    return;
                }
            };
            let _ = tx.send(Update {
                chat: chat.clone(),
                message: message.clone(),
                state: TranscriptState::Running,
            });
            wake();
            let state = match transcribe_file(&audio_path, &model_path) {
                Ok(text) if text.trim().is_empty() => {
                    TranscriptState::Done("(No speech detected)".to_owned())
                }
                Ok(text) => TranscriptState::Done(text.trim().to_owned()),
                Err(err) => TranscriptState::Failed(err),
            };
            let _ = tx.send(Update {
                chat,
                message,
                state,
            });
            wake();
        });
}

fn download_model(
    data_dir: &Path,
    chat: &ChatId,
    message: &str,
    tx: &std::sync::mpsc::Sender<Update>,
    wake: &(impl Fn() + Send),
) -> Result<PathBuf, String> {
    let dir = models_dir(data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create models folder: {e}"))?;
    let target = dir.join(DEFAULT_MODEL_FILE);
    let partial = dir.join(format!("{DEFAULT_MODEL_FILE}.part"));
    crate::proxy::https_ready();
    let mut builder = reqwest::blocking::Client::builder()
        .user_agent("ZapFast")
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(300))
        .redirect(reqwest::redirect::Policy::limited(10));
    // Android ships no platform root verifier for reqwest's rustls backend;
    // load the bundled Mozilla roots just like link_preview.rs does.
    #[cfg(target_os = "android")]
    {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let tls = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("ring supports the default protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
        builder = builder.use_preconfigured_tls(tls);
    }
    if let Some(proxy) = crate::proxy::from_settings()
        && let Ok(reqwest_proxy) = reqwest::Proxy::all(proxy.url())
    {
        builder = builder.proxy(reqwest_proxy);
    }
    let client = builder
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let mut response = client
        .get(DEFAULT_MODEL_URL)
        .send()
        .map_err(|e| format!("Download failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Download returned HTTP {}", response.status()));
    }
    let total = response.content_length().unwrap_or(32_000_000).max(1);
    let _ = tx.send(Update {
        chat: chat.clone(),
        message: message.to_owned(),
        state: TranscriptState::DownloadingModel { progress: 0.01 },
    });
    wake();
    let mut file =
        std::fs::File::create(&partial).map_err(|e| format!("Could not create model file: {e}"))?;
    let mut buf = [0u8; 64 * 1024];
    let mut written: u64 = 0;
    let mut last_bucket = 0u32;
    let mut last_tick = std::time::Instant::now();
    loop {
        use std::io::Read;
        let read = response
            .read(&mut buf)
            .map_err(|e| format!("Download interrupted: {e}"))?;
        if read == 0 {
            break;
        }
        file.write_all(&buf[..read])
            .map_err(|e| format!("Write error: {e}"))?;
        written += read as u64;
        let progress = (written as f32 / total as f32).clamp(0.01, 1.0);
        let bucket = (progress * 50.0) as u32;
        if bucket != last_bucket || last_tick.elapsed().as_millis() >= 250 {
            last_bucket = bucket;
            last_tick = std::time::Instant::now();
            let _ = tx.send(Update {
                chat: chat.clone(),
                message: message.to_owned(),
                state: TranscriptState::DownloadingModel { progress },
            });
            wake();
        }
    }
    file.flush().map_err(|e| format!("Flush error: {e}"))?;
    drop(file);
    if written < MIN_MODEL_BYTES {
        let _ = std::fs::remove_file(&partial);
        return Err("Downloaded model file was incomplete.".to_owned());
    }
    std::fs::rename(&partial, &target).map_err(|e| format!("Could not save model file: {e}"))?;
    Ok(target)
}

fn transcribe_file(audio_path: &Path, model_path: &Path) -> Result<String, String> {
    let samples = decode_to_16k_mono(audio_path)?;
    if samples.is_empty() {
        return Ok(String::new());
    }
    let cache = CACHED_CTX.get_or_init(|| Mutex::new(None));
    let mut guard = cache.lock().unwrap_or_else(|p| p.into_inner());
    let needs_load = guard
        .as_ref()
        .is_none_or(|(loaded_path, _)| loaded_path != model_path);
    if needs_load {
        let params = whisper_rs::WhisperContextParameters::default();
        let path_str = model_path
            .to_str()
            .ok_or_else(|| "Model path is not valid UTF-8".to_owned())?;
        let ctx = whisper_rs::WhisperContext::new_with_params(path_str, params)
            .map_err(|e| format!("Could not load Whisper model: {e}"))?;
        *guard = Some((model_path.to_path_buf(), ctx));
    }
    let (_, ctx) = guard.as_ref().ok_or("Model unavailable")?;
    let mut state = ctx
        .create_state()
        .map_err(|e| format!("Whisper state error: {e}"))?;
    let mut params =
        whisper_rs::FullParams::new(whisper_rs::SamplingStrategy::Greedy { best_of: 1 });
    let threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 4))
        .unwrap_or(2) as i32;
    params.set_n_threads(threads);
    params.set_language(None); // auto-detect language like Telegram
    params.set_translate(false);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_suppress_blank(true);

    state
        .full(params, &samples)
        .map_err(|e| format!("Transcription failed: {e}"))?;

    let mut text = String::new();
    for segment in state.as_iter() {
        if let Ok(piece) = segment.to_str() {
            let trimmed = piece.trim();
            if !trimmed.is_empty() {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(trimmed);
            }
        }
    }
    Ok(text)
}

/// Decodes an OGG/Opus voice message or other supported audio file to 16 kHz mono PCM.
fn decode_to_16k_mono(path: &Path) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read audio: {e}"))?;
    if let Ok(mono_48k) = crate::voice::decode(&bytes) {
        return Ok(downsample_48k_to_16k(&mono_48k));
    }
    // Fallback for WAV/MP3/M4A via rodio.
    let cursor = std::io::Cursor::new(bytes);
    let source = rodio::Decoder::new(cursor).map_err(|e| format!("Unsupported audio: {e}"))?;
    use rodio::Source;
    let channels = usize::from(source.channels().get()).max(1);
    let rate = source.sample_rate().get();
    let interleaved: Vec<f32> = source.collect();
    if interleaved.is_empty() {
        return Ok(Vec::new());
    }
    let mono: Vec<f32> = interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect();
    Ok(resample_linear(&mono, rate, WHISPER_RATE))
}

/// Exact 3:1 box-filter downsample from WhatsApp's 48 kHz voice rate to Whisper's 16 kHz.
pub fn downsample_48k_to_16k(mono_48k: &[f32]) -> Vec<f32> {
    mono_48k
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| (c[0] + c[1] + c[2]) / 3.0)
        .collect()
}

/// Linear resampler for arbitrary non-48 kHz audio files.
pub fn resample_linear(input: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    if input.is_empty() || from_rate == 0 || to_rate == 0 {
        return Vec::new();
    }
    if from_rate == to_rate {
        return input.to_vec();
    }
    let ratio = f64::from(from_rate) / f64::from(to_rate);
    let out_len = ((input.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos as usize;
        let frac = (pos - idx as f64) as f32;
        let a = input[idx.min(input.len() - 1)];
        let b = input[(idx + 1).min(input.len() - 1)];
        out.push(a + (b - a) * frac);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsample_48k_to_16k_averages_triplets() {
        let input = [0.0, 0.3, 0.6, 1.0, 1.0, 1.0];
        let out = downsample_48k_to_16k(&input);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 0.3).abs() < 1e-5);
        assert!((out[1] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn resample_linear_handles_identity_and_downsampling() {
        let input = [0.0, 1.0, 0.0, -1.0];
        assert_eq!(resample_linear(&input, 16_000, 16_000), input);
        let halved = resample_linear(&input, 32_000, 16_000);
        assert_eq!(halved.len(), 2);
    }
}
