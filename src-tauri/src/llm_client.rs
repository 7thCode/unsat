use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::schema::{AssertionItem, FormulaNode, VerificationPayload};

pub const DEFAULT_LLM_ENDPOINT: &str = "http://localhost:11434/v1/chat/completions";
pub const DEFAULT_LLM_MODEL: &str = "qwen2.5-coder:7b";
pub const EMBEDDED_LLAMA_PORT: u16 = 11435;
pub const MAX_JSON_PARSE_RETRIES: usize = 2;
pub const LLM_REQUEST_TIMEOUT_SECS: u64 = 180;
pub const MAX_PROMPT_HISTORY_ITEMS: usize = 20;

/// ローカルLLM（Ollama等）から検出されたモデル情報
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocalModelInfo {
    pub name: String,
    pub size_bytes: u64,
    pub parameter_size: Option<String>,
}

/// 内蔵 llama-server (GGUF) の稼働ステータス
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EmbeddedLlmStatus {
    pub running: bool,
    pub endpoint: String,
    pub model_path: Option<String>,
}

/// アプリ内蔵の llama-server プロセス管理（終了時に自動クリーンアップ）
#[derive(Default)]
pub struct EmbeddedLlamaManager {
    child: Mutex<Option<Child>>,
    model_path: Mutex<Option<String>>,
}

impl EmbeddedLlamaManager {
    pub fn endpoint() -> String {
        format!("http://127.0.0.1:{EMBEDDED_LLAMA_PORT}/v1/chat/completions")
    }

    pub fn status(&self) -> EmbeddedLlmStatus {
        let mut child_guard = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let running = match child_guard.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(None) => true,
                _ => {
                    *child_guard = None;
                    false
                }
            },
            None => false,
        };
        let model_path = self
            .model_path
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        EmbeddedLlmStatus {
            running,
            endpoint: Self::endpoint(),
            model_path: if running { model_path } else { None },
        }
    }

    pub fn start(&self, gguf_path: &str) -> Result<EmbeddedLlmStatus, String> {
        let trimmed = gguf_path.trim();
        if trimmed.is_empty() {
            return Err("GGUF モデルファイルパスを指定してください".to_string());
        }
        if !Path::new(trimmed).exists() {
            return Err(format!("指定された GGUF ファイルが見つかりません: {trimmed}"));
        }

        // 既存プロセスがあれば停止
        self.stop();

        let bin = find_llama_server_binary().ok_or_else(|| {
            "llama-server バイナリが見つかりません（`brew install llama.cpp` で導入してください）"
                .to_string()
        })?;

        let child = Command::new(&bin)
            .args([
                "-m",
                trimmed,
                "--host",
                "127.0.0.1",
                "--port",
                &EMBEDDED_LLAMA_PORT.to_string(),
                "-ngl",
                "99",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("内蔵 llama-server の起動に失敗しました ({bin}): {e}"))?;

        *self.child.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
        *self.model_path.lock().unwrap_or_else(|e| e.into_inner()) = Some(trimmed.to_string());

        Ok(self.status())
    }

    pub fn stop(&self) {
        if let Some(mut child) = self.child.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        *self.model_path.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

impl Drop for EmbeddedLlamaManager {
    fn drop(&mut self) {
        self.stop();
    }
}

fn find_llama_server_binary() -> Option<String> {
    for candidate in [
        "/opt/homebrew/bin/llama-server",
        "/usr/local/bin/llama-server",
        "llama-server",
    ] {
        if candidate.starts_with('/') {
            if Path::new(candidate).exists() {
                return Some(candidate.to_string());
            }
        } else if Command::new("which")
            .arg(candidate)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return Some(candidate.to_string());
        }
    }
    None
}

#[derive(Debug, Deserialize)]
struct OllamaTagsResponse {
    #[serde(default)]
    models: Vec<OllamaTagItem>,
}

#[derive(Debug, Deserialize)]
struct OllamaTagItem {
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    details: Option<OllamaTagDetails>,
    #[serde(default)]
    capabilities: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct OllamaTagDetails {
    parameter_size: Option<String>,
}

/// Ollama エンドポイントから利用可能なチャット向けローカルモデル一覧を取得する。
pub async fn list_ollama_models(endpoint: &str) -> Result<Vec<LocalModelInfo>, String> {
    let tags_url = derive_ollama_tags_url(endpoint);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .map_err(|e| format!("HTTPクライアント初期化エラー: {e}"))?;

    let resp = client
        .get(&tags_url)
        .send()
        .await
        .map_err(|e| format!("ローカルLLM ({tags_url}) に接続できません: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "モデル一覧の取得に失敗しました (HTTP {})",
            resp.status()
        ));
    }

    let parsed: OllamaTagsResponse = resp
        .json()
        .await
        .map_err(|e| format!("モデル一覧JSONの解析に失敗しました: {e}"))?;

    let models: Vec<LocalModelInfo> = parsed
        .models
        .into_iter()
        .filter(|m| {
            let lower = m.name.to_lowercase();
            let is_embed_name = lower.contains("embed");
            let is_embed_only = !m.capabilities.is_empty()
                && m.capabilities.iter().all(|c| c == "embedding");
            !is_embed_name && !is_embed_only
        })
        .map(|m| LocalModelInfo {
            name: m.name,
            size_bytes: m.size,
            parameter_size: m.details.and_then(|d| d.parameter_size),
        })
        .collect();

    Ok(models)
}

/// 検出されたローカルモデル群から応答速度と精度のバランスが良い既定モデルを選択する。
pub fn pick_best_default_model(models: &[LocalModelInfo]) -> Option<String> {
    if models.is_empty() {
        return None;
    }
    // 10GB未満の軽快なモデルがあれば優先（例: qwen2.5-coder:7b）、なければ先頭を選択
    models
        .iter()
        .find(|m| m.size_bytes > 0 && m.size_bytes < 10_000_000_000)
        .or_else(|| models.first())
        .map(|m| m.name.clone())
}

pub fn derive_ollama_tags_url(endpoint: &str) -> String {
    let trimmed = endpoint.trim().trim_end_matches('/');
    if let Some(base) = trimmed.strip_suffix("/v1/chat/completions") {
        format!("{base}/api/tags")
    } else if let Some(base) = trimmed.strip_suffix("/api/chat") {
        format!("{base}/api/tags")
    } else if trimmed.ends_with("/api/tags") {
        trimmed.to_string()
    } else {
        "http://localhost:11434/api/tags".to_string()
    }
}

/// ローカルLLM（OpenAI互換API）接続設定
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LlmConfig {
    pub endpoint: String,
    pub model: String,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_LLM_ENDPOINT.to_string(),
            model: DEFAULT_LLM_MODEL.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct ChatMessage {
    role: String,
    content: String,
}

#[derive(Debug, Serialize)]
struct ResponseFormat {
    #[serde(rename = "type")]
    format_type: String,
}

#[derive(Debug, Serialize)]
struct ChatCompletionRequest {
    model: String,
    messages: Vec<ChatMessage>,
    response_format: ResponseFormat,
    temperature: f32,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatChoiceMessage,
}

#[derive(Debug, Deserialize)]
struct ChatChoiceMessage {
    content: Option<String>,
}

/// デフォルト設定（Ollama互換エンドポイント）で自然言語テキストから論理ASTを抽出する。
pub async fn extract_logic_ast(
    text: &str,
    history_context: &[AssertionItem],
) -> Result<VerificationPayload, String> {
    let config = LlmConfig::default();
    extract_logic_ast_with_config(&config, text, history_context).await
}

/// 指定した `LlmConfig` を用いて自然言語テキストから論理ASTを抽出する。
/// JSONパースに失敗した場合は最大2回（合計3試行）まで自動リトライする。
pub async fn extract_logic_ast_with_config(
    config: &LlmConfig,
    text: &str,
    history_context: &[AssertionItem],
) -> Result<VerificationPayload, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(LLM_REQUEST_TIMEOUT_SECS))
        .build()
        .map_err(|e| format!("HTTPクライアント初期化エラー: {e}"))?;
    let system_prompt = build_system_prompt(history_context);
    let user_prompt = build_user_prompt(text, history_context);

    let mut messages = vec![
        ChatMessage {
            role: "system".to_string(),
            content: system_prompt,
        },
        ChatMessage {
            role: "user".to_string(),
            content: user_prompt,
        },
    ];

    extract_with_json_retry(MAX_JSON_PARSE_RETRIES, |attempt, last_err| {
        if attempt > 0 {
            if let Some((bad_output, parse_err)) = last_err {
                messages.push(ChatMessage {
                    role: "assistant".to_string(),
                    content: bad_output.to_string(),
                });
                messages.push(ChatMessage {
                    role: "user".to_string(),
                    content: format!(
                        "前回の出力は VerificationPayload の JSON スキーマとしてパースできませんでした。\n\
                         エラー詳細: {parse_err}\n\
                         余計な説明やマークダウンを含めず、有効な JSON オブジェクトのみを再出力してください。"
                    ),
                });
            }
        }

        let req_body = ChatCompletionRequest {
            model: config.model.clone(),
            messages: messages.clone(),
            response_format: ResponseFormat {
                format_type: "json_object".to_string(),
            },
            temperature: 0.0,
        };
        let endpoint = config.endpoint.clone();
        let client_cloned = client.clone();

        async move {
            let mut last_send_err = None;
            let mut response_opt = None;

            // 一時的な接続切れ（keep-alive断など）に対して1回だけ再試行
            for net_attempt in 0..2 {
                match client_cloned.post(&endpoint).json(&req_body).send().await {
                    Ok(resp) => {
                        response_opt = Some(resp);
                        break;
                    }
                    Err(e) => {
                        let should_retry = net_attempt == 0 && !e.is_timeout();
                        last_send_err = Some(e);
                        if should_retry {
                            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                            continue;
                        }
                        break;
                    }
                }
            }

            let response = match response_opt {
                Some(resp) => resp,
                None => {
                    let e = last_send_err.expect("error must be set when response is None");
                    if e.is_timeout() {
                        return Err(format!(
                            "LLM API がタイムアウトしました（{LLM_REQUEST_TIMEOUT_SECS}秒経過 / {endpoint}）。軽量なモデルへの切替または発言件数の調整をお試しください"
                        ));
                    } else if e.is_connect() {
                        return Err(format!(
                            "LLM API ({endpoint}) に接続できません。Ollama または内蔵 llama-server が起動しているか確認してください"
                        ));
                    } else {
                        return Err(format!(
                            "LLM API への接続に失敗しました ({endpoint}): {e}"
                        ));
                    }
                }
            };

            let status = response.status();
            if !status.is_success() {
                let body = response.text().await.unwrap_or_default();
                return Err(format!("LLM API がエラーステータス {status} を返しました: {body}"));
            }

            let parsed_resp: ChatCompletionResponse = response
                .json()
                .await
                .map_err(|e| format!("LLM API レスポンスのJSON解析に失敗しました: {e}"))?;

            parsed_resp
                .choices
                .into_iter()
                .next()
                .and_then(|c| c.message.content)
                .ok_or_else(|| "LLM API レスポンスに content が含まれていません".to_string())
        }
    })
    .await
}

/// JSON パース失敗時に最大 `max_retries` 回まで自動リトライする共通ヘルパー。
async fn extract_with_json_retry<F, Fut>(
    max_retries: usize,
    mut fetch_raw: F,
) -> Result<VerificationPayload, String>
where
    F: FnMut(usize, Option<(&str, &str)>) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    let mut last_failure: Option<(String, String)> = None;

    for attempt in 0..=max_retries {
        let retry_ctx = last_failure
            .as_ref()
            .map(|(raw, err)| (raw.as_str(), err.as_str()));

        let raw_content = fetch_raw(attempt, retry_ctx).await?;

        match parse_verification_payload(&raw_content) {
            Ok(payload) => return Ok(payload),
            Err(parse_err) => {
                if attempt == max_retries {
                    return Err(format!(
                        "LLM出力のJSONパースに{}回失敗しました（最終エラー: {parse_err}）",
                        max_retries + 1
                    ));
                }
                last_failure = Some((raw_content, parse_err));
            }
        }
    }

    unreachable!("retry loop always returns on success or final attempt")
}

/// LLM の生の応答文字列から `VerificationPayload` をパースする。
/// コードフェンス（```json ... ```）が付与されていた場合は除去してから解析する。
pub fn parse_verification_payload(raw: &str) -> Result<VerificationPayload, String> {
    let trimmed = strip_markdown_code_fence(raw.trim());
    serde_json::from_str::<VerificationPayload>(trimmed).map_err(|e| e.to_string())
}

fn strip_markdown_code_fence(s: &str) -> &str {
    let Some(rest) = s.strip_prefix("```") else {
        return s;
    };
    let after_lang = match rest.find('\n') {
        Some(idx) => &rest[idx + 1..],
        None => rest,
    };
    after_lang
        .trim_end()
        .strip_suffix("```")
        .map(str::trim)
        .unwrap_or(after_lang.trim())
}

/// 履歴内の `FormulaNode` を再帰走査し、既出の述語名とアリティを収集する。
pub fn collect_history_predicates(history_context: &[AssertionItem]) -> BTreeMap<String, usize> {
    let mut predicates = BTreeMap::new();
    for item in history_context {
        collect_predicates_from_node(&item.formula, &mut predicates);
    }
    predicates
}

fn collect_predicates_from_node(node: &FormulaNode, out: &mut BTreeMap<String, usize>) {
    match node {
        FormulaNode::ForAll { body, .. } | FormulaNode::Exists { body, .. } => {
            collect_predicates_from_node(body, out);
        }
        FormulaNode::Implies {
            premise,
            conclusion,
        } => {
            collect_predicates_from_node(premise, out);
            collect_predicates_from_node(conclusion, out);
        }
        FormulaNode::And { operands } | FormulaNode::Or { operands } => {
            for op in operands {
                collect_predicates_from_node(op, out);
            }
        }
        FormulaNode::Not { operand } => {
            collect_predicates_from_node(operand, out);
        }
        FormulaNode::PredicateCall { name, args } => {
            out.entry(name.clone()).or_insert(args.len());
        }
    }
}

pub fn build_system_prompt(history_context: &[AssertionItem]) -> String {
    let known_predicates = collect_history_predicates(history_context);
    let predicate_guidance = if known_predicates.is_empty() {
        "（現在、履歴に登録済みの述語はありません）".to_string()
    } else {
        known_predicates
            .iter()
            .map(|(name, arity)| format!("- `{name}` (arity: {arity})"))
            .collect::<Vec<_>>()
            .join("\n")
    };

    format!(
        r#"あなたは自然言語の発言を一階述語論理のAST（VerificationPayload）へ厳密に変換する論理抽出エンジンです。

## 厳守すべきルール
1. **JSONのみ出力**: 必ず有効な JSON オブジェクトのみを出力してください。説明文やマークダウンは一切含めないでください。
2. **一般常識の勝手な補完を禁止**: 人間の一般常識や暗黙のルールを勝手に通常の公理（`is_implicit_assumption: false`）として補完しないでください。
   - テキストに明記されていない関係は未定義の述語のままにするか、どうしても暗黙の前提として表現する必要がある場合は必ず `"is_implicit_assumption": true` を設定して明示的発言と分離してください。
3. **既存述語の再利用**: 履歴（history_context）にすでに存在する述語名（例: `IsExcellent`, `WorksOvertime`）と意味が一致する場合は、新しい述語名を作らず、必ず同じ述語名・同じアリティを再利用して過去の論理と繋がるように抽出してください。
4. **曖昧さの記録**: 数量・範囲・基準が曖昧な主観的表現（例: 「すごい」「必読」「非常に」「だいたい」「深い理解」「ほぼ」など）が含まれる場合は、必ず `ambiguities` 配列に日本語で具体的に記録してください。
5. **述語宣言の整合性**: `assertions` 内で呼び出す全ての `PredicateCall` は、必ず `predicates` 配列に同じ `name` と `arity` で宣言してください。

## 履歴に存在する既出の述語一覧
{predicate_guidance}

## 出力JSONスキーマ (VerificationPayload)
```json
{{
  "entities": ["Alice", "Bob"],
  "predicates": [
    {{ "name": "IsExcellent", "arity": 1, "description": "優秀である" }},
    {{ "name": "WorksOvertime", "arity": 1, "description": "残業する" }}
  ],
  "assertions": [
    {{
      "id": "S1",
      "text": "元の発言テキスト",
      "is_implicit_assumption": false,
      "formula": {{
        "type": "ForAll",
        "vars": ["x"],
        "body": {{
          "type": "Implies",
          "premise": {{ "type": "PredicateCall", "name": "IsExcellent", "args": ["x"] }},
          "conclusion": {{
            "type": "Not",
            "operand": {{ "type": "PredicateCall", "name": "WorksOvertime", "args": ["x"] }}
          }}
        }}
      }}
    }}
  ],
  "ambiguities": []
}}
```

## FormulaNode で使用可能な `type` 一覧
- `ForAll`: `{{ "type": "ForAll", "vars": ["x"], "body": <FormulaNode> }}`
- `Exists`: `{{ "type": "Exists", "vars": ["x"], "body": <FormulaNode> }}`
- `Implies`: `{{ "type": "Implies", "premise": <FormulaNode>, "conclusion": <FormulaNode> }}`
- `And`: `{{ "type": "And", "operands": [<FormulaNode>, ...] }}`
- `Or`: `{{ "type": "Or", "operands": [<FormulaNode>, ...] }}`
- `Not`: `{{ "type": "Not", "operand": <FormulaNode> }}`
- `PredicateCall`: `{{ "type": "PredicateCall", "name": "<PredicateName>", "args": ["arg1", ...] }}`
"#
    )
}

fn build_user_prompt(text: &str, history_context: &[AssertionItem]) -> String {
    if history_context.is_empty() {
        return format!("以下のテキストを VerificationPayload JSON に変換してください:\n\n{text}");
    }

    let start_idx = history_context.len().saturating_sub(MAX_PROMPT_HISTORY_ITEMS);
    let history_summary = history_context[start_idx..]
        .iter()
        .map(|a| format!("- [{}] {}", a.id, a.text))
        .collect::<Vec<_>>()
        .join("\n");

    format!(
        "## これまでの発言履歴（直近最大{MAX_PROMPT_HISTORY_ITEMS}件・述語名やエンティティ名の一貫性のために参照）\n\
         {history_summary}\n\n\
         ## 今回新しく解析するテキスト（この新規テキストに対応するアサーションのみを出力してください）\n\
         {text}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn test_collect_history_predicates_and_prompt_inclusion() {
        let history = vec![AssertionItem {
            id: "H1".to_string(),
            text: "優秀な人は残業しない".to_string(),
            is_implicit_assumption: false,
            formula: FormulaNode::ForAll {
                vars: vec!["x".to_string()],
                body: Box::new(FormulaNode::Implies {
                    premise: Box::new(FormulaNode::PredicateCall {
                        name: "IsExcellent".to_string(),
                        args: vec!["x".to_string()],
                    }),
                    conclusion: Box::new(FormulaNode::Not {
                        operand: Box::new(FormulaNode::PredicateCall {
                            name: "WorksOvertime".to_string(),
                            args: vec!["x".to_string()],
                        }),
                    }),
                }),
            },
        }];

        let preds = collect_history_predicates(&history);
        assert_eq!(preds.get("IsExcellent"), Some(&1));
        assert_eq!(preds.get("WorksOvertime"), Some(&1));

        let prompt = build_system_prompt(&history);
        assert!(prompt.contains("IsExcellent"));
        assert!(prompt.contains("WorksOvertime"));
        assert!(prompt.contains("is_implicit_assumption"));
    }

    #[test]
    fn test_parse_payload_strips_markdown_fence() {
        let raw = r#"```json
{
  "entities": ["Alice"],
  "predicates": [{"name": "IsExcellent", "arity": 1}],
  "assertions": [
    {
      "id": "S1",
      "text": "Aliceは優秀だ",
      "formula": {"type": "PredicateCall", "name": "IsExcellent", "args": ["Alice"]}
    }
  ],
  "ambiguities": []
}
```"#;

        let payload = parse_verification_payload(raw).expect("should parse fenced JSON");
        assert_eq!(payload.entities, vec!["Alice"]);
        assert_eq!(payload.assertions.len(), 1);
    }

    #[tokio::test]
    async fn test_json_parse_retry_succeeds_on_third_attempt() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_cloned = Arc::clone(&attempts);

        let result = extract_with_json_retry(MAX_JSON_PARSE_RETRIES, move |attempt, _| {
            let counter = Arc::clone(&attempts_cloned);
            async move {
                counter.fetch_add(1, Ordering::SeqCst);
                if attempt < 2 {
                    Ok("{ invalid json".to_string())
                } else {
                    Ok(r#"{"entities":[],"predicates":[],"assertions":[],"ambiguities":[]}"#
                        .to_string())
                }
            }
        })
        .await;

        assert!(result.is_ok());
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn test_json_parse_retry_fails_after_max_retries() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_cloned = Arc::clone(&attempts);

        let result = extract_with_json_retry(MAX_JSON_PARSE_RETRIES, move |_, _| {
            let counter = Arc::clone(&attempts_cloned);
            async move {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok("not json at all".to_string())
            }
        })
        .await;

        assert!(result.is_err());
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn test_derive_ollama_tags_url_and_best_model_selection() {
        assert_eq!(
            derive_ollama_tags_url("http://localhost:11434/v1/chat/completions"),
            "http://localhost:11434/api/tags"
        );

        let models = vec![
            LocalModelInfo {
                name: "qwen3.8:27b".to_string(),
                size_bytes: 18_000_000_000,
                parameter_size: Some("27B".to_string()),
            },
            LocalModelInfo {
                name: "qwen2.5-coder:7b".to_string(),
                size_bytes: 4_700_000_000,
                parameter_size: Some("7B".to_string()),
            },
        ];
        assert_eq!(
            pick_best_default_model(&models),
            Some("qwen2.5-coder:7b".to_string())
        );
    }
}
