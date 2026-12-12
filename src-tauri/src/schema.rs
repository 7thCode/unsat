use serde::{Deserialize, Serialize};

/// 述語定義（名前とアリティ）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PredicateDef {
    pub name: String,
    pub arity: usize,
    #[serde(default)]
    pub description: Option<String>,
}

/// Phase 2 以降の互換用型エイリアス
pub type PredicateDecl = PredicateDef;

/// 再帰的な一階述語論理ASTノード
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type")]
pub enum FormulaNode {
    ForAll {
        vars: Vec<String>,
        body: Box<FormulaNode>,
    },
    Exists {
        vars: Vec<String>,
        body: Box<FormulaNode>,
    },
    Implies {
        premise: Box<FormulaNode>,
        conclusion: Box<FormulaNode>,
    },
    And {
        operands: Vec<FormulaNode>,
    },
    Or {
        operands: Vec<FormulaNode>,
    },
    Not {
        operand: Box<FormulaNode>,
    },
    PredicateCall {
        name: String,
        args: Vec<String>,
    },
}

/// 論理検証対象の発言・前提（アサーション）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Assertion {
    pub id: String,
    pub text: String,
    pub formula: FormulaNode,
    #[serde(default)]
    pub is_implicit_assumption: bool,
}

/// Phase 2 以降の互換用型エイリアス
pub type AssertionItem = Assertion;

/// 発言行為（Speech Act）の分類
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum SpeechAct {
    /// 政策方針・事実陳述・将来予測・価値判断など実質的な主張
    #[default]
    Claim,
    /// 情報要求・質問
    Question,
    /// 用語定義の確認・曖昧さの指摘・追及
    ClarificationRequest,
    /// 純粋な挨拶・自己紹介・議事進行のみ
    Procedural,
}

/// 曖昧性の種別
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AmbiguityCategory {
    /// 単語に複数の意味がある
    Lexical,
    /// 対象範囲・定義の境界が不明確
    Scope,
    /// 数値・評価基準・程度が不明確
    Quantitative,
    /// 指示対象が特定できない
    Referential,
    /// 根拠・証拠が不足している
    Epistemic,
    /// その他
    #[default]
    #[serde(other)]
    Other,
}

/// 曖昧性に対する発言者の役割
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AmbiguityRole {
    /// 発言者自身が曖昧な表現・未定義概念を持ち込んだ
    #[default]
    Introduced,
    /// 既存の曖昧な概念を前提として参照した
    Referenced,
    /// 相手や議論中の曖昧さ・定義不足を指摘・追及した（減点対象外）
    Challenged,
    /// 複数の解釈・定義の存在を説明したが確定はしていない（減点対象外）
    Explained,
    /// 曖昧な定義を明確化・解消した（減点対象外）
    Resolved,
}

/// 構造化された曖昧性アイテム（意味的重複排除・帰属分離・原文根拠追跡用）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StructuredAmbiguity {
    pub term: String,
    #[serde(default)]
    pub category: AmbiguityCategory,
    #[serde(default)]
    pub role: AmbiguityRole,
    pub description: String,
    #[serde(default)]
    pub evidence: String,
}

/// Z3検証エンジンへの入力ペイロード
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct VerificationPayload {
    #[serde(default)]
    pub speech_act: SpeechAct,
    #[serde(default)]
    pub entities: Vec<String>,
    #[serde(default)]
    pub predicates: Vec<PredicateDef>,
    #[serde(default)]
    pub assertions: Vec<Assertion>,
    #[serde(default)]
    pub ambiguities: Vec<String>,
    #[serde(default)]
    pub structured_ambiguities: Vec<StructuredAmbiguity>,
}

/// 検証ステータス（ポリグラフ信号）
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PolygraphStatus {
    /// 矛盾なし・曖昧さなし
    Green,
    /// 矛盾なしだが曖昧さが残る（または判定不能）
    Yellow,
    /// 明示的発言のみでは無矛盾だが、暗黙の前提を有効化すると矛盾
    Orange,
    /// 明示的発言のみで矛盾が発生
    Red,
}

/// Z3検証エンジンの判定結果レポート
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VerificationReport {
    pub status: PolygraphStatus,
    pub summary: String,
    pub conflicting_ids: Vec<String>,
    pub conflicting_texts: Vec<String>,
    pub model_dump: Option<String>,
    pub ambiguities: Vec<String>,
}
