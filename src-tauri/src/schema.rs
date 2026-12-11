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

/// Z3検証エンジンへの入力ペイロード
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VerificationPayload {
    #[serde(default)]
    pub entities: Vec<String>,
    #[serde(default)]
    pub predicates: Vec<PredicateDef>,
    #[serde(default)]
    pub assertions: Vec<Assertion>,
    #[serde(default)]
    pub ambiguities: Vec<String>,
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
