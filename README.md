# UNSAT

**UNSAT** は、Rust + Tauri v2 + Z3 SMT ソルバー + ローカルLLM で動作する論理検証デスクトップアプリケーションです。

自然言語のテキスト（SNSポスト、会議メモ、主張文など）やマイク音声から一階述語論理の AST を抽出し、Z3 の `unsat_core` 機能を用いて矛盾（Unsatisfiable）の核となった発言をピンポイントで特定します。

## 主な機能

- **4段階ポリグラフ判定（計器盤UI）**
  - `[ CONSISTENT (GREEN) ]`: 矛盾なし・曖昧さなし
  - `[ AMBIGUOUS (YELLOW) ]`: 矛盾なしだが曖昧な表現あり（または判定不能）
  - `[ FORCED (ORANGE) ]`: 明示的発言のみでは無矛盾だが、暗黙の前提を有効化すると矛盾
  - `[ UNSAT (RED) ]`: 明示的発言のみで論理矛盾を検出（パネルが赤発光し衝突IDを表示）
- **最小矛盾コア（UNSAT Core）のピンポイント抽出**
  - Z3 の `assert_and_track` により、多数の発言の中から矛盾の原因となった発言ID（例: `S1 <-> S2`）のみを抽出し、タイムライン上で赤アンダーライン＋バッジ表示します。
- **履歴累積（ダブスタ監視モード）**
  - ON にすると過去の発言AST・述語宣言・曖昧さをセッション内で累積保持し、過去の発言との矛盾（ダブルスタンダード）を検出します。
- **ローカルLLM統合（Ollama 自動検出 & 内蔵 `llama-server`）**
  - 起動時に Ollama (`http://localhost:11434/api/tags`) からマシン内のチャット向けモデルを自動検出し、ヘッダーからワンクリックで切り替え可能です。
  - 設定ダイアログから `.gguf` モデルを指定し、アプリ内蔵ワーカーとして `llama-server` を直接起動・停止することもできます。
- **リアルタイム音声監視パイプライン（オプション）**
  - `cpal` によるマイク入力キャプチャ・16kHz リサンプリング・エネルギーベース VAD による発話区間検出・音量レベルメーターを実装しています。`--features whisper` で `whisper-rs` ローカル文字起こしも有効化可能です。

## 前提環境 (macOS)

- Node.js 20+ / npm
- Rust (stable) & Cargo
- Z3 (`brew install z3`)
- ローカルLLM: [Ollama](https://ollama.com/)（または `brew install llama.cpp` + GGUF モデル）

## セットアップと起動

```bash
# 1. フロントエンド依存関係のインストール
npm install

# 2. 開発モードで起動
npm run tauri dev

# 3. リリースビルド（UNSAT.app / .dmg 生成）
npm run tauri build
```

Whisper ローカル文字起こしを有効化してビルドする場合:

```bash
cd src-tauri && cargo build --release --features whisper
```

## テスト

```bash
# Rust バックエンド & Z3 コアエンジン単体テスト
cd src-tauri && cargo test

# フロントエンド型チェック & ビルド確認
npm run build
```

## ドキュメント

- アーキテクチャ・ASTスキーマ・Tauri IPC仕様: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
