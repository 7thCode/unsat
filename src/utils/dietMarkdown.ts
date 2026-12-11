import type {
  DietAnalysisSummary,
  DietSearchQuery,
  PolygraphStatus,
} from "../types";

const STATUS_LABEL: Record<PolygraphStatus, string> = {
  Green: "CONSISTENT (GREEN)",
  Yellow: "AMBIGUOUS (YELLOW)",
  Orange: "FORCED (ORANGE)",
  Red: "UNSAT (RED)",
};

function pct(part: number, total: number): string {
  if (total <= 0) return "0.0%";
  return `${((part / total) * 100).toFixed(1)}%`;
}

function escapeCell(text: string): string {
  return text.replace(/\|/g, "\\|").replace(/\r?\n/g, " ").trim();
}

export function buildDietMarkdownReport(options: {
  query: DietSearchQuery;
  summary: DietAnalysisSummary;
  historyModeLabel: string;
  strictMode: boolean;
}): string {
  const { query, summary, historyModeLabel, strictMode } = options;
  const total = summary.totalAnalyzed;
  const { counts } = summary;
  const lines: string[] = [];

  const now = new Date();
  const generatedAt = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(
    now.getDate(),
  ).padStart(2, "0")} ${String(now.getHours()).padStart(2, "0")}:${String(
    now.getMinutes(),
  ).padStart(2, "0")}`;

  lines.push("# UNSAT 国会会議録 論理検証レポート");
  lines.push("");
  lines.push(`- **生成日時**: ${generatedAt}`);
  lines.push(`- **検証モード**: ${historyModeLabel} / 厳格度: ${strictMode ? "ON" : "OFF"}`);
  lines.push(
    `- **検証件数**: ${summary.totalAnalyzed} / ${summary.totalRequested} 件${summary.cancelled ? "（途中中断）" : ""}`,
  );

  const conds: string[] = [];
  if (query.any.trim()) conds.push(`キーワード: \`${query.any.trim()}\``);
  if (query.speaker.trim()) conds.push(`発言者: \`${query.speaker.trim()}\``);
  if (query.nameOfHouse.trim()) conds.push(`院: ${query.nameOfHouse.trim()}`);
  if (query.nameOfMeeting.trim()) conds.push(`会議名: ${query.nameOfMeeting.trim()}`);
  if (query.from.trim() || query.until.trim()) {
    conds.push(`期間: ${query.from.trim() || "指定なし"} 〜 ${query.until.trim() || "指定なし"}`);
  }
  if (conds.length > 0) {
    lines.push(`- **検索条件**: ${conds.join(" / ")}`);
  }

  lines.push("");
  lines.push("## 1. 全体統計サマリー");
  lines.push("");
  lines.push("| 判定 | 件数 | 割合 |");
  lines.push("| --- | ---: | ---: |");
  lines.push(`| CONSISTENT (GREEN) | ${counts.green} | ${pct(counts.green, total)} |`);
  lines.push(`| AMBIGUOUS (YELLOW) | ${counts.yellow} | ${pct(counts.yellow, total)} |`);
  lines.push(`| FORCED (ORANGE) | ${counts.orange} | ${pct(counts.orange, total)} |`);
  lines.push(`| UNSAT (RED) | ${counts.red} | ${pct(counts.red, total)} |`);
  if (counts.errors > 0) {
    lines.push(`| ERROR | ${counts.errors} | ${pct(counts.errors, total)} |`);
  }

  const conflicts = summary.results.filter(
    (r) => r.report && (r.report.status === "Red" || r.report.status === "Orange"),
  );

  lines.push("");
  lines.push(`## 2. 検出された矛盾ハイライト (${conflicts.length} 件)`);
  lines.push("");
  if (conflicts.length === 0) {
    lines.push("明示的矛盾（UNSAT）および暗黙の前提による矛盾（FORCED）は検出されませんでした。");
  } else {
    for (const item of conflicts) {
      const rep = item.report!;
      const sp = item.speech;
      lines.push(
        `### [${STATUS_LABEL[rep.status]}] ${sp.speaker}（${sp.date} ${sp.nameOfHouse} ${sp.nameOfMeeting}）`,
      );
      lines.push("");
      lines.push(`- **サマリー**: ${rep.summary}`);
      if (rep.conflicting_ids.length > 0) {
        lines.push(`- **矛盾の核 (UNSAT Core)**: \`${rep.conflicting_ids.join(" <-> ")}\``);
      }
      if (rep.conflicting_texts.length > 0) {
        for (const t of rep.conflicting_texts) {
          lines.push(`  - 「${t}」`);
        }
      }
      if (sp.speechUrl) {
        lines.push(`- **公式会議録**: ${sp.speechUrl}`);
      }
      lines.push("");
    }
  }

  lines.push("");
  lines.push("## 3. 発言者別統計");
  lines.push("");
  lines.push("| 発言者 | 所属会派 | 件数 | GREEN | YELLOW | ORANGE | RED | 曖昧表現数 |");
  lines.push("| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |");
  for (const st of summary.speakerStats) {
    lines.push(
      `| ${escapeCell(st.speaker)} | ${escapeCell(st.speakerGroup ?? "-")} | ${st.total} | ${st.counts.green} | ${st.counts.yellow} | ${st.counts.orange} | ${st.counts.red} | ${st.ambiguityCount} |`,
    );
  }

  lines.push("");
  lines.push("## 4. 会議（スレッド）別統計");
  lines.push("");
  lines.push("| 日付 | 会議名 | 件数 | GREEN | YELLOW | ORANGE | RED | 原文 |");
  lines.push("| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |");
  for (const mt of summary.meetingStats) {
    const title = `${mt.nameOfHouse} ${mt.nameOfMeeting} ${mt.issue}`.trim();
    const link = mt.meetingUrl ? `[開く](${mt.meetingUrl})` : "-";
    lines.push(
      `| ${mt.date} | ${escapeCell(title)} | ${mt.total} | ${mt.counts.green} | ${mt.counts.yellow} | ${mt.counts.orange} | ${mt.counts.red} | ${link} |`,
    );
  }

  lines.push("");
  lines.push("## 5. 発言別 検証詳細");
  lines.push("");
  for (const item of summary.results) {
    const sp = item.speech;
    const statusText = item.report ? STATUS_LABEL[item.report.status] : "ERROR";
    const groupText = sp.speakerPosition
      ? `（${sp.speakerPosition}）`
      : sp.speakerGroup
        ? `（${sp.speakerGroup}）`
        : "";
    lines.push(
      `- **[${statusText}] ${sp.speaker}${groupText}** — ${sp.date} ${sp.nameOfHouse} ${sp.nameOfMeeting} ${sp.issue}`,
    );
    if (item.error) {
      lines.push(`  - エラー: ${item.error}`);
    } else if (item.report) {
      lines.push(`  - 判定: ${item.report.summary}`);
      if (item.report.ambiguities.length > 0) {
        lines.push(`  - 曖昧表現: ${item.report.ambiguities.join(" / ")}`);
      }
    }
    if (sp.speechUrl) {
      lines.push(`  - 公式会議録: ${sp.speechUrl}`);
    }
  }

  lines.push("");
  return lines.join("\n");
}
