use std::collections::{HashMap, HashSet};

use z3::ast::{Ast, Bool, Dynamic};
use z3::{Config, Context, FuncDecl, Params, SatResult, Solver, Sort, Symbol};

use crate::schema::{
    Assertion, FormulaNode, PolygraphStatus, VerificationPayload, VerificationReport,
};

pub struct LogicVerifier;

enum CheckOutcome {
    Sat {
        model_dump: Option<String>,
    },
    Unsat {
        conflicting_ids: Vec<String>,
        conflicting_texts: Vec<String>,
    },
    Unknown {
        reason: Option<String>,
    },
}

impl LogicVerifier {
    /// ペイロードの論理整合性を Z3 SMT ソルバーで検証する。
    ///
    /// - `enable_implicit_assumptions == false`: 明示的発言（`is_implicit_assumption == false`）のみを検証。
    /// - `enable_implicit_assumptions == true`: まず明示的発言のみで検証し、無矛盾であれば暗黙の前提も含めて再検証。
    ///   暗黙の前提を有効化した時のみ矛盾する場合は `PolygraphStatus::Orange` を返す。
    pub fn verify(
        payload: &VerificationPayload,
        enable_implicit_assumptions: bool,
    ) -> Result<VerificationReport, String> {
        let explicit_assertions: Vec<&Assertion> = payload
            .assertions
            .iter()
            .filter(|a| !a.is_implicit_assumption)
            .collect();

        let explicit_outcome = Self::run_z3_check(payload, &explicit_assertions)?;

        if !enable_implicit_assumptions {
            return Ok(Self::build_report(
                explicit_outcome,
                false,
                &payload.ambiguities,
            ));
        }

        // 明示的発言のみで既に矛盾している場合は Red を返す
        if let CheckOutcome::Unsat { .. } = explicit_outcome {
            return Ok(Self::build_report(
                explicit_outcome,
                false,
                &payload.ambiguities,
            ));
        }

        let has_implicit = payload.assertions.iter().any(|a| a.is_implicit_assumption);
        if !has_implicit {
            return Ok(Self::build_report(
                explicit_outcome,
                false,
                &payload.ambiguities,
            ));
        }

        // 暗黙の前提も含めた全発言で再検証
        let all_assertions: Vec<&Assertion> = payload.assertions.iter().collect();
        let combined_outcome = Self::run_z3_check(payload, &all_assertions)?;
        Ok(Self::build_report(
            combined_outcome,
            true,
            &payload.ambiguities,
        ))
    }

    fn build_report(
        outcome: CheckOutcome,
        unsat_requires_implicit: bool,
        ambiguities: &[String],
    ) -> VerificationReport {
        match outcome {
            CheckOutcome::Unsat {
                conflicting_ids,
                conflicting_texts,
            } => {
                if unsat_requires_implicit {
                    VerificationReport {
                        status: PolygraphStatus::Orange,
                        summary: format!(
                            "暗黙の前提を含めた場合に論理矛盾を検出しました（衝突ID: {}）",
                            conflicting_ids.join(", ")
                        ),
                        conflicting_ids,
                        conflicting_texts,
                        model_dump: None,
                        ambiguities: ambiguities.to_vec(),
                    }
                } else {
                    VerificationReport {
                        status: PolygraphStatus::Red,
                        summary: format!(
                            "明示的な発言間で論理矛盾を検出しました（衝突ID: {}）",
                            conflicting_ids.join(", ")
                        ),
                        conflicting_ids,
                        conflicting_texts,
                        model_dump: None,
                        ambiguities: ambiguities.to_vec(),
                    }
                }
            }
            CheckOutcome::Sat { model_dump } => {
                if ambiguities.is_empty() {
                    VerificationReport {
                        status: PolygraphStatus::Green,
                        summary: "矛盾は検出されませんでした。".to_string(),
                        conflicting_ids: Vec::new(),
                        conflicting_texts: Vec::new(),
                        model_dump,
                        ambiguities: Vec::new(),
                    }
                } else {
                    VerificationReport {
                        status: PolygraphStatus::Yellow,
                        summary: format!(
                            "論理矛盾は検出されませんでしたが、{}件の曖昧な表現があります。",
                            ambiguities.len()
                        ),
                        conflicting_ids: Vec::new(),
                        conflicting_texts: Vec::new(),
                        model_dump,
                        ambiguities: ambiguities.to_vec(),
                    }
                }
            }
            CheckOutcome::Unknown { reason } => VerificationReport {
                status: PolygraphStatus::Yellow,
                summary: format!(
                    "ソルバーによる充足可能性の判定が不能でした（理由: {}）。",
                    reason.unwrap_or_else(|| "unknown".to_string())
                ),
                conflicting_ids: Vec::new(),
                conflicting_texts: Vec::new(),
                model_dump: None,
                ambiguities: ambiguities.to_vec(),
            },
        }
    }

    fn run_z3_check(
        payload: &VerificationPayload,
        assertions: &[&Assertion],
    ) -> Result<CheckOutcome, String> {
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let solver = Solver::new(&ctx);

        let mut params = Params::new(&ctx);
        params.set_bool("unsat_core", true);
        params.set_u32("timeout", 10_000);
        solver.set_params(&params);

        let entity_sort = Sort::uninterpreted(&ctx, Symbol::String("Entity".to_string()));
        let bool_sort = Sort::bool(&ctx);

        // 述語宣言の登録（(name, arity) をキーにして、LLMの宣言ミスやオーバーロードでも安全に解決する）
        let mut predicates: HashMap<(String, usize), FuncDecl<'_>> = HashMap::new();
        for pred in &payload.predicates {
            let domain: Vec<&Sort<'_>> = vec![&entity_sort; pred.arity];
            let symbol_name = format!("{}__arity_{}", pred.name, pred.arity);
            let decl = FuncDecl::new(&ctx, symbol_name.as_str(), &domain, &bool_sort);
            predicates.insert((pred.name.clone(), pred.arity), decl);
        }

        // エンティティ定数の登録
        let mut entities: HashMap<String, Dynamic<'_>> = HashMap::new();
        for entity_name in &payload.entities {
            let decl = FuncDecl::new(&ctx, entity_name.as_str(), &[], &entity_sort);
            entities.insert(entity_name.clone(), decl.apply(&[]));
        }

        // 各アサーションをトラッキング変数付きで追加
        let mut tracker_to_id: HashMap<String, String> = HashMap::new();
        let mut built_formulas: Vec<(String, Bool<'_>)> = Vec::with_capacity(assertions.len());
        for (idx, assertion) in assertions.iter().enumerate() {
            let bound_vars: HashMap<String, Dynamic<'_>> = HashMap::new();
            let formula_bool = Self::build_formula(
                &ctx,
                &entity_sort,
                &bool_sort,
                &mut predicates,
                &mut entities,
                &bound_vars,
                &assertion.formula,
            )?;

            let tracker_name = format!("__unsat_track_{idx}_{}", assertion.id);
            let tracker = Bool::new_const(&ctx, tracker_name.as_str());
            let key = tracker.decl().name();
            tracker_to_id.insert(key, assertion.id.clone());

            solver.assert_and_track(&formula_bool, &tracker);
            built_formulas.push((assertion.id.clone(), formula_bool));
        }

        match solver.check() {
            SatResult::Sat => {
                let model_dump = solver.get_model().map(|m| {
                    let raw = m.to_string();
                    if !raw.trim().is_empty() {
                        raw
                    } else {
                        let eval_lines: Vec<String> = built_formulas
                            .iter()
                            .map(|(id, f)| {
                                let val = m
                                    .eval(f, true)
                                    .map(|v| v.to_string())
                                    .unwrap_or_else(|| "true".to_string());
                                format!("{id} => {val}")
                            })
                            .collect();
                        if eval_lines.is_empty() {
                            "; SAT (制約なし)".to_string()
                        } else {
                            format!("; SAT (充足モデル検証済み)\n{}", eval_lines.join("\n"))
                        }
                    }
                });
                Ok(CheckOutcome::Sat { model_dump })
            }
            SatResult::Unsat => {
                let core = solver.get_unsat_core();
                let core_ids: HashSet<String> = core
                    .iter()
                    .filter_map(|lit| tracker_to_id.get(&lit.decl().name()).cloned())
                    .collect();

                // 元のアサーション順で衝突ID・テキストを収集
                let mut conflicting_ids = Vec::new();
                let mut conflicting_texts = Vec::new();
                for assertion in assertions {
                    if core_ids.contains(&assertion.id) {
                        conflicting_ids.push(assertion.id.clone());
                        conflicting_texts.push(assertion.text.clone());
                    }
                }

                Ok(CheckOutcome::Unsat {
                    conflicting_ids,
                    conflicting_texts,
                })
            }
            SatResult::Unknown => Ok(CheckOutcome::Unknown {
                reason: solver.get_reason_unknown(),
            }),
        }
    }

    fn build_formula<'ctx>(
        ctx: &'ctx Context,
        entity_sort: &Sort<'ctx>,
        bool_sort: &Sort<'ctx>,
        predicates: &mut HashMap<(String, usize), FuncDecl<'ctx>>,
        entities: &mut HashMap<String, Dynamic<'ctx>>,
        bound_vars: &HashMap<String, Dynamic<'ctx>>,
        node: &FormulaNode,
    ) -> Result<Bool<'ctx>, String> {
        match node {
            FormulaNode::ForAll { vars, body } => {
                if vars.is_empty() {
                    return Self::build_formula(
                        ctx,
                        entity_sort,
                        bool_sort,
                        predicates,
                        entities,
                        bound_vars,
                        body,
                    );
                }
                let mut inner_bound = bound_vars.clone();
                let mut bound_consts: Vec<Dynamic<'ctx>> = Vec::with_capacity(vars.len());
                for var_name in vars {
                    let decl = FuncDecl::new(ctx, var_name.as_str(), &[], entity_sort);
                    let var_const = decl.apply(&[]);
                    inner_bound.insert(var_name.clone(), var_const.clone());
                    bound_consts.push(var_const);
                }
                let body_bool = Self::build_formula(
                    ctx,
                    entity_sort,
                    bool_sort,
                    predicates,
                    entities,
                    &inner_bound,
                    body,
                )?;
                let bound_refs: Vec<&dyn Ast<'ctx>> =
                    bound_consts.iter().map(|c| c as &dyn Ast<'ctx>).collect();
                Ok(z3::ast::forall_const(ctx, &bound_refs, &[], &body_bool))
            }
            FormulaNode::Exists { vars, body } => {
                if vars.is_empty() {
                    return Self::build_formula(
                        ctx,
                        entity_sort,
                        bool_sort,
                        predicates,
                        entities,
                        bound_vars,
                        body,
                    );
                }
                let mut inner_bound = bound_vars.clone();
                let mut bound_consts: Vec<Dynamic<'ctx>> = Vec::with_capacity(vars.len());
                for var_name in vars {
                    let decl = FuncDecl::new(ctx, var_name.as_str(), &[], entity_sort);
                    let var_const = decl.apply(&[]);
                    inner_bound.insert(var_name.clone(), var_const.clone());
                    bound_consts.push(var_const);
                }
                let body_bool = Self::build_formula(
                    ctx,
                    entity_sort,
                    bool_sort,
                    predicates,
                    entities,
                    &inner_bound,
                    body,
                )?;
                let bound_refs: Vec<&dyn Ast<'ctx>> =
                    bound_consts.iter().map(|c| c as &dyn Ast<'ctx>).collect();
                Ok(z3::ast::exists_const(ctx, &bound_refs, &[], &body_bool))
            }
            FormulaNode::Implies {
                premise,
                conclusion,
            } => {
                let p = Self::build_formula(
                    ctx,
                    entity_sort,
                    bool_sort,
                    predicates,
                    entities,
                    bound_vars,
                    premise,
                )?;
                let c = Self::build_formula(
                    ctx,
                    entity_sort,
                    bool_sort,
                    predicates,
                    entities,
                    bound_vars,
                    conclusion,
                )?;
                Ok(p.implies(&c))
            }
            FormulaNode::And { operands } => {
                if operands.is_empty() {
                    return Ok(Bool::from_bool(ctx, true));
                }
                let mut built = Vec::with_capacity(operands.len());
                for op in operands {
                    built.push(Self::build_formula(
                        ctx,
                        entity_sort,
                        bool_sort,
                        predicates,
                        entities,
                        bound_vars,
                        op,
                    )?);
                }
                let refs: Vec<&Bool<'ctx>> = built.iter().collect();
                Ok(Bool::and(ctx, &refs))
            }
            FormulaNode::Or { operands } => {
                if operands.is_empty() {
                    return Ok(Bool::from_bool(ctx, false));
                }
                let mut built = Vec::with_capacity(operands.len());
                for op in operands {
                    built.push(Self::build_formula(
                        ctx,
                        entity_sort,
                        bool_sort,
                        predicates,
                        entities,
                        bound_vars,
                        op,
                    )?);
                }
                let refs: Vec<&Bool<'ctx>> = built.iter().collect();
                Ok(Bool::or(ctx, &refs))
            }
            FormulaNode::Not { operand } => {
                let inner = Self::build_formula(
                    ctx,
                    entity_sort,
                    bool_sort,
                    predicates,
                    entities,
                    bound_vars,
                    operand,
                )?;
                Ok(inner.not())
            }
            FormulaNode::PredicateCall { name, args } => {
                let arity = args.len();
                let mut arg_values: Vec<Dynamic<'ctx>> = Vec::with_capacity(arity);
                for arg_name in args {
                    if let Some(bound) = bound_vars.get(arg_name) {
                        arg_values.push(bound.clone());
                    } else {
                        let entity_const = entities.entry(arg_name.clone()).or_insert_with(|| {
                            let c_decl = FuncDecl::new(ctx, arg_name.as_str(), &[], entity_sort);
                            c_decl.apply(&[])
                        });
                        arg_values.push(entity_const.clone());
                    }
                }

                let decl = predicates
                    .entry((name.clone(), arity))
                    .or_insert_with(|| {
                        let domain: Vec<&Sort<'_>> = vec![entity_sort; arity];
                        let symbol_name = format!("{name}__arity_{arity}");
                        FuncDecl::new(ctx, symbol_name.as_str(), &domain, bool_sort)
                    });

                let arg_refs: Vec<&dyn Ast<'ctx>> =
                    arg_values.iter().map(|v| v as &dyn Ast<'ctx>).collect();
                decl.apply(&arg_refs)
                    .as_bool()
                    .ok_or_else(|| format!("述語 `{name}` の評価結果が Bool ではありません"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::PredicateDef;

    fn pred(name: &str, arity: usize) -> PredicateDef {
        PredicateDef {
            name: name.to_string(),
            arity,
            description: None,
        }
    }

    fn call(name: &str, args: &[&str]) -> FormulaNode {
        FormulaNode::PredicateCall {
            name: name.to_string(),
            args: args.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn test_consistent_statements_return_green() {
        let payload = VerificationPayload {
            entities: vec!["Alice".to_string(), "Bob".to_string()],
            predicates: vec![pred("InTokyo", 1), pred("InOsaka", 1)],
            assertions: vec![
                Assertion {
                    id: "S1".to_string(),
                    text: "Aliceは東京にいる".to_string(),
                    formula: call("InTokyo", &["Alice"]),
                    is_implicit_assumption: false,
                },
                Assertion {
                    id: "S2".to_string(),
                    text: "Bobは大阪にいる".to_string(),
                    formula: call("InOsaka", &["Bob"]),
                    is_implicit_assumption: false,
                },
            ],
            ambiguities: vec![],
            ..Default::default()
        };

        let report = LogicVerifier::verify(&payload, true).expect("verify should succeed");
        assert_eq!(report.status, PolygraphStatus::Green);
        assert!(report.conflicting_ids.is_empty());
        assert!(report.model_dump.is_some());
    }

    #[test]
    fn test_consistent_with_ambiguities_returns_yellow() {
        let payload = VerificationPayload {
            entities: vec!["Alice".to_string()],
            predicates: vec![pred("Busy", 1)],
            assertions: vec![Assertion {
                id: "S1".to_string(),
                text: "Aliceはだいたい忙しい".to_string(),
                formula: call("Busy", &["Alice"]),
                is_implicit_assumption: false,
            }],
            ambiguities: vec!["「だいたい」の範囲が不明確".to_string()],
            ..Default::default()
        };

        let report = LogicVerifier::verify(&payload, true).expect("verify should succeed");
        assert_eq!(report.status, PolygraphStatus::Yellow);
        assert_eq!(report.ambiguities.len(), 1);
        assert!(report.model_dump.is_some());
    }

    #[test]
    fn test_direct_contradiction_returns_red_with_exact_unsat_core() {
        // S1 と S2 が矛盾、S3 は無関係な発言 -> conflicting_ids は S1, S2 のみになるべき
        let payload = VerificationPayload {
            entities: vec!["Alice".to_string(), "Bob".to_string()],
            predicates: vec![pred("Human", 1), pred("Mortal", 1), pred("Tall", 1)],
            assertions: vec![
                Assertion {
                    id: "S1".to_string(),
                    text: "すべての人間は死ぬ".to_string(),
                    formula: FormulaNode::ForAll {
                        vars: vec!["x".to_string()],
                        body: Box::new(FormulaNode::Implies {
                            premise: Box::new(call("Human", &["x"])),
                            conclusion: Box::new(call("Mortal", &["x"])),
                        }),
                    },
                    is_implicit_assumption: false,
                },
                Assertion {
                    id: "S2".to_string(),
                    text: "Aliceは人間だが不死である".to_string(),
                    formula: FormulaNode::And {
                        operands: vec![
                            call("Human", &["Alice"]),
                            FormulaNode::Not {
                                operand: Box::new(call("Mortal", &["Alice"])),
                            },
                        ],
                    },
                    is_implicit_assumption: false,
                },
                Assertion {
                    id: "S3".to_string(),
                    text: "Bobは背が高い".to_string(),
                    formula: call("Tall", &["Bob"]),
                    is_implicit_assumption: false,
                },
            ],
            ambiguities: vec![],
            ..Default::default()
        };

        let report = LogicVerifier::verify(&payload, false).expect("verify should succeed");
        assert_eq!(report.status, PolygraphStatus::Red);
        assert_eq!(report.conflicting_ids, vec!["S1", "S2"]);
        assert_eq!(report.conflicting_texts.len(), 2);
        assert!(report.model_dump.is_none());
    }

    #[test]
    fn test_implicit_assumption_contradiction_returns_orange() {
        // 明示的発言:
        //   S1: Aliceは東京にいる
        //   S2: Aliceは大阪にいる
        //   S3: Bobは京都にいる（無関係）
        // 暗黙の前提:
        //   I1: 同じ人物が同時に東京と大阪の両方にいることはできない
        let payload = VerificationPayload {
            entities: vec!["Alice".to_string(), "Bob".to_string()],
            predicates: vec![pred("InTokyo", 1), pred("InOsaka", 1), pred("InKyoto", 1)],
            assertions: vec![
                Assertion {
                    id: "S1".to_string(),
                    text: "Aliceは東京にいる".to_string(),
                    formula: call("InTokyo", &["Alice"]),
                    is_implicit_assumption: false,
                },
                Assertion {
                    id: "S2".to_string(),
                    text: "Aliceは大阪にいる".to_string(),
                    formula: call("InOsaka", &["Alice"]),
                    is_implicit_assumption: false,
                },
                Assertion {
                    id: "S3".to_string(),
                    text: "Bobは京都にいる".to_string(),
                    formula: call("InKyoto", &["Bob"]),
                    is_implicit_assumption: false,
                },
                Assertion {
                    id: "I1".to_string(),
                    text: "同一人物は同時に東京と大阪に存在できない".to_string(),
                    formula: FormulaNode::ForAll {
                        vars: vec!["x".to_string()],
                        body: Box::new(FormulaNode::Not {
                            operand: Box::new(FormulaNode::And {
                                operands: vec![call("InTokyo", &["x"]), call("InOsaka", &["x"])],
                            }),
                        }),
                    },
                    is_implicit_assumption: true,
                },
            ],
            ambiguities: vec![],
            ..Default::default()
        };

        // 暗黙の前提を無効化 -> Green
        let report_without_implicit =
            LogicVerifier::verify(&payload, false).expect("verify should succeed");
        assert_eq!(report_without_implicit.status, PolygraphStatus::Green);

        // 暗黙の前提を有効化 -> Orange（かつ S3 は含まれない）
        let report_with_implicit =
            LogicVerifier::verify(&payload, true).expect("verify should succeed");
        assert_eq!(report_with_implicit.status, PolygraphStatus::Orange);
        assert_eq!(report_with_implicit.conflicting_ids, vec!["S1", "S2", "I1"]);
    }

    #[test]
    fn test_exists_and_or_serde_roundtrip() {
        let json = r#"{
            "entities": ["Alice"],
            "predicates": [
                {"name": "HasKey", "arity": 1},
                {"name": "LockedOut", "arity": 1}
            ],
            "assertions": [
                {
                    "id": "A1",
                    "text": "誰かが鍵を持っている",
                    "formula": {
                        "type": "Exists",
                        "vars": ["x"],
                        "body": { "type": "PredicateCall", "name": "HasKey", "args": ["x"] }
                    }
                },
                {
                    "id": "A2",
                    "text": "誰も鍵を持っていない",
                    "formula": {
                        "type": "ForAll",
                        "vars": ["y"],
                        "body": {
                            "type": "Not",
                            "operand": { "type": "PredicateCall", "name": "HasKey", "args": ["y"] }
                        }
                    }
                }
            ],
            "ambiguities": []
        }"#;

        let payload: VerificationPayload =
            serde_json::from_str(json).expect("payload JSON should deserialize");
        let report = LogicVerifier::verify(&payload, true).expect("verify should succeed");
        assert_eq!(report.status, PolygraphStatus::Red);
        assert_eq!(report.conflicting_ids, vec!["A1", "A2"]);
    }

    #[test]
    fn test_arity_mismatch_and_undeclared_predicate_are_auto_resolved() {
        // LLM が predicates に arity=2 と宣言したのに実際は 1引数で呼び出したケース
        let payload = VerificationPayload {
            entities: vec!["AnthropicEngineer".to_string()],
            predicates: vec![pred("HasDeepUnderstanding", 2)],
            assertions: vec![Assertion {
                id: "S1".to_string(),
                text: "Anthropicの社内エンジニアは文章について深い理解を持っている".to_string(),
                formula: call("HasDeepUnderstanding", &["AnthropicEngineer"]),
                is_implicit_assumption: false,
            }],
            ambiguities: vec![],
            ..Default::default()
        };

        let report = LogicVerifier::verify(&payload, true)
            .expect("arity mismatch should be resolved gracefully");
        assert_eq!(report.status, PolygraphStatus::Green);
    }
}
