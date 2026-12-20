//! Local, on-device voice message transcription. Audio never leaves the
//! device, and transcripts stay only in memory (never written to unencrypted
//! files on disk).
//!
//! Supported models (none bundled; downloaded only after explicit opt-in):
//! - **Whisper Tiny (Q5_1)** (`ggml-tiny-q5_1.bin`, ~31 MB) via `whisper.cpp`
//! - **Qwen3-ASR 1.7B** (`Qwen/Qwen3-ASR-1.7B`, ~4.7 GB) via pure-Rust
//!   `qwen-asr` (mmap'd safetensors, ARM NEON / int8 encoder & prefill on Unix)

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::model::ChatId;
use crate::settings::TranscriptionModel;

/// Default compact multilingual quantized Whisper model.
pub const DEFAULT_MODEL_FILE: &str = "ggml-tiny-q5_1.bin";
pub const DEFAULT_MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny-q5_1.bin";
const MIN_WHISPER_BYTES: u64 = 10 * 1024 * 1024;

/// Hugging Face repository files required for `Qwen/Qwen3-ASR-0.6B`.
pub const QWEN_06B_MODEL_DIR: &str = "qwen3-asr-0.6b";
const QWEN_06B_BASE_URL: &str = "https://huggingface.co/Qwen/Qwen3-ASR-0.6B/resolve/main";
const QWEN_06B_FILES: &[(&str, u64)] = &[
    ("config.json", 6_193),
    ("vocab.json", 2_776_833),
    ("merges.txt", 1_671_853),
    ("model.safetensors", 1_876_091_704),
];
const QWEN_06B_TOTAL_BYTES: u64 = 1_880_546_583;

/// Hugging Face repository files required for `Qwen/Qwen3-ASR-1.7B`.
pub const QWEN_MODEL_DIR: &str = "qwen3-asr-1.7b";
const QWEN_BASE_URL: &str = "https://huggingface.co/Qwen/Qwen3-ASR-1.7B/resolve/main";
const QWEN_FILES: &[(&str, u64)] = &[
    ("config.json", 6_194),
    ("vocab.json", 2_776_833),
    ("merges.txt", 1_671_853),
    ("model.safetensors.index.json", 64_821),
    ("model-00001-of-00002.safetensors", 4_220_320_824),
    ("model-00002-of-00002.safetensors", 478_200_688),
];
const QWEN_TOTAL_BYTES: u64 = 4_703_041_213;

const TARGET_RATE: u32 = 16_000;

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

/// Background download status shown in Settings → Transcription.
#[derive(Clone, Debug, PartialEq)]
pub enum DownloadStatus {
    Downloading { progress: f32, file_label: String },
    Failed(String),
}

static WHISPER_CTX: OnceLock<Mutex<Option<(PathBuf, whisper_rs::WhisperContext)>>> =
    OnceLock::new();
#[cfg(unix)]
type QwenCache = Mutex<Option<(PathBuf, Arc<qwen_asr::context::QwenModel>)>>;
#[cfg(unix)]
static QWEN_MODEL: OnceLock<QwenCache> = OnceLock::new();
static MODEL_DOWNLOADS: OnceLock<Mutex<HashMap<TranscriptionModel, DownloadStatus>>> =
    OnceLock::new();

fn downloads_map() -> &'static Mutex<HashMap<TranscriptionModel, DownloadStatus>> {
    MODEL_DOWNLOADS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Returns active Settings download/error state for `model`, if any.
pub fn download_status(model: TranscriptionModel) -> Option<DownloadStatus> {
    downloads_map()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&model)
        .cloned()
}

/// Folder holding optional user-installed local transcription models.
pub fn models_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("models")
}

/// Returns the local model path (file for Whisper, directory for Qwen3-ASR)
/// if `model` is fully installed on disk.
pub fn find_model(data_dir: &Path, model: TranscriptionModel) -> Option<PathBuf> {
    let dir = models_dir(data_dir);
    match model {
        TranscriptionModel::WhisperTiny => {
            let preferred = dir.join(DEFAULT_MODEL_FILE);
            if is_valid_file(&preferred, MIN_WHISPER_BYTES) {
                return Some(preferred);
            }
            let entries = std::fs::read_dir(dir).ok()?;
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .find(|path| {
                    path.extension().and_then(|e| e.to_str()) == Some("bin")
                        && is_valid_file(path, MIN_WHISPER_BYTES)
                })
        }
        TranscriptionModel::Qwen3Asr06B => {
            let qdir = dir.join(QWEN_06B_MODEL_DIR);
            let complete = QWEN_06B_FILES
                .iter()
                .all(|(name, expected)| is_valid_file(&qdir.join(name), expected / 2));
            complete.then_some(qdir)
        }
        TranscriptionModel::Qwen3Asr17B => {
            let qdir = dir.join(QWEN_MODEL_DIR);
            let complete = QWEN_FILES
                .iter()
                .all(|(name, expected)| is_valid_file(&qdir.join(name), expected / 2));
            complete.then_some(qdir)
        }
    }
}

/// Whether `model` is currently installed locally.
pub fn is_installed(data_dir: &Path, model: TranscriptionModel) -> bool {
    find_model(data_dir, model).is_some()
}

/// Deletes a downloaded model's files from disk and clears any cached context.
pub fn delete_model(data_dir: &Path, model: TranscriptionModel) -> Result<(), String> {
    let dir = models_dir(data_dir);
    match model {
        TranscriptionModel::WhisperTiny => {
            let path = dir.join(DEFAULT_MODEL_FILE);
            if path.exists() {
                std::fs::remove_file(&path)
                    .map_err(|e| format!("Could not remove Whisper model: {e}"))?;
            }
            let part = dir.join(format!("{DEFAULT_MODEL_FILE}.part"));
            let _ = std::fs::remove_file(&part);
            if let Some(cache) = WHISPER_CTX.get() {
                *cache.lock().unwrap_or_else(|p| p.into_inner()) = None;
            }
        }
        TranscriptionModel::Qwen3Asr06B | TranscriptionModel::Qwen3Asr17B => {
            let folder = if model == TranscriptionModel::Qwen3Asr06B {
                QWEN_06B_MODEL_DIR
            } else {
                QWEN_MODEL_DIR
            };
            let qdir = dir.join(folder);
            if qdir.exists() {
                std::fs::remove_dir_all(&qdir)
                    .map_err(|e| format!("Could not remove {} model: {e}", model.label()))?;
            }
            #[cfg(unix)]
            if let Some(cache) = QWEN_MODEL.get() {
                let mut guard = cache.lock().unwrap_or_else(|p| p.into_inner());
                if guard.as_ref().is_some_and(|(loaded, _)| loaded == &qdir) {
                    *guard = None;
                }
            }
        }
    }
    downloads_map()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&model);
    Ok(())
}

fn is_valid_file(path: &Path, min_bytes: u64) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.len() >= min_bytes)
        .unwrap_or(false)
}

/// Downloads `model` in the background from Settings without a voice message.
pub fn spawn_download_model(
    model: TranscriptionModel,
    data_dir: PathBuf,
    wake: impl Fn() + Send + 'static,
) {
    {
        let mut map = downloads_map().lock().unwrap_or_else(|p| p.into_inner());
        if matches!(map.get(&model), Some(DownloadStatus::Downloading { .. })) {
            return;
        }
        map.insert(
            model,
            DownloadStatus::Downloading {
                progress: 0.01,
                file_label: model.label().to_owned(),
            },
        );
    }
    wake();
    let _ = std::thread::Builder::new()
        .name("zapfast-model-dl".to_owned())
        .spawn(move || {
            let result = download_model(model, &data_dir, &|progress, file_label| {
                downloads_map()
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(
                        model,
                        DownloadStatus::Downloading {
                            progress,
                            file_label: file_label.to_owned(),
                        },
                    );
                wake();
            });
            let mut map = downloads_map().lock().unwrap_or_else(|p| p.into_inner());
            match result {
                Ok(_) => {
                    map.remove(&model);
                }
                Err(err) => {
                    map.insert(model, DownloadStatus::Failed(err));
                }
            }
            drop(map);
            wake();
        });
}

/// Starts local transcription of `audio_path` using `model` and `model_path`.
pub fn spawn_transcribe(
    chat: ChatId,
    message: String,
    audio_path: PathBuf,
    model: TranscriptionModel,
    model_path: PathBuf,
    tx: std::sync::mpsc::Sender<Update>,
    wake: impl Fn() + Send + 'static,
) {
    let _ = std::thread::Builder::new()
        .name("zapfast-transcribe".to_owned())
        .spawn(move || {
            let result = transcribe_file(&audio_path, model, &model_path);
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

/// Downloads the selected model once (only after user opt-in), then transcribes.
pub fn spawn_download_and_transcribe(
    chat: ChatId,
    message: String,
    audio_path: PathBuf,
    model: TranscriptionModel,
    data_dir: PathBuf,
    tx: std::sync::mpsc::Sender<Update>,
    wake: impl Fn() + Send + 'static,
) {
    let _ = std::thread::Builder::new()
        .name("zapfast-asr-dl".to_owned())
        .spawn(move || {
            let progress_cb = |progress: f32, file_label: &str| {
                downloads_map()
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(
                        model,
                        DownloadStatus::Downloading {
                            progress,
                            file_label: file_label.to_owned(),
                        },
                    );
                let _ = tx.send(Update {
                    chat: chat.clone(),
                    message: message.clone(),
                    state: TranscriptState::DownloadingModel { progress },
                });
                wake();
            };
            let model_path = match download_model(model, &data_dir, &progress_cb) {
                Ok(path) => {
                    downloads_map()
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .remove(&model);
                    path
                }
                Err(err) => {
                    downloads_map()
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .insert(model, DownloadStatus::Failed(err.clone()));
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
            let state = match transcribe_file(&audio_path, model, &model_path) {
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

fn build_http_client() -> Result<reqwest::blocking::Client, String> {
    crate::proxy::https_ready();
    let mut builder = reqwest::blocking::Client::builder()
        .user_agent("ZapFast")
        .connect_timeout(std::time::Duration::from_secs(20))
        .timeout(std::time::Duration::from_secs(1800))
        .redirect(reqwest::redirect::Policy::limited(10));
    // Android ships no platform root verifier for reqwest's rustls backend;
    // load the bundled Mozilla roots just like link_preview.rs does.
    #[cfg(target_os = "android")]
    {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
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
    builder
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))
}

struct DownloadTarget<'a> {
    url: &'a str,
    target: &'a Path,
    min_bytes: u64,
    fallback_total: u64,
    base_written: u64,
    grand_total: u64,
    label: &'a str,
}

fn download_file(
    client: &reqwest::blocking::Client,
    spec: DownloadTarget<'_>,
    on_progress: &dyn Fn(f32, &str),
) -> Result<u64, String> {
    let DownloadTarget {
        url,
        target,
        min_bytes,
        fallback_total,
        base_written,
        grand_total,
        label,
    } = spec;
    let partial = target.with_extension(
        target
            .extension()
            .map(|e| format!("{}.part", e.to_string_lossy()))
            .unwrap_or_else(|| "part".to_owned()),
    );
    let mut response = client
        .get(url)
        .send()
        .map_err(|e| format!("Download failed ({label}): {e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "Download returned HTTP {} for {label}",
            response.status()
        ));
    }
    let file_total = response.content_length().unwrap_or(fallback_total).max(1);
    let total = grand_total.max(base_written + file_total).max(1);
    on_progress(
        (base_written as f32 / total as f32).clamp(0.01, 0.99),
        label,
    );

    let mut file =
        std::fs::File::create(&partial).map_err(|e| format!("Could not create {label}: {e}"))?;
    let mut buf = [0u8; 64 * 1024];
    let mut written: u64 = 0;
    let mut last_bucket = 0u32;
    let mut last_tick = std::time::Instant::now();
    loop {
        let read = response
            .read(&mut buf)
            .map_err(|e| format!("Download interrupted ({label}): {e}"))?;
        if read == 0 {
            break;
        }
        file.write_all(&buf[..read])
            .map_err(|e| format!("Write error ({label}): {e}"))?;
        written += read as u64;
        let progress = ((base_written + written) as f32 / total as f32).clamp(0.01, 1.0);
        let bucket = (progress * 100.0) as u32;
        if bucket != last_bucket || last_tick.elapsed().as_millis() >= 250 {
            last_bucket = bucket;
            last_tick = std::time::Instant::now();
            on_progress(progress, label);
        }
    }
    file.flush()
        .map_err(|e| format!("Flush error ({label}): {e}"))?;
    drop(file);
    if written < min_bytes {
        let _ = std::fs::remove_file(&partial);
        return Err(format!("Downloaded file {label} was incomplete."));
    }
    std::fs::rename(&partial, target).map_err(|e| format!("Could not save {label}: {e}"))?;
    Ok(written)
}

fn download_model(
    model: TranscriptionModel,
    data_dir: &Path,
    on_progress: &dyn Fn(f32, &str),
) -> Result<PathBuf, String> {
    let dir = models_dir(data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create models folder: {e}"))?;
    let client = build_http_client()?;
    match model {
        TranscriptionModel::WhisperTiny => {
            let target = dir.join(DEFAULT_MODEL_FILE);
            download_file(
                &client,
                DownloadTarget {
                    url: DEFAULT_MODEL_URL,
                    target: &target,
                    min_bytes: MIN_WHISPER_BYTES,
                    fallback_total: 32_000_000,
                    base_written: 0,
                    grand_total: 32_000_000,
                    label: DEFAULT_MODEL_FILE,
                },
                on_progress,
            )?;
            Ok(target)
        }
        TranscriptionModel::Qwen3Asr06B | TranscriptionModel::Qwen3Asr17B => {
            let (folder, base_url, files, grand_total) = if model == TranscriptionModel::Qwen3Asr06B
            {
                (
                    QWEN_06B_MODEL_DIR,
                    QWEN_06B_BASE_URL,
                    QWEN_06B_FILES,
                    QWEN_06B_TOTAL_BYTES,
                )
            } else {
                (QWEN_MODEL_DIR, QWEN_BASE_URL, QWEN_FILES, QWEN_TOTAL_BYTES)
            };
            let qdir = dir.join(folder);
            std::fs::create_dir_all(&qdir)
                .map_err(|e| format!("Could not create {} folder: {e}", model.label()))?;
            let mut written_total = 0u64;
            for (name, expected) in files {
                let target = qdir.join(name);
                if is_valid_file(&target, expected / 2) {
                    written_total += *expected;
                    on_progress(
                        (written_total as f32 / grand_total as f32).clamp(0.01, 0.99),
                        name,
                    );
                    continue;
                }
                let url = format!("{base_url}/{name}");
                let got = download_file(
                    &client,
                    DownloadTarget {
                        url: &url,
                        target: &target,
                        min_bytes: expected / 2,
                        fallback_total: *expected,
                        base_written: written_total,
                        grand_total,
                        label: name,
                    },
                    on_progress,
                )?;
                written_total += got;
            }
            Ok(qdir)
        }
    }
}

fn transcribe_file(
    audio_path: &Path,
    model: TranscriptionModel,
    model_path: &Path,
) -> Result<String, String> {
    let samples = decode_to_16k_mono(audio_path)?;
    if samples.is_empty() {
        return Ok(String::new());
    }
    match model {
        TranscriptionModel::WhisperTiny => transcribe_whisper(&samples, model_path),
        TranscriptionModel::Qwen3Asr06B | TranscriptionModel::Qwen3Asr17B => {
            transcribe_qwen(&samples, model_path)
        }
    }
}

fn transcribe_whisper(samples: &[f32], model_path: &Path) -> Result<String, String> {
    let cache = WHISPER_CTX.get_or_init(|| Mutex::new(None));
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
        .full(params, samples)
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

#[cfg(unix)]
fn transcribe_qwen(samples: &[f32], model_dir: &Path) -> Result<String, String> {
    let dir_str = model_dir
        .to_str()
        .ok_or_else(|| "Qwen3-ASR path is not valid UTF-8".to_owned())?;
    let model = {
        let cache = QWEN_MODEL.get_or_init(|| Mutex::new(None));
        let mut guard = cache.lock().unwrap_or_else(|p| p.into_inner());
        let needs_load = guard
            .as_ref()
            .is_none_or(|(loaded_path, _)| loaded_path != model_dir);
        if needs_load {
            let loaded = qwen_asr::context::QwenModel::load(dir_str).ok_or_else(|| {
                "Could not load Qwen3-ASR 1.7B model files (check available RAM and complete download)."
                    .to_owned()
            })?;
            *guard = Some((model_dir.to_path_buf(), Arc::clone(&loaded)));
            loaded
        } else {
            Arc::clone(&guard.as_ref().ok_or("Model unavailable")?.1)
        }
    };
    let mut ctx = model.new_session();
    ctx.segment_sec = 30.0;
    qwen_asr::transcribe::transcribe_audio(&mut ctx, samples)
        .ok_or_else(|| "Qwen3-ASR transcription failed.".to_owned())
}

#[cfg(not(unix))]
fn transcribe_qwen(_samples: &[f32], _model_dir: &Path) -> Result<String, String> {
    Err("Qwen3-ASR local engine is currently available on Linux, macOS, and Android.".to_owned())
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
    Ok(resample_linear(&mono, rate, TARGET_RATE))
}

/// Exact 3:1 box-filter downsample from WhatsApp's 48 kHz voice rate to 16 kHz.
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
