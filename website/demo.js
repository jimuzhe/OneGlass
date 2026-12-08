/* OneGlass 1:1 Interactive App Window & 4-Locale Controller */
(function () {
  "use strict";

  const APPLE_SVG =
    '<path d="M18.71 19.5c-.83 1.24-1.71 2.45-3.05 2.47-1.34.03-1.77-.79-3.29-.79-1.53 0-2 .77-3.27.82-1.31.05-2.3-1.32-3.14-2.53C4.25 17 2.94 12.45 4.7 9.39c.87-1.52 2.43-2.48 4.12-2.51 1.28-.02 2.5.87 3.29.87.78 0 2.26-1.07 3.81-.91.65.03 2.47.26 3.64 1.98-.09.06-2.17 1.28-2.15 3.81.03 3.02 2.65 4.03 2.68 4.04-.03.07-.42 1.44-1.38 2.83M15.96 6.32c.67-.81 1.12-1.94 1-3.07-.96.04-2.13.64-2.82 1.45-.61.7-.15 1.85-.99 2.96 1.07.08 2.15-.53 2.81-1.34z"/>';
  const WIN_SVG =
    '<path d="M3 5.55L10.95 4.4v7.15H3V5.55zm8.85-1.28L21 3v8.55h-9.15V4.27zM3 12.45h7.95v7.15L3 18.45v-6zm8.85 0H21V21l-9.15-1.27v-7.28z"/>';

  const MCP_SNIPPET =
    '{\n' +
    '  "mcpServers": {\n' +
    '    "oneglass": {\n' +
    '      "command": "/Applications/OneGlass.app/Contents/MacOS/OneGlass",\n' +
    '      "args": ["--mcp"]\n' +
    '    }\n' +
    '  }\n' +
    '}';

  const CLI_SNIPPET =
    '# List paired LAN devices\n' +
    'OneGlass cli peers\n\n' +
    '# Run a command or inspect screen on a paired PC\n' +
    'OneGlass cli exec "Windows Studio PC" "nvidia-smi"\n' +
    'OneGlass cli screenshot "Windows Studio PC"';

  function copySnippetText(text) {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).catch(() => {});
    }
  }

  const state = {
    locale: detectInitialLocale(),
    isWindowsVisitor: /Win/i.test(navigator.platform || navigator.userAgent || ""),
    view: "home", // "home" | "settings" | "remote"
    settingsTab: "gen", // "gen" | "disp" | "sec" | "about"
    stack: ["Studio PC"],
    pinCode: "4826",
    shareMonitors: false,
    swapKeys: true,
    clamshellAwake: true,
    adaptiveFill: true,
    remoteFill: false,
    allowAiControl: false,
    audioOnMonitor: false,
    muteRemoteSpeaker: true,
    requirePin: true,
    aiTab: "mcp",
    version: "2.4.3",
    macBytes: null,
    winBytes: null,
    toastTimer: null,
    remoteToastTimer: null
  };

  function detectInitialLocale() {
    const pageLoc = document.documentElement.getAttribute("data-page-locale");
    if (pageLoc && pageLoc !== "zh-Hans") {
      return pageLoc;
    }
    const ua = navigator.userAgent || "";
    if (/bot|crawl|spider|slurp|bingpreview|mediapartners/i.test(ua)) {
      return pageLoc || "zh-Hans";
    }
    const raw = (navigator.language || "zh-Hans").toLowerCase();
    if (raw.startsWith("zh-tw") || raw.startsWith("zh-hk") || raw.startsWith("zh-hant")) {
      return "zh-Hant";
    }
    if (raw.startsWith("zh")) return "zh-Hans";
    if (raw.startsWith("ja")) return "ja";
    if (raw.startsWith("en")) return "en";
    return pageLoc || "zh-Hans";
  }

  function t(key) {
    const dict = window.ONEGLASS_WEB_I18N || {};
    const tbl = dict[state.locale] || dict["en"] || {};
    return tbl[key] !== undefined ? tbl[key] : key;
  }

  function showWindowToast(msg) {
    const el = document.getElementById("ogWindowToast");
    if (!el) return;
    el.textContent = msg;
    el.classList.remove("hidden");
    clearTimeout(state.toastTimer);
    state.toastTimer = setTimeout(() => el.classList.add("hidden"), 2200);
  }

  function formatBytesLabel(bytes) {
    if (!bytes || bytes <= 0) return null;
    if (bytes >= 1024 * 1024) {
      return (bytes / (1024 * 1024)).toFixed(1) + " MB";
    }
    return Math.round(bytes / 1024) + " KB";
  }

  function applyLiveReleaseMetadata() {
    const verEl = document.getElementById("footerVersion");
    if (verEl && state.version) {
      verEl.textContent = "v" + state.version;
    }
    const macLabel = formatBytesLabel(state.macBytes);
    if (macLabel) {
      const macFoot = document.getElementById("footDlMacLink");
      if (macFoot) {
        macFoot.textContent = macFoot.textContent.replace(/\([^)]*\)/, "(" + macLabel + ")");
      }
    }
    const winLabel = formatBytesLabel(state.winBytes);
    if (winLabel) {
      const winFoot = document.getElementById("footDlWinLink");
      if (winFoot) {
        winFoot.textContent = winFoot.textContent.replace(/\([^)]*\)/, "(" + winLabel + ")");
      }
    }
  }

  function applyStaticCopy() {
    document.documentElement.lang = state.locale;
    document.title = t("metaTitle");
    const descMeta = document.querySelector('meta[name="description"]');
    if (descMeta) descMeta.setAttribute("content", t("metaDesc"));
    document.querySelectorAll("[data-i18n]").forEach((el) => {
      const k = el.getAttribute("data-i18n");
      if (k) el.textContent = t(k);
    });
    applyLiveReleaseMetadata();
  }

  function renderSettingsPane() {
    const body = document.getElementById("ogSettingsBody");
    if (!body) return;

    document.querySelectorAll("[data-stab]").forEach((btn) => {
      btn.classList.toggle("active", btn.getAttribute("data-stab") === state.settingsTab);
    });

    if (state.settingsTab === "gen") {
      body.innerHTML =
        '<div class="og-sec-block">' +
        '  <div class="og-sec-label">' + t("ogSecDevice") + "</div>" +
        '  <div class="og-card-group">' +
        '    <div class="og-row"><span class="og-row-title">' + t("ogDevName") + '</span><span class="og-row-right mono">MacBook Pro</span></div>' +
        '    <div class="og-row"><span class="og-row-title">' + t("ogLang") + '</span><span class="og-row-right">' + t("ogLangFollow") + " ▾</span></div>" +
        '    <div class="og-row">' +
        '      <div><div class="og-row-title">' + t("ogShareTitle") + '</div><div class="og-row-sub">' + t("ogShareSub") + "</div></div>" +
        '      <button type="button" class="og-switch ' + (state.shareMonitors ? "on" : "") + '" data-sw="share"></button>' +
        "    </div>" +
        "  </div>" +
        "</div>" +
        '<div class="og-sec-block">' +
        '  <div class="og-card-group">' +
        '    <div class="og-row">' +
        '      <div><div class="og-row-title">' + t("ogSwapTitle") + '</div><div class="og-row-sub">' + t("ogSwapSub") + "</div></div>" +
        '      <button type="button" class="og-switch ' + (state.swapKeys ? "on" : "") + '" data-sw="swap"></button>' +
        "    </div>" +
        '    <div class="og-row">' +
        '      <div><div class="og-row-title">' + t("ogClamshellTitle") + '</div><div class="og-row-sub">' + t("ogClamshellSub") + "</div></div>" +
        '      <button type="button" class="og-switch ' + (state.clamshellAwake ? "on" : "") + '" data-sw="clamshell"></button>' +
        "    </div>" +
        "  </div>" +
        "</div>";
    } else if (state.settingsTab === "disp") {
      body.innerHTML =
        '<div class="og-sec-block">' +
        '  <div class="og-sec-label">' + t("ogSecDisplay") + "</div>" +
        '  <div class="og-card-group">' +
        '    <div class="og-row">' +
        '      <div><div class="og-row-title">' + t("ogFillTitle") + '</div><div class="og-row-sub">' + t("ogFillSub") + "</div></div>" +
        '      <button type="button" class="og-switch ' + (state.adaptiveFill ? "on" : "") + '" data-sw="fill"></button>' +
        "    </div>" +
        '    <div class="og-row"><span class="og-row-title">' + t("ogResTitle") + '</span><span class="og-row-right">' + t("ogResAuto") + " ▾</span></div>" +
        '    <div class="og-row"><span class="og-row-title">' + t("ogFpsTitle") + '</span><span class="og-row-right mono">120 Hz ▾</span></div>' +
        '    <div class="og-row"><span class="og-row-title">' + t("ogBitrateTitle") + '</span><span class="og-row-right mono">100 Mbps ▾</span></div>' +
        "  </div>" +
        '  <div class="og-footnote"><span>' + t("ogWifiFoot") + '</span><button type="button" class="og-link-btn" id="openWifiModalLink">' + t("ogWifiOpen") + "</button></div>" +
        "</div>" +
        '<div class="og-sec-block">' +
        '  <div class="og-sec-label">' + t("ogSecAudio") + "</div>" +
        '  <div class="og-card-group">' +
        '    <div class="og-row"><span class="og-row-title">' + t("ogPlayOnMon") + '</span><button type="button" class="og-switch ' + (state.audioOnMonitor ? "on" : "") + '" data-sw="audmon"></button></div>' +
        '    <div class="og-row"><span class="og-row-title">' + t("ogMuteRemote") + '</span><button type="button" class="og-switch ' + (state.muteRemoteSpeaker ? "on" : "") + '" data-sw="muterem"></button></div>' +
        "  </div>" +
        "</div>";
    } else if (state.settingsTab === "sec") {
      body.innerHTML =
        '<div class="og-sec-block">' +
        '  <div class="og-sec-label">' + t("ogSecSecurity") + "</div>" +
        '  <div class="og-card-group">' +
        '    <div class="og-row">' +
        '      <div><div class="og-row-title">' + t("ogPinTitle") + '</div><div class="og-row-sub">' + t("ogPinSub") + "</div></div>" +
        '      <div class="og-row-right"><strong class="mono">' + state.pinCode + '</strong><button type="button" class="og-link-btn" id="resetPinInlineBtn">' + t("ogPinReset") + "</button></div>" +
        "    </div>" +
        '    <div class="og-row"><span class="og-row-title">' + t("ogReqPin") + '</span><button type="button" class="og-switch ' + (state.requirePin ? "on" : "") + '" data-sw="reqpin"></button></div>' +
        '    <div class="og-row"><span class="og-row-title">' + t("ogLocalIp") + '</span><span class="og-row-right mono">192.168.1.12</span></div>' +
        "  </div>" +
        "</div>" +
        '<div class="og-sec-block">' +
        '  <div class="og-sec-label">' + t("ogSecAi") + "</div>" +
        '  <div class="og-card-group">' +
        '    <div class="og-row">' +
        '      <div><div class="og-row-title">' + t("ogAiTitle") + '</div><div class="og-row-sub">' + t("ogAiSub") + "</div></div>" +
        '      <button type="button" class="og-switch ' + (state.allowAiControl ? "on" : "") + '" data-sw="ai"></button>' +
        "    </div>" +
        '    <div class="og-row">' +
        '      <button type="button" class="og-link-btn" id="demoCopyMcpBtn">' + t("ogCopyMcp") + "</button>" +
        '      <button type="button" class="og-link-btn" id="demoCopyCliBtn">' + t("ogCopyCli") + "</button>" +
        "    </div>" +
        "  </div>" +
        "</div>" +
        '<div class="og-sec-block">' +
        '  <div class="og-sec-label">' + t("ogSecPerm") + "</div>" +
        '  <div class="og-card-group">' +
        '    <div class="og-row"><span class="og-row-title">' + t("ogPermScreen") + '</span><span class="og-row-right" style="color:#28cd41;font-weight:600;">✓ ' + t("ogPermGranted") + "</span></div>" +
        '    <div class="og-row"><span class="og-row-title">' + t("ogPermAx") + '</span><span class="og-row-right" style="color:#28cd41;font-weight:600;">✓ ' + t("ogPermGranted") + "</span></div>" +
        "  </div>" +
        "</div>";
    } else {
      body.innerHTML =
        '<div class="og-sec-block">' +
        '  <div class="og-card-group">' +
        '    <div class="og-row"><span class="og-row-title">OneGlass</span><span class="og-row-right mono">v' + state.version + "</span></div>" +
        '    <div class="og-row"><span class="og-row-title">' + t("ogUpdateTitle") + '</span><button type="button" class="og-link-btn" id="demoCheckUpdateBtn">' + t("ogCheckUpdate") + "</button></div>" +
        '    <div class="og-row"><span class="og-row-title">' + t("ogGithubTitle") + '</span><button type="button" class="og-link-btn" id="demoStarGithubBtn">' + t("ogGithubStar") + "</button></div>" +
        "  </div>" +
        "</div>";
    }
  }

  function renderAll() {
    const appWin = document.getElementById("ogAppWindow");
    const remScreen = document.getElementById("ogRemoteScreen");
    const ctxLine = document.getElementById("stageContextLine");
    const remHint = document.getElementById("stageRemoteHint");
    const stackInline = document.getElementById("stackStatusInline");
    const joinSimBtn = document.getElementById("simPeerJoinBtn");
    const popSimBtn = document.getElementById("simPeerPopBtn");

    document.getElementById("ogPinTopValue").textContent = state.pinCode;

    if (state.view === "remote") {
      appWin.classList.add("hidden");
      remScreen.classList.remove("hidden");
      if (window.matchMedia && window.matchMedia("(hover: none), (max-width: 640px)").matches) {
        document.getElementById("ogRemoteHud").classList.add("visible");
      }
      ctxLine.classList.remove("hidden");
      remHint.classList.remove("hidden");
      stackInline.classList.add("hidden");
      joinSimBtn.classList.add("hidden");
      popSimBtn.classList.add("hidden");

      const remCanvas = document.getElementById("remDesktopCanvas");
      const fillBtn = document.getElementById("remToggleFillBtn");
      remCanvas.classList.toggle("fill", state.remoteFill);
      fillBtn.classList.toggle("active", state.remoteFill);
      fillBtn.textContent = state.remoteFill ? t("remFillOn") : t("remFillOff");
      return;
    }

    appWin.classList.remove("hidden");
    remScreen.classList.add("hidden");
    remHint.classList.add("hidden");

    const isSettings = state.view === "settings";
    document.getElementById("ogHomeStage").classList.toggle("hidden", isSettings);
    document.getElementById("ogSettingsStage").classList.toggle("hidden", !isSettings);
    document.getElementById("ogBackBtn").classList.toggle("hidden", !isSettings);
    document.getElementById("ogSettingsTabs").classList.toggle("hidden", !isSettings);
    document.getElementById("ogPinBadge").classList.toggle("hidden", isSettings);
    document.getElementById("ogSelfBadge").classList.toggle("hidden", isSettings);
    document.getElementById("ogGearBtn").classList.toggle("active", isSettings);

    if (isSettings) {
      renderSettingsPane();
    }

    const topOwner = state.stack[state.stack.length - 1];
    const macJoined = state.stack.includes("MacBook Pro");
    const thirdJoined = state.stack.includes("ThinkPad X1");

    const hasActiveStack = state.stack.length > 1;
    ctxLine.classList.toggle("hidden", !hasActiveStack);
    stackInline.classList.toggle("hidden", !hasActiveStack);
    stackInline.textContent = t("ogStackLabel") + state.stack.join(" → ");
    joinSimBtn.classList.toggle("hidden", !macJoined || thirdJoined);
    popSimBtn.classList.toggle("hidden", !thirdJoined);

    const hudCard = document.getElementById("ogMonitorHud");
    const hudEye = document.getElementById("ogHudEyebrow");
    const hudCap = document.getElementById("ogHudCaption");
    const extBtn = document.getElementById("ogExtendToggleBtn");
    const audBtn = document.getElementById("ogAudioRouteBtn");

    audBtn.textContent = state.audioOnMonitor ? t("ogAudioMonitor") : t("ogAudioLocal");

    if (macJoined && topOwner === "MacBook Pro") {
      hudCard.classList.add("is-active");
      hudEye.textContent = t("ogExtending");
      hudCap.textContent = t("ogLiveExtend");
      extBtn.textContent = t("ogLeaveExtend");
      extBtn.classList.add("is-leave");
      audBtn.classList.remove("hidden");
    } else if (macJoined && topOwner === "ThinkPad X1") {
      hudCard.classList.add("is-active");
      hudEye.textContent = t("ogQueued");
      hudCap.textContent = t("ogPreemptedBy");
      extBtn.textContent = t("ogLeaveExtend");
      extBtn.classList.add("is-leave");
      audBtn.classList.add("hidden");
    } else if (topOwner === "ThinkPad X1") {
      hudCard.classList.remove("is-active");
      hudEye.textContent = t("ogAvailable");
      hudCap.textContent = t("ogPreemptedBy");
      extBtn.textContent = t("ogJoinExtend");
      extBtn.classList.remove("is-leave");
      audBtn.classList.add("hidden");
    } else {
      hudCard.classList.remove("is-active");
      hudEye.textContent = t("ogAvailable");
      hudCap.textContent = t("ogShowingDesktop");
      extBtn.textContent = t("ogJoinExtend");
      extBtn.classList.remove("is-leave");
      audBtn.classList.add("hidden");
    }
  }

  function bindEvents() {
    const langSel = document.getElementById("langSelect");
    langSel.value = state.locale;
    langSel.addEventListener("change", (e) => {
      state.locale = e.target.value;
      applyStaticCopy();
      renderAll();
    });

    document.getElementById("ogExtendToggleBtn").addEventListener("click", () => {
      if (state.stack.includes("MacBook Pro")) {
        state.stack = state.stack.filter((d) => d !== "MacBook Pro");
      } else {
        state.stack.push("MacBook Pro");
      }
      renderAll();
    });

    document.getElementById("ogAudioRouteBtn").addEventListener("click", () => {
      state.audioOnMonitor = !state.audioOnMonitor;
      renderAll();
    });

    document.getElementById("ogEnterRemoteBtn").addEventListener("click", () => {
      state.view = "remote";
      document.getElementById("ogRemoteHud").classList.remove("visible");
      renderAll();
    });

    document.getElementById("ogGearBtn").addEventListener("click", () => {
      state.view = state.view === "settings" ? "home" : "settings";
      renderAll();
    });

    document.getElementById("ogBackBtn").addEventListener("click", () => {
      state.view = "home";
      renderAll();
    });

    document.getElementById("ogPinBadge").addEventListener("click", () => {
      showWindowToast(t("ogCode") + ": " + state.pinCode);
    });

    document.getElementById("ogSettingsTabs").addEventListener("click", (e) => {
      const btn = e.target.closest("[data-stab]");
      if (btn) {
        state.settingsTab = btn.getAttribute("data-stab");
        renderSettingsPane();
      }
    });

    document.getElementById("ogSettingsBody").addEventListener("click", (e) => {
      const sw = e.target.closest("[data-sw]");
      if (sw) {
        const k = sw.getAttribute("data-sw");
        if (k === "share") state.shareMonitors = !state.shareMonitors;
        if (k === "swap") state.swapKeys = !state.swapKeys;
        if (k === "clamshell") state.clamshellAwake = !state.clamshellAwake;
        if (k === "fill") state.adaptiveFill = !state.adaptiveFill;
        if (k === "audmon") state.audioOnMonitor = !state.audioOnMonitor;
        if (k === "muterem") state.muteRemoteSpeaker = !state.muteRemoteSpeaker;
        if (k === "reqpin") state.requirePin = !state.requirePin;
        if (k === "ai") state.allowAiControl = !state.allowAiControl;
        renderSettingsPane();
        return;
      }
      if (e.target.closest("#openWifiModalLink")) {
        document.getElementById("ogWifiModal").classList.remove("hidden");
        return;
      }
      if (e.target.closest("#resetPinInlineBtn")) {
        state.pinCode = String(Math.floor(1000 + Math.random() * 9000));
        renderAll();
      }
    });

    document.getElementById("ogWifiCloseBtn").addEventListener("click", () => {
      document.getElementById("ogWifiModal").classList.add("hidden");
    });

    document.getElementById("simPeerJoinBtn").addEventListener("click", () => {
      if (!state.stack.includes("ThinkPad X1")) {
        state.stack.push("ThinkPad X1");
        renderAll();
      }
    });

    document.getElementById("simPeerPopBtn").addEventListener("click", () => {
      if (state.stack.length > 1) {
        state.stack.pop();
        renderAll();
      }
    });

    // Remote Fullscreen Auto-Hiding Dark Frosted Glass Top Bar
    const remScreen = document.getElementById("ogRemoteScreen");
    const remHud = document.getElementById("ogRemoteHud");
    remScreen.addEventListener("mousemove", (e) => {
      if (state.view !== "remote") return;
      const r = remScreen.getBoundingClientRect();
      const y = e.clientY - r.top;
      if (y <= 34) {
        remHud.classList.add("visible");
      } else if (y > 82 && !remHud.matches(":hover")) {
        if (!window.matchMedia || !window.matchMedia("(hover: none), (max-width: 640px)").matches) {
          remHud.classList.remove("visible");
        }
      }
    });
    remScreen.addEventListener("mouseleave", () => {
      if (!window.matchMedia || !window.matchMedia("(hover: none), (max-width: 640px)").matches) {
        remHud.classList.remove("visible");
      }
    });
    remScreen.addEventListener("click", (e) => {
      if (state.view !== "remote") return;
      if (e.target && e.target.closest && e.target.closest("#ogRemoteHud")) return;
      if (window.matchMedia && window.matchMedia("(hover: none), (max-width: 640px)").matches) {
        remHud.classList.toggle("visible");
      }
    });

    const settingsBody = document.getElementById("ogSettingsBody");
    if (settingsBody) {
      settingsBody.addEventListener("click", (e) => {
        const tEl = e.target;
        if (tEl && tEl.id === "demoCheckUpdateBtn") {
          showWindowToast(t("ogUpToDateToast") + " (v" + state.version + ")");
        } else if (tEl && tEl.id === "demoStarGithubBtn") {
          window.open("https://github.com/jimuzhe/OneGlass", "_blank", "noopener,noreferrer");
        } else if (tEl && tEl.id === "demoCopyMcpBtn") {
          copySnippetText(MCP_SNIPPET);
          showWindowToast(t("ogCopiedMcpToast"));
        } else if (tEl && tEl.id === "demoCopyCliBtn") {
          copySnippetText(CLI_SNIPPET);
          showWindowToast(t("ogCopiedCliToast"));
        }
      });
    }

    document.getElementById("remToggleFillBtn").addEventListener("click", () => {
      state.remoteFill = !state.remoteFill;
      renderAll();
    });

    const aiTabs = document.getElementById("aiCodeTabs");
    const aiCodeEl = document.getElementById("aiCodeBlock");
    const aiCopyBtn = document.getElementById("aiCodeCopyBtn");
    if (aiTabs && aiCodeEl) {
      aiTabs.addEventListener("click", (e) => {
        const btn = e.target.closest("[data-aitab]");
        if (!btn) return;
        state.aiTab = btn.getAttribute("data-aitab") || "mcp";
        aiTabs.querySelectorAll("[data-aitab]").forEach((b) => {
          b.classList.toggle("active", b === btn);
        });
        aiCodeEl.textContent = state.aiTab === "cli" ? CLI_SNIPPET : MCP_SNIPPET;
      });
    }
    if (aiCopyBtn && aiCodeEl) {
      aiCopyBtn.addEventListener("click", () => {
        copySnippetText(aiCodeEl.textContent || "");
        aiCopyBtn.textContent = t("aiCopiedBtn");
        setTimeout(() => {
          aiCopyBtn.textContent = t("aiCopyBtn");
        }, 1600);
      });
    }

    document.getElementById("remSendFileBtn").addEventListener("click", () => {
      const toast = document.getElementById("remTransferToast");
      toast.textContent = t("remSentToast");
      toast.classList.remove("hidden");
      clearTimeout(state.remoteToastTimer);
      state.remoteToastTimer = setTimeout(() => toast.classList.add("hidden"), 2600);
    });

    document.getElementById("remExitBtn").addEventListener("click", () => {
      state.view = "home";
      renderAll();
    });
  }

  async function syncLatestReleaseVersion() {
    try {
      const macBtn = document.getElementById("macDownloadBtn");
      const versionUrl = macBtn && macBtn.href
        ? new URL("version.json", macBtn.href).toString()
        : "./downloads/version.json";
      const resp = await fetch(versionUrl, { cache: "no-cache" });
      if (!resp.ok) return;
      const info = await resp.json();
      if (!info || !info.ok || !info.version) return;
      state.version = String(info.version);
      state.macBytes = typeof info.macBytes === "number" ? info.macBytes : null;
      state.winBytes = typeof info.winBytes === "number" ? info.winBytes : null;
      applyLiveReleaseMetadata();
      if (state.view === "settings" && state.settingsTab === "about") {
        renderSettingsPane();
      }
    } catch (_) {}
  }

  applyStaticCopy();
  bindEvents();
  renderAll();
  syncLatestReleaseVersion();
})();
