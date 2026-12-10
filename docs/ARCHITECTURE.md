# UNSAT アーキテクチャ仕様

## 1. システム構成

```mermaid
flowchart LR
    UI["React + Tailwind UI\n(計器盤 / タイムライン / 設定)"]
    IPC["Tauri v2 IPC & Events"]
    LLM["llm_client.rs\n(Ollama / 内蔵 llama-server)"]
    Z3["solver.rs\n(Z3 SMT Solver / unsat_core)"]
    AUDIO["audio_pipeline.rs\n(cpal + VAD + whisper-rs)"]

    UI -->|analyze_text / clear_history| IPC
    AUDIO -->|statement-verified / audio-level| UI
    IPC --> LLM
    LLM -->|VerificationPayload JSON| Z3
    Z3 -->|VerificationReport| IPC
    IPC --> UI
```

## 2. コアデータスキーマ (`src-tauri/src/schema.rs`)

### `VerificationPayload`
ローカルLLMから抽出され、Z3 エンジンへ渡される論理ペイロードです。

- `entities: Vec<String>` — ドメイン `Entity` 上の定数名リスト
- `predicates: Vec<PredicateDef>` — 述語名 (`name`), 引数数 (`arity`), 説明 (`description`)
- `assertions: Vec<AssertionItem>` — 発言ID (`id`), 原文 (`text`), 論理式 (`formula`), 暗黙の前提フラグ (`is_implicit_assumption`)
- `ambiguities: Vec<String>` — 主観的・定義不明確な表現のリスト

### `FormulaNode` (`#[serde(tag = "type")]`)
再帰的な一階述語論理 AST:

| `type` | フィールド | 意味 |
| --- | --- | --- |
| `ForAll` | `vars: Vec<String>`, `body: Box<FormulaNode>` | 全称量化 $\forall x.\ \phi$ |
| `Exists` | `vars: Vec<String>`, `body: Box<FormulaNode>` | 存在量化 $\exists x.\ \phi$ |
| `Implies` | `premise`, `conclusion` | 含意 $\phi \to \psi$ |
| `And` | `operands: Vec<FormulaNode>` | 連言 $\bigwedge \phi_i$ |
| `Or` | `operands: Vec<FormulaNode>` | 選言 $\bigvee \phi_i$ |
| `Not` | `operand` | 否定 $\neg \phi$ |
| `PredicateCall` | `name: String`, `args: Vec<String>` | 述語適用 $P(t_1, \dots, t_n)$ |

## 3. Z3 2段階検証アルゴリズム (`src-tauri/src/solver.rs`)

`LogicVerifier::verify(payload, enable_implicit_assumptions)` は `unsat_core = true` と `assert_and_track` を用いて以下を判定します。

1. **第1段階（明示的発言のみ）**: `is_implicit_assumption == false` のアサーションのみで充足可能性を判定。
   - `Unsat` の場合 → **`PolygraphStatus::Red`** と最小矛盾コア (`conflicting_ids`, `conflicting_texts`) を返却。
2. **第2段階（暗黙の前提を含む）**: `enable_implicit_assumptions == true` かつ暗黙の前提が存在する場合、全アサーションで再判定。
   - `Unsat` の場合 → **`PolygraphStatus::Orange`** と衝突コアを返却。
3. **充足 (`Sat`) の場合**:
   - `ambiguities` が空 → **`PolygraphStatus::Green`**
   - `ambiguities` が 1 件以上 → **`PolygraphStatus::Yellow`**
   - `model_dump` に Z3 モデル（自明モデル時は各アサーションの充足評価サマリー）を格納。

また、LLM が述語の `arity` 宣言と実際の `PredicateCall` 引数数を誤った場合でも破綻しないよう、述語テーブルは `(name, actual_arity)` キーでオンデマンド解決します。

## 4. Tauri IPC コマンド & イベント (`src-tauri/src/lib.rs`)

### コマンド (`invoke`)
- `analyze_text(text, strictMode, accumulateHistory) -> VerificationReport`
- `verify_logic(payload, enableImplicitAssumptions) -> VerificationReport`
- `get_assertions() -> Vec<AssertionItem>`
- `clear_history() -> ()`
- `get_llm_config() -> LlmConfig`
- `update_llm_config(endpoint, model) -> ()`
- `list_local_models() -> Vec<LocalModelInfo>`
- `start_embedded_llm(ggufPath) -> EmbeddedLlmStatus`
- `stop_embedded_llm() -> EmbeddedLlmStatus`
- `get_embedded_llm_status() -> EmbeddedLlmStatus`
- `start_audio_monitoring(strictMode, accumulateHistory, whisperModelPath) -> ()`
- `stop_audio_monitoring() -> ()`

### イベント (`listen`)
- `audio-level`: `{ level: f32, is_speech: bool }` — マイク音量レベルメーター用
- `audio-status`: `{ active: bool, message: String }` — 音声監視状態通知
- `statement-verified`: `{ transcript, report, assertions }` — 音声からの自動検証結果
