pub mod audio_pipeline;
pub mod diet_api;
pub mod llm_client;
pub mod schema;
pub mod solver;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use audio_pipeline::AudioMonitorController;
use diet_api::{
    aggregate_diet_stats, normalize_diet_speech, search_diet_speeches as fetch_diet_speeches,
    BatchVerificationContext, DietAnalysisProgressEvent, DietAnalysisSummary, DietSearchQuery,
    DietSearchResponse, DietSpeech, DietSpeechAnalysisResult, StatusCounts,
    DEFAULT_SPEECH_MAX_CHARS,
};
use llm_client::{
    extract_logic_ast_with_config, list_ollama_models, pick_best_default_model,
    EmbeddedLlamaManager, EmbeddedLlmStatus, LlmConfig, LocalModelInfo, DEFAULT_LLM_ENDPOINT,
};
use schema::{AssertionItem, PredicateDecl, SpeechAct, VerificationPayload, VerificationReport};
use solver::LogicVerifier;
use tauri::Emitter;

/// アプリケーション全体で共有するセッション状態
#[derive(Default)]
pub struct AppState {
    pub history_assertions: Mutex<Vec<AssertionItem>>,
    pub history_predicates: Mutex<Vec<PredicateDecl>>,
    pub history_ambiguities: Mutex<Vec<String>>,
    pub last_assertions: Mutex<Vec<AssertionItem>>,
    pub llm_config: Mutex<LlmConfig>,
    pub embedded_llm: EmbeddedLlamaManager,
    pub audio_monitor: AudioMonitorController,
    pub diet_cancel_flag: Arc<AtomicBool>,
}

impl AppState {
    /// 抽出済みペイロードを（必要なら過去履歴とマージして）Z3で検証し、履歴を更新する。
    pub fn verify_with_session(
        &self,
        new_payload: VerificationPayload,
        strict_mode: bool,
        accumulate_history: bool,
    ) -> Result<VerificationReport, String> {
        if !accumulate_history {
            let report = LogicVerifier::verify(&new_payload, strict_mode)?;
            if let Ok(mut last) = self.last_assertions.lock() {
                *last = new_payload.assertions;
            }
            return Ok(report);
        }

        let mut assertions_guard = self
            .history_assertions
            .lock()
            .map_err(|_| "履歴アサーションのロック取得に失敗しました".to_string())?;
        let mut predicates_guard = self
            .history_predicates
            .lock()
            .map_err(|_| "履歴述語のロック取得に失敗しました".to_string())?;

        // 述語宣言を名前ベースでマージ
        let mut merged_predicates = predicates_guard.clone();
        let mut existing_pred_names: HashSet<String> =
            merged_predicates.iter().map(|p| p.name.clone()).collect();
        for pred in &new_payload.predicates {
            if existing_pred_names.insert(pred.name.clone()) {
                merged_predicates.push(pred.clone());
            }
        }

        // アサーションIDの衝突と、LLMによる過去発言の再出力重複を避けつつマージ
        let mut merged_assertions = assertions_guard.clone();
        let mut existing_ids: HashSet<String> =
            merged_assertions.iter().map(|a| a.id.clone()).collect();
        let existing_texts: HashSet<String> = merged_assertions
            .iter()
            .map(|a| a.text.trim().to_string())
            .collect();
        let mut deduplicated_new_assertions = Vec::with_capacity(new_payload.assertions.len());

        for mut item in new_payload.assertions {
            if existing_texts.contains(item.text.trim()) {
                continue;
            }
            if existing_ids.contains(&item.id) {
                let base_id = item.id.clone();
                let mut suffix = 2usize;
                loop {
                    let candidate = format!("{base_id}_{suffix}");
                    if !existing_ids.contains(&candidate) {
                        item.id = candidate;
                        break;
                    }
                    suffix += 1;
                }
            }
            existing_ids.insert(item.id.clone());
            deduplicated_new_assertions.push(item.clone());
            merged_assertions.push(item);
        }

        let mut ambiguities_guard = self
            .history_ambiguities
            .lock()
            .map_err(|_| "履歴曖昧さリストのロック取得に失敗しました".to_string())?;
        let mut merged_ambiguities = ambiguities_guard.clone();
        for amb in &new_payload.ambiguities {
            if !merged_ambiguities.contains(amb) {
                merged_ambiguities.push(amb.clone());
            }
        }

        let merged_payload = VerificationPayload {
            entities: new_payload.entities,
            predicates: merged_predicates.clone(),
            assertions: merged_assertions,
            ambiguities: merged_ambiguities.clone(),
            ..Default::default()
        };

        let report = LogicVerifier::verify(&merged_payload, strict_mode)?;

        // 検証が正常完了したら履歴へ反映
        *predicates_guard = merged_predicates;
        assertions_guard.extend(deduplicated_new_assertions);
        *ambiguities_guard = merged_ambiguities;
        if let Ok(mut last) = self.last_assertions.lock() {
            *last = assertions_guard.clone();
        }

        Ok(report)
    }

    pub fn clear_session_history(&self) -> Result<(), String> {
        let mut assertions_guard = self
            .history_assertions
            .lock()
            .map_err(|_| "履歴アサーションのロック取得に失敗しました".to_string())?;
        let mut predicates_guard = self
            .history_predicates
            .lock()
            .map_err(|_| "履歴述語のロック取得に失敗しました".to_string())?;
        assertions_guard.clear();
        predicates_guard.clear();
        if let Ok(mut amb) = self.history_ambiguities.lock() {
            amb.clear();
        }
        if let Ok(mut last) = self.last_assertions.lock() {
            last.clear();
        }
        Ok(())
    }

    pub fn set_llm_config(&self, endpoint: String, model: String) -> Result<(), String> {
        let endpoint = endpoint.trim().to_string();
        let model = model.trim().to_string();
        if endpoint.is_empty() {
            return Err("エンドポイントURLが空です".to_string());
        }
        if model.is_empty() {
            return Err("モデル名が空です".to_string());
        }
        let mut config_guard = self
            .llm_config
            .lock()
            .map_err(|_| "LLM設定のロック取得に失敗しました".to_string())?;
        config_guard.endpoint = endpoint;
        config_guard.model = model;
        Ok(())
    }
}

#[tauri::command]
fn verify_logic(
    payload: VerificationPayload,
    enable_implicit_assumptions: bool,
) -> Result<VerificationReport, String> {
    LogicVerifier::verify(&payload, enable_implicit_assumptions)
}

#[tauri::command]
async fn analyze_text(
    state: tauri::State<'_, AppState>,
    text: String,
    strict_mode: bool,
    accumulate_history: bool,
) -> Result<VerificationReport, String> {
    if text.trim().is_empty() {
        return Err("解析対象のテキストが空です".to_string());
    }

    let config = {
        let guard = state
            .llm_config
            .lock()
            .map_err(|_| "LLM設定のロック取得に失敗しました".to_string())?;
        guard.clone()
    };

    let history_snapshot = if accumulate_history {
        let guard = state
            .history_assertions
            .lock()
            .map_err(|_| "履歴アサーションのロック取得に失敗しました".to_string())?;
        guard.clone()
    } else {
        Vec::new()
    };

    let extracted_payload =
        extract_logic_ast_with_config(&config, &text, &history_snapshot).await?;

    state.verify_with_session(extracted_payload, strict_mode, accumulate_history)
}

#[tauri::command]
fn clear_history(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.clear_session_history()
}

#[tauri::command]
fn update_llm_config(
    state: tauri::State<'_, AppState>,
    endpoint: String,
    model: String,
) -> Result<(), String> {
    state.set_llm_config(endpoint, model)
}

#[tauri::command]
fn get_llm_config(state: tauri::State<'_, AppState>) -> Result<LlmConfig, String> {
    let guard = state
        .llm_config
        .lock()
        .map_err(|_| "LLM設定のロック取得に失敗しました".to_string())?;
    Ok(guard.clone())
}

#[tauri::command]
async fn list_local_models(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<LocalModelInfo>, String> {
    let current = {
        let guard = state
            .llm_config
            .lock()
            .map_err(|_| "LLM設定のロック取得に失敗しました".to_string())?;
        guard.clone()
    };

    let models = list_ollama_models(&current.endpoint).await?;

    // 現在設定中のモデルが一覧にない場合、利用可能なローカルモデルを自動選択する
    if !models.is_empty() && !models.iter().any(|m| m.name == current.model) {
        if let Some(best) = pick_best_default_model(&models) {
            if let Ok(mut guard) = state.llm_config.lock() {
                guard.model = best;
            }
        }
    }

    Ok(models)
}

#[tauri::command]
fn start_embedded_llm(
    state: tauri::State<'_, AppState>,
    gguf_path: String,
) -> Result<EmbeddedLlmStatus, String> {
    let status = state.embedded_llm.start(&gguf_path)?;
    let model_name = std::path::Path::new(&gguf_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("local-gguf")
        .to_string();
    state.set_llm_config(status.endpoint.clone(), model_name)?;
    Ok(status)
}

#[tauri::command]
fn stop_embedded_llm(state: tauri::State<'_, AppState>) -> Result<EmbeddedLlmStatus, String> {
    state.embedded_llm.stop();
    if let Ok(mut guard) = state.llm_config.lock() {
        if guard.endpoint == EmbeddedLlamaManager::endpoint() {
            guard.endpoint = DEFAULT_LLM_ENDPOINT.to_string();
        }
    }
    Ok(state.embedded_llm.status())
}

#[tauri::command]
fn get_embedded_llm_status(state: tauri::State<'_, AppState>) -> Result<EmbeddedLlmStatus, String> {
    Ok(state.embedded_llm.status())
}

#[tauri::command]
fn get_assertions(state: tauri::State<'_, AppState>) -> Result<Vec<AssertionItem>, String> {
    let guard = state
        .last_assertions
        .lock()
        .map_err(|_| "アサーション一覧のロック取得に失敗しました".to_string())?;
    Ok(guard.clone())
}

#[tauri::command]
fn start_audio_monitoring(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    strict_mode: bool,
    accumulate_history: bool,
    whisper_model_path: Option<String>,
) -> Result<(), String> {
    state
        .audio_monitor
        .start(app, strict_mode, accumulate_history, whisper_model_path)
}

#[tauri::command]
fn stop_audio_monitoring(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    state.audio_monitor.stop(&app);
    Ok(())
}

#[tauri::command]
async fn search_diet_speeches(query: DietSearchQuery) -> Result<DietSearchResponse, String> {
    fetch_diet_speeches(&query).await
}

#[tauri::command]
fn cancel_diet_analysis(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.diet_cancel_flag.store(true, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
async fn analyze_diet_speeches(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    speeches: Vec<DietSpeech>,
    strict_mode: bool,
    accumulate_history: bool,
    group_by_thread: bool,
) -> Result<DietAnalysisSummary, String> {
    if speeches.is_empty() {
        return Err("検証対象の発言が選択されていません".to_string());
    }

    state.diet_cancel_flag.store(false, Ordering::SeqCst);

    let config = {
        let guard = state
            .llm_config
            .lock()
            .map_err(|_| "LLM設定のロック取得に失敗しました".to_string())?;
        guard.clone()
    };

    // 時系列順（日付 → 発言順）にソートして累積検証が自然になるようにする
    let mut ordered = speeches;
    ordered.sort_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| a.issue_id.cmp(&b.issue_id))
            .then_with(|| a.speech_order.cmp(&b.speech_order))
    });

    let total_requested = ordered.len();
    let mut thread_contexts: HashMap<String, BatchVerificationContext> = HashMap::new();
    let mut global_context = BatchVerificationContext::default();
    let mut results = Vec::with_capacity(total_requested);
    let mut running_counts = StatusCounts::default();
    let mut cancelled = false;

    for speech in ordered {
        if state.diet_cancel_flag.load(Ordering::SeqCst) {
            cancelled = true;
            break;
        }

        let ctx = if group_by_thread {
            thread_contexts
                .entry(speech.issue_id.clone())
                .or_default()
        } else {
            &mut global_context
        };

        let history_snapshot = if accumulate_history {
            ctx.assertions.clone()
        } else {
            Vec::new()
        };

        let prompt_text = normalize_diet_speech(&speech, DEFAULT_SPEECH_MAX_CHARS);

        let item_result =
            match extract_logic_ast_with_config(&config, &prompt_text, &history_snapshot).await {
                Ok(payload) => match ctx.verify_next(
                    payload,
                    &speech.speech,
                    strict_mode,
                    accumulate_history,
                ) {
                    Ok(outcome) => {
                        if outcome.not_applicable {
                            running_counts.not_applicable += 1;
                        } else {
                            running_counts.record(outcome.report.status);
                        }
                        DietSpeechAnalysisResult {
                            speech,
                            speech_act: outcome.speech_act,
                            report: Some(outcome.report),
                            assertions: outcome.extracted_assertions,
                            structured_ambiguities: outcome.structured_ambiguities,
                            not_applicable: outcome.not_applicable,
                            error: None,
                        }
                    }
                    Err(err) => {
                        running_counts.errors += 1;
                        DietSpeechAnalysisResult {
                            speech,
                            speech_act: SpeechAct::Claim,
                            report: None,
                            assertions: Vec::new(),
                            structured_ambiguities: Vec::new(),
                            not_applicable: false,
                            error: Some(err),
                        }
                    }
                },
                Err(err) => {
                    running_counts.errors += 1;
                    DietSpeechAnalysisResult {
                        speech,
                        speech_act: SpeechAct::Claim,
                        report: None,
                        assertions: Vec::new(),
                        structured_ambiguities: Vec::new(),
                        not_applicable: false,
                        error: Some(err),
                    }
                }
            };

        results.push(item_result.clone());

        let _ = app.emit(
            "diet-analysis-progress",
            DietAnalysisProgressEvent {
                completed: results.len(),
                total: total_requested,
                latest_result: item_result,
                counts: running_counts.clone(),
            },
        );
    }

    Ok(aggregate_diet_stats(total_requested, cancelled, results))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            verify_logic,
            analyze_text,
            clear_history,
            update_llm_config,
            get_llm_config,
            list_local_models,
            start_embedded_llm,
            stop_embedded_llm,
            get_embedded_llm_status,
            get_assertions,
            start_audio_monitoring,
            stop_audio_monitoring,
            search_diet_speeches,
            analyze_diet_speeches,
            cancel_diet_analysis
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{FormulaNode, PolygraphStatus};

    fn call(name: &str, args: &[&str]) -> FormulaNode {
        FormulaNode::PredicateCall {
            name: name.to_string(),
            args: args.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn test_accumulate_history_detects_double_standard_as_red() {
        let state = AppState::default();

        // 1回目の発言: 「優秀な人は残業しない」
        let first_payload = VerificationPayload {
            entities: vec![],
            predicates: vec![
                PredicateDecl {
                    name: "IsExcellent".to_string(),
                    arity: 1,
                    description: None,
                },
                PredicateDecl {
                    name: "WorksOvertime".to_string(),
                    arity: 1,
                    description: None,
                },
            ],
            assertions: vec![AssertionItem {
                id: "S1".to_string(),
                text: "優秀な人は残業しない".to_string(),
                is_implicit_assumption: false,
                formula: FormulaNode::ForAll {
                    vars: vec!["x".to_string()],
                    body: Box::new(FormulaNode::Implies {
                        premise: Box::new(call("IsExcellent", &["x"])),
                        conclusion: Box::new(FormulaNode::Not {
                            operand: Box::new(call("WorksOvertime", &["x"])),
                        }),
                    }),
                },
            }],
            ambiguities: vec![],
            ..Default::default()
        };

        let first_report = state
            .verify_with_session(first_payload, false, true)
            .expect("first verification should succeed");
        assert_eq!(first_report.status, PolygraphStatus::Green);

        // 2回目の発言: 「田中は優秀で、かつ残業している」（過去発言と矛盾＝ダブスタ）
        // ID が同じく "S1" でも自動リネーム ("S1_2") されて両方が unsat_core に抽出される
        let second_payload = VerificationPayload {
            entities: vec!["Tanaka".to_string()],
            predicates: vec![], // 既存述語を再利用
            assertions: vec![AssertionItem {
                id: "S1".to_string(),
                text: "田中は優秀で、かつ残業している".to_string(),
                is_implicit_assumption: false,
                formula: FormulaNode::And {
                    operands: vec![
                        call("IsExcellent", &["Tanaka"]),
                        call("WorksOvertime", &["Tanaka"]),
                    ],
                },
            }],
            ambiguities: vec![],
            ..Default::default()
        };

        let second_report = state
            .verify_with_session(second_payload, false, true)
            .expect("second verification should succeed");
        assert_eq!(second_report.status, PolygraphStatus::Red);
        assert_eq!(second_report.conflicting_ids, vec!["S1", "S1_2"]);

        // 履歴クリア後は履歴が空になること
        state.clear_session_history().expect("clear should succeed");
        assert!(state.history_assertions.lock().unwrap().is_empty());
        assert!(state.history_predicates.lock().unwrap().is_empty());
    }

    #[test]
    fn test_update_llm_config() {
        let state = AppState::default();
        state
            .set_llm_config(
                "http://localhost:11434/v1/chat/completions".to_string(),
                "llama3.1:8b".to_string(),
            )
            .expect("config update should succeed");
        let cfg = state.llm_config.lock().unwrap().clone();
        assert_eq!(cfg.model, "llama3.1:8b");
    }
}
