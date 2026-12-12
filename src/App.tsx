import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import { DietAnalyzerPanel } from "./components/DietAnalyzerPanel";
import { PolygraphGauge } from "./components/PolygraphGauge";
import { SettingsDialog } from "./components/SettingsDialog";
import type {
  AssertionItem,
  AudioLevelPayload,
  AudioStatusPayload,
  EmbeddedLlmStatus,
  LlmConfig,
  LocalModelInfo,
  PolygraphStatus,
  StatementVerifiedEvent,
  VerificationReport,
} from "./types";

const STATUS_INDICATORS: {
  key: PolygraphStatus;
  label: string;
  activeClass: string;
  dotClass: string;
}[] = [
  {
    key: "Green",
    label: "[ CONSISTENT (GREEN) ]",
    activeClass:
      "border-emerald-400 bg-emerald-500/20 text-emerald-200 shadow-[0_0_20px_rgba(16,185,129,0.45)]",
    dotClass: "bg-emerald-400 shadow-[0_0_8px_#34d399]",
  },
  {
    key: "Yellow",
    label: "[ AMBIGUOUS (YELLOW) ]",
    activeClass:
      "border-amber-400 bg-amber-500/20 text-amber-200 shadow-[0_0_20px_rgba(245,158,11,0.45)]",
    dotClass: "bg-amber-400 shadow-[0_0_8px_#fbbf24]",
  },
  {
    key: "Orange",
    label: "[ FORCED (ORANGE) ]",
    activeClass:
      "border-orange-400 bg-orange-500/20 text-orange-200 shadow-[0_0_20px_rgba(249,115,22,0.45)]",
    dotClass: "bg-orange-400 shadow-[0_0_8px_#fb923c]",
  },
  {
    key: "Red",
    label: "[ UNSAT (RED) ]",
    activeClass:
      "border-red-400 bg-red-600/30 text-red-100 shadow-[0_0_26px_rgba(239,68,68,0.75)]",
    dotClass: "bg-red-500 shadow-[0_0_10px_#ef4444]",
  },
];

const SAMPLE_STATEMENTS = [
  "すべての優秀なエンジニアは残業しない。田中は優秀なエンジニアだが、毎日残業している。",
  "Aliceは東京にいる。Aliceは大阪にいる。",
];

function App() {
  const [activeTab, setActiveTab] = useState<"live" | "diet">("live");
  const [inputText, setInputText] = useState("");
  const [strictMode, setStrictMode] = useState(true);
  const [accumulateHistory, setAccumulateHistory] = useState(false);
  const [analyzing, setAnalyzing] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const [report, setReport] = useState<VerificationReport | null>(null);
  const [assertions, setAssertions] = useState<AssertionItem[]>([]);
  const timelineTopRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    timelineTopRef.current?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  }, [assertions]);

  const [settingsOpen, setSettingsOpen] = useState(false);
  const [llmConfig, setLlmConfig] = useState<LlmConfig>({
    endpoint: "http://localhost:11434/v1/chat/completions",
    model: "qwen2.5-coder:7b",
  });
  const [localModels, setLocalModels] = useState<LocalModelInfo[]>([]);
  const [embeddedStatus, setEmbeddedStatus] = useState<EmbeddedLlmStatus>({
    running: false,
    endpoint: "http://127.0.0.1:11435/v1/chat/completions",
    model_path: null,
  });
  const [llmConnected, setLlmConnected] = useState<boolean | null>(null);
  const [whisperModelPath, setWhisperModelPath] = useState("");

  // 音声監視状態
  const [micActive, setMicActive] = useState(false);
  const [audioLevel, setAudioLevel] = useState(0);
  const [isSpeech, setIsSpeech] = useState(false);
  const [audioStatusMsg, setAudioStatusMsg] = useState<string | null>(null);

  const isUnsat = report?.status === "Red";
  const conflictIdSet = useMemo(
    () => new Set(report?.conflicting_ids ?? []),
    [report],
  );

  const refreshLocalModels = async () => {
    try {
      const models = await invoke<LocalModelInfo[]>("list_local_models");
      setLocalModels(models);
      setLlmConnected(models.length > 0);
      const updatedCfg = await invoke<LlmConfig>("get_llm_config");
      setLlmConfig(updatedCfg);
    } catch {
      setLocalModels([]);
      setLlmConnected(false);
    }
  };

  // 初期設定読み込み & ローカルモデル自動検出 & Tauri イベント購読
  useEffect(() => {
    invoke<LlmConfig>("get_llm_config")
      .then(setLlmConfig)
      .catch(() => {});
    invoke<EmbeddedLlmStatus>("get_embedded_llm_status")
      .then(setEmbeddedStatus)
      .catch(() => {});
    refreshLocalModels();

    let unlistenLevel: (() => void) | undefined;
    let unlistenStatus: (() => void) | undefined;
    let unlistenVerified: (() => void) | undefined;

    const setupListeners = async () => {
      try {
        unlistenLevel = await listen<AudioLevelPayload>("audio-level", (event) => {
          setAudioLevel(event.payload.level);
          setIsSpeech(event.payload.is_speech);
        });
        unlistenStatus = await listen<AudioStatusPayload>("audio-status", (event) => {
          setMicActive(event.payload.active);
          setAudioStatusMsg(event.payload.message);
        });
        unlistenVerified = await listen<StatementVerifiedEvent>(
          "statement-verified",
          (event) => {
            setReport(event.payload.report);
            setAssertions(event.payload.assertions);
            setErrorMessage(null);
            setAudioStatusMsg(`音声検証完了: 「${event.payload.transcript}」`);
          },
        );
      } catch {
        // 非Tauri環境（vite dev単体など）ではスキップ
      }
    };

    setupListeners();

    return () => {
      unlistenLevel?.();
      unlistenStatus?.();
      unlistenVerified?.();
    };
  }, []);

  const handleAnalyze = async () => {
    const trimmed = inputText.trim();
    if (!trimmed || analyzing) return;

    setAnalyzing(true);
    setErrorMessage(null);
    try {
      const nextReport = await invoke<VerificationReport>("analyze_text", {
        text: trimmed,
        strictMode,
        accumulateHistory,
      });
      setReport(nextReport);

      const latestAssertions = await invoke<AssertionItem[]>("get_assertions");
      setAssertions(latestAssertions);
    } catch (err) {
      setErrorMessage(String(err));
    } finally {
      setAnalyzing(false);
    }
  };

  const handleClearHistory = async () => {
    try {
      await invoke("clear_history");
      setAssertions([]);
      setReport(null);
      setErrorMessage(null);
    } catch (err) {
      setErrorMessage(String(err));
    }
  };

  const handleSaveConfig = async (
    nextConfig: LlmConfig,
    nextWhisperPath: string,
  ) => {
    await invoke("update_llm_config", {
      endpoint: nextConfig.endpoint,
      model: nextConfig.model,
    });
    setLlmConfig(nextConfig);
    setWhisperModelPath(nextWhisperPath);
  };

  const handleQuickModelChange = async (modelName: string) => {
    const nextConfig: LlmConfig = {
      endpoint: "http://localhost:11434/v1/chat/completions",
      model: modelName,
    };
    try {
      await invoke("update_llm_config", {
        endpoint: nextConfig.endpoint,
        model: nextConfig.model,
      });
      setLlmConfig(nextConfig);
    } catch (err) {
      setErrorMessage(String(err));
    }
  };

  const handleStartEmbedded = async (ggufPath: string) => {
    const status = await invoke<EmbeddedLlmStatus>("start_embedded_llm", {
      ggufPath,
    });
    setEmbeddedStatus(status);
    setLlmConnected(true);
    const updatedCfg = await invoke<LlmConfig>("get_llm_config");
    setLlmConfig(updatedCfg);
  };

  const handleStopEmbedded = async () => {
    const status = await invoke<EmbeddedLlmStatus>("stop_embedded_llm");
    setEmbeddedStatus(status);
    await refreshLocalModels();
  };

  const handleToggleMic = async () => {
    setErrorMessage(null);
    try {
      if (micActive) {
        await invoke("stop_audio_monitoring");
        setMicActive(false);
        setAudioLevel(0);
        setIsSpeech(false);
      } else {
        await invoke("start_audio_monitoring", {
          strictMode,
          accumulateHistory,
          whisperModelPath: whisperModelPath || null,
        });
        setMicActive(true);
      }
    } catch (err) {
      setErrorMessage(String(err));
      setMicActive(false);
    }
  };

  const meterSegments = 12;
  const activeSegments = Math.round(audioLevel * meterSegments);

  return (
    <div className="min-h-screen px-4 py-4 md:px-6 md:py-5">
      <div className="mx-auto flex max-w-6xl flex-col gap-4">
        {/* ヘッダー */}
        <header className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-slate-800 bg-slate-900/90 px-4 py-2.5 shadow">
          <div className="flex items-center gap-3">
            <div className="flex h-8 w-8 items-center justify-center rounded border border-cyan-500/40 bg-cyan-950/60 font-mono text-sm font-bold text-cyan-300">
              ⊥
            </div>
            <div>
              <div className="flex items-center gap-2">
                <h1 className="font-mono text-base font-bold tracking-widest text-slate-100">
                  UNSAT
                </h1>
                <span className="rounded border border-slate-700 bg-slate-950 px-1.5 py-0.5 font-mono text-[10px] text-slate-400">
                  Z3 SMT LOGIC ANALYZER
                </span>
              </div>
              <p className="font-mono text-[11px] text-slate-500">
                MODEL: {llmConfig.model}
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {/* ローカルLLM接続ステータス & クイックモデル切替 */}
            <div className="flex items-center gap-2 rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1">
              <span
                className={`h-2 w-2 rounded-full ${
                  embeddedStatus.running
                    ? "bg-cyan-400 shadow-[0_0_6px_#22d3ee]"
                    : llmConnected
                      ? "bg-emerald-400 shadow-[0_0_6px_#34d399]"
                      : "bg-red-500"
                }`}
              />
              {localModels.length > 0 && !embeddedStatus.running ? (
                <select
                  aria-label="ローカルLLMモデル選択"
                  value={llmConfig.model}
                  onChange={(e) => handleQuickModelChange(e.target.value)}
                  className="bg-transparent font-mono text-xs text-slate-200 focus:outline-none"
                >
                  {localModels.map((m) => (
                    <option
                      key={m.name}
                      value={m.name}
                      className="bg-slate-900 text-slate-100"
                    >
                      {m.name}
                    </option>
                  ))}
                </select>
              ) : (
                <span className="font-mono text-xs text-slate-300">
                  {embeddedStatus.running
                    ? `EMBEDDED: ${llmConfig.model}`
                    : llmConnected === false
                      ? "LLM OFFLINE"
                      : llmConfig.model}
                </span>
              )}
            </div>

            <button
              type="button"
              onClick={() => setSettingsOpen(true)}
              className="rounded-md border border-slate-700 bg-slate-950 px-3 py-1.5 font-mono text-xs text-slate-300 transition hover:border-cyan-500/60 hover:text-cyan-200"
            >
              ⚙ LLM設定
            </button>
          </div>
        </header>

        {/* モード切替タブ */}
        <nav
          aria-label="モード切替"
          className="flex flex-wrap items-center gap-2 rounded-lg border border-slate-800 bg-slate-900/80 p-1.5"
        >
          <button
            type="button"
            onClick={() => setActiveTab("live")}
            className={`rounded-md px-3.5 py-1.5 font-mono text-xs font-bold tracking-wider transition ${
              activeTab === "live"
                ? "border border-cyan-500/60 bg-cyan-500/20 text-cyan-100"
                : "border border-transparent text-slate-400 hover:text-slate-200"
            }`}
          >
            ⚡ ライブ検証 (POLYGRAPH)
          </button>
          <button
            type="button"
            onClick={() => setActiveTab("diet")}
            className={`rounded-md px-3.5 py-1.5 font-mono text-xs font-bold tracking-wider transition ${
              activeTab === "diet"
                ? "border border-cyan-500/60 bg-cyan-500/20 text-cyan-100"
                : "border border-transparent text-slate-400 hover:text-slate-200"
            }`}
          >
            🏛 国会会議録統計 (DIET ARCHIVE)
          </button>
        </nav>

        <div className={activeTab === "diet" ? "block" : "hidden"}>
          <DietAnalyzerPanel
            strictMode={strictMode}
            onChangeStrictMode={setStrictMode}
            llmModel={llmConfig.model}
          />
        </div>

        <div className={activeTab === "live" ? "flex flex-col gap-4" : "hidden"}>
        {/* 1. メイン計器パネル（上部） */}
        <section
          aria-label="メイン計器パネル"
          className={`rounded-xl border p-4 transition-colors duration-300 ${
            isUnsat
              ? "unsat-alarm-glow border-red-500 bg-red-950/35"
              : "border-slate-800 bg-slate-900/90"
          }`}
        >
          <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
            {/* 左〜中央: 4段階ステータスインジケータ＋衝突コア表示 */}
            <div className="flex flex-col justify-between gap-3 lg:col-span-8">
              <div className="flex items-center justify-between font-mono text-[11px] tracking-widest text-slate-400">
                <span>VERIFICATION TELEMETRY</span>
                <span>
                  {report
                    ? `ASSERTIONS: ${assertions.length}`
                    : "AWAITING INPUT"}
                </span>
              </div>

              <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                {STATUS_INDICATORS.map((ind) => {
                  const active = report?.status === ind.key;
                  return (
                    <div
                      key={ind.key}
                      className={`flex items-center gap-3 rounded-lg border px-4 py-3.5 font-mono text-sm font-bold tracking-wider transition-all ${
                        active
                          ? ind.activeClass
                          : "border-slate-800 bg-slate-950/70 text-slate-600"
                      }`}
                    >
                      <span
                        className={`h-3 w-3 shrink-0 rounded-full ${
                          active ? ind.dotClass : "bg-slate-800"
                        }`}
                      />
                      <span className="truncate">{ind.label}</span>
                    </div>
                  );
                })}
              </div>

              {/* 判定サマリー & 衝突IDバー */}
              <div
                className={`rounded-lg border px-4 py-3 font-mono text-xs ${
                  isUnsat
                    ? "border-red-500/70 bg-red-950/60 text-red-100"
                    : report?.status === "Orange"
                      ? "border-orange-500/60 bg-orange-950/40 text-orange-100"
                      : "border-slate-800 bg-slate-950/80 text-slate-300"
                }`}
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span>
                    {analyzing
                      ? "ローカルLLMによる論理AST抽出およびZ3検証を実行中..."
                      : report?.summary ??
                        "テキストを入力して「論理検証を実行」を押すか、マイク監視を開始してください。"}
                  </span>

                  {report && report.conflicting_ids.length > 0 && (
                    <span className="inline-flex items-center gap-1.5 rounded border border-red-400/70 bg-red-500/25 px-2.5 py-1 font-mono text-xs font-bold text-red-100">
                      <span>CONFLICT CORE:</span>
                      <span>{report.conflicting_ids.join(" <-> ")}</span>
                    </span>
                  )}
                </div>
              </div>
            </div>

            {/* 右: アナログ風ポリグラフ針 */}
            <div className="lg:col-span-4">
              <PolygraphGauge status={report?.status ?? null} analyzing={analyzing} />
            </div>
          </div>
        </section>

        {/* 2. コントロールバー */}
        <section
          aria-label="検証コントロールバー"
          className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-slate-800 bg-slate-900/90 px-4 py-3"
        >
          <div className="flex flex-wrap items-center gap-4">
            {/* 厳格度トグル */}
            <label className="flex cursor-pointer items-center gap-2.5 select-none">
              <input
                type="checkbox"
                checked={strictMode}
                onChange={(e) => setStrictMode(e.target.checked)}
                className="peer sr-only"
              />
              <span className="relative h-5 w-9 rounded-full border border-slate-700 bg-slate-950 transition peer-checked:border-orange-500/70 peer-checked:bg-orange-500/30 after:absolute after:top-0.5 after:left-0.5 after:h-3.5 after:w-3.5 after:rounded-full after:bg-slate-400 after:transition peer-checked:after:translate-x-4 peer-checked:after:bg-orange-300" />
              <span className="font-mono text-xs text-slate-200">
                厳格度（暗黙の前提を許容しない）
              </span>
            </label>

            {/* 履歴累積トグル */}
            <label className="flex cursor-pointer items-center gap-2.5 select-none">
              <input
                type="checkbox"
                checked={accumulateHistory}
                onChange={(e) => setAccumulateHistory(e.target.checked)}
                className="peer sr-only"
              />
              <span className="relative h-5 w-9 rounded-full border border-slate-700 bg-slate-950 transition peer-checked:border-cyan-500/70 peer-checked:bg-cyan-500/30 after:absolute after:top-0.5 after:left-0.5 after:h-3.5 after:w-3.5 after:rounded-full after:bg-slate-400 after:transition peer-checked:after:translate-x-4 peer-checked:after:bg-cyan-300" />
              <span className="font-mono text-xs text-slate-200">
                履歴累積（ダブスタ監視モード）
              </span>
            </label>

            <button
              type="button"
              onClick={handleClearHistory}
              className="rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1 font-mono text-xs text-slate-300 transition hover:border-red-500/60 hover:text-red-200"
            >
              履歴クリア
            </button>
          </div>

          {/* マイク監視 ON/OFF ＋ 簡易音声レベルメーター */}
          <div className="flex items-center gap-3 rounded-lg border border-slate-800 bg-slate-950/90 px-3 py-1.5">
            <button
              type="button"
              onClick={handleToggleMic}
              className={`flex items-center gap-2 rounded border px-2.5 py-1 font-mono text-xs font-semibold transition ${
                micActive
                  ? "border-red-500/70 bg-red-500/20 text-red-200"
                  : "border-slate-700 bg-slate-900 text-slate-300 hover:border-slate-500"
              }`}
            >
              <span
                className={`h-2 w-2 rounded-full ${
                  micActive ? "bg-red-500 shadow-[0_0_6px_#ef4444]" : "bg-slate-600"
                }`}
              />
              <span>{micActive ? "マイク監視 ON" : "マイク監視 OFF"}</span>
            </button>

            <div
              className="flex items-center gap-0.5"
              role="meter"
              aria-label="マイク音声レベル"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(audioLevel * 100)}
            >
              {Array.from({ length: meterSegments }, (_, idx) => {
                const lit = micActive && idx < activeSegments;
                const segColor =
                  idx >= 9
                    ? "bg-red-500"
                    : idx >= 6
                      ? "bg-amber-400"
                      : "bg-emerald-400";
                return (
                  <span
                    key={idx}
                    className={`h-4 w-1.5 rounded-[1px] transition-colors ${
                      lit ? segColor : "bg-slate-800"
                    }`}
                  />
                );
              })}
            </div>

            {isSpeech && micActive && (
              <span className="font-mono text-[10px] font-bold text-emerald-400">
                VAD
              </span>
            )}
          </div>
        </section>

        {audioStatusMsg && (
          <div className="rounded-lg border border-slate-800 bg-slate-900/70 px-3.5 py-2 font-mono text-xs text-slate-400">
            [AUDIO] {audioStatusMsg}
          </div>
        )}

        {errorMessage && (
          <div
            role="alert"
            className="rounded-lg border border-red-500/50 bg-red-950/50 px-4 py-2.5 font-mono text-xs text-red-200"
          >
            [ERROR] {errorMessage}
          </div>
        )}

        {/* 3. 発言タイムライン＆検証ログ（下部） */}
        <section className="grid grid-cols-1 gap-4 lg:grid-cols-12">
          {/* 入力パネル */}
          <div className="flex flex-col gap-3 rounded-xl border border-slate-800 bg-slate-900/90 p-4 lg:col-span-5">
            <div className="flex items-center justify-between">
              <h2 className="font-mono text-xs font-bold tracking-widest text-slate-300">
                STATEMENT INPUT
              </h2>
              <div className="flex gap-1.5">
                {SAMPLE_STATEMENTS.map((sample, i) => (
                  <button
                    key={i}
                    type="button"
                    onClick={() => setInputText(sample)}
                    className="rounded border border-slate-700 bg-slate-950 px-2 py-0.5 font-mono text-[10px] text-slate-400 hover:border-cyan-500/50 hover:text-cyan-200"
                  >
                    例{i + 1}
                  </button>
                ))}
              </div>
            </div>

            <textarea
              value={inputText}
              onChange={(e) => setInputText(e.target.value)}
              onKeyDown={(e) => {
                if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
                  e.preventDefault();
                  handleAnalyze();
                }
              }}
              rows={6}
              placeholder="Xのポストや会議メモ、主張テキストを貼り付けてください...&#10;（Cmd/Ctrl + Enter で論理検証を実行）"
              className="w-full flex-1 resize-y rounded-lg border border-slate-700 bg-slate-950 p-3 text-sm leading-relaxed text-slate-100 placeholder:text-slate-600 focus:border-cyan-500 focus:outline-none"
            />

            <button
              type="button"
              onClick={handleAnalyze}
              disabled={analyzing || !inputText.trim()}
              className="w-full rounded-lg border border-cyan-500/60 bg-cyan-600/20 px-4 py-2.5 font-mono text-xs font-bold tracking-wider text-cyan-100 transition hover:bg-cyan-600/30 disabled:cursor-not-allowed disabled:opacity-45"
            >
              {analyzing ? "ANALYZING WITH Z3..." : "▶ 論理検証を実行 (VERIFY)"}
            </button>
          </div>

          {/* 検証済みタイムライン＆診断ログ */}
          <div className="flex flex-col gap-3 rounded-xl border border-slate-800 bg-slate-900/90 p-4 lg:col-span-7">
            <div className="flex items-center justify-between">
              <h2 className="font-mono text-xs font-bold tracking-widest text-slate-300">
                VERIFIED TIMELINE & DIAGNOSTICS
              </h2>
              <span className="font-mono text-[11px] text-slate-500">
                {assertions.length} 件の発言
              </span>
            </div>

            {/* 発言リスト（最新を上部に表示） */}
            <div className="max-h-72 space-y-2 overflow-y-auto pr-1">
              <div ref={timelineTopRef} />
              {assertions.length === 0 ? (
                <div className="rounded-lg border border-dashed border-slate-800 bg-slate-950/50 px-4 py-8 text-center font-mono text-xs text-slate-500">
                  検証済みの発言はまだありません
                </div>
              ) : (
                [...assertions].reverse().map((item) => {
                  const isConflict = conflictIdSet.has(item.id);
                  return (
                    <article
                      key={item.id}
                      className={`rounded-lg border px-3.5 py-2.5 transition ${
                        isConflict
                          ? "border-red-500/70 bg-red-950/30"
                          : "border-slate-800 bg-slate-950/75"
                      }`}
                    >
                      <div className="flex flex-wrap items-center gap-2">
                        <span
                          className={`rounded px-1.5 py-0.5 font-mono text-[11px] font-bold ${
                            isConflict
                              ? "bg-red-500/30 text-red-200"
                              : "bg-slate-800 text-slate-300"
                          }`}
                        >
                          {item.id}
                        </span>

                        {isConflict && (
                          <span className="rounded border border-red-400/70 bg-red-600/30 px-2 py-0.5 font-mono text-[10px] font-bold text-red-100">
                            矛盾の核（UNSAT Core）
                          </span>
                        )}

                        {item.is_implicit_assumption && (
                          <span className="rounded border border-orange-400/50 bg-orange-500/15 px-2 py-0.5 font-mono text-[10px] text-orange-200">
                            暗黙の前提
                          </span>
                        )}
                      </div>

                      <p
                        className={`mt-1.5 text-sm leading-relaxed ${
                          isConflict
                            ? "text-red-100 underline decoration-red-500 decoration-2 underline-offset-4"
                            : "text-slate-200"
                        }`}
                      >
                        {item.text}
                      </p>
                    </article>
                  );
                })
              )}
            </div>

            {/* 折りたたみ診断パネル: ambiguities & model_dump */}
            <div className="space-y-2 border-t border-slate-800 pt-3">
              <details className="unsat-panel rounded-lg border border-slate-800 bg-slate-950/80">
                <summary className="px-3.5 py-2.5 font-mono text-xs font-semibold text-amber-300">
                  <span className="flex w-full items-center justify-between">
                    <span>
                      曖昧な表現 (Ambiguities:{" "}
                      {report?.ambiguities.length ?? 0} 件)
                    </span>
                    {report && report.ambiguities.length > 0 && (
                      <span className="rounded bg-amber-500/20 px-1.5 py-0.5 text-[10px] text-amber-200">
                        DETECTED
                      </span>
                    )}
                  </span>
                </summary>
                <div className="border-t border-slate-800 px-3.5 py-2.5 text-xs text-slate-300">
                  {report && report.ambiguities.length > 0 ? (
                    <ul className="list-disc space-y-1 pl-4">
                      {report.ambiguities.map((amb, i) => (
                        <li key={i}>{amb}</li>
                      ))}
                    </ul>
                  ) : (
                    <p className="font-mono text-slate-500">
                      検出された曖昧な表現はありません。
                    </p>
                  )}
                </div>
              </details>

              <details className="unsat-panel rounded-lg border border-slate-800 bg-slate-950/80">
                <summary className="px-3.5 py-2.5 font-mono text-xs font-semibold text-cyan-300">
                  <span className="flex w-full items-center justify-between">
                    <span>Z3 反例・充足モデルダンプ (model_dump)</span>
                    <span className="rounded bg-slate-800 px-1.5 py-0.5 text-[10px] text-slate-300">
                      {report?.model_dump
                        ? "MODEL READY"
                        : report?.status === "Red" || report?.status === "Orange"
                          ? "UNSAT"
                          : "IDLE"}
                    </span>
                  </span>
                </summary>
                <div className="border-t border-slate-800 px-3.5 py-2.5">
                  {report?.model_dump ? (
                    <pre className="max-h-48 overflow-auto rounded bg-slate-900/90 p-2.5 font-mono text-[11px] leading-relaxed text-emerald-200">
                      {report.model_dump}
                    </pre>
                  ) : (
                    <p className="font-mono text-xs text-slate-500">
                      {report?.status === "Red" || report?.status === "Orange"
                        ? "UNSAT（充足不能）のためモデルは存在しません。"
                        : "まだモデルが生成されていません。"}
                    </p>
                  )}
                </div>
              </details>
            </div>
          </div>
        </section>
        </div>
      </div>

      <SettingsDialog
        open={settingsOpen}
        config={llmConfig}
        localModels={localModels}
        embeddedStatus={embeddedStatus}
        whisperModelPath={whisperModelPath}
        onRefreshModels={refreshLocalModels}
        onStartEmbedded={handleStartEmbedded}
        onStopEmbedded={handleStopEmbedded}
        onSave={handleSaveConfig}
        onClose={() => setSettingsOpen(false)}
      />
    </div>
  );
}

export default App;
