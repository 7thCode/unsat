import type {
  AmbiguityRole,
  DietAnalysisSummary,
  DietSearchQuery,
  DietSpeechAnalysisResult,
  MeetingStats,
  PolygraphStatus,
  SpeechAct,
  StatusCounts,
} from "../types";

const SPEECH_ACT_LABEL: Record<SpeechAct, string> = {
  Claim: "主張",
  Question: "質問",
  ClarificationRequest: "明確化要求",
  Procedural: "儀礼・進行",
};

const AMBIGUITY_ROLE_LABEL: Record<AmbiguityRole, string> = {
  INTRODUCED: "導入",
  REFERENCED: "参照",
  CHALLENGED: "指摘・追及",
  EXPLAINED: "複数解釈を説明",
  RESOLVED: "解消",
};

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
  const evaluableItems = items.filter((i) => !i.notApplicable && !i.error && i.report);
  const redItems = evaluableItems.filter((i) => i.report?.status === "Red");
  const orangeItems = evaluableItems.filter((i) => i.report?.status === "Orange");
  const yellowItems = evaluableItems.filter((i) => i.report?.status === "Yellow");
  const greenItems = evaluableItems.filter((i) => i.report?.status === "Green");
  const uniqueAmbCount = meeting.uniqueAmbiguities.length;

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
    const sampleAmbs = meeting.uniqueAmbiguities
      .slice(0, 3)
      .map((a) => `${a.id}:${a.text}`);
    const ambHint =
      sampleAmbs.length > 0 ? `（例: ${sampleAmbs.join(" / ")}）` : "";
    return {
      headline: "曖昧さを残し終了（AMBIGUOUS）",
      keyFactor: `${speakers}の曖昧発言（ユニーク曖昧事項 ${uniqueAmbCount}件）`,
      narrative: `明確な論理矛盾は検出されなかったが、${speakers}の発言により計 ${uniqueAmbCount} 件のユニークな曖昧・未定義事項が残り${ambHint}、定義や根拠の厳密さに余地を残す結果となった。`,
    };
  }

  if (greenItems.length > 0) {
    const speakers = formatSpeakerList(uniqueSpeakers(greenItems));
    return {
      headline: "論理的に整合（CONSISTENT）",
      keyFactor: `${speakers}の信頼性「高」発言（有効 ${greenItems.length}件）`,
      narrative: `${speakers}による有効検証対象 ${greenItems.length} 件の発言において矛盾・曖昧さともに検出されず、論理的に一貫した結果となった。`,
    };
  }

  if (meeting.counts.notApplicable > 0 && meeting.counts.errors === 0) {
    return {
      headline: "検証対象外のみ（実質的主張なし）",
      keyFactor: `儀礼的・進行発言 ${meeting.counts.notApplicable}件`,
      narrative: `対象発言（${meeting.total}件）はいずれも挨拶・議事進行等で実質的な論理主張が抽出されなかったため、評価対象外となった。`,
    };
  }

  return {
    headline: "判定不能（エラー）",
    keyFactor: `検証エラー ${meeting.counts.errors}件`,
    narrative: `対象発言（${meeting.total}件）の検証を完了できなかったため、会議の論理的帰結を判定できなかった。`,
  };
}

export const APP_VERSION = "0.1.0";
export const PIPELINE_SCHEMA_VERSION = "v3-grounded-structured";
export const REPORT_VERSION = "v3";

export function buildDietMarkdownReport(options: {
  query: DietSearchQuery;
  summary: DietAnalysisSummary;
  historyModeLabel: string;
  strictMode: boolean;
  llmModel?: string;
}): string {
  const { query, summary, historyModeLabel, strictMode, llmModel } = options;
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
  const evaluableTotal =
    counts.green + counts.yellow + counts.orange + counts.red;

  const buildMode = (import.meta as { env?: { DEV?: boolean } }).env?.DEV
    ? "dev"
    : "release";

  lines.push("# UNSAT 国会会議録 信頼性・結果レポート");
  lines.push("");
  lines.push(`- **生成日時**: ${generatedAt}`);
  lines.push(
    `- **実行環境**: UNSAT v${APP_VERSION} (${buildMode}) / Pipeline: \`${PIPELINE_SCHEMA_VERSION}\` / Report: \`${REPORT_VERSION}\` / Model: \`${llmModel || "unknown"}\``,
  );
  lines.push(
    `- **検証モード**: ${historyModeLabel} / 厳格度: ${strictMode ? "ON" : "OFF"}`,
  );
  lines.push(
    `- **対象規模**: ${summary.meetingStats.length} 会議 / ${summary.speakerStats.length} 名 / ${summary.totalAnalyzed} 発言（有効検証 ${evaluableTotal} 件・検証対象外 ${counts.notApplicable} 件 / 総合信頼性: **${scoreToGrade(overallScore)}**）${summary.cancelled ? " ※途中中断" : ""}`,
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
        counts: {
          green: 0,
          yellow: 0,
          orange: 0,
          red: 0,
          notApplicable: 0,
          errors: 0,
        },
        total: 0,
      };
      entry.total += 1;
      if (item.notApplicable) {
        entry.counts.notApplicable += 1;
      } else if (item.report) {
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
    lines.push("| 発言者 | 役職・会派 | 発言数 | 信頼性スコア | 高(G) | 中(Y) | 要注意(O) | 低(R) | 対象外 |");
    lines.push("| --- | --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |");
    for (const [spName, st] of perSpeaker.entries()) {
      lines.push(
        `| ${escapeCell(spName)} | ${escapeCell(st.group ?? "-")} | ${st.total} | ${scoreToGrade(calcReliabilityScore(st.counts))} | ${st.counts.green} | ${st.counts.yellow} | ${st.counts.orange} | ${st.counts.red} | ${st.counts.notApplicable} |`,
      );
    }

    if (mt.uniqueAmbiguities.length > 0) {
      lines.push("");
      lines.push(
        `#### 会議内の意味的ユニーク曖昧事項 (${mt.uniqueAmbiguities.length} 件)`,
      );
      lines.push("");
      lines.push(
        "| ID | 対象用語 | 種別 | 内容 | 状態 | 初出 | 導入者 | 指摘者(CHALLENGED) | 言及発言 |",
      );
      lines.push("| --- | --- | --- | --- | --- | --- | --- | --- | --- |");
      for (const amb of mt.uniqueAmbiguities) {
        const introduced =
          amb.introducedBy.length > 0 ? amb.introducedBy.join("・") : "-";
        const challenged =
          amb.challengedBy.length > 0 ? amb.challengedBy.join("・") : "-";
        const refs = amb.references.map((n) => `#${n}`).join(", ");
        lines.push(
          `| \`${amb.id}\` | ${escapeCell(amb.term)} | ${amb.category} | ${escapeCell(amb.text)} | ${amb.status} | #${amb.firstObservedAt} | ${escapeCell(introduced)} | ${escapeCell(challenged)} | ${refs} |`,
        );
      }

      const unresolved = mt.uniqueAmbiguities.filter(
        (a) => a.status !== "RESOLVED",
      );
      if (unresolved.length > 0) {
        lines.push("");
        lines.push("#### 議論を前進させるための確認課題（未解決の定義・前提）");
        lines.push("");
        for (const amb of unresolved) {
          lines.push(
            `- **\`${amb.id}\` ${amb.term}**（${amb.category}）: ${amb.text}`,
          );
        }
      }
    }

    lines.push("");
    lines.push("#### 議論の流れと各発言の構造・信頼性");
    lines.push("");
    for (const item of items) {
      const sp = item.speech;
      const role = sp.speakerPosition ?? sp.speakerGroup;
      const roleText = role ? `（${role}）` : "";
      const actLabel = SPEECH_ACT_LABEL[item.speechAct ?? "Claim"] ?? "主張";
      if (item.notApplicable) {
        lines.push(
          `- **#${sp.speechOrder} ${sp.speaker}${roleText}** [${actLabel}] — **[検証対象外]** 実質的な論理主張なし（挨拶・進行等）`,
        );
        lines.push(`  - 発言要旨: ${excerptSpeech(sp.speech)}`);
        continue;
      }
      if (item.error || !item.report) {
        lines.push(
          `- **#${sp.speechOrder} ${sp.speaker}${roleText}** [${actLabel}] — [ERROR] 検証失敗: ${item.error ?? "不明なエラー"}`,
        );
        continue;
      }
      const meta = RELIABILITY_MAP[item.report.status];
      lines.push(
        `- **#${sp.speechOrder} ${sp.speaker}${roleText}** [${actLabel}] — 信頼性: **${meta.stars} ${meta.reliabilityLabel}**（${meta.statusLabel}）`,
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
      if (item.structuredAmbiguities && item.structuredAmbiguities.length > 0) {
        const selfAmbs = item.structuredAmbiguities.filter(
          (a) => a.role === "INTRODUCED" || a.role === "REFERENCED",
        );
        const nonPenaltyAmbs = item.structuredAmbiguities.filter(
          (a) =>
            a.role === "CHALLENGED" ||
            a.role === "EXPLAINED" ||
            a.role === "RESOLVED",
        );
        if (selfAmbs.length > 0) {
          lines.push(
            `  - 自己曖昧表現: ${selfAmbs
              .map(
                (a) =>
                  `[${AMBIGUITY_ROLE_LABEL[a.role]}/${a.category}] ${a.term}: ${a.description}${a.evidence ? `（根拠:「${a.evidence}」）` : ""}`,
              )
              .join(" / ")}`,
          );
        }
        if (nonPenaltyAmbs.length > 0) {
          lines.push(
            `  - 曖昧さの指摘・説明・解消（減点対象外）: ${nonPenaltyAmbs
              .map(
                (a) =>
                  `[${AMBIGUITY_ROLE_LABEL[a.role]}] ${a.term}: ${a.description}${a.evidence ? `（根拠:「${a.evidence}」）` : ""}`,
              )
              .join(" / ")}`,
          );
        }
      } else if (item.report.ambiguities.length > 0) {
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
  lines.push(
    "| 発言者 | 所属会派 | 発言数 | 信頼性スコア | 高(G) | 中(Y) | 要注意(O) | 低(R) | 対象外 | 自己曖昧数 | 曖昧指摘数 |",
  );
  lines.push("| --- | --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |");
  for (const st of summary.speakerStats) {
    lines.push(
      `| ${escapeCell(st.speaker)} | ${escapeCell(st.speakerGroup ?? "-")} | ${st.total} | ${scoreToGrade(calcReliabilityScore(st.counts))} | ${st.counts.green} | ${st.counts.yellow} | ${st.counts.orange} | ${st.counts.red} | ${st.counts.notApplicable} | ${st.ambiguityCount} | ${st.challengedCount} |`,
    );
  }

  // 4. 全体統計サマリー
  lines.push("");
  lines.push("## 4. 全体統計サマリー");
  lines.push("");
  lines.push("| 信頼性ランク | 判定ステータス | 件数 | 全発言比 | 有効検証比 |");
  lines.push("| --- | --- | ---: | ---: | ---: |");
  lines.push(
    `| ★★★★ 高（無矛盾・明確） | CONSISTENT (GREEN) | ${counts.green} | ${pct(counts.green, total)} | ${pct(counts.green, evaluableTotal)} |`,
  );
  lines.push(
    `| ★★★☆ 中（曖昧表現あり） | AMBIGUOUS (YELLOW) | ${counts.yellow} | ${pct(counts.yellow, total)} | ${pct(counts.yellow, evaluableTotal)} |`,
  );
  lines.push(
    `| ★★☆☆ 要注意（暗黙前提で矛盾） | FORCED (ORANGE) | ${counts.orange} | ${pct(counts.orange, total)} | ${pct(counts.orange, evaluableTotal)} |`,
  );
  lines.push(
    `| ★☆☆☆ 低（明示的矛盾を検出） | UNSAT (RED) | ${counts.red} | ${pct(counts.red, total)} | ${pct(counts.red, evaluableTotal)} |`,
  );
  if (counts.notApplicable > 0) {
    lines.push(
      `| - 検証対象外（挨拶・進行等） | NOT APPLICABLE | ${counts.notApplicable} | ${pct(counts.notApplicable, total)} | - |`,
    );
  }
  if (counts.errors > 0) {
    lines.push(
      `| - 判定不能 | ERROR | ${counts.errors} | ${pct(counts.errors, total)} | - |`,
    );
  }

  lines.push("");
  return lines.join("\n");
}
