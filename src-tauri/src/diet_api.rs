use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::schema::{
    AssertionItem, PolygraphStatus, PredicateDecl, VerificationPayload, VerificationReport,
};
use crate::solver::LogicVerifier;

pub const DIET_API_SPEECH_URL: &str = "https://kokkai.ndl.go.jp/api/speech";
pub const DEFAULT_MAX_RECORDS: u32 = 20;
pub const MAX_ALLOWED_RECORDS: u32 = 100;
pub const DEFAULT_SPEECH_MAX_CHARS: usize = 1200;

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
}

/// 1発言ごとの検証結果
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DietSpeechAnalysisResult {
    pub speech: DietSpeech,
    pub report: Option<VerificationReport>,
    pub assertions: Vec<AssertionItem>,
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
#[derive(Default)]
pub struct BatchVerificationContext {
    pub assertions: Vec<AssertionItem>,
    pub predicates: Vec<PredicateDecl>,
    pub ambiguities: Vec<String>,
}

impl BatchVerificationContext {
    pub fn verify_next(
        &mut self,
        new_payload: VerificationPayload,
        strict_mode: bool,
        accumulate_history: bool,
    ) -> Result<(VerificationReport, Vec<AssertionItem>), String> {
        if !accumulate_history {
            let report = LogicVerifier::verify(&new_payload, strict_mode)?;
            return Ok((report, new_payload.assertions));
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

        let mut merged_ambiguities = self.ambiguities.clone();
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
        };

        let report = LogicVerifier::verify(&merged_payload, strict_mode)?;

        self.predicates = merged_predicates;
        self.assertions.extend(deduplicated_new.clone());
        self.ambiguities = merged_ambiguities;

        Ok((report, deduplicated_new))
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
            });
        speaker_entry.total += 1;

        let meeting_key = (res.speech.date.clone(), res.speech.issue_id.clone());
        let meeting_entry = meeting_map.entry(meeting_key).or_insert_with(|| MeetingStats {
            issue_id: res.speech.issue_id.clone(),
            date: res.speech.date.clone(),
            name_of_house: res.speech.name_of_house.clone(),
            name_of_meeting: res.speech.name_of_meeting.clone(),
            issue: res.speech.issue.clone(),
            meeting_url: res.speech.meeting_url.clone(),
            total: 0,
            counts: StatusCounts::default(),
            conflict_count: 0,
        });
        meeting_entry.total += 1;

        if let Some(report) = &res.report {
            total_counts.record(report.status);
            speaker_entry.counts.record(report.status);
            meeting_entry.counts.record(report.status);

            if !report.conflicting_ids.is_empty() {
                speaker_entry.conflict_count += 1;
                meeting_entry.conflict_count += 1;
            }
            speaker_entry.ambiguity_count += report.ambiguities.len();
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
                report: Some(VerificationReport {
                    status: PolygraphStatus::Red,
                    summary: "矛盾検出".to_string(),
                    conflicting_ids: vec!["A1".to_string(), "A2".to_string()],
                    conflicting_texts: vec![],
                    model_dump: None,
                    ambiguities: vec!["適切に".to_string()],
                }),
                assertions: vec![],
                error: None,
            },
            DietSpeechAnalysisResult {
                speech: s2,
                report: Some(VerificationReport {
                    status: PolygraphStatus::Yellow,
                    summary: "曖昧".to_string(),
                    conflicting_ids: vec![],
                    conflicting_texts: vec![],
                    model_dump: None,
                    ambiguities: vec!["総合的に判断".to_string(), "丁寧に説明".to_string()],
                }),
                assertions: vec![],
                error: None,
            },
            DietSpeechAnalysisResult {
                speech: s3,
                report: Some(VerificationReport {
                    status: PolygraphStatus::Green,
                    summary: "無矛盾".to_string(),
                    conflicting_ids: vec![],
                    conflicting_texts: vec![],
                    model_dump: None,
                    ambiguities: vec![],
                }),
                assertions: vec![],
                error: None,
            },
        ];

        let summary = aggregate_diet_stats(3, false, results);
        assert_eq!(summary.total_analyzed, 3);
        assert_eq!(summary.counts.red, 1);
        assert_eq!(summary.counts.yellow, 1);
        assert_eq!(summary.counts.green, 1);
        assert_eq!(summary.speaker_stats.len(), 2);
        assert_eq!(summary.speaker_stats[0].speaker, "山田太郎");
        assert_eq!(summary.speaker_stats[0].conflict_count, 1);
        assert_eq!(summary.speaker_stats[0].ambiguity_count, 3);
        assert_eq!(summary.meeting_stats.len(), 2);
        assert_eq!(summary.meeting_stats[0].issue_id, "ISSUE-2");
        assert_eq!(summary.meeting_stats[1].issue_id, "ISSUE-1");
        assert_eq!(summary.meeting_stats[1].conflict_count, 1);
    }
}
