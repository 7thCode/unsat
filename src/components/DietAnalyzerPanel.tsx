import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";

import { buildDietMarkdownReport } from "../utils/dietMarkdown";
import type {
  DietAnalysisProgressEvent,
  DietAnalysisSummary,
  DietSearchQuery,
  DietSearchResponse,
  DietSpeech,
  DietSpeechAnalysisResult,
  PolygraphStatus,
  SpeechAct,
  StatusCounts,
} from "../types";

const SPEECH_ACT_BADGE: Record<SpeechAct, string> = {
  Claim: "主張",
  Question: "質問",
  ClarificationRequest: "明確化要求",
  Procedural: "儀礼・進行",
};

interface DietAnalyzerPanelProps {
  strictMode: boolean;
  onChangeStrictMode: (next: boolean) => void;
  llmModel: string;
}

type HistoryMode = "thread" | "cross_meeting" | "single";
type StatsTab = "speaker" | "meeting";
type ViewMode = "select" | "results" | "markdown";

const HISTORY_MODE_LABELS: Record<HistoryMode, string> = {
  thread: "会議（スレッド）別累積",
  cross_meeting: "発言者横断（ダブスタ監視）",
  single: "単発検証（履歴なし）",
};

const PRESET_QUERIES: { label: string; query: Partial<DietSearchQuery> }[] = [
  {
    label: "予算委員会・物価高",
    query: { any: "物価高", nameOfMeeting: "予算委員会", maximumRecords: 15 },
  },
  {
    label: "衆議院・AI規制",
    query: { any: "生成AI", nameOfHouse: "衆議院", maximumRecords: 15 },
  },
  {
    label: "減税・社会保険料",
    query: { any: "減税 社会保険料", maximumRecords: 15 },
  },
];

const STATUS_BADGE: Record<
  PolygraphStatus,
  { label: string; badgeClass: string; borderClass: string }
> = {
  Green: {
    label: "CONSISTENT",
    badgeClass: "border-emerald-500/60 bg-emerald-500/20 text-emerald-200",
    borderClass: "border-slate-800 bg-slate-950/75",
  },
  Yellow: {
    label: "AMBIGUOUS",
    badgeClass: "border-amber-500/60 bg-amber-500/20 text-amber-200",
    borderClass: "border-amber-500/35 bg-amber-950/15",
  },
  Orange: {
    label: "FORCED",
    badgeClass: "border-orange-500/60 bg-orange-500/20 text-orange-200",
    borderClass: "border-orange-500/45 bg-orange-950/20",
  },
  Red: {
    label: "UNSAT",
    badgeClass: "border-red-500/70 bg-red-600/30 text-red-100",
    borderClass: "border-red-500/70 bg-red-950/30",
  },
};

function openExternalLink(url: string) {
  if (!url) return;
  openUrl(url).catch(() => {
    window.open(url, "_blank", "noopener,noreferrer");
  });
}

function StatusDistributionBar({
  counts,
  total,
}: {
  counts: StatusCounts;
  total: number;
}) {
  if (total <= 0) {
    return <div className="h-2 w-full rounded-full bg-slate-800" />;
  }
  const pct = (n: number) => `${((n / total) * 100).toFixed(1)}%`;
  return (
    <div
      className="flex h-2.5 w-full overflow-hidden rounded-full bg-slate-800"
      title={`CONSISTENT:${counts.green} / AMBIGUOUS:${counts.yellow} / FORCED:${counts.orange} / UNSAT:${counts.red} / 対象外:${counts.notApplicable}`}
    >
      {counts.green > 0 && (
        <div className="bg-emerald-400" style={{ width: pct(counts.green) }} />
      )}
      {counts.yellow > 0 && (
        <div className="bg-amber-400" style={{ width: pct(counts.yellow) }} />
      )}
      {counts.orange > 0 && (
        <div className="bg-orange-400" style={{ width: pct(counts.orange) }} />
      )}
      {counts.red > 0 && (
        <div className="bg-red-500" style={{ width: pct(counts.red) }} />
      )}
      {counts.notApplicable > 0 && (
        <div
          className="bg-slate-600"
          style={{ width: pct(counts.notApplicable) }}
        />
      )}
      {counts.errors > 0 && (
        <div className="bg-slate-500" style={{ width: pct(counts.errors) }} />
      )}
    </div>
  );
}

export function DietAnalyzerPanel({
  strictMode,
  onChangeStrictMode,
  llmModel,
}: DietAnalyzerPanelProps) {
  const [query, setQuery] = useState<DietSearchQuery>({
    any: "",
    speaker: "",
    nameOfHouse: "",
    nameOfMeeting: "",
    from: "",
    until: "",
    maximumRecords: 15,
    startRecord: 1,
  });

  const [searching, setSearching] = useState(false);
  const [searchResult, setSearchResult] = useState<DietSearchResponse | null>(
    null,
  );
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [viewMode, setViewMode] = useState<ViewMode>("select");

  const [historyMode, setHistoryMode] = useState<HistoryMode>("thread");
  const [analyzing, setAnalyzing] = useState(false);
  const [progress, setProgress] = useState<{
    completed: number;
    total: number;
    counts: StatusCounts;
  } | null>(null);
  const [liveResults, setLiveResults] = useState<DietSpeechAnalysisResult[]>([]);
  const [summary, setSummary] = useState<DietAnalysisSummary | null>(null);
  const [statsTab, setStatsTab] = useState<StatsTab>("speaker");
  const [statusFilter, setStatusFilter] = useState<
    PolygraphStatus | "ALL" | "NA"
  >("ALL");
  const [copiedMarkdown, setCopiedMarkdown] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    listen<DietAnalysisProgressEvent>("diet-analysis-progress", (event) => {
      if (!active) return;
      setProgress({
        completed: event.payload.completed,
        total: event.payload.total,
        counts: event.payload.counts,
      });
      setLiveResults((prev) => {
        const incoming = event.payload.latestResult;
        if (prev.some((r) => r.speech.speechId === incoming.speech.speechId)) {
          return prev;
        }
        return [...prev, incoming];
      });
    })
      .then((fn) => {
        if (!active) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {
        // 非Tauri環境ではスキップ
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  const speeches = searchResult?.speeches ?? [];

  const selectedSpeeches = useMemo(
    () => speeches.filter((s) => selectedIds.has(s.speechId)),
    [speeches, selectedIds],
  );

  const displayedResults = useMemo(() => {
    const base = summary ? summary.results : liveResults;
    if (statusFilter === "ALL") return base;
    if (statusFilter === "NA") return base.filter((r) => r.notApplicable);
    return base.filter(
      (r) => !r.notApplicable && r.report?.status === statusFilter,
    );
  }, [summary, liveResults, statusFilter]);

  const activeCounts: StatusCounts = summary?.counts ??
    progress?.counts ?? {
      green: 0,
      yellow: 0,
      orange: 0,
      red: 0,
      notApplicable: 0,
      errors: 0,
    };

  const activeTotal =
    summary?.totalAnalyzed ?? progress?.completed ?? liveResults.length;
  const activeEvaluable =
    activeCounts.green +
    activeCounts.yellow +
    activeCounts.orange +
    activeCounts.red;

  const markdownReport = useMemo(() => {
    if (!summary) return "";
    return buildDietMarkdownReport({
      query,
      summary,
      historyModeLabel: HISTORY_MODE_LABELS[historyMode],
      strictMode,
      llmModel,
    });
  }, [query, summary, historyMode, strictMode, llmModel]);

  const runSearch = async (override?: DietSearchQuery) => {
    const targetQuery = override ?? query;
    setSearching(true);
    setErrorMessage(null);
    try {
      const resp = await invoke<DietSearchResponse>("search_diet_speeches", {
        query: targetQuery,
      });
      setSearchResult(resp);
      setSelectedIds(new Set(resp.speeches.map((s) => s.speechId)));
      setSummary(null);
      setLiveResults([]);
      setProgress(null);
      setViewMode("select");
    } catch (err) {
      setErrorMessage(String(err));
    } finally {
      setSearching(false);
    }
  };

  const handleApplyPreset = (preset: Partial<DietSearchQuery>) => {
    const next: DietSearchQuery = {
      any: preset.any ?? "",
      speaker: preset.speaker ?? "",
      nameOfHouse: preset.nameOfHouse ?? "",
      nameOfMeeting: preset.nameOfMeeting ?? "",
      from: preset.from ?? "",
      until: preset.until ?? "",
      maximumRecords: preset.maximumRecords ?? 15,
      startRecord: 1,
    };
    setQuery(next);
    runSearch(next);
  };

  const handleToggleSelect = (id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
  };

  const handleSelectAll = () => {
    setSelectedIds(new Set(speeches.map((s) => s.speechId)));
  };

  const handleClearSelection = () => {
    setSelectedIds(new Set());
  };

  const handleAnalyzeSelected = async () => {
    if (selectedSpeeches.length === 0 || analyzing) return;
    setAnalyzing(true);
    setErrorMessage(null);
    setSummary(null);
    setLiveResults([]);
    setStatusFilter("ALL");
    setViewMode("results");
    setProgress({
      completed: 0,
      total: selectedSpeeches.length,
      counts: {
        green: 0,
        yellow: 0,
        orange: 0,
        red: 0,
        notApplicable: 0,
        errors: 0,
      },
    });

    try {
      const result = await invoke<DietAnalysisSummary>("analyze_diet_speeches", {
        speeches: selectedSpeeches,
        strictMode,
        accumulateHistory: historyMode !== "single",
        groupByThread: historyMode === "thread",
      });
      setSummary(result);
      setViewMode("markdown");
    } catch (err) {
      setErrorMessage(String(err));
    } finally {
      setAnalyzing(false);
    }
  };

  const handleCancelAnalysis = async () => {
    try {
      await invoke("cancel_diet_analysis");
    } catch (err) {
      setErrorMessage(String(err));
    }
  };

  const handleCopyMarkdown = async () => {
    if (!markdownReport) return;
    try {
      await navigator.clipboard.writeText(markdownReport);
      setCopiedMarkdown(true);
      window.setTimeout(() => setCopiedMarkdown(false), 2000);
    } catch (err) {
      setErrorMessage(`クリップボードへのコピーに失敗しました: ${String(err)}`);
    }
  };

  const handleDownloadMarkdown = () => {
    if (!markdownReport) return;
    const now = new Date();
    const stamp = `${now.getFullYear()}${String(now.getMonth() + 1).padStart(2, "0")}${String(
      now.getDate(),
    ).padStart(2, "0")}-${String(now.getHours()).padStart(2, "0")}${String(
      now.getMinutes(),
    ).padStart(2, "0")}`;
    const blob = new Blob([markdownReport], {
      type: "text/markdown;charset=utf-8",
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `unsat-diet-report-${stamp}.md`;
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    URL.revokeObjectURL(url);
  };

  const formatRate = (n: number, denom: number) =>
    denom > 0 ? `${Math.round((n / denom) * 100)}%` : "0%";

  return (
    <div className="flex flex-col gap-4">
      {/* 1. 国会会議録検索フォーム */}
      <section className="rounded-xl border border-slate-800 bg-slate-900/90 p-4">
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 className="font-mono text-xs font-bold tracking-widest text-cyan-300">
              NATIONAL DIET MINUTES API (kokkai.ndl.go.jp)
            </h2>
            <p className="mt-0.5 text-xs text-slate-400">
              国会会議録から発言を検索し、Z3 で論理検証した結果を統計・Markdown レポートにまとめます。
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {PRESET_QUERIES.map((p) => (
              <button
                key={p.label}
                type="button"
                onClick={() => handleApplyPreset(p.query)}
                disabled={searching || analyzing}
                className="rounded border border-slate-700 bg-slate-950 px-2.5 py-1 font-mono text-[11px] text-slate-300 transition hover:border-cyan-500/60 hover:text-cyan-200 disabled:opacity-45"
              >
                {p.label}
              </button>
            ))}
          </div>
        </div>

        <form
          onSubmit={(e) => {
            e.preventDefault();
            runSearch();
          }}
          className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-6"
        >
          <label className="flex flex-col gap-1 lg:col-span-2">
            <span className="font-mono text-[11px] text-slate-400">
              キーワード (any)
            </span>
            <input
              type="text"
              value={query.any}
              onChange={(e) => setQuery({ ...query, any: e.target.value })}
              placeholder="例: 減税、防衛費、生成AI"
              className="rounded-md border border-slate-700 bg-slate-950 px-3 py-1.5 text-xs text-slate-100 placeholder:text-slate-600 focus:border-cyan-500 focus:outline-none"
            />
          </label>

          <label className="flex flex-col gap-1">
            <span className="font-mono text-[11px] text-slate-400">
              発言者 (speaker)
            </span>
            <input
              type="text"
              value={query.speaker}
              onChange={(e) => setQuery({ ...query, speaker: e.target.value })}
              placeholder="例: 議員名・大臣名"
              className="rounded-md border border-slate-700 bg-slate-950 px-3 py-1.5 text-xs text-slate-100 placeholder:text-slate-600 focus:border-cyan-500 focus:outline-none"
            />
          </label>

          <label className="flex flex-col gap-1">
            <span className="font-mono text-[11px] text-slate-400">院</span>
            <select
              value={query.nameOfHouse}
              onChange={(e) =>
                setQuery({ ...query, nameOfHouse: e.target.value })
              }
              className="rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 text-xs text-slate-100 focus:border-cyan-500 focus:outline-none"
            >
              <option value="">すべて</option>
              <option value="衆議院">衆議院</option>
              <option value="参議院">参議院</option>
              <option value="両院">両院</option>
            </select>
          </label>

          <label className="flex flex-col gap-1">
            <span className="font-mono text-[11px] text-slate-400">会議名</span>
            <input
              type="text"
              value={query.nameOfMeeting}
              onChange={(e) =>
                setQuery({ ...query, nameOfMeeting: e.target.value })
              }
              placeholder="例: 予算委員会"
              className="rounded-md border border-slate-700 bg-slate-950 px-3 py-1.5 text-xs text-slate-100 placeholder:text-slate-600 focus:border-cyan-500 focus:outline-none"
            />
          </label>

          <label className="flex flex-col gap-1">
            <span className="font-mono text-[11px] text-slate-400">取得件数</span>
            <select
              value={query.maximumRecords ?? 15}
              onChange={(e) =>
                setQuery({ ...query, maximumRecords: Number(e.target.value) })
              }
              className="rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 font-mono text-xs text-slate-100 focus:border-cyan-500 focus:outline-none"
            >
              <option value={10}>10 件</option>
              <option value={15}>15 件</option>
              <option value={30}>30 件</option>
              <option value={50}>50 件</option>
            </select>
          </label>

          <label className="flex flex-col gap-1 lg:col-span-2">
            <span className="font-mono text-[11px] text-slate-400">
              開始日 (from)
            </span>
            <input
              type="date"
              value={query.from}
              onChange={(e) => setQuery({ ...query, from: e.target.value })}
              className="rounded-md border border-slate-700 bg-slate-950 px-3 py-1.5 font-mono text-xs text-slate-100 focus:border-cyan-500 focus:outline-none"
            />
          </label>

          <label className="flex flex-col gap-1 lg:col-span-2">
            <span className="font-mono text-[11px] text-slate-400">
              終了日 (until)
            </span>
            <input
              type="date"
              value={query.until}
              onChange={(e) => setQuery({ ...query, until: e.target.value })}
              className="rounded-md border border-slate-700 bg-slate-950 px-3 py-1.5 font-mono text-xs text-slate-100 focus:border-cyan-500 focus:outline-none"
            />
          </label>

          <div className="flex items-end lg:col-span-2">
            <button
              type="submit"
              disabled={searching || analyzing}
              className="w-full rounded-md border border-cyan-500/60 bg-cyan-600/20 px-4 py-1.5 font-mono text-xs font-bold text-cyan-100 transition hover:bg-cyan-600/30 disabled:cursor-not-allowed disabled:opacity-45"
            >
              {searching ? "国会会議録を取得中..." : "🔍 会議録を検索"}
            </button>
          </div>
        </form>
      </section>

      {errorMessage && (
        <div
          role="alert"
          className="rounded-lg border border-red-500/50 bg-red-950/50 px-4 py-2.5 font-mono text-xs text-red-200"
        >
          [ERROR] {errorMessage}
        </div>
      )}

      {/* 2. ワークフローバー（ビュー切替 & 検証実行） */}
      {searchResult && (
        <section className="flex flex-col gap-3 rounded-xl border border-slate-800 bg-slate-900/90 p-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            {/* 明確な3ステップ切替タブ */}
            <div className="flex flex-wrap items-center gap-1.5">
              <button
                type="button"
                onClick={() => setViewMode("select")}
                className={`rounded-md border px-3 py-1.5 font-mono text-xs font-semibold transition ${
                  viewMode === "select"
                    ? "border-cyan-500/70 bg-cyan-500/20 text-cyan-100"
                    : "border-slate-700 bg-slate-950 text-slate-400 hover:text-slate-200"
                }`}
              >
                ① 発言を選択 ({selectedIds.size}/{speeches.length})
              </button>
              <button
                type="button"
                onClick={() => setViewMode("results")}
                disabled={activeTotal === 0 && !analyzing}
                className={`rounded-md border px-3 py-1.5 font-mono text-xs font-semibold transition disabled:cursor-not-allowed disabled:opacity-40 ${
                  viewMode === "results"
                    ? "border-cyan-500/70 bg-cyan-500/20 text-cyan-100"
                    : "border-slate-700 bg-slate-950 text-slate-400 hover:text-slate-200"
                }`}
              >
                ② 統計・詳細 ({activeTotal})
              </button>
              <button
                type="button"
                onClick={() => setViewMode("markdown")}
                disabled={!summary}
                className={`rounded-md border px-3 py-1.5 font-mono text-xs font-semibold transition disabled:cursor-not-allowed disabled:opacity-40 ${
                  viewMode === "markdown"
                    ? "border-emerald-500/70 bg-emerald-500/20 text-emerald-100"
                    : "border-slate-700 bg-slate-950 text-slate-400 hover:text-slate-200"
                }`}
              >
                ③ Markdown レポート
              </button>
            </div>

            {/* 検証オプション & 実行ボタン */}
            <div className="flex flex-wrap items-center gap-3">
              <select
                aria-label="累積検証モード"
                value={historyMode}
                onChange={(e) => setHistoryMode(e.target.value as HistoryMode)}
                disabled={analyzing}
                className="rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 font-mono text-xs text-slate-200 focus:border-cyan-500 focus:outline-none"
              >
                <option value="thread">{HISTORY_MODE_LABELS.thread}</option>
                <option value="cross_meeting">
                  {HISTORY_MODE_LABELS.cross_meeting}
                </option>
                <option value="single">{HISTORY_MODE_LABELS.single}</option>
              </select>

              <label className="flex cursor-pointer items-center gap-2 select-none">
                <input
                  type="checkbox"
                  checked={strictMode}
                  onChange={(e) => onChangeStrictMode(e.target.checked)}
                  disabled={analyzing}
                  className="accent-orange-400"
                />
                <span className="font-mono text-xs text-slate-300">
                  厳格度ON
                </span>
              </label>

              {analyzing ? (
                <button
                  type="button"
                  onClick={handleCancelAnalysis}
                  className="rounded-md border border-red-500/70 bg-red-600/25 px-4 py-1.5 font-mono text-xs font-bold text-red-100 transition hover:bg-red-600/40"
                >
                  ■ 検証を中断
                </button>
              ) : (
                <button
                  type="button"
                  onClick={handleAnalyzeSelected}
                  disabled={selectedIds.size === 0}
                  className="rounded-md border border-emerald-500/60 bg-emerald-600/20 px-4 py-1.5 font-mono text-xs font-bold text-emerald-100 transition hover:bg-emerald-600/30 disabled:cursor-not-allowed disabled:opacity-45"
                >
                  ▶ 選択した {selectedIds.size} 件を Z3 検証
                </button>
              )}
            </div>
          </div>

          {progress && (
            <div className="space-y-1.5">
              <div className="flex items-center justify-between font-mono text-[11px] text-slate-400">
                <span>
                  {analyzing
                    ? `ローカルLLM + Z3 連続検証中... (${progress.completed} / ${progress.total})`
                    : summary?.cancelled
                      ? `中断されました (${progress.completed} / ${progress.total} 件完了)`
                      : `検証完了 (${progress.completed} / ${progress.total} 件) — Markdown レポートを生成しました`}
                </span>
                <span>
                  {Math.round(
                    (progress.completed / Math.max(progress.total, 1)) * 100,
                  )}
                  %
                </span>
              </div>
              <div className="h-2 w-full overflow-hidden rounded-full bg-slate-800">
                <div
                  className="h-full bg-cyan-400 transition-all duration-300"
                  style={{
                    width: `${(progress.completed / Math.max(progress.total, 1)) * 100}%`,
                  }}
                />
              </div>
            </div>
          )}
        </section>
      )}

      {/* ビュー①: 対象発言の選択リスト（選択/全解除ボタンはここに限定配置） */}
      {searchResult && viewMode === "select" && (
        <section className="flex flex-col gap-3 rounded-xl border border-slate-800 bg-slate-900/90 p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="font-mono text-xs text-slate-300">
              ヒット総数:{" "}
              <strong className="text-cyan-300">
                {searchResult.totalRecords.toLocaleString()}
              </strong>{" "}
              件（取得 {speeches.length} 件中{" "}
              <strong className="text-slate-100">{selectedIds.size}</strong>{" "}
              件を選択中）
            </div>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={handleSelectAll}
                disabled={analyzing || speeches.length === 0}
                className="rounded border border-slate-700 bg-slate-950 px-2.5 py-1 font-mono text-[11px] text-slate-200 transition hover:border-cyan-500/60 hover:text-cyan-200 disabled:opacity-45"
              >
                すべて選択
              </button>
              <button
                type="button"
                onClick={handleClearSelection}
                disabled={analyzing || selectedIds.size === 0}
                className="rounded border border-slate-700 bg-slate-950 px-2.5 py-1 font-mono text-[11px] text-slate-300 transition hover:border-red-500/60 hover:text-red-200 disabled:opacity-45"
              >
                選択をすべて解除
              </button>
            </div>
          </div>

          {speeches.length === 0 ? (
            <div className="rounded-lg border border-dashed border-slate-800 bg-slate-950/50 px-4 py-8 text-center font-mono text-xs text-slate-500">
              条件に一致する発言は見つかりませんでした
            </div>
          ) : (
            <div className="max-h-[28rem] space-y-2 overflow-y-auto pr-1">
              {speeches.map((sp: DietSpeech) => {
                const checked = selectedIds.has(sp.speechId);
                return (
                  <label
                    key={sp.speechId}
                    className={`flex cursor-pointer items-start gap-3 rounded-lg border p-3 transition ${
                      checked
                        ? "border-cyan-500/50 bg-cyan-950/15"
                        : "border-slate-800 bg-slate-950/60 opacity-70"
                    }`}
                  >
                    <input
                      type="checkbox"
                      checked={checked}
                      disabled={analyzing}
                      onChange={() => handleToggleSelect(sp.speechId)}
                      className="mt-1 accent-cyan-400"
                    />
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2 font-mono text-xs">
                        <span className="font-bold text-slate-100">
                          {sp.speaker}
                        </span>
                        {sp.speakerGroup && (
                          <span className="rounded bg-slate-800 px-1.5 py-0.5 text-[10px] text-slate-300">
                            {sp.speakerGroup}
                          </span>
                        )}
                        <span className="text-[11px] text-slate-400">
                          {sp.date} {sp.nameOfHouse} {sp.nameOfMeeting}{" "}
                          {sp.issue}
                        </span>
                      </div>
                      <p className="mt-1 line-clamp-2 text-xs leading-relaxed text-slate-300">
                        {sp.speech}
                      </p>
                    </div>
                  </label>
                );
              })}
            </div>
          )}
        </section>
      )}

      {/* ビュー③: Markdown レポート */}
      {summary && viewMode === "markdown" && (
        <section className="flex flex-col gap-3 rounded-xl border border-slate-800 bg-slate-900/90 p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h3 className="font-mono text-xs font-bold tracking-widest text-emerald-300">
                MARKDOWN REPORT
              </h3>
              <p className="mt-0.5 text-xs text-slate-400">
                このまま Notion / GitHub / Obsidian 等に貼り付けたり、`.md` ファイルとして保存できます。
              </p>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                onClick={handleCopyMarkdown}
                className="rounded-md border border-cyan-500/60 bg-cyan-600/20 px-3 py-1.5 font-mono text-xs font-bold text-cyan-100 transition hover:bg-cyan-600/30"
              >
                {copiedMarkdown ? "✓ コピーしました" : "📋 Markdown をコピー"}
              </button>
              <button
                type="button"
                onClick={handleDownloadMarkdown}
                className="rounded-md border border-emerald-500/60 bg-emerald-600/20 px-3 py-1.5 font-mono text-xs font-bold text-emerald-100 transition hover:bg-emerald-600/30"
              >
                💾 .md を保存
              </button>
            </div>
          </div>

          <pre className="max-h-[36rem] overflow-auto rounded-lg border border-slate-800 bg-slate-950 p-4 font-mono text-xs leading-relaxed whitespace-pre-wrap text-slate-200 select-text">
            {markdownReport}
          </pre>
        </section>
      )}

      {/* ビュー②: 統計ダッシュボード & 詳細カード */}
      {viewMode === "results" && activeTotal > 0 && (
        <>
          <section className="flex flex-col gap-4 rounded-xl border border-slate-800 bg-slate-900/90 p-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h3 className="font-mono text-xs font-bold tracking-widest text-slate-200">
                STATISTICS TELEMETRY ({activeTotal} 件検証済み)
              </h3>
              <div className="flex flex-wrap items-center gap-1.5 font-mono text-[11px]">
                <button
                  type="button"
                  onClick={() => setStatusFilter("ALL")}
                  className={`rounded border px-2 py-0.5 ${
                    statusFilter === "ALL"
                      ? "border-cyan-500/70 bg-cyan-500/20 text-cyan-200"
                      : "border-slate-700 bg-slate-950 text-slate-400"
                  }`}
                >
                  ALL ({activeTotal})
                </button>
                <button
                  type="button"
                  onClick={() => setStatusFilter("Red")}
                  className={`rounded border px-2 py-0.5 ${
                    statusFilter === "Red"
                      ? "border-red-500/70 bg-red-500/25 text-red-100"
                      : "border-slate-700 bg-slate-950 text-red-300"
                  }`}
                >
                  UNSAT ({activeCounts.red})
                </button>
                <button
                  type="button"
                  onClick={() => setStatusFilter("Orange")}
                  className={`rounded border px-2 py-0.5 ${
                    statusFilter === "Orange"
                      ? "border-orange-500/70 bg-orange-500/25 text-orange-100"
                      : "border-slate-700 bg-slate-950 text-orange-300"
                  }`}
                >
                  FORCED ({activeCounts.orange})
                </button>
                <button
                  type="button"
                  onClick={() => setStatusFilter("Yellow")}
                  className={`rounded border px-2 py-0.5 ${
                    statusFilter === "Yellow"
                      ? "border-amber-500/70 bg-amber-500/25 text-amber-100"
                      : "border-slate-700 bg-slate-950 text-amber-300"
                  }`}
                >
                  AMBIGUOUS ({activeCounts.yellow})
                </button>
                <button
                  type="button"
                  onClick={() => setStatusFilter("Green")}
                  className={`rounded border px-2 py-0.5 ${
                    statusFilter === "Green"
                      ? "border-emerald-500/70 bg-emerald-500/25 text-emerald-100"
                      : "border-slate-700 bg-slate-950 text-emerald-300"
                  }`}
                >
                  CONSISTENT ({activeCounts.green})
                </button>
                <button
                  type="button"
                  onClick={() => setStatusFilter("NA")}
                  className={`rounded border px-2 py-0.5 ${
                    statusFilter === "NA"
                      ? "border-slate-400/70 bg-slate-700/40 text-slate-100"
                      : "border-slate-700 bg-slate-950 text-slate-400"
                  }`}
                >
                  対象外 ({activeCounts.notApplicable})
                </button>
              </div>
            </div>

            <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
              <div className="rounded-lg border border-emerald-500/30 bg-emerald-950/20 p-3">
                <div className="font-mono text-[10px] text-emerald-300">
                  CONSISTENT (GREEN)
                </div>
                <div className="mt-1 flex items-baseline justify-between font-mono">
                  <span className="text-xl font-bold text-emerald-200">
                    {activeCounts.green}
                  </span>
                  <span className="text-xs text-emerald-400">
                    {formatRate(activeCounts.green, activeEvaluable)}
                  </span>
                </div>
              </div>
              <div className="rounded-lg border border-amber-500/30 bg-amber-950/20 p-3">
                <div className="font-mono text-[10px] text-amber-300">
                  AMBIGUOUS (YELLOW)
                </div>
                <div className="mt-1 flex items-baseline justify-between font-mono">
                  <span className="text-xl font-bold text-amber-200">
                    {activeCounts.yellow}
                  </span>
                  <span className="text-xs text-amber-400">
                    {formatRate(activeCounts.yellow, activeEvaluable)}
                  </span>
                </div>
              </div>
              <div className="rounded-lg border border-orange-500/30 bg-orange-950/20 p-3">
                <div className="font-mono text-[10px] text-orange-300">
                  FORCED (ORANGE)
                </div>
                <div className="mt-1 flex items-baseline justify-between font-mono">
                  <span className="text-xl font-bold text-orange-200">
                    {activeCounts.orange}
                  </span>
                  <span className="text-xs text-orange-400">
                    {formatRate(activeCounts.orange, activeEvaluable)}
                  </span>
                </div>
              </div>
              <div className="rounded-lg border border-red-500/40 bg-red-950/25 p-3">
                <div className="font-mono text-[10px] text-red-300">
                  UNSAT (RED)
                </div>
                <div className="mt-1 flex items-baseline justify-between font-mono">
                  <span className="text-xl font-bold text-red-200">
                    {activeCounts.red}
                  </span>
                  <span className="text-xs text-red-400">
                    {formatRate(activeCounts.red, activeEvaluable)}
                  </span>
                </div>
              </div>
            </div>

            <StatusDistributionBar counts={activeCounts} total={activeTotal} />

            {summary && (
              <div className="space-y-2 border-t border-slate-800 pt-3">
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => setStatsTab("speaker")}
                    className={`rounded-md border px-3 py-1 font-mono text-xs transition ${
                      statsTab === "speaker"
                        ? "border-cyan-500/60 bg-cyan-500/20 text-cyan-200"
                        : "border-slate-700 bg-slate-950 text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    発言者別統計 ({summary.speakerStats.length})
                  </button>
                  <button
                    type="button"
                    onClick={() => setStatsTab("meeting")}
                    className={`rounded-md border px-3 py-1 font-mono text-xs transition ${
                      statsTab === "meeting"
                        ? "border-cyan-500/60 bg-cyan-500/20 text-cyan-200"
                        : "border-slate-700 bg-slate-950 text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    会議（スレッド）別統計 ({summary.meetingStats.length})
                  </button>
                </div>

                {statsTab === "speaker" ? (
                  <div className="overflow-x-auto">
                    <table className="w-full border-collapse text-left font-mono text-xs">
                      <thead>
                        <tr className="border-b border-slate-800 text-[11px] text-slate-400">
                          <th className="py-2 pr-3">発言者</th>
                          <th className="py-2 pr-3">所属会派</th>
                          <th className="py-2 pr-3 text-right">件数</th>
                          <th className="w-36 py-2 pr-3">判定分布</th>
                          <th className="py-2 pr-3 text-right text-red-300">
                            UNSAT
                          </th>
                          <th className="py-2 pr-3 text-right text-amber-300">
                            曖昧表現
                          </th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-slate-800/70">
                        {summary.speakerStats.map((st) => (
                          <tr key={st.speaker} className="text-slate-200">
                            <td className="py-2 pr-3 font-semibold">
                              {st.speaker}
                            </td>
                            <td className="py-2 pr-3 text-slate-400">
                              {st.speakerGroup ?? "-"}
                            </td>
                            <td className="py-2 pr-3 text-right">{st.total}</td>
                            <td className="py-2 pr-3">
                              <StatusDistributionBar
                                counts={st.counts}
                                total={st.total}
                              />
                            </td>
                            <td className="py-2 pr-3 text-right font-bold text-red-300">
                              {st.counts.red}
                            </td>
                            <td className="py-2 pr-3 text-right text-amber-300">
                              {st.ambiguityCount}
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                ) : (
                  <div className="overflow-x-auto">
                    <table className="w-full border-collapse text-left font-mono text-xs">
                      <thead>
                        <tr className="border-b border-slate-800 text-[11px] text-slate-400">
                          <th className="py-2 pr-3">日付</th>
                          <th className="py-2 pr-3">会議（スレッド）</th>
                          <th className="py-2 pr-3 text-right">件数</th>
                          <th className="w-36 py-2 pr-3">判定分布</th>
                          <th className="py-2 pr-3 text-right text-red-300">
                            矛盾検出
                          </th>
                          <th className="py-2 pr-3 text-right text-amber-300">
                            ユニーク曖昧
                          </th>
                          <th className="py-2 text-right">原文</th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-slate-800/70">
                        {summary.meetingStats.map((mt) => (
                          <tr key={mt.issueId} className="text-slate-200">
                            <td className="py-2 pr-3 text-slate-400">
                              {mt.date}
                            </td>
                            <td className="py-2 pr-3">
                              {mt.nameOfHouse} {mt.nameOfMeeting} {mt.issue}
                            </td>
                            <td className="py-2 pr-3 text-right">{mt.total}</td>
                            <td className="py-2 pr-3">
                              <StatusDistributionBar
                                counts={mt.counts}
                                total={mt.total}
                              />
                            </td>
                            <td className="py-2 pr-3 text-right font-bold text-red-300">
                              {mt.conflictCount}
                            </td>
                            <td className="py-2 pr-3 text-right text-amber-300">
                              {mt.uniqueAmbiguities.length}
                            </td>
                            <td className="py-2 text-right">
                              {mt.meetingUrl && (
                                <button
                                  type="button"
                                  onClick={() => openExternalLink(mt.meetingUrl)}
                                  className="text-cyan-400 underline hover:text-cyan-200"
                                >
                                  開く
                                </button>
                              )}
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </div>
            )}
          </section>

          <section className="flex flex-col gap-2.5 rounded-xl border border-slate-800 bg-slate-900/90 p-4">
            <h3 className="font-mono text-xs font-bold tracking-widest text-slate-300">
              VERIFIED DIET SPEECHES ({displayedResults.length} 件)
            </h3>
            <div className="max-h-[30rem] space-y-2.5 overflow-y-auto pr-1">
              {displayedResults.map((item) => {
                const st = item.notApplicable ? null : item.report?.status;
                const style = st ? STATUS_BADGE[st] : null;
                return (
                  <article
                    key={item.speech.speechId}
                    className={`rounded-lg border p-3 ${
                      item.notApplicable
                        ? "border-slate-800/80 bg-slate-950/45 opacity-80"
                        : style
                          ? style.borderClass
                          : "border-slate-800 bg-slate-950/75"
                    }`}
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex flex-wrap items-center gap-2">
                        {item.notApplicable ? (
                          <span className="rounded border border-slate-600/70 bg-slate-800/80 px-2 py-0.5 font-mono text-[10px] font-bold text-slate-300">
                            対象外 (N/A)
                          </span>
                        ) : style ? (
                          <span
                            className={`rounded border px-2 py-0.5 font-mono text-[10px] font-bold ${style.badgeClass}`}
                          >
                            {style.label}
                          </span>
                        ) : (
                          <span className="rounded border border-slate-600 bg-slate-800 px-2 py-0.5 font-mono text-[10px] text-slate-300">
                            ERROR
                          </span>
                        )}
                        <span className="rounded border border-slate-700 bg-slate-900 px-1.5 py-0.5 font-mono text-[10px] text-slate-300">
                          {SPEECH_ACT_BADGE[item.speechAct ?? "Claim"] ?? "主張"}
                        </span>
                        <span className="font-mono text-xs font-bold text-slate-100">
                          {item.speech.speaker}
                        </span>
                        {item.speech.speakerPosition && (
                          <span className="font-mono text-[11px] text-slate-400">
                            ({item.speech.speakerPosition})
                          </span>
                        )}
                        <span className="font-mono text-[11px] text-slate-500">
                          {item.speech.date} {item.speech.nameOfHouse}{" "}
                          {item.speech.nameOfMeeting}
                        </span>
                      </div>

                      {item.speech.speechUrl && (
                        <button
                          type="button"
                          onClick={() => openExternalLink(item.speech.speechUrl)}
                          className="font-mono text-[11px] text-cyan-400 underline hover:text-cyan-200"
                        >
                          公式会議録 ↗
                        </button>
                      )}
                    </div>

                    {item.error ? (
                      <p className="mt-2 font-mono text-xs text-red-300">
                        検証エラー: {item.error}
                      </p>
                    ) : (
                      item.report && (
                        <div className="mt-2 space-y-1.5">
                          <p className="font-mono text-xs text-slate-300">
                            {item.report.summary}
                          </p>

                          {item.report.conflicting_texts.length > 0 && (
                            <div className="rounded border border-red-500/50 bg-red-950/40 p-2">
                              <div className="font-mono text-[10px] font-bold text-red-200">
                                矛盾の核（UNSAT Core:{" "}
                                {item.report.conflicting_ids.join(" <-> ")}）
                              </div>
                              <ul className="mt-1 list-disc space-y-0.5 pl-4 text-xs text-red-100">
                                {item.report.conflicting_texts.map((t, idx) => (
                                  <li key={idx}>{t}</li>
                                ))}
                              </ul>
                            </div>
                          )}

                          {item.report.ambiguities.length > 0 && (
                            <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                              <span className="font-mono text-[10px] text-amber-300">
                                曖昧表現:
                              </span>
                              {item.report.ambiguities.map((amb, idx) => (
                                <span
                                  key={idx}
                                  className="rounded border border-amber-500/40 bg-amber-500/15 px-1.5 py-0.5 font-mono text-[10px] text-amber-200"
                                >
                                  {amb}
                                </span>
                              ))}
                            </div>
                          )}
                        </div>
                      )
                    )}

                    <details className="mt-2">
                      <summary className="cursor-pointer font-mono text-[11px] text-slate-500 hover:text-slate-300">
                        発言原文を表示 ({item.speech.speech.length} 文字)
                      </summary>
                      <p className="mt-1.5 max-h-40 overflow-y-auto whitespace-pre-wrap rounded bg-slate-900/90 p-2.5 text-xs leading-relaxed text-slate-300">
                        {item.speech.speech}
                      </p>
                    </details>
                  </article>
                );
              })}
            </div>
          </section>
        </>
      )}
    </div>
  );
}
