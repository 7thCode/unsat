use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc;

use crate::llm_client::extract_logic_ast_with_config;
use crate::schema::{AssertionItem, VerificationReport};
use crate::AppState;

const TARGET_SAMPLE_RATE: u32 = 16_000;

/// フロントエンドの音声レベルメーター向けイベントペイロード
#[derive(Debug, Clone, Serialize)]
pub struct AudioLevelPayload {
    pub level: f32,
    pub is_speech: bool,
}

/// 音声パイプライン状態通知イベントペイロード
#[derive(Debug, Clone, Serialize)]
pub struct AudioStatusPayload {
    pub active: bool,
    pub message: String,
}

/// 音声入力→文字起こし→論理検証の完了イベント (`statement-verified`)
#[derive(Debug, Clone, Serialize)]
pub struct StatementVerifiedEvent {
    pub transcript: String,
    pub report: VerificationReport,
    pub assertions: Vec<AssertionItem>,
}

/// 簡易エネルギーベース VAD（Voice Activity Detection）セグメンタ
pub struct VadSegmenter {
    speech_threshold: f32,
    silence_samples_to_end: usize,
    min_speech_samples: usize,
    max_speech_samples: usize,
    in_speech: bool,
    silence_counter: usize,
    buffer: Vec<f32>,
}

impl Default for VadSegmenter {
    fn default() -> Self {
        Self::new(0.018, 900, 400, 15_000)
    }
}

impl VadSegmenter {
    pub fn new(
        speech_threshold: f32,
        silence_ms_to_end: usize,
        min_speech_ms: usize,
        max_speech_ms: usize,
    ) -> Self {
        let samples_per_ms = (TARGET_SAMPLE_RATE as usize) / 1000;
        Self {
            speech_threshold,
            silence_samples_to_end: silence_ms_to_end * samples_per_ms,
            min_speech_samples: min_speech_ms * samples_per_ms,
            max_speech_samples: max_speech_ms * samples_per_ms,
            in_speech: false,
            silence_counter: 0,
            buffer: Vec::new(),
        }
    }

    /// 16kHz モノラルチャンクを入力し、`(正規化音量 0.0..=1.0, 発話中フラグ, 確定した発話バッファ)` を返す。
    pub fn push_chunk(&mut self, mono_16k: &[f32]) -> (f32, bool, Option<Vec<f32>>) {
        if mono_16k.is_empty() {
            return (0.0, self.in_speech, None);
        }

        let sum_sq: f32 = mono_16k.iter().map(|s| s * s).sum();
        let rms = (sum_sq / mono_16k.len() as f32).sqrt();
        // メーター表示用に 0.0..=1.0 へ見やすくスケーリング
        let normalized_level = (rms * 8.0).clamp(0.0, 1.0);

        let mut completed = None;

        if rms >= self.speech_threshold {
            self.in_speech = true;
            self.silence_counter = 0;
            self.buffer.extend_from_slice(mono_16k);

            if self.buffer.len() >= self.max_speech_samples {
                completed = Some(std::mem::take(&mut self.buffer));
                self.in_speech = false;
                self.silence_counter = 0;
            }
        } else if self.in_speech {
            self.buffer.extend_from_slice(mono_16k);
            self.silence_counter += mono_16k.len();

            if self.silence_counter >= self.silence_samples_to_end {
                let utterance = std::mem::take(&mut self.buffer);
                self.in_speech = false;
                self.silence_counter = 0;
                if utterance.len() >= self.min_speech_samples {
                    completed = Some(utterance);
                }
            }
        }

        (normalized_level, self.in_speech, completed)
    }
}

/// 任意のチャンネル数・サンプルレートから 16kHz モノラル PCM (`f32`) へ変換する。
pub fn resample_to_16k_mono(input: &[f32], channels: usize, input_sample_rate: u32) -> Vec<f32> {
    if input.is_empty() || channels == 0 || input_sample_rate == 0 {
        return Vec::new();
    }

    let frame_count = input.len() / channels;
    let mut mono = Vec::with_capacity(frame_count);
    for frame in input.chunks_exact(channels) {
        let sum: f32 = frame.iter().copied().sum();
        mono.push(sum / channels as f32);
    }

    if input_sample_rate == TARGET_SAMPLE_RATE {
        return mono;
    }

    let ratio = input_sample_rate as f64 / TARGET_SAMPLE_RATE as f64;
    let out_len = ((mono.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);

    for i in 0..out_len {
        let src_pos = i as f64 * ratio;
        let idx = src_pos.floor() as usize;
        let frac = (src_pos - idx as f64) as f32;
        let s0 = mono[idx];
        let s1 = mono.get(idx + 1).copied().unwrap_or(s0);
        out.push(s0 + (s1 - s0) * frac);
    }
    out
}

/// 16kHz モノラル音声をローカル Whisper で文字起こしする。
#[cfg(feature = "whisper")]
fn transcribe_audio_16k(samples: &[f32], model_path: Option<&str>) -> Result<String, String> {
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

    let path = model_path
        .filter(|p| !p.trim().is_empty())
        .ok_or_else(|| "Whisper モデルパスが未設定です（GGML/GGUFモデルを指定してください）".to_string())?;

    let ctx = WhisperContext::new_with_params(path, WhisperContextParameters::default())
        .map_err(|e| format!("Whisper モデルの読み込みに失敗しました ({path}): {e}"))?;
    let mut state = ctx
        .create_state()
        .map_err(|e| format!("Whisper 状態の作成に失敗しました: {e}"))?;

    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some("ja"));
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);

    state
        .full(params, samples)
        .map_err(|e| format!("Whisper 推論に失敗しました: {e}"))?;

    let num_segments = state
        .full_n_segments()
        .map_err(|e| format!("セグメント数の取得に失敗しました: {e}"))?;
    let mut transcript = String::new();
    for i in 0..num_segments {
        if let Ok(seg) = state.full_get_segment_text(i) {
            transcript.push_str(seg.trim());
        }
    }
    Ok(transcript.trim().to_string())
}

#[cfg(not(feature = "whisper"))]
fn transcribe_audio_16k(_samples: &[f32], _model_path: Option<&str>) -> Result<String, String> {
    Err(
        "音声区間(VAD)を検出しました。ローカル文字起こしを実行するには `--features whisper` でビルドし、Whisperモデルを指定してください。"
            .to_string(),
    )
}

/// バックグラウンドマイク監視ワーカーのライフサイクル管理
#[derive(Default)]
pub struct AudioMonitorController {
    running: Arc<AtomicBool>,
}

impl AudioMonitorController {
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn stop(&self, app: &AppHandle) {
        self.running.store(false, Ordering::SeqCst);
        let _ = app.emit(
            "audio-level",
            AudioLevelPayload {
                level: 0.0,
                is_speech: false,
            },
        );
        let _ = app.emit(
            "audio-status",
            AudioStatusPayload {
                active: false,
                message: "マイク監視を停止しました".to_string(),
            },
        );
    }

    pub fn start(
        &self,
        app: AppHandle,
        strict_mode: bool,
        accumulate_history: bool,
        whisper_model_path: Option<String>,
    ) -> Result<(), String> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Ok(());
        }

        let host = cpal::default_host();
        let device = host.default_input_device().ok_or_else(|| {
            self.running.store(false, Ordering::SeqCst);
            "利用可能なマイク入力デバイスが見つかりません".to_string()
        })?;
        let supported_config = device.default_input_config().map_err(|e| {
            self.running.store(false, Ordering::SeqCst);
            format!("マイク入力設定の取得に失敗しました: {e}")
        })?;

        let sample_rate = supported_config.sample_rate().0;
        let channels = supported_config.channels() as usize;
        let sample_format = supported_config.sample_format();
        let stream_config: cpal::StreamConfig = supported_config.into();

        let (utterance_tx, mut utterance_rx) = mpsc::channel::<Vec<f32>>(8);
        let running_for_capture = Arc::clone(&self.running);
        let app_for_capture = app.clone();

        // 1. 音声キャプチャ専用スレッド（cpal::Stream は Send でないプラットフォームがあるため専用スレッドで保持）
        std::thread::Builder::new()
            .name("unsat-audio-capture".to_string())
            .spawn(move || {
                let mut vad = VadSegmenter::default();
                let mut last_level_emit = Instant::now() - Duration::from_secs(1);
                let running_for_cb = Arc::clone(&running_for_capture);
                let app_for_cb = app_for_capture.clone();

                let mut process_f32 = move |samples: &[f32]| {
                    if !running_for_cb.load(Ordering::SeqCst) {
                        return;
                    }
                    let mono_16k = resample_to_16k_mono(samples, channels, sample_rate);
                    let (level, is_speech, completed) = vad.push_chunk(&mono_16k);

                    if last_level_emit.elapsed() >= Duration::from_millis(60) {
                        last_level_emit = Instant::now();
                        let _ = app_for_cb.emit(
                            "audio-level",
                            AudioLevelPayload { level, is_speech },
                        );
                    }

                    if let Some(utterance) = completed {
                        let _ = utterance_tx.try_send(utterance);
                    }
                };

                let err_fn = |err| {
                    eprintln!("[UNSAT audio_pipeline] input stream error: {err}");
                };

                let stream_result = match sample_format {
                    cpal::SampleFormat::F32 => device.build_input_stream(
                        &stream_config,
                        move |data: &[f32], _| process_f32(data),
                        err_fn,
                        None,
                    ),
                    cpal::SampleFormat::I16 => device.build_input_stream(
                        &stream_config,
                        move |data: &[i16], _| {
                            let converted: Vec<f32> =
                                data.iter().map(|&s| s as f32 / i16::MAX as f32).collect();
                            process_f32(&converted);
                        },
                        err_fn,
                        None,
                    ),
                    cpal::SampleFormat::U16 => device.build_input_stream(
                        &stream_config,
                        move |data: &[u16], _| {
                            let converted: Vec<f32> = data
                                .iter()
                                .map(|&s| (s as f32 / u16::MAX as f32) * 2.0 - 1.0)
                                .collect();
                            process_f32(&converted);
                        },
                        err_fn,
                        None,
                    ),
                    other => {
                        let _ = app_for_capture.emit(
                            "audio-status",
                            AudioStatusPayload {
                                active: false,
                                message: format!("未対応の音声サンプル形式です: {other:?}"),
                            },
                        );
                        running_for_capture.store(false, Ordering::SeqCst);
                        return;
                    }
                };

                let stream = match stream_result {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = app_for_capture.emit(
                            "audio-status",
                            AudioStatusPayload {
                                active: false,
                                message: format!("マイクストリーム構築に失敗しました: {e}"),
                            },
                        );
                        running_for_capture.store(false, Ordering::SeqCst);
                        return;
                    }
                };

                if let Err(e) = stream.play() {
                    let _ = app_for_capture.emit(
                        "audio-status",
                        AudioStatusPayload {
                            active: false,
                            message: format!("マイクストリーム開始に失敗しました: {e}"),
                        },
                    );
                    running_for_capture.store(false, Ordering::SeqCst);
                    return;
                }

                let _ = app_for_capture.emit(
                    "audio-status",
                    AudioStatusPayload {
                        active: true,
                        message: "マイク監視中（VAD待機）".to_string(),
                    },
                );

                while running_for_capture.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(80));
                }
                drop(stream);
            })
            .map_err(|e| {
                self.running.store(false, Ordering::SeqCst);
                format!("音声キャプチャスレッドの起動に失敗しました: {e}")
            })?;

        // 2. VAD確定済み発話の非同期ワーカー（文字起こし -> analyze_text相当 -> statement-verified emit）
        let running_for_worker = Arc::clone(&self.running);
        let app_for_worker = app.clone();
        tauri::async_runtime::spawn(async move {
            while running_for_worker.load(Ordering::SeqCst) {
                let Some(utterance) = utterance_rx.recv().await else {
                    break;
                };

                let model_path = whisper_model_path.clone();
                let transcription = tokio::task::spawn_blocking(move || {
                    transcribe_audio_16k(&utterance, model_path.as_deref())
                })
                .await
                .map_err(|e| format!("文字起こしタスクの実行エラー: {e}"))
                .and_then(|res| res);

                let transcript = match transcription {
                    Ok(t) if !t.trim().is_empty() => t,
                    Ok(_) => continue,
                    Err(msg) => {
                        let _ = app_for_worker.emit(
                            "audio-status",
                            AudioStatusPayload {
                                active: running_for_worker.load(Ordering::SeqCst),
                                message: msg,
                            },
                        );
                        continue;
                    }
                };

                let state = app_for_worker.state::<AppState>();
                let config = match state.llm_config.lock() {
                    Ok(g) => g.clone(),
                    Err(_) => continue,
                };
                let history_snapshot = if accumulate_history {
                    match state.history_assertions.lock() {
                        Ok(g) => g.clone(),
                        Err(_) => Vec::new(),
                    }
                } else {
                    Vec::new()
                };

                match extract_logic_ast_with_config(&config, &transcript, &history_snapshot).await {
                    Ok(payload) => {
                        match state.verify_with_session(payload, strict_mode, accumulate_history) {
                            Ok(report) => {
                                let assertions = state
                                    .history_assertions
                                    .lock()
                                    .map(|g| g.clone())
                                    .unwrap_or_default();
                                let _ = app_for_worker.emit(
                                    "statement-verified",
                                    StatementVerifiedEvent {
                                        transcript,
                                        report,
                                        assertions,
                                    },
                                );
                            }
                            Err(e) => {
                                let _ = app_for_worker.emit(
                                    "audio-status",
                                    AudioStatusPayload {
                                        active: running_for_worker.load(Ordering::SeqCst),
                                        message: format!("音声発話の検証エラー: {e}"),
                                    },
                                );
                            }
                        }
                    }
                    Err(e) => {
                        let _ = app_for_worker.emit(
                            "audio-status",
                            AudioStatusPayload {
                                active: running_for_worker.load(Ordering::SeqCst),
                                message: format!("音声発話のAST抽出エラー: {e}"),
                            },
                        );
                    }
                }
            }
        });

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resample_to_16k_mono_downsamples_48k_stereo() {
        // 48kHz ステレオ 480フレーム (= 10ms) -> 16kHz モノラル 160サンプル
        let stereo_48k: Vec<f32> = vec![0.5; 480 * 2];
        let mono_16k = resample_to_16k_mono(&stereo_48k, 2, 48_000);
        assert_eq!(mono_16k.len(), 160);
        assert!((mono_16k[0] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn test_vad_segmenter_extracts_utterance_after_silence() {
        let mut vad = VadSegmenter::new(0.05, 100, 100, 5_000);
        let speech_chunk = vec![0.2_f32; 1600]; // 100ms @ 16kHz
        let silence_chunk = vec![0.0_f32; 1600]; // 100ms @ 16kHz

        let (lvl1, is_speech1, out1) = vad.push_chunk(&speech_chunk);
        assert!(lvl1 > 0.5);
        assert!(is_speech1);
        assert!(out1.is_none());

        let (_, is_speech2, out2) = vad.push_chunk(&silence_chunk);
        assert!(!is_speech2);
        assert!(out2.is_some());
        assert_eq!(out2.unwrap().len(), 3200);
    }
}
