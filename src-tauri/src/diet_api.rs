use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::schema::{
    AmbiguityCategory, AmbiguityRole, AssertionItem, PolygraphStatus, PredicateDecl, SpeechAct,
    StructuredAmbiguity, VerificationPayload, VerificationReport,
};
use crate::solver::LogicVerifier;

pub const DIET_API_SPEECH_URL: &str = "https://kokkai.ndl.go.jp/api/speech";
pub const DEFAULT_MAX_RECORDS: u32 = 20;
pub const MAX_ALLOWED_RECORDS: u32 = 100;
pub const DEFAULT_SPEECH_MAX_CHARS: usize = 900;

/// 国会会議録検索クエリ
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DietSearchQuery {
    #[serde(default)]
    pub any: String,
    #[serde(default)]
    pub speaker: String,
    #[serde(default)]
    pub name_of_house: String,
    #[serde(default)]
    pub name_of_meeting: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub until: String,
    #[serde(default)]
    pub maximum_records: Option<u32>,
    #[serde(default)]
    pub start_record: Option<u32>,
}

/// 国会会議録 1発言レコード
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DietSpeech {
    pub speech_id: String,
    pub issue_id: String,
    pub session: Option<u32>,
    pub name_of_house: String,
    pub name_of_meeting: String,
    pub issue: String,
    pub date: String,
    pub speech_order: u32,
    pub speaker: String,
    pub speaker_group: Option<String>,
    pub speaker_position: Option<String>,
    pub speech: String,
    pub speech_url: String,
    pub meeting_url: String,
}

/// 検索レスポンス（フロントエンド返却用）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DietSearchResponse {
    pub total_records: u32,
    pub returned_records: u32,
    pub start_record: u32,
    pub next_record_position: Option<u32>,
    pub speeches: Vec<DietSpeech>,
}

/// 4段階ステータス集計
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StatusCounts {
    pub green: usize,
    pub yellow: usize,
    pub orange: usize,
    pub red: usize,
    pub not_applicable: usize,
    pub errors: usize,
}

impl StatusCounts {
    pub fn record(&mut self, status: PolygraphStatus) {
        match status {
            PolygraphStatus::Green => self.green += 1,
            PolygraphStatus::Yellow => self.yellow += 1,
            PolygraphStatus::Orange => self.orange += 1,
            PolygraphStatus::Red => self.red += 1,
        }
    }
}

/// 会議単位で意味的にユニーク管理される曖昧事項（導入者・指摘者・説明者・解消者を分離）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MeetingAmbiguity {
    pub id: String,
    pub term: String,
    pub category: AmbiguityCategory,
    pub text: String,
    pub first_observed_at: u32,
    pub introduced_by: Vec<String>,
    pub challenged_by: Vec<String>,
    pub explained_by: Vec<String>,
    pub resolved_by: Vec<String>,
    pub references: Vec<u32>,
    pub status: String,
}

/// 発言者別統計
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerStats {
    pub speaker: String,
    pub speaker_group: Option<String>,
    pub total: usize,
    pub counts: StatusCounts,
    pub conflict_count: usize,
    pub ambiguity_count: usize,
    pub challenged_count: usize,
}

/// 会議（スレッド）別統計
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MeetingStats {
    pub issue_id: String,
    pub date: String,
    pub name_of_house: String,
    pub name_of_meeting: String,
    pub issue: String,
    pub meeting_url: String,
    pub total: usize,
    pub counts: StatusCounts,
    pub conflict_count: usize,
    pub unique_ambiguities: Vec<MeetingAmbiguity>,
}

/// 1発言ごとの検証結果
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DietSpeechAnalysisResult {
    pub speech: DietSpeech,
    #[serde(default)]
    pub speech_act: SpeechAct,
    pub report: Option<VerificationReport>,
    pub assertions: Vec<AssertionItem>,
    #[serde(default)]
    pub structured_ambiguities: Vec<StructuredAmbiguity>,
    #[serde(default)]
    pub not_applicable: bool,
    pub error: Option<String>,
}

/// バッチ検証の最終サマリー
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DietAnalysisSummary {
    pub total_requested: usize,
    pub total_analyzed: usize,
    pub cancelled: bool,
    pub counts: StatusCounts,
    pub speaker_stats: Vec<SpeakerStats>,
    pub meeting_stats: Vec<MeetingStats>,
    pub results: Vec<DietSpeechAnalysisResult>,
}

/// リアルタイム進捗イベント
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DietAnalysisProgressEvent {
    pub completed: usize,
    pub total: usize,
    pub latest_result: DietSpeechAnalysisResult,
    pub counts: StatusCounts,
}

// --- 国会会議録 API 生レスポンス用デシリアライズ構造体 ---

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDietApiResponse {
    #[serde(default)]
    number_of_records: u32,
    #[serde(default)]
    number_of_return: u32,
    #[serde(default)]
    start_record: u32,
    #[serde(default)]
    next_record_position: Option<u32>,
    #[serde(default)]
    speech_record: Vec<RawSpeechRecord>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    details: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSpeechRecord {
    #[serde(default, rename = "speechID")]
    speech_id: String,
    #[serde(default, rename = "issueID")]
    issue_id: String,
    #[serde(default)]
    session: Option<u32>,
    #[serde(default)]
    name_of_house: String,
    #[serde(default)]
    name_of_meeting: String,
    #[serde(default)]
    issue: String,
    #[serde(default)]
    date: String,
    #[serde(default)]
    speech_order: u32,
    #[serde(default)]
    speaker: String,
    #[serde(default)]
    speaker_group: Option<String>,
    #[serde(default)]
    speaker_position: Option<String>,
    #[serde(default)]
    speech: String,
    #[serde(default, rename = "speechURL")]
    speech_url: String,
    #[serde(default, rename = "meetingURL")]
    meeting_url: String,
}

/// クエリを検証し、APIパラメータのペア一覧を構築する
pub fn build_query_params(query: &DietSearchQuery) -> Result<Vec<(String, String)>, String> {
    let any = query.any.trim();
    let speaker = query.speaker.trim();
    let house = query.name_of_house.trim();
    let meeting = query.name_of_meeting.trim();
    let from = query.from.trim();
    let until = query.until.trim();

    if any.is_empty() && speaker.is_empty() && meeting.is_empty() && from.is_empty() && until.is_empty() {
        return Err(
            "検索条件（キーワード・発言者・会議名・期間のいずれか）を1つ以上入力してください"
                .to_string(),
        );
    }

    let max_records = query
        .maximum_records
        .unwrap_or(DEFAULT_MAX_RECORDS)
        .clamp(1, MAX_ALLOWED_RECORDS);
    let start_record = query.start_record.unwrap_or(1).max(1);

    let mut params = vec![
        ("recordPacking".to_string(), "json".to_string()),
        ("maximumRecords".to_string(), max_records.to_string()),
        ("startRecord".to_string(), start_record.to_string()),
    ];

    if !any.is_empty() {
        params.push(("any".to_string(), any.to_string()));
    }
    if !speaker.is_empty() {
        params.push(("speaker".to_string(), speaker.to_string()));
    }
    if !house.is_empty() {
        params.push(("nameOfHouse".to_string(), house.to_string()));
    }
    if !meeting.is_empty() {
        params.push(("nameOfMeeting".to_string(), meeting.to_string()));
    }
    if !from.is_empty() {
        params.push(("from".to_string(), from.to_string()));
    }
    if !until.is_empty() {
        params.push(("until".to_string(), until.to_string()));
    }

    Ok(params)
}

/// 国会会議録検索APIへ問い合わせて発言一覧を取得する
pub async fn search_diet_speeches(query: &DietSearchQuery) -> Result<DietSearchResponse, String> {
    let params = build_query_params(query)?;

    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent("UNSAT-LogicAnalyzer/0.1")
        .build()
        .map_err(|e| format!("HTTPクライアントの初期化に失敗しました: {e}"))?;

    let resp = client
        .get(DIET_API_SPEECH_URL)
        .query(&params)
        .send()
        .await
        .map_err(|e| format!("国会会議録APIへの接続に失敗しました: {e}"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("国会会議録APIがエラーを返しました ({status}): {body}"));
    }

    let raw: RawDietApiResponse = resp
        .json()
        .await
        .map_err(|e| format!("国会会議録APIレスポンスの解析に失敗しました: {e}"))?;

    if let Some(msg) = raw.message {
        let detail = if raw.details.is_empty() {
            String::new()
        } else {
            format!(" ({})", raw.details.join(", "))
        };
        return Err(format!("国会会議録APIエラー: {msg}{detail}"));
    }

    let speeches = raw
        .speech_record
        .into_iter()
        .enumerate()
        .map(|(idx, r)| {
            let issue_id = if r.issue_id.trim().is_empty() {
                format!("{}_{}_{}", r.date, r.name_of_meeting, r.issue)
            } else {
                r.issue_id
            };
            let speech_id = if r.speech_id.trim().is_empty() {
                format!("{issue_id}_order_{}_{idx}", r.speech_order)
            } else {
                r.speech_id
            };
            DietSpeech {
                speech_id,
                issue_id,
                session: r.session,
                name_of_house: r.name_of_house,
                name_of_meeting: r.name_of_meeting,
                issue: r.issue,
                date: r.date,
                speech_order: r.speech_order,
                speaker: if r.speaker.trim().is_empty() {
                    "不明".to_string()
                } else {
                    r.speaker
                },
                speaker_group: r.speaker_group.filter(|s| !s.trim().is_empty()),
                speaker_position: r.speaker_position.filter(|s| !s.trim().is_empty()),
                speech: r.speech,
                speech_url: r.speech_url,
                meeting_url: r.meeting_url,
            }
        })
        .collect();

    Ok(DietSearchResponse {
        total_records: raw.number_of_records,
        returned_records: raw.number_of_return,
        start_record: raw.start_record,
        next_record_position: raw.next_record_position,
        speeches,
    })
}

/// 国会会議録の発言テキストを LLM 入力向けに正規化・長さ調整する
pub fn normalize_diet_speech(speech: &DietSpeech, max_chars: usize) -> String {
    let cleaned_lines: Vec<&str> = speech
        .speech
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();

    let mut body = cleaned_lines.join("\n");

    // 冒頭の「○〇〇君　」「○〇〇国務大臣　」などの発言者プレフィックスを取り除く
    if let Some(rest) = body.strip_prefix('○') {
        if let Some(idx) = rest.find(|c: char| c == '　' || c == ' ' || c == '\n') {
            let after = rest[idx..].trim_start_matches(|c: char| c == '　' || c == ' ' || c == '\n');
            if !after.is_empty() {
                body = after.to_string();
            }
        }
    }

    let chars: Vec<char> = body.chars().collect();
    if chars.len() > max_chars && max_chars > 0 {
        let truncated: String = chars[..max_chars].iter().collect();
        // できるだけ直近の句点「。」で綺麗に切る（UTF-8文字境界を安全に計算）
        if let Some(pos) = truncated.rfind('。') {
            if pos >= truncated.len() / 2 {
                let end = pos + '。'.len_utf8();
                body = truncated[..end].to_string();
            } else {
                body = format!("{truncated}…");
            }
        } else {
            body = format!("{truncated}…");
        }
    }

    format!(
        "【{} {} {} / 発言者: {}】\n{}",
        speech.date, speech.name_of_house, speech.name_of_meeting, speech.speaker, body
    )
}

/// バッチ検証用の独立した履歴コンテキスト（メイン画面の履歴を汚さない）
///
/// 重要: 論理アサーションと述語は会議内／横断で累積して矛盾を検出するが、
/// 曖昧性（`ambiguities`）は発言単位の帰属を保つため後続発言へ伝播させない。
#[derive(Default)]
pub struct BatchVerificationContext {
    pub assertions: Vec<AssertionItem>,
    pub predicates: Vec<PredicateDecl>,
}

/// 単一発言の検証結果（`not_applicable` は挨拶・進行など実質的主張がない発言）
pub struct BatchStepOutcome {
    pub speech_act: SpeechAct,
    pub report: VerificationReport,
    pub extracted_assertions: Vec<AssertionItem>,
    pub structured_ambiguities: Vec<StructuredAmbiguity>,
    pub not_applicable: bool,
}

/// 曖昧性の対象用語を意味的重複排除向けに正規化する
pub fn normalize_ambiguity_term(raw: &str) -> String {
    let mut s = raw
        .trim()
        .replace(['　', ' ', '「', '」', '『', '』', '（', '）', '(', ')', '。', '.', '、', ','], "");
    for suffix in [
        "の具体的な定義が明確になっていない",
        "の具体的な定義が不明確です",
        "の具体的な定義が不明確",
        "の具体的な定義",
        "の定義が不明確です",
        "の定義が不明確",
        "の定義が明確になっていない",
        "の定義",
        "が不明確です",
        "が不明確",
        "が明確になっていない",
        "が曖昧です",
        "が曖昧",
        "について",
        "に関して",
        "等",
    ] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            if !stripped.is_empty() {
                s = stripped.to_string();
            }
        }
    }
    s
}

/// 照合用に空白・改行・句読点を除去し、全角英数字を半角へ正規化する
fn normalize_for_grounding(s: &str) -> String {
    s.chars()
        .filter_map(|c| {
            if c.is_whitespace() || matches!(c, '、' | '。' | '「' | '」' | '『' | '』' | '（' | '）' | '(' | ')' | ',' | '.') {
                return None;
            }
            // 全角英数字（Ａ-Ｚ, ａ-ｚ, ０-９）を半角へ変換
            let code = c as u32;
            if (0xFF01..=0xFF5E).contains(&code) {
                char::from_u32(code - 0xFEE0).map(|ch| ch.to_ascii_lowercase())
            } else {
                Some(c.to_ascii_lowercase())
            }
        })
        .collect()
}

/// 曖昧性アイテムが当該発言の原文に追跡可能な根拠を持つか機械的に検証する。
/// 原文が空（単体テスト等で原文未指定）の場合は通す。
pub fn is_ambiguity_grounded_in_source(amb: &StructuredAmbiguity, source_speech: &str) -> bool {
    let norm_source = normalize_for_grounding(source_speech);
    if norm_source.is_empty() {
        return true;
    }

    let norm_evidence = normalize_for_grounding(&amb.evidence);
    if norm_evidence.chars().count() >= 2 && norm_source.contains(&norm_evidence) {
        return true;
    }

    let norm_term = normalize_for_grounding(&amb.term);
    if norm_term.chars().count() >= 2 && norm_source.contains(&norm_term) {
        return true;
    }

    false
}

/// ペイロードから構造化曖昧性リストを正規化・原文照合して取得する（旧 `ambiguities` 配列からのフォールバック対応）
fn extract_structured_ambiguities(
    payload: &VerificationPayload,
    source_speech: &str,
) -> Vec<StructuredAmbiguity> {
    let mut result: Vec<StructuredAmbiguity> = Vec::new();
    let mut seen_keys: HashSet<(String, AmbiguityCategory)> = HashSet::new();

    for item in &payload.structured_ambiguities {
        let desc = item.description.trim();
        let raw_term = if item.term.trim().is_empty() {
            desc
        } else {
            item.term.trim()
        };
        if raw_term.is_empty() && desc.is_empty() {
            continue;
        }
        let norm_term = normalize_ambiguity_term(raw_term);
        let candidate = StructuredAmbiguity {
            term: if norm_term.is_empty() {
                raw_term.to_string()
            } else {
                norm_term.clone()
            },
            category: item.category,
            role: item.role,
            description: if desc.is_empty() {
                raw_term.to_string()
            } else {
                desc.to_string()
            },
            evidence: item.evidence.trim().to_string(),
        };
        if !is_ambiguity_grounded_in_source(&candidate, source_speech) {
            continue;
        }
        let key = (candidate.term.clone(), candidate.category);
        if seen_keys.insert(key) {
            result.push(candidate);
        }
    }

    // LLM が構造化配列を返さず旧 ambiguities 配列のみ返した場合のフォールバック
    if result.is_empty() {
        for amb in &payload.ambiguities {
            let trimmed = amb.trim();
            if trimmed.is_empty() {
                continue;
            }
            let norm_term = normalize_ambiguity_term(trimmed);
            let candidate = StructuredAmbiguity {
                term: if norm_term.is_empty() {
                    trimmed.to_string()
                } else {
                    norm_term.clone()
                },
                category: AmbiguityCategory::Other,
                role: AmbiguityRole::Introduced,
                description: trimmed.to_string(),
                evidence: String::new(),
            };
            if !is_ambiguity_grounded_in_source(&candidate, source_speech) {
                continue;
            }
            let key = (candidate.term.clone(), candidate.category);
            if seen_keys.insert(key) {
                result.push(candidate);
            }
        }
    }

    result
}

impl BatchVerificationContext {
    pub fn verify_next(
        &mut self,
        new_payload: VerificationPayload,
        source_speech: &str,
        strict_mode: bool,
        accumulate_history: bool,
    ) -> Result<BatchStepOutcome, String> {
        let speech_act = new_payload.speech_act;
        let structured_ambiguities = extract_structured_ambiguities(&new_payload, source_speech);

        // 重要: 発言者自身の減点対象（Yellow要因）にするのは INTRODUCED / REFERENCED のみ。
        // CHALLENGED（指摘・追及）、EXPLAINED（複数解釈の説明）、RESOLVED（解消）は減点対象にしない。
        let attributable_ambiguities: Vec<String> = structured_ambiguities
            .iter()
            .filter(|a| matches!(a.role, AmbiguityRole::Introduced | AmbiguityRole::Referenced))
            .map(|a| a.description.clone())
            .collect();

        // 実質的な明示的主張が 0 件かつ構造化曖昧さも 0 件、または Procedural のみなら「検証対象外」
        let has_explicit_claim = new_payload
            .assertions
            .iter()
            .any(|a| !a.is_implicit_assumption);
        if (speech_act == SpeechAct::Procedural && !has_explicit_claim)
            || (!has_explicit_claim && structured_ambiguities.is_empty())
        {
            return Ok(BatchStepOutcome {
                speech_act,
                report: VerificationReport {
                    status: PolygraphStatus::Green,
                    summary: "検証対象外（挨拶・進行など実質的な論理主張が抽出されませんでした）"
                        .to_string(),
                    conflicting_ids: Vec::new(),
                    conflicting_texts: Vec::new(),
                    model_dump: None,
                    ambiguities: Vec::new(),
                },
                extracted_assertions: Vec::new(),
                structured_ambiguities,
                not_applicable: true,
            });
        }

        if !accumulate_history {
            let single_payload = VerificationPayload {
                speech_act,
                entities: new_payload.entities,
                predicates: new_payload.predicates,
                assertions: new_payload.assertions.clone(),
                ambiguities: attributable_ambiguities,
                structured_ambiguities: Vec::new(),
            };
            let report = LogicVerifier::verify(&single_payload, strict_mode)?;
            return Ok(BatchStepOutcome {
                speech_act,
                report,
                extracted_assertions: new_payload.assertions,
                structured_ambiguities,
                not_applicable: false,
            });
        }

        let mut merged_predicates = self.predicates.clone();
        let mut existing_pred_names: HashSet<String> =
            merged_predicates.iter().map(|p| p.name.clone()).collect();
        for pred in &new_payload.predicates {
            if existing_pred_names.insert(pred.name.clone()) {
                merged_predicates.push(pred.clone());
            }
        }

        let mut merged_assertions = self.assertions.clone();
        let mut existing_ids: HashSet<String> =
            merged_assertions.iter().map(|a| a.id.clone()).collect();
        let existing_texts: HashSet<String> = merged_assertions
            .iter()
            .map(|a| a.text.trim().to_string())
            .collect();
        let mut deduplicated_new = Vec::with_capacity(new_payload.assertions.len());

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
            deduplicated_new.push(item.clone());
            merged_assertions.push(item);
        }

        // 重要: ambiguities は当該発言自身が持ち込んだ/参照したもののみを渡し、
        // 過去発言の曖昧さや CHALLENGED/RESOLVED は伝播・減点させない
        let merged_payload = VerificationPayload {
            speech_act,
            entities: new_payload.entities,
            predicates: merged_predicates.clone(),
            assertions: merged_assertions,
            ambiguities: attributable_ambiguities,
            structured_ambiguities: Vec::new(),
        };

        let report = LogicVerifier::verify(&merged_payload, strict_mode)?;

        self.predicates = merged_predicates;
        self.assertions.extend(deduplicated_new.clone());

        Ok(BatchStepOutcome {
            speech_act,
            report,
            extracted_assertions: deduplicated_new,
            structured_ambiguities,
            not_applicable: false,
        })
    }
}

/// 検証結果一覧から全体・発言者別・会議（スレッド）別の統計を集計する
pub fn aggregate_diet_stats(
    total_requested: usize,
    cancelled: bool,
    results: Vec<DietSpeechAnalysisResult>,
) -> DietAnalysisSummary {
    let mut total_counts = StatusCounts::default();
    let mut speaker_map: HashMap<String, SpeakerStats> = HashMap::new();
    let mut meeting_map: BTreeMap<(String, String), MeetingStats> = BTreeMap::new();
    // 会議ごとの意味的ユニーク曖昧事項のインデックス管理: (meeting_key -> ((norm_term, category) -> vec_idx))
    let mut meeting_amb_index: HashMap<(String, String), HashMap<(String, AmbiguityCategory), usize>> =
        HashMap::new();

    for res in &results {
        let speaker_entry = speaker_map
            .entry(res.speech.speaker.clone())
            .or_insert_with(|| SpeakerStats {
                speaker: res.speech.speaker.clone(),
                speaker_group: res.speech.speaker_group.clone(),
                total: 0,
                counts: StatusCounts::default(),
                conflict_count: 0,
                ambiguity_count: 0,
                challenged_count: 0,
            });
        speaker_entry.total += 1;

        let meeting_key = (res.speech.date.clone(), res.speech.issue_id.clone());
        let meeting_entry = meeting_map.entry(meeting_key.clone()).or_insert_with(|| {
            MeetingStats {
                issue_id: res.speech.issue_id.clone(),
                date: res.speech.date.clone(),
                name_of_house: res.speech.name_of_house.clone(),
                name_of_meeting: res.speech.name_of_meeting.clone(),
                issue: res.speech.issue.clone(),
                meeting_url: res.speech.meeting_url.clone(),
                total: 0,
                counts: StatusCounts::default(),
                conflict_count: 0,
                unique_ambiguities: Vec::new(),
            }
        });
        meeting_entry.total += 1;

        if res.not_applicable {
            total_counts.not_applicable += 1;
            speaker_entry.counts.not_applicable += 1;
            meeting_entry.counts.not_applicable += 1;
            continue;
        }

        if let Some(report) = &res.report {
            total_counts.record(report.status);
            speaker_entry.counts.record(report.status);
            meeting_entry.counts.record(report.status);

            if !report.conflicting_ids.is_empty() {
                speaker_entry.conflict_count += 1;
                meeting_entry.conflict_count += 1;
            }
            speaker_entry.ambiguity_count += report.ambiguities.len();

            // 構造化曖昧性（ない場合は report.ambiguities からフォールバック）を会議単位で意味統合
            let items_to_record: Vec<StructuredAmbiguity> = if !res.structured_ambiguities.is_empty() {
                res.structured_ambiguities.clone()
            } else {
                report
                    .ambiguities
                    .iter()
                    .map(|t| StructuredAmbiguity {
                        term: normalize_ambiguity_term(t),
                        category: AmbiguityCategory::Other,
                        role: AmbiguityRole::Introduced,
                        description: t.clone(),
                        evidence: String::new(),
                    })
                    .collect()
            };

            let amb_idx_map = meeting_amb_index.entry(meeting_key).or_default();
            for amb in items_to_record {
                if amb.role == AmbiguityRole::Challenged {
                    speaker_entry.challenged_count += 1;
                }
                let norm_term = normalize_ambiguity_term(&amb.term);
                if norm_term.is_empty() {
                    continue;
                }
                let key = (norm_term.clone(), amb.category);
                let idx = if let Some(&existing_idx) = amb_idx_map.get(&key) {
                    existing_idx
                } else {
                    let next_idx = meeting_entry.unique_ambiguities.len();
                    amb_idx_map.insert(key, next_idx);
                    meeting_entry.unique_ambiguities.push(MeetingAmbiguity {
                        id: format!("AMB-{:03}", next_idx + 1),
                        term: norm_term,
                        category: amb.category,
                        text: amb.description.clone(),
                        first_observed_at: res.speech.speech_order,
                        introduced_by: Vec::new(),
                        challenged_by: Vec::new(),
                        explained_by: Vec::new(),
                        resolved_by: Vec::new(),
                        references: Vec::new(),
                        status: "UNRESOLVED".to_string(),
                    });
                    next_idx
                };

                let target = &mut meeting_entry.unique_ambiguities[idx];
                if !target.references.contains(&res.speech.speech_order) {
                    target.references.push(res.speech.speech_order);
                }
                let sp_name = &res.speech.speaker;
                match amb.role {
                    AmbiguityRole::Introduced | AmbiguityRole::Referenced => {
                        if !target.introduced_by.contains(sp_name) {
                            target.introduced_by.push(sp_name.clone());
                        }
                    }
                    AmbiguityRole::Challenged => {
                        if !target.challenged_by.contains(sp_name) {
                            target.challenged_by.push(sp_name.clone());
                        }
                    }
                    AmbiguityRole::Explained => {
                        if !target.explained_by.contains(sp_name) {
                            target.explained_by.push(sp_name.clone());
                        }
                    }
                    AmbiguityRole::Resolved => {
                        if !target.resolved_by.contains(sp_name) {
                            target.resolved_by.push(sp_name.clone());
                        }
                        target.status = "RESOLVED".to_string();
                    }
                }
            }
        } else {
            total_counts.errors += 1;
            speaker_entry.counts.errors += 1;
            meeting_entry.counts.errors += 1;
        }
    }

    let mut speaker_stats: Vec<SpeakerStats> = speaker_map.into_values().collect();
    speaker_stats.sort_by(|a, b| {
        b.counts
            .red
            .cmp(&a.counts.red)
            .then_with(|| b.counts.orange.cmp(&a.counts.orange))
            .then_with(|| b.total.cmp(&a.total))
            .then_with(|| a.speaker.cmp(&b.speaker))
    });

    let meeting_stats: Vec<MeetingStats> = meeting_map.into_values().rev().collect();

    DietAnalysisSummary {
        total_requested,
        total_analyzed: results.len(),
        cancelled,
        counts: total_counts,
        speaker_stats,
        meeting_stats,
        results,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_speech(id: &str, issue_id: &str, date: &str, speaker: &str, text: &str) -> DietSpeech {
        DietSpeech {
            speech_id: id.to_string(),
            issue_id: issue_id.to_string(),
            session: Some(213),
            name_of_house: "衆議院".to_string(),
            name_of_meeting: "予算委員会".to_string(),
            issue: "第1号".to_string(),
            date: date.to_string(),
            speech_order: 1,
            speaker: speaker.to_string(),
            speaker_group: Some("自由民主党".to_string()),
            speaker_position: Some("内閣総理大臣".to_string()),
            speech: text.to_string(),
            speech_url: format!("https://kokkai.ndl.go.jp/txt/{id}"),
            meeting_url: format!("https://kokkai.ndl.go.jp/txt/{issue_id}"),
        }
    }

    #[test]
    fn test_build_query_params_requires_at_least_one_filter() {
        let empty = DietSearchQuery {
            any: "  ".to_string(),
            speaker: "".to_string(),
            name_of_house: "".to_string(),
            name_of_meeting: "".to_string(),
            from: "".to_string(),
            until: "".to_string(),
            maximum_records: None,
            start_record: None,
        };
        assert!(build_query_params(&empty).is_err());

        let valid = DietSearchQuery {
            any: "減税".to_string(),
            speaker: "岸田".to_string(),
            name_of_house: "衆議院".to_string(),
            name_of_meeting: "予算委員会".to_string(),
            from: "2024-01-01".to_string(),
            until: "2024-12-31".to_string(),
            maximum_records: Some(200),
            start_record: Some(0),
        };
        let params = build_query_params(&valid).expect("valid query should build");
        assert!(params.contains(&("recordPacking".to_string(), "json".to_string())));
        assert!(params.contains(&("maximumRecords".to_string(), "100".to_string())));
        assert!(params.contains(&("startRecord".to_string(), "1".to_string())));
        assert!(params.contains(&("any".to_string(), "減税".to_string())));
        assert!(params.contains(&("speaker".to_string(), "岸田".to_string())));
    }

    #[test]
    fn test_normalize_diet_speech_strips_prefix_and_truncates() {
        let speech = sample_speech(
            "S1",
            "I1",
            "2024-02-01",
            "山田太郎",
            "○山田太郎君　減税は行いません。しかし負担は軽減します。",
        );
        let normalized = normalize_diet_speech(&speech, 200);
        assert!(normalized.contains("発言者: 山田太郎"));
        assert!(normalized.contains("減税は行いません。しかし負担は軽減します。"));
        assert!(!normalized.contains("○山田太郎君"));

        // 長文の日本語テキストが句点「。」のUTF-8境界でパニックせず切り詰められること
        let long_text = format!(
            "○山田太郎君　{}最後の文です。",
            "これは国会での長い質疑応答のテスト文です。".repeat(80)
        );
        let long_speech = sample_speech("S2", "I1", "2024-02-01", "山田太郎", &long_text);
        let truncated = normalize_diet_speech(&long_speech, DEFAULT_SPEECH_MAX_CHARS);
        assert!(truncated.ends_with('。'));
        assert!(truncated.chars().count() <= DEFAULT_SPEECH_MAX_CHARS + 64);
    }

    #[test]
    fn test_raw_diet_api_deserializes_speech_id_and_issue_id() {
        let raw_json = r#"{
            "numberOfRecords": 1,
            "numberOfReturn": 1,
            "startRecord": 1,
            "speechRecord": [
                {
                    "speechID": "121305261X00120240201_005",
                    "issueID": "121305261X00120240201",
                    "session": 213,
                    "nameOfHouse": "衆議院",
                    "nameOfMeeting": "予算委員会",
                    "issue": "第1号",
                    "date": "2024-02-01",
                    "speechOrder": 5,
                    "speaker": "山田太郎",
                    "speakerGroup": "自由民主党",
                    "speakerPosition": "内閣総理大臣",
                    "speech": "○山田太郎君　テスト発言です。",
                    "speechURL": "https://kokkai.ndl.go.jp/txt/121305261X00120240201/5",
                    "meetingURL": "https://kokkai.ndl.go.jp/txt/121305261X00120240201"
                }
            ]
        }"#;
        let parsed: RawDietApiResponse =
            serde_json::from_str(raw_json).expect("should deserialize API response");
        assert_eq!(parsed.speech_record.len(), 1);
        assert_eq!(parsed.speech_record[0].speech_id, "121305261X00120240201_005");
        assert_eq!(parsed.speech_record[0].issue_id, "121305261X00120240201");
        assert_eq!(
            parsed.speech_record[0].speech_url,
            "https://kokkai.ndl.go.jp/txt/121305261X00120240201/5"
        );
    }

    #[test]
    fn test_aggregate_diet_stats_by_speaker_and_meeting() {
        let s1 = sample_speech("S1", "ISSUE-1", "2024-02-01", "山田太郎", "発言1");
        let s2 = sample_speech("S2", "ISSUE-1", "2024-02-01", "山田太郎", "発言2");
        let s3 = sample_speech("S3", "ISSUE-2", "2024-03-01", "佐藤花子", "発言3");

        let results = vec![
            DietSpeechAnalysisResult {
                speech: s1,
                speech_act: SpeechAct::Claim,
                report: Some(VerificationReport {
                    status: PolygraphStatus::Red,
                    summary: "矛盾検出".to_string(),
                    conflicting_ids: vec!["A1".to_string(), "A2".to_string()],
                    conflicting_texts: vec![],
                    model_dump: None,
                    ambiguities: vec!["防衛費の具体的な定義が明確になっていない".to_string()],
                }),
                assertions: vec![],
                structured_ambiguities: vec![StructuredAmbiguity {
                    term: "防衛費の具体的な定義が明確になっていない".to_string(),
                    category: AmbiguityCategory::Scope,
                    role: AmbiguityRole::Introduced,
                    description: "防衛費の具体的な定義が明確になっていない".to_string(),
                    evidence: "防衛費".to_string(),
                }],
                not_applicable: false,
                error: None,
            },
            DietSpeechAnalysisResult {
                speech: s2,
                speech_act: SpeechAct::ClarificationRequest,
                report: Some(VerificationReport {
                    status: PolygraphStatus::Green,
                    summary: "矛盾なし".to_string(),
                    conflicting_ids: vec![],
                    conflicting_texts: vec![],
                    model_dump: None,
                    ambiguities: vec![],
                }),
                assertions: vec![],
                structured_ambiguities: vec![StructuredAmbiguity {
                    term: "防衛費の具体的な定義が不明確です。".to_string(),
                    category: AmbiguityCategory::Scope,
                    role: AmbiguityRole::Challenged,
                    description: "防衛費の具体的な定義が不明確です。".to_string(),
                    evidence: "防衛費".to_string(),
                }],
                not_applicable: false,
                error: None,
            },
            DietSpeechAnalysisResult {
                speech: s3,
                speech_act: SpeechAct::Claim,
                report: Some(VerificationReport {
                    status: PolygraphStatus::Green,
                    summary: "無矛盾".to_string(),
                    conflicting_ids: vec![],
                    conflicting_texts: vec![],
                    model_dump: None,
                    ambiguities: vec![],
                }),
                assertions: vec![],
                structured_ambiguities: vec![],
                not_applicable: false,
                error: None,
            },
        ];

        let summary = aggregate_diet_stats(3, false, results);
        assert_eq!(summary.total_analyzed, 3);
        assert_eq!(summary.counts.red, 1);
        assert_eq!(summary.counts.yellow, 0);
        assert_eq!(summary.counts.green, 2);
        assert_eq!(summary.counts.not_applicable, 0);
        assert_eq!(summary.speaker_stats.len(), 2);
        assert_eq!(summary.speaker_stats[0].speaker, "山田太郎");
        assert_eq!(summary.speaker_stats[0].conflict_count, 1);
        assert_eq!(summary.speaker_stats[0].ambiguity_count, 1);
        assert_eq!(summary.speaker_stats[0].challenged_count, 1);
        assert_eq!(summary.meeting_stats.len(), 2);
        assert_eq!(summary.meeting_stats[0].issue_id, "ISSUE-2");
        assert_eq!(summary.meeting_stats[1].issue_id, "ISSUE-1");
        assert_eq!(summary.meeting_stats[1].conflict_count, 1);
        // 表現揺れのある2件が正規化されて AMB-001 の1件に意味統合され、introduced_by / challenged_by が分離されること
        assert_eq!(summary.meeting_stats[1].unique_ambiguities.len(), 1);
        assert_eq!(summary.meeting_stats[1].unique_ambiguities[0].id, "AMB-001");
        assert_eq!(summary.meeting_stats[1].unique_ambiguities[0].term, "防衛費");
        assert_eq!(
            summary.meeting_stats[1].unique_ambiguities[0].introduced_by,
            vec!["山田太郎"]
        );
        assert_eq!(
            summary.meeting_stats[1].unique_ambiguities[0].challenged_by,
            vec!["山田太郎"]
        );
    }

    #[test]
    fn test_batch_context_does_not_propagate_ambiguities_and_handles_not_applicable() {
        use crate::schema::{FormulaNode, PredicateDef};

        let mut ctx = BatchVerificationContext::default();

        // 発言1: 挨拶のみ（Procedural / 明示的アサーション0件） -> not_applicable
        let greeting_payload = VerificationPayload {
            speech_act: SpeechAct::Procedural,
            ..Default::default()
        };
        let step1 = ctx
            .verify_next(greeting_payload, "おはようございます。", true, true)
            .expect("greeting step should succeed");
        assert!(step1.not_applicable);

        // 発言2: 防衛費の曖昧さを「指摘(CHALLENGED)」した質問者 -> 減点(Yellow)されず Green になること
        let challenged_payload = VerificationPayload {
            speech_act: SpeechAct::ClarificationRequest,
            entities: vec!["DefenseBudget".to_string()],
            predicates: vec![PredicateDef {
                name: "NeedsDefinition".to_string(),
                arity: 1,
                description: None,
            }],
            assertions: vec![AssertionItem {
                id: "S1".to_string(),
                text: "防衛費がどちらの経費を指すのか明確にすべきだ".to_string(),
                is_implicit_assumption: false,
                formula: FormulaNode::PredicateCall {
                    name: "NeedsDefinition".to_string(),
                    args: vec!["DefenseBudget".to_string()],
                },
            }],
            structured_ambiguities: vec![StructuredAmbiguity {
                term: "防衛費".to_string(),
                category: AmbiguityCategory::Scope,
                role: AmbiguityRole::Challenged,
                description: "防衛費の定義が未確定である点を追及".to_string(),
                evidence: "防衛費とおっしゃるときには".to_string(),
            }],
            ..Default::default()
        };
        let step_challenged = ctx
            .verify_next(
                challenged_payload,
                "財務省が防衛費とおっしゃるときにはどちらを指すのですか。",
                true,
                true,
            )
            .expect("challenged step should succeed");
        assert!(!step_challenged.not_applicable);
        assert_eq!(step_challenged.report.status, PolygraphStatus::Green);
        assert!(step_challenged.report.ambiguities.is_empty());
        assert_eq!(step_challenged.structured_ambiguities.len(), 1);

        // 発言3: 防衛費に関する曖昧発言（INTRODUCED） -> Yellow
        let ambiguous_payload = VerificationPayload {
            speech_act: SpeechAct::Claim,
            entities: vec!["DefenseBudget".to_string()],
            predicates: vec![PredicateDef {
                name: "IsExpanding".to_string(),
                arity: 1,
                description: None,
            }],
            assertions: vec![AssertionItem {
                id: "S1".to_string(),
                text: "防衛費は適切に拡充する".to_string(),
                is_implicit_assumption: false,
                formula: FormulaNode::PredicateCall {
                    name: "IsExpanding".to_string(),
                    args: vec!["DefenseBudget".to_string()],
                },
            }],
            structured_ambiguities: vec![StructuredAmbiguity {
                term: "防衛費".to_string(),
                category: AmbiguityCategory::Scope,
                role: AmbiguityRole::Introduced,
                description: "防衛費の定義が不明確".to_string(),
                evidence: "防衛費は適切に".to_string(),
            }],
            ..Default::default()
        };
        let step2 = ctx
            .verify_next(ambiguous_payload, "防衛費は適切に拡充する方針です。", true, true)
            .expect("ambiguous step should succeed");
        assert!(!step2.not_applicable);
        assert_eq!(step2.report.status, PolygraphStatus::Yellow);
        assert_eq!(step2.report.ambiguities, vec!["防衛費の定義が不明確"]);

        // 発言4: バングラデシュ発言に対してLLMが誤って「防衛費」の曖昧性を混入しても、
        // 原文根拠フィルタで自動棄却され Green になること
        let polluted_unrelated_payload = VerificationPayload {
            speech_act: SpeechAct::Claim,
            entities: vec!["Bangladesh".to_string()],
            predicates: vec![PredicateDef {
                name: "IsPartner".to_string(),
                arity: 1,
                description: None,
            }],
            assertions: vec![AssertionItem {
                id: "S1".to_string(),
                text: "バングラデシュはサプライチェーン分散のパートナーである".to_string(),
                is_implicit_assumption: false,
                formula: FormulaNode::PredicateCall {
                    name: "IsPartner".to_string(),
                    args: vec!["Bangladesh".to_string()],
                },
            }],
            structured_ambiguities: vec![StructuredAmbiguity {
                term: "防衛費".to_string(),
                category: AmbiguityCategory::Scope,
                role: AmbiguityRole::Challenged,
                description: "防衛力整備計画対象経費と安全保障関連経費のどちらを指すか未確定".to_string(),
                evidence: "防衛費".to_string(),
            }],
            ..Default::default()
        };
        let step3 = ctx
            .verify_next(
                polluted_unrelated_payload,
                "バングラデシュはサプライチェーン分散のパートナーになると思います。",
                true,
                true,
            )
            .expect("unrelated step should succeed");
        assert!(!step3.not_applicable);
        assert_eq!(step3.report.status, PolygraphStatus::Green);
        assert!(step3.report.ambiguities.is_empty());
        assert!(step3.structured_ambiguities.is_empty());
    }
}
