const DEMO_STATES = {
  Green: {
    angle: -58,
    accent: "#22c55e",
    panelClass: "is-green",
    jitter: false,
    summary: "矛盾は検出されませんでした（SAT）",
    core: null,
    statements: [
      { id: "S1", text: "Aliceは東京にいる。", conflict: false },
      { id: "S2", text: "Bobは大阪にいる。", conflict: false },
    ],
  },
  Yellow: {
    angle: -16,
    accent: "#eab308",
    panelClass: "is-yellow",
    jitter: false,
    summary: "矛盾なし・曖昧な表現を 1 件検出",
    core: null,
    statements: [
      { id: "S1", text: "この施策は「だいたい」効果があるはずだ。", conflict: false },
    ],
  },
  Orange: {
    angle: 28,
    accent: "#f97316",
    panelClass: "is-orange",
    jitter: false,
    summary: "暗黙の前提を含めた場合に矛盾を検出（FORCED）",
    core: "CORE: S1 <-> S2 <-> I1",
    statements: [
      { id: "S1", text: "Aliceは同時に東京にいる。", conflict: true },
      { id: "S2", text: "Aliceは同時に大阪にいる。", conflict: true },
      { id: "I1", text: "[暗黙の前提] 同一人物は同時に2都市に存在できない。", conflict: true },
    ],
  },
  Red: {
    angle: 64,
    accent: "#ef4444",
    panelClass: "is-red",
    jitter: true,
    summary: "明示的な発言間で論理矛盾を検出しました（UNSAT）",
    core: "CORE: S1 <-> S2",
    statements: [
      { id: "S1", text: "すべての優秀なエンジニアは残業しない。", conflict: true },
      { id: "S2", text: "田中は優秀なエンジニアだが、毎日残業している。", conflict: true },
      { id: "S3", text: "今日は快晴である。", conflict: false },
    ],
  },
};

function renderDemo(statusKey) {
  const state = DEMO_STATES[statusKey];
  if (!state) return;

  const panel = document.getElementById("demo-panel");
  const needle = document.getElementById("demo-needle");
  const jitter = document.getElementById("demo-needle-jitter");
  const poly = document.getElementById("demo-needle-poly");
  const pivot = document.getElementById("demo-pivot");
  const summary = document.getElementById("demo-summary");
  const coreBadge = document.getElementById("demo-core-badge");
  const statementsEl = document.getElementById("demo-statements");

  panel.classList.remove("is-green", "is-yellow", "is-orange", "is-red");
  panel.classList.add(state.panelClass);

  needle.style.transform = `rotate(${state.angle}deg)`;
  jitter.classList.toggle("demo-jitter", state.jitter);
  poly.setAttribute("fill", state.accent);
  pivot.setAttribute("stroke", state.accent);
  summary.textContent = state.summary;

  if (state.core) {
    coreBadge.textContent = state.core;
    coreBadge.classList.remove("is-hidden");
  } else {
    coreBadge.classList.add("is-hidden");
  }

  statementsEl.replaceChildren();
  for (const stmt of state.statements) {
    const row = document.createElement("div");
    row.className = stmt.conflict ? "demo-stmt is-conflict" : "demo-stmt";

    const idSpan = document.createElement("span");
    idSpan.className = "stmt-id";
    idSpan.textContent = stmt.id;

    const textSpan = document.createElement("span");
    textSpan.className = "stmt-text";
    textSpan.textContent = stmt.text;

    row.append(idSpan, textSpan);
    statementsEl.appendChild(row);
  }

  for (const btn of document.querySelectorAll(".status-pill")) {
    const active = btn.dataset.status === statusKey;
    btn.classList.toggle("is-active", active);
    btn.setAttribute("aria-selected", String(active));
  }
}

async function fetchLatestRelease() {
  const metaEl = document.getElementById("release-meta");
  const dmgLink = document.getElementById("primary-dmg-link");
  const dmgLabel = document.getElementById("primary-dmg-label");
  const heroBtn = document.getElementById("hero-download-btn");
  const heroBadge = document.getElementById("hero-version-badge");

  try {
    const resp = await fetch(
      "https://api.github.com/repos/7thCode/unsat/releases/latest",
      { headers: { Accept: "application/vnd.github+json" } },
    );
    if (!resp.ok) {
      metaEl.textContent =
        "GitHub Releases にまだ公開バイナリがありません。ソースビルドまたはリリース公開後にダウンロードできます。";
      return;
    }

    const release = await resp.json();
    const tag = release.tag_name || "latest";
    heroBadge.textContent = tag;

    const dmgAsset = (release.assets || []).find((a) =>
      a.name.endsWith(".dmg"),
    );

    if (dmgAsset) {
      const mb = (dmgAsset.size / (1024 * 1024)).toFixed(1);
      dmgLink.href = dmgAsset.browser_download_url;
      dmgLabel.textContent = `${dmgAsset.name} をダウンロード`;
      heroBtn.href = dmgAsset.browser_download_url;
      metaEl.textContent = `最新リリース: ${tag} (${mb} MB) — GitHub Releases から直接ダウンロード`;
    } else {
      dmgLink.href = release.html_url || "https://github.com/7thCode/unsat/releases";
      metaEl.textContent = `最新リリース: ${tag} — GitHub Releases ページから取得できます`;
    }
  } catch {
    metaEl.textContent =
      "GitHub Releases ページから最新バイナリを確認できます。";
  }
}

function setupCopyButton() {
  const btn = document.getElementById("copy-cmd-btn");
  const code = document.getElementById("install-cmd");
  if (!btn || !code) return;

  btn.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(code.textContent.trim());
      btn.textContent = "COPIED!";
      setTimeout(() => {
        btn.textContent = "COPY";
      }, 1600);
    } catch {
      btn.textContent = "FAILED";
    }
  });
}

document.addEventListener("DOMContentLoaded", () => {
  for (const btn of document.querySelectorAll(".status-pill")) {
    btn.addEventListener("click", () => renderDemo(btn.dataset.status));
  }
  renderDemo("Red");
  setupCopyButton();
  fetchLatestRelease();
});
