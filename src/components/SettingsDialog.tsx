import { useEffect, useId, useRef, useState } from "react";
import type { EmbeddedLlmStatus, LlmConfig, LocalModelInfo } from "../types";

interface SettingsDialogProps {
  open: boolean;
  config: LlmConfig;
  localModels: LocalModelInfo[];
  embeddedStatus: EmbeddedLlmStatus;
  whisperModelPath: string;
  onRefreshModels: () => Promise<void>;
  onStartEmbedded: (ggufPath: string) => Promise<void>;
  onStopEmbedded: () => Promise<void>;
  onSave: (config: LlmConfig, whisperModelPath: string) => Promise<void>;
  onClose: () => void;
}

function formatBytes(bytes: number): string {
  if (!bytes) return "";
  const gb = bytes / (1024 * 1024 * 1024);
  return `${gb.toFixed(1)} GB`;
}

export function SettingsDialog({
  open,
  config,
  localModels,
  embeddedStatus,
  whisperModelPath,
  onRefreshModels,
  onStartEmbedded,
  onStopEmbedded,
  onSave,
  onClose,
}: SettingsDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const titleId = useId();

  const [endpoint, setEndpoint] = useState(config.endpoint);
  const [model, setModel] = useState(config.model);
  const [ggufPath, setGgufPath] = useState(embeddedStatus.model_path ?? "");
  const [modelPath, setModelPath] = useState(whisperModelPath);
  const [saving, setSaving] = useState(false);
  const [embeddedBusy, setEmbeddedBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setEndpoint(config.endpoint);
    setModel(config.model);
    setModelPath(whisperModelPath);
    if (embeddedStatus.model_path) {
      setGgufPath(embeddedStatus.model_path);
    }
  }, [config, whisperModelPath, embeddedStatus.model_path, open]);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      dialog.showModal();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open]);

  // Fallback light-dismiss for WebKit / browsers without native closedby="any"
  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if ("closedBy" in HTMLDialogElement.prototype) return;

    let pressedOutside = false;
    const isOutside = (e: PointerEvent) => {
      const r = dialog.getBoundingClientRect();
      return (
        e.clientX < r.left ||
        e.clientX > r.right ||
        e.clientY < r.top ||
        e.clientY > r.bottom
      );
    };

    const onDown = (e: PointerEvent) => {
      pressedOutside = isOutside(e);
    };
    const onUp = (e: PointerEvent) => {
      if (pressedOutside && isOutside(e)) {
        dialog.close();
      }
    };

    dialog.addEventListener("pointerdown", onDown);
    dialog.addEventListener("pointerup", onUp);
    return () => {
      dialog.removeEventListener("pointerdown", onDown);
      dialog.removeEventListener("pointerup", onUp);
    };
  }, []);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setSaving(true);
    setError(null);
    try {
      await onSave(
        { endpoint: endpoint.trim(), model: model.trim() },
        modelPath.trim(),
      );
      dialogRef.current?.close();
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleToggleEmbedded = async () => {
    setEmbeddedBusy(true);
    setError(null);
    try {
      if (embeddedStatus.running) {
        await onStopEmbedded();
      } else {
        await onStartEmbedded(ggufPath.trim());
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setEmbeddedBusy(false);
    }
  };

  return (
    <dialog
      ref={dialogRef}
      {...({ closedby: "any" } as Record<string, string>)}
      aria-labelledby={titleId}
      onClose={() => {
        if (dialogRef.current) {
          dialogRef.current.returnValue = "";
        }
        onClose();
      }}
      className="m-auto w-full max-w-xl rounded-xl border border-slate-700 bg-slate-900 p-0 text-slate-100 shadow-2xl"
    >
      <form onSubmit={handleSubmit} className="p-6">
        <div className="flex items-center justify-between border-b border-slate-800 pb-3">
          <h1
            id={titleId}
            className="font-mono text-sm font-bold tracking-wider text-slate-100"
          >
            LOCAL LLM / EMBEDDED ENGINE CONFIG
          </h1>
          <button
            type="button"
            onClick={() => dialogRef.current?.close()}
            aria-label="設定ダイアログを閉じる"
            className="rounded border border-slate-700 px-2 py-0.5 font-mono text-xs text-slate-400 hover:border-slate-500 hover:text-white"
          >
            ESC
          </button>
        </div>

        <div className="mt-4 space-y-4">
          {/* 検出済みローカルモデル（Ollama） */}
          <div className="rounded-lg border border-slate-800 bg-slate-950/70 p-3">
            <div className="flex items-center justify-between">
              <span className="font-mono text-xs font-semibold text-emerald-300">
                ローカル検出モデル (Ollama)
              </span>
              <button
                type="button"
                onClick={() => onRefreshModels().catch((e) => setError(String(e)))}
                className="rounded border border-slate-700 px-2 py-0.5 font-mono text-[10px] text-slate-300 hover:border-cyan-500/60 hover:text-cyan-200"
              >
                ↻ 再検出
              </button>
            </div>

            {localModels.length > 0 ? (
              <div className="mt-2 flex flex-wrap gap-1.5">
                {localModels.map((m) => {
                  const selected = model === m.name;
                  return (
                    <button
                      key={m.name}
                      type="button"
                      onClick={() => {
                        setModel(m.name);
                        setEndpoint("http://localhost:11434/v1/chat/completions");
                      }}
                      className={`rounded border px-2.5 py-1 font-mono text-[11px] transition ${
                        selected
                          ? "border-emerald-400 bg-emerald-500/20 text-emerald-100"
                          : "border-slate-700 bg-slate-900 text-slate-300 hover:border-slate-500"
                      }`}
                    >
                      {m.name}
                      {m.size_bytes > 0 && (
                        <span className="ml-1.5 text-[10px] text-slate-400">
                          ({formatBytes(m.size_bytes)})
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            ) : (
              <p className="mt-1.5 font-mono text-[11px] text-slate-500">
                Ollama モデルが見つかりません。Ollama を起動するか、下の内蔵 llama-server を使用してください。
              </p>
            )}
          </div>

          {/* 内蔵 llama-server (GGUF) */}
          <div className="rounded-lg border border-slate-800 bg-slate-950/70 p-3">
            <div className="flex items-center justify-between">
              <span className="font-mono text-xs font-semibold text-cyan-300">
                内蔵 llama-server (GGUF直起動)
              </span>
              <span
                className={`font-mono text-[10px] ${
                  embeddedStatus.running ? "text-emerald-400" : "text-slate-500"
                }`}
              >
                {embeddedStatus.running ? "● RUNNING" : "○ STOPPED"}
              </span>
            </div>

            <div className="mt-2 flex gap-2">
              <input
                type="text"
                value={ggufPath}
                onChange={(e) => setGgufPath(e.target.value)}
                placeholder="/path/to/model.gguf"
                className="flex-1 rounded-md border border-slate-700 bg-slate-900 px-2.5 py-1.5 font-mono text-xs text-slate-100 focus:border-cyan-500 focus:outline-none"
              />
              <button
                type="button"
                disabled={embeddedBusy || (!embeddedStatus.running && !ggufPath.trim())}
                onClick={handleToggleEmbedded}
                className={`rounded-md border px-3 py-1.5 font-mono text-xs font-semibold transition disabled:opacity-45 ${
                  embeddedStatus.running
                    ? "border-red-500/60 bg-red-500/20 text-red-200 hover:bg-red-500/30"
                    : "border-cyan-500/60 bg-cyan-600/20 text-cyan-200 hover:bg-cyan-600/30"
                }`}
              >
                {embeddedBusy
                  ? "処理中..."
                  : embeddedStatus.running
                    ? "停止"
                    : "内蔵起動"}
              </button>
            </div>
          </div>

          <div>
            <label
              htmlFor="llm-endpoint"
              className="block font-mono text-xs uppercase tracking-wider text-slate-400"
            >
              OpenAI互換エンドポイント URL
            </label>
            <input
              id="llm-endpoint"
              type="url"
              required
              autoFocus
              value={endpoint}
              onChange={(e) => setEndpoint(e.target.value)}
              placeholder="http://localhost:11434/v1/chat/completions"
              className="mt-1.5 w-full rounded-md border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 focus:border-cyan-500 focus:outline-none"
            />
          </div>

          <div>
            <label
              htmlFor="llm-model"
              className="block font-mono text-xs uppercase tracking-wider text-slate-400"
            >
              ローカルLLM モデル名
            </label>
            <input
              id="llm-model"
              type="text"
              required
              value={model}
              onChange={(e) => setModel(e.target.value)}
              placeholder="qwen2.5-coder:7b"
              className="mt-1.5 w-full rounded-md border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 focus:border-cyan-500 focus:outline-none"
            />
          </div>

          <div>
            <label
              htmlFor="whisper-model-path"
              className="block font-mono text-xs uppercase tracking-wider text-slate-400"
            >
              Whisper モデルパス（音声監視用・任意）
            </label>
            <input
              id="whisper-model-path"
              type="text"
              value={modelPath}
              onChange={(e) => setModelPath(e.target.value)}
              placeholder="/path/to/ggml-base.bin"
              className="mt-1.5 w-full rounded-md border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 focus:border-cyan-500 focus:outline-none"
            />
          </div>

          {error && (
            <p className="rounded border border-red-500/40 bg-red-950/60 px-3 py-2 font-mono text-xs text-red-300">
              {error}
            </p>
          )}
        </div>

        <div className="mt-6 flex items-center justify-end gap-2 border-t border-slate-800 pt-4">
          <button
            type="button"
            onClick={() => dialogRef.current?.close()}
            className="rounded-md border border-slate-700 bg-slate-800 px-3.5 py-1.5 font-mono text-xs text-slate-300 hover:bg-slate-700"
          >
            キャンセル
          </button>
          <button
            type="submit"
            disabled={saving}
            className="rounded-md border border-cyan-500/60 bg-cyan-600/20 px-4 py-1.5 font-mono text-xs font-semibold text-cyan-200 hover:bg-cyan-600/30 disabled:opacity-50"
          >
            {saving ? "保存中..." : "設定を適用"}
          </button>
        </div>
      </form>
    </dialog>
  );
}
