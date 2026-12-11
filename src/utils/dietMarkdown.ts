import type {
  DietAnalysisSummary,
  DietSearchQuery,
  DietSpeechAnalysisResult,
  MeetingStats,
  PolygraphStatus,
  StatusCounts,
} from "../types";

interface ReliabilityMeta {
  statusLabel: string;
  reliabilityLabel: string;
  stars: string;
  score: number;
}

const RELIABILITY_MAP: Record<PolygraphStatus, ReliabilityMeta> = {
  Green: {
    statusLabel: "CONSISTENT",
    reliabilityLabel: "高（無矛盾・明確）",
    stars: "★★★★",
    score: 100,
  },
  Yellow: {
    statusLabel: "AMBIGUOUS",
    reliabilityLabel: "中（曖昧表現あり）",
    stars: "★★★☆",
    score: 65,
  },
  Orange: {
    statusLabel: "FORCED",
    reliabilityLabel: "要注意（暗黙前提で矛盾）",
    stars: "★★☆☆",
    score: 35,
  },
  Red: {
    statusLabel: "UNSAT",
    reliabilityLabel: "低（明示的矛盾を検出）",
    stars: "★☆☆☆",
    score: 0,
  },
};

function pct(part: number, total: number): string {
  if (total <= 0) return "0.0%";
  return `${((part / total) * 100).toFixed(1)}%`;
}

function calcReliabilityScore(counts: StatusCounts): number | null {
  const valid = counts.green + counts.yellow + counts.orange + counts.red;
  if (valid === 0) return null;
  const weighted =
    counts.green * RELIABILITY_MAP.Green.score +
    counts.yellow * RELIABILITY_MAP.Yellow.score +
    counts.orange * RELIABILITY_MAP.Orange.score +
    counts.red * RELIABILITY_MAP.Red.score;
  return Math.round(weighted / valid);
}

function scoreToGrade(score: number | null): string {
  if (score === null) return "判定不能";
  if (score >= 90) return `高 (${score}点)`;
  if (score >= 60) return `中 (${score}点)`;
  if (score >= 35) return `要注意 (${score}点)`;
  return `低 (${score}点)`;
}

function escapeCell(text: string): string {
  return text.replace(/\|/g, "\\|").replace(/\r?\n/g, " ").trim();
}

function excerptSpeech(raw: string, maxChars = 110): string {
  const singleLine = raw
    .replace(/^○[^\s　]+[\s　]+/, "")
    .replace(/\s+/g, " ")
    .trim();
  const chars = Array.from(singleLine);
  if (chars.length <= maxChars) return singleLine;
  return `${chars.slice(0, maxChars).join("")}…`;
}

function uniqueSpeakers(items: DietSpeechAnalysisResult[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const item of items) {
    if (!seen.has(item.speech.speaker)) {
      seen.add(item.speech.speaker);
      out.push(item.speech.speaker);
    }
  }
  return out;
}

function formatSpeakerList(names: string[], maxCount = 3): string {
  if (names.length === 0) return "不明";
  if (names.length <= maxCount) return names.map((n) => `${n}氏`).join("・");
  return `${names
    .slice(0, maxCount)
    .map((n) => `${n}氏`)
    .join("・")}ら${names.length}名`;
}

interface MeetingOutcomeSummary {
  headline: string;
  keyFactor: string;
  narrative: string;
}

function summarizeMeetingOutcome(
  meeting: MeetingStats,
  items: DietSpeechAnalysisResult[],
): MeetingOutcomeSummary {
  const redItems = items.filter((i) => i.report?.status === "Red");
  const orangeItems = items.filter((i) => i.report?.status === "Orange");
  const yellowItems = items.filter((i) => i.report?.status === "Yellow");
  const greenItems = items.filter((i) => i.report?.status === "Green");
  const totalAmbiguities = items.reduce(
    (acc, i) => acc + (i.report?.ambiguities.length ?? 0),
    0,
  );

  if (redItems.length > 0) {
    const speakers = formatSpeakerList(uniqueSpeakers(redItems));
    const coreTexts = redItems
      .flatMap((i) => i.report?.conflicting_texts ?? [])
      .slice(0, 2);
    const coreHint =
      coreTexts.length > 0
        ? `（衝突の核: 「${coreTexts.join("」⇔「")}」）`
        : "";
    return {
      headline: "明示的矛盾を検出（UNSAT）",
      keyFactor: `${speakers}の信頼性「低」発言（${redItems.length}件）`,
      narrative: `${speakers}の発言において明示的な論理矛盾が ${redItems.length} 件検出され、会議全体の論理的整合性が崩れる結果となった${coreHint}。`,
    };
  }

  if (orangeItems.length > 0) {
    const speakers = formatSpeakerList(uniqueSpeakers(orangeItems));
    return {
      headline: "暗黙の前提で矛盾（FORCED）",
      keyFactor: `${speakers}の信頼性「要注意」発言（${orangeItems.length}件）`,
      narrative: `明示的な発言同士は矛盾していないものの、${speakers}の発言（${orangeItems.length}件）では暗黙の前提を置くと論理矛盾が生じ、前提条件の擦り合わせに課題を残す結果となった。`,
    };
  }

  if (yellowItems.length > 0) {
    const speakers = formatSpeakerList(uniqueSpeakers(yellowItems));
    const sampleAmbs = yellowItems
      .flatMap((i) => i.report?.ambiguities ?? [])
      .slice(0, 3);
    const ambHint =
      sampleAmbs.length > 0 ? `（例: ${sampleAmbs.join(" / ")}）` : "";
    return {
      headline: "曖昧さを残し終了（AMBIGUOUS）",
      keyFactor: `${speakers}の信頼性「中」発言（曖昧表現 ${totalAmbiguities}件）`,
      narrative: `明確な論理矛盾は検出されなかったが、${speakers}の発言に計 ${totalAmbiguities} 件の曖昧・主観的表現が残り${ambHint}、定義や根拠の厳密さに余地を残す結果となった。`,
    };
  }

  if (greenItems.length > 0) {
    const speakers = formatSpeakerList(uniqueSpeakers(greenItems));
    return {
      headline: "論理的に整合（CONSISTENT）",
      keyFactor: `${speakers}の信頼性「高」発言（全${greenItems.length}件）`,
      narrative: `${speakers}による全 ${greenItems.length} 件の発言において矛盾・曖昧さともに検出されず、論理的に一貫した結果となった。`,
    };
  }

  return {
    headline: "判定不能（エラー）",
    keyFactor: `検証エラー ${meeting.counts.errors}件`,
    narrative: `対象発言（${meeting.total}件）の検証を完了できなかったため、会議の論理的帰結を判定できなかった。`,
  };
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

  // 会議 (issueId) ごとに発言を時系列グルーピング
  const resultsByMeeting = new Map<string, DietSpeechAnalysisResult[]>();
  for (const item of summary.results) {
    const list = resultsByMeeting.get(item.speech.issueId) ?? [];
    list.push(item);
    resultsByMeeting.set(item.speech.issueId, list);
  }
  for (const list of resultsByMeeting.values()) {
    list.sort((a, b) => a.speech.speechOrder - b.speech.speechOrder);
  }

  const overallScore = calcReliabilityScore(counts);

  lines.push("# UNSAT 国会会議録 信頼性・結果レポート");
  lines.push("");
  lines.push(`- **生成日時**: ${generatedAt}`);
  lines.push(
    `- **検証モード**: ${historyModeLabel} / 厳格度: ${strictMode ? "ON" : "OFF"}`,
  );
  lines.push(
    `- **対象規模**: ${summary.meetingStats.length} 会議 / ${summary.speakerStats.length} 名 / ${summary.totalAnalyzed} 発言（総合信頼性: **${scoreToGrade(overallScore)}**）${summary.cancelled ? " ※途中中断" : ""}`,
  );

  const conds: string[] = [];
  if (query.any.trim()) conds.push(`キーワード: \`${query.any.trim()}\``);
  if (query.speaker.trim()) conds.push(`発言者: \`${query.speaker.trim()}\``);
  if (query.nameOfHouse.trim()) conds.push(`院: ${query.nameOfHouse.trim()}`);
  if (query.nameOfMeeting.trim()) {
    conds.push(`会議名: ${query.nameOfMeeting.trim()}`);
  }
  if (query.from.trim() || query.until.trim()) {
    conds.push(
      `期間: ${query.from.trim() || "指定なし"} 〜 ${query.until.trim() || "指定なし"}`,
    );
  }
  if (conds.length > 0) {
    lines.push(`- **検索条件**: ${conds.join(" / ")}`);
  }

  // 1. エグゼクティブサマリー（会議別の結果一覧）
  lines.push("");
  lines.push("## 1. 会議別の結果サマリー（どの会議が・誰のどの信頼性の発言で・どうなったか）");
  lines.push("");
  lines.push("| 開催日 | 会議名 | 会議信頼性 | 決定打となった発言（誰・信頼性） | 会議の結果 |");
  lines.push("| --- | --- | --- | --- | --- |");
  for (const mt of summary.meetingStats) {
    const items = resultsByMeeting.get(mt.issueId) ?? [];
    const outcome = summarizeMeetingOutcome(mt, items);
    const title = `${mt.nameOfHouse} ${mt.nameOfMeeting} ${mt.issue}`.trim();
    const meetingScore = scoreToGrade(calcReliabilityScore(mt.counts));
    lines.push(
      `| ${mt.date} | ${escapeCell(title)} | ${meetingScore} | ${escapeCell(outcome.keyFactor)} | **${escapeCell(outcome.headline)}** |`,
    );
  }

  // 2. 会議別 詳細ストーリー
  lines.push("");
  lines.push("## 2. 会議別 検証ストーリー（詳細）");
  lines.push("");
  for (const mt of summary.meetingStats) {
    const items = resultsByMeeting.get(mt.issueId) ?? [];
    const outcome = summarizeMeetingOutcome(mt, items);
    const title = `${mt.nameOfHouse} ${mt.nameOfMeeting} ${mt.issue}`.trim();
    const meetingScore = scoreToGrade(calcReliabilityScore(mt.counts));

    lines.push(`### ${mt.date} ${title}`);
    lines.push("");
    lines.push(`- **結果**: **${outcome.headline}**（会議信頼性: ${meetingScore} / 検証 ${mt.total} 発言）`);
    lines.push(`- **総括**: ${outcome.narrative}`);
    if (mt.meetingUrl) {
      lines.push(`- **公式会議録**: ${mt.meetingUrl}`);
    }

    // この会議の発言者別信頼性内訳
    const perSpeaker = new Map<
      string,
      { group: string | null; counts: StatusCounts; total: number }
    >();
    for (const item of items) {
      const entry = perSpeaker.get(item.speech.speaker) ?? {
        group: item.speech.speakerPosition ?? item.speech.speakerGroup,
        counts: { green: 0, yellow: 0, orange: 0, red: 0, errors: 0 },
        total: 0,
      };
      entry.total += 1;
      if (item.report) {
        if (item.report.status === "Green") entry.counts.green += 1;
        else if (item.report.status === "Yellow") entry.counts.yellow += 1;
        else if (item.report.status === "Orange") entry.counts.orange += 1;
        else if (item.report.status === "Red") entry.counts.red += 1;
      } else {
        entry.counts.errors += 1;
      }
      perSpeaker.set(item.speech.speaker, entry);
    }

    lines.push("");
    lines.push("#### 発言者別の信頼性内訳");
    lines.push("");
    lines.push("| 発言者 | 役職・会派 | 発言数 | 信頼性スコア | 高(G) | 中(Y) | 要注意(O) | 低(R) |");
    lines.push("| --- | --- | ---: | --- | ---: | ---: | ---: | ---: |");
    for (const [spName, st] of perSpeaker.entries()) {
      lines.push(
        `| ${escapeCell(spName)} | ${escapeCell(st.group ?? "-")} | ${st.total} | ${scoreToGrade(calcReliabilityScore(st.counts))} | ${st.counts.green} | ${st.counts.yellow} | ${st.counts.orange} | ${st.counts.red} |`,
      );
    }

    lines.push("");
    lines.push("#### 議論の流れと各発言の信頼性");
    lines.push("");
    for (const item of items) {
      const sp = item.speech;
      const role = sp.speakerPosition ?? sp.speakerGroup;
      const roleText = role ? `（${role}）` : "";
      if (item.error || !item.report) {
        lines.push(
          `- **#${sp.speechOrder} ${sp.speaker}${roleText}** — [ERROR] 検証失敗: ${item.error ?? "不明なエラー"}`,
        );
        continue;
      }
      const meta = RELIABILITY_MAP[item.report.status];
      lines.push(
        `- **#${sp.speechOrder} ${sp.speaker}${roleText}** — 信頼性: **${meta.stars} ${meta.reliabilityLabel}**（${meta.statusLabel}）`,
      );
      lines.push(`  - 発言要旨: ${excerptSpeech(sp.speech)}`);
      if (item.assertions.length > 0) {
        const claims = item.assertions
          .filter((a) => !a.is_implicit_assumption)
          .slice(0, 2)
          .map((a) => `「${a.text}」`);
        if (claims.length > 0) {
          lines.push(`  - 抽出された主張: ${claims.join(" / ")}`);
        }
      }
      lines.push(`  - 判定理由: ${item.report.summary}`);
      if (item.report.conflicting_texts.length > 0) {
        lines.push(
          `  - **矛盾の核 (${item.report.conflicting_ids.join(" <-> ")})**: ${item.report.conflicting_texts
            .map((t) => `「${t}」`)
            .join(" ⇔ ")}`,
        );
      }
      if (item.report.ambiguities.length > 0) {
        lines.push(`  - 曖昧表現: ${item.report.ambiguities.join(" / ")}`);
      }
      if (sp.speechUrl) {
        lines.push(`  - 公式会議録: ${sp.speechUrl}`);
      }
    }

    lines.push("");
  }

  // 3. 発言者別 総合信頼性プロファイル
  lines.push("## 3. 発言者別 総合信頼性プロファイル");
  lines.push("");
  lines.push("| 発言者 | 所属会派 | 発言数 | 信頼性スコア | 高(G) | 中(Y) | 要注意(O) | 低(R) | 曖昧表現数 |");
  lines.push("| --- | --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |");
  for (const st of summary.speakerStats) {
    lines.push(
      `| ${escapeCell(st.speaker)} | ${escapeCell(st.speakerGroup ?? "-")} | ${st.total} | ${scoreToGrade(calcReliabilityScore(st.counts))} | ${st.counts.green} | ${st.counts.yellow} | ${st.counts.orange} | ${st.counts.red} | ${st.ambiguityCount} |`,
    );
  }

  // 4. 全体統計サマリー
  lines.push("");
  lines.push("## 4. 全体統計サマリー");
  lines.push("");
  lines.push("| 信頼性ランク | 判定ステータス | 件数 | 割合 |");
  lines.push("| --- | --- | ---: | ---: |");
  lines.push(
    `| ★★★★ 高（無矛盾・明確） | CONSISTENT (GREEN) | ${counts.green} | ${pct(counts.green, total)} |`,
  );
  lines.push(
    `| ★★★☆ 中（曖昧表現あり） | AMBIGUOUS (YELLOW) | ${counts.yellow} | ${pct(counts.yellow, total)} |`,
  );
  lines.push(
    `| ★★☆☆ 要注意（暗黙前提で矛盾） | FORCED (ORANGE) | ${counts.orange} | ${pct(counts.orange, total)} |`,
  );
  lines.push(
    `| ★☆☆☆ 低（明示的矛盾を検出） | UNSAT (RED) | ${counts.red} | ${pct(counts.red, total)} |`,
  );
  if (counts.errors > 0) {
    lines.push(`| - 判定不能 | ERROR | ${counts.errors} | ${pct(counts.errors, total)} |`);
  }

  lines.push("");
  return lines.join("\n");
}
