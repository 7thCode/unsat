import type { PolygraphStatus } from "../types";

interface PolygraphGaugeProps {
  status: PolygraphStatus | null;
  analyzing: boolean;
}

function getNeedleAngle(status: PolygraphStatus | null, analyzing: boolean): number {
  if (analyzing) return 0;
  switch (status) {
    case "Green":
      return -58;
    case "Yellow":
      return -16;
    case "Orange":
      return 28;
    case "Red":
      return 64;
    default:
      return -72;
  }
}

function getStatusAccent(status: PolygraphStatus | null): string {
  switch (status) {
    case "Green":
      return "#22c55e";
    case "Yellow":
      return "#eab308";
    case "Orange":
      return "#f97316";
    case "Red":
      return "#ef4444";
    default:
      return "#64748b";
  }
}

export function PolygraphGauge({ status, analyzing }: PolygraphGaugeProps) {
  const angle = getNeedleAngle(status, analyzing);
  const accent = getStatusAccent(status);
  const isRed = status === "Red" && !analyzing;

  const ticks = Array.from({ length: 25 }, (_, i) => {
    const deg = -75 + i * (150 / 24);
    const rad = ((deg - 90) * Math.PI) / 180;
    const isMajor = i % 4 === 0;
    const rOuter = 108;
    const rInner = isMajor ? 94 : 100;
    const x1 = 140 + rInner * Math.cos(rad);
    const y1 = 132 + rInner * Math.sin(rad);
    const x2 = 140 + rOuter * Math.cos(rad);
    const y2 = 132 + rOuter * Math.sin(rad);
    return { x1, y1, x2, y2, isMajor, key: i };
  });

  return (
    <div className="relative flex flex-col items-center justify-center rounded-lg border border-slate-800 bg-slate-950/90 px-4 py-3 shadow-inner">
      <div className="mb-1 flex w-full items-center justify-between font-mono text-[10px] tracking-widest text-slate-500">
        <span>POLYGRAPH METER</span>
        <span style={{ color: accent }}>
          {analyzing ? "SCANNING..." : status ? status.toUpperCase() : "STANDBY"}
        </span>
      </div>

      <svg
        viewBox="0 0 280 155"
        className="h-36 w-full max-w-[280px] select-none"
        role="img"
        aria-label={`ポリグラフ計器: ${analyzing ? "解析中" : status ?? "待機中"}`}
      >
        {/* 計器背景アーク */}
        <path
          d="M 32 132 A 108 108 0 0 1 248 132"
          fill="none"
          stroke="#1e293b"
          strokeWidth="12"
          strokeLinecap="butt"
        />

        {/* 4段階カラーゾーンアーク */}
        {/* GREEN (-75° to -35°) */}
        <path
          d="M 35.7 104 A 108 108 0 0 1 78.1 43.5"
          fill="none"
          stroke="#16a34a"
          strokeWidth="8"
          opacity={status === "Green" ? 1 : 0.35}
        />
        {/* YELLOW (-35° to +5°) */}
        <path
          d="M 78.1 43.5 A 108 108 0 0 1 149.4 24.4"
          fill="none"
          stroke="#ca8a04"
          strokeWidth="8"
          opacity={status === "Yellow" ? 1 : 0.35}
        />
        {/* ORANGE (+5° to +42°) */}
        <path
          d="M 149.4 24.4 A 108 108 0 0 1 212.3 51.7"
          fill="none"
          stroke="#ea580c"
          strokeWidth="8"
          opacity={status === "Orange" ? 1 : 0.35}
        />
        {/* RED (+42° to +75°) */}
        <path
          d="M 212.3 51.7 A 108 108 0 0 1 244.3 104"
          fill="none"
          stroke="#dc2626"
          strokeWidth="8"
          opacity={status === "Red" ? 1 : 0.35}
        />

        {/* 目盛り */}
        {ticks.map((t) => (
          <line
            key={t.key}
            x1={t.x1}
            y1={t.y1}
            x2={t.x2}
            y2={t.y2}
            stroke={t.isMajor ? "#94a3b8" : "#475569"}
            strokeWidth={t.isMajor ? 1.8 : 1}
          />
        ))}

        {/* ゾーンラベル */}
        <text x="48" y="88" fill="#4ade80" fontSize="8" fontFamily="monospace">
          OK
        </text>
        <text x="108" y="54" fill="#facc15" fontSize="8" fontFamily="monospace">
          AMB
        </text>
        <text x="166" y="58" fill="#fb923c" fontSize="8" fontFamily="monospace">
          IMP
        </text>
        <text x="206" y="88" fill="#f87171" fontSize="8" fontFamily="monospace">
          UNSAT
        </text>

        {/* ポリグラフ針 */}
        <g
          className="polygraph-needle"
          style={{ transform: `rotate(${angle}deg)` }}
        >
          <g className={isRed ? "polygraph-jitter" : undefined}>
            <polygon
              points="137.5,132 142.5,132 140.8,34 139.2,34"
              fill={accent}
            />
            <line
              x1="140"
              y1="132"
              x2="140"
              y2="34"
              stroke="#f8fafc"
              strokeWidth="0.9"
              opacity="0.7"
            />
          </g>
        </g>

        {/* 針のピボット */}
        <circle
          cx="140"
          cy="132"
          r="9"
          fill="#0f172a"
          stroke={accent}
          strokeWidth="2.5"
        />
        <circle cx="140" cy="132" r="3" fill="#e2e8f0" />
      </svg>
    </div>
  );
}
