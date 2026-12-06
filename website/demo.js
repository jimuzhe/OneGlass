/* OneGlass Interactive Studio Desk Sandbox & 4-Locale Controller */
(function () {
  "use strict";

  const APPLE_SVG =
    '<path d="M18.71 19.5c-.83 1.24-1.71 2.45-3.05 2.47-1.34.03-1.77-.79-3.29-.79-1.53 0-2 .77-3.27.82-1.31.05-2.3-1.32-3.14-2.53C4.25 17 2.94 12.45 4.7 9.39c.87-1.52 2.43-2.48 4.12-2.51 1.28-.02 2.5.87 3.29.87.78 0 2.26-1.07 3.81-.91.65.03 2.47.26 3.64 1.98-.09.06-2.17 1.28-2.15 3.81.03 3.02 2.65 4.03 2.68 4.04-.03.07-.42 1.44-1.38 2.83M15.96 6.32c.67-.81 1.12-1.94 1-3.07-.96.04-2.13.64-2.82 1.45-.61.7-.15 1.85-.99 2.96 1.07.08 2.15-.53 2.81-1.34z"/>';
  const WIN_SVG =
    '<path d="M3 5.55L10.95 4.4v7.15H3V5.55zm8.85-1.28L21 3v8.55h-9.15V4.27zM3 12.45h7.95v7.15L3 18.45v-6zm8.85 0H21V21l-9.15-1.27v-7.28z"/>';

  const state = {
    locale: detectInitialLocale(),
    isWindowsVisitor: /Win/i.test(navigator.platform || navigator.userAgent || ""),
    scenario: "extend", // "extend" | "stack" | "remote" | "settings"
    appView: "stage", // "stage" | "settings"
    settingsTab: "gen", // "gen" | "disp" | "sec" | "about"
    stack: ["Studio PC", "MacBook Pro"], // LIFO Display Stack
    remoteActive: false,
    aspectFill: true,
    placementRight: true,
    shareMonitorOn: false,
    swapKeysOn: true,
    topBarPinnedHover: false,
    transferTimer: null
  };

  function detectInitialLocale() {
    const raw = (navigator.language || "en").toLowerCase();
    if (raw.startsWith("zh-tw") || raw.startsWith("zh-hk") || raw.startsWith("zh-hant")) {
      return "zh-Hant";
    }
    if (raw.startsWith("zh")) return "zh-Hans";
    if (raw.startsWith("ja")) return "ja";
    return "en";
  }

  function t(key) {
    const dict = window.ONEGLASS_WEB_I18N || {};
    const tbl = dict[state.locale] || dict["en"] || {};
    return tbl[key] !== undefined ? tbl[key] : key;
  }

  function applyStaticTranslations() {
    document.documentElement.lang = state.locale;
    document.title = t("metaTitle");
    document.querySelectorAll("[data-i18n]").forEach((el) => {
      const k = el.getAttribute("data-i18n");
      if (k) el.textContent = t(k);
    });
    updateOsDownloadButtons();
  }

  function updateOsDownloadButtons() {
    const macHref = "./downloads/OneGlass-macOS-arm64.zip";
    const winHref = "./downloads/OneGlass-Windows-x64.zip";

    const pBtn = document.getElementById("heroPrimaryDlBtn");
    const pIcon = document.getElementById("heroPrimaryIcon");
    const pLabel = document.getElementById("heroPrimaryLabel");
    const pMeta = document.getElementById("heroPrimaryMeta");
    const sLink = document.getElementById("heroSecondaryDlLink");

    const bpBtn = document.getElementById("bottomPrimaryDlBtn");
    const bpLabel = document.getElementById("bottomPrimaryLabel");
    const bsLink = document.getElementById("bottomSecondaryDlLink");

    if (state.isWindowsVisitor) {
      pBtn.href = winHref;
      pIcon.innerHTML = WIN_SVG;
      pLabel.textContent = t("dlWinPrimary");
      pMeta.textContent = t("dlWinMeta");
      sLink.href = macHref;
      sLink.textContent = t("dlSwitchToMac");

      bpBtn.href = winHref;
      bpLabel.textContent = t("dlWinPrimary");
      bsLink.href = macHref;
      bsLink.textContent = t("dlSwitchToMac");
    } else {
      pBtn.href = macHref;
      pIcon.innerHTML = APPLE_SVG;
      pLabel.textContent = t("dlMacPrimary");
      pMeta.textContent = t("dlMacMeta");
      sLink.href = winHref;
      sLink.textContent = t("dlSwitchToWin");

      bpBtn.href = macHref;
      bpLabel.textContent = t("dlMacPrimary");
      bsLink.href = winHref;
      bsLink.textContent = t("dlSwitchToWin");
    }
  }

  function renderMiniSettings() {
    const container = document.getElementById("miniSetContent");
    if (!container) return;

    document.querySelectorAll("[data-mset]").forEach((b) => {
      b.classList.toggle("active", b.getAttribute("data-mset") === state.settingsTab);
    });

    if (state.settingsTab === "gen") {
      container.innerHTML =
        '<div class="mini-set-card">' +
        '  <div class="mini-set-row"><span>' + t("appSetDevName") + '</span><span class="mini-set-val mono">MacBook Pro</span></div>' +
        '  <div class="mini-set-row">' +
        '    <div><div>' + t("appSetShareMon") + '</div><div class="mini-set-sub">' + t("appSetShareSub") + '</div></div>' +
        '    <button class="mini-pill-switch ' + (state.shareMonitorOn ? "on" : "") + '" data-toggle-key="share"></button>' +
        '  </div>' +
        '  <div class="mini-set-row"><span>' + t("appSetSwapKey") + '</span>' +
        '    <button class="mini-pill-switch ' + (state.swapKeysOn ? "on" : "") + '" data-toggle-key="swap"></button>' +
        '  </div>' +
        '</div>';
    } else if (state.settingsTab === "disp") {
      container.innerHTML =
        '<div class="mini-set-card">' +
        '  <div class="mini-set-row">' +
        '    <div><div>' + t("appSetAdaptive") + '</div><div class="mini-set-sub">' + t("appSetAdaptiveSub") + '</div></div>' +
        '    <button class="mini-pill-switch ' + (state.aspectFill ? "on" : "") + '" data-toggle-key="aspect"></button>' +
        '  </div>' +
        '  <div class="mini-set-row"><span>' + t("appSetFps") + '</span><span class="mini-set-val mono">120 Hz ▾</span></div>' +
        '  <div class="mini-set-row"><span>' + t("appSetBitrate") + '</span><span class="mini-set-val mono">100 Mbps ▾</span></div>' +
        '</div>' +
        '<div class="mini-foot-tip">' + t("appSetWifiNote") + '</div>';
    } else if (state.settingsTab === "sec") {
      container.innerHTML =
        '<div class="mini-set-card">' +
        '  <div class="mini-set-row"><span>' + t("appSetPin") + '</span><span class="mini-set-val mono"><strong>4826</strong></span></div>' +
        '  <div class="mini-set-row"><span>IP</span><span class="mini-set-val mono">192.168.1.12</span></div>' +
        '  <div class="mini-set-row"><span>' + t("appSetPermScreen") + '</span><span class="mini-set-val" style="color:#28cd41;font-weight:600;">✓ ' + t("appSetGranted") + '</span></div>' +
        '</div>';
    } else {
      container.innerHTML =
        '<div class="mini-set-card">' +
        '  <div class="mini-set-row"><span>OneGlass</span><span class="mini-set-val mono">v2.0.0</span></div>' +
        '  <div class="mini-set-row"><span>' + t("appSetEdition") + '</span><span class="mini-set-val">' + t("appSetEditionVal") + '</span></div>' +
        '</div>';
    }
  }

  function renderDeskSandbox() {
    document.querySelectorAll(".scenario-tab").forEach((btn) => {
      btn.classList.toggle("active", btn.getAttribute("data-scenario") === state.scenario);
    });

    const rig = document.getElementById("dualRig");
    rig.classList.toggle("reversed", !state.placementRight);

    // Top context bar
    const topOwner = state.stack[state.stack.length - 1];
    const macInStack = state.stack.includes("MacBook Pro");
    const thirdInStack = state.stack.includes("ThinkPad X1");

    const bc = document.getElementById("demoStackBreadcrumb");
    bc.textContent = t("deskQueuePrefix") + state.stack.join("  →  ");

    const thirdBtn = document.getElementById("simThirdLaptopBtn");
    const popBtn = document.getElementById("simPopTopBtn");
    const dropBtn = document.getElementById("simDropFileBtn");

    thirdBtn.classList.toggle("hidden", state.remoteActive || thirdInStack);
    popBtn.classList.toggle("hidden", state.remoteActive || state.stack.length <= 1);
    dropBtn.classList.toggle("hidden", !state.remoteActive);

    // Mini OneGlass Window inside MacBook
    const isSettings = state.appView === "settings";
    document.getElementById("miniStagePane").classList.toggle("hidden", isSettings);
    document.getElementById("miniSettingsPane").classList.toggle("hidden", !isSettings);
    document.getElementById("miniBackBtn").classList.toggle("hidden", !isSettings);
    document.getElementById("miniSettingsSeg").classList.toggle("hidden", !isSettings);
    document.getElementById("miniSelfPill").classList.toggle("hidden", isSettings);

    if (isSettings) {
      renderMiniSettings();
    }

    const miniCard = document.getElementById("miniMonCard");
    const miniEyebrow = document.getElementById("miniCardEyebrow");
    const miniSub = document.getElementById("miniCardSub");
    const extBtn = document.getElementById("miniExtendBtn");
    const posBtn = document.getElementById("miniPlacementBtn");

    posBtn.textContent = state.placementRight ? t("appPosRight") : t("appPosLeft");

    if (macInStack && topOwner === "MacBook Pro" && !state.remoteActive) {
      miniCard.classList.add("is-active");
      miniEyebrow.textContent = t("appActiveExtend");
      miniSub.textContent = "2560 × 1440 · 60Hz HiDPI";
      extBtn.textContent = t("appLeaveExtend");
      extBtn.classList.add("is-leave");
    } else if (macInStack && topOwner !== "MacBook Pro" && !state.remoteActive) {
      miniCard.classList.add("is-active");
      miniEyebrow.textContent = t("appParkedExtend");
      miniSub.textContent = topOwner + " · LIFO";
      extBtn.textContent = t("appLeaveExtend");
      extBtn.classList.add("is-leave");
    } else {
      miniCard.classList.remove("is-active");
      miniEyebrow.textContent = t("appAvailableHost");
      miniSub.textContent = "2560 × 1440 · Code 4826";
      extBtn.textContent = t("appJoinExtend");
      extBtn.classList.remove("is-leave");
    }

    // Right 27" Studio Monitor Screen
    const viewport = document.getElementById("studioMonitorViewport");
    const canvas = document.getElementById("simMonitorCanvas");
    const centerBadge = document.getElementById("simCenterBadge");
    const scbEyebrow = document.getElementById("scbEyebrow");
    const scbPin = document.getElementById("scbPin");
    const scbSub = document.getElementById("scbSub");
    const remoteWs = document.getElementById("simRemoteWorkstation");
    const crossWin = document.getElementById("crossDragWindow");
    const floatBar = document.getElementById("simFloatingBar");
    const aspectBtn = document.getElementById("simToggleAspectBtn");

    viewport.classList.toggle("fill-aspect", state.aspectFill);
    aspectBtn.classList.toggle("active", state.aspectFill);
    aspectBtn.textContent = state.aspectFill ? t("deskAspectFillOn") : t("deskAspectFillOff");

    canvas.className = "sim-monitor-canvas";

    if (state.remoteActive) {
      canvas.classList.add("mode-remote");
      centerBadge.classList.add("hidden");
      remoteWs.classList.remove("hidden");
      crossWin.classList.add("hidden");
      floatBar.classList.toggle("visible", state.topBarPinnedHover);
    } else {
      remoteWs.classList.add("hidden");
      floatBar.classList.remove("visible");
      centerBadge.classList.remove("hidden");

      if (topOwner === "MacBook Pro") {
        canvas.classList.add("mode-extend");
        scbEyebrow.textContent = t("deskWinExtendedFrom");
        scbPin.classList.add("hidden");
        scbSub.textContent = "2560 × 1440 HiDPI · 60 FPS · 100 Mbps";
        crossWin.classList.remove("hidden");
      } else if (topOwner === "ThinkPad X1") {
        canvas.classList.add("mode-third");
        scbEyebrow.textContent = t("deskWinExtendedThird");
        scbPin.classList.add("hidden");
        scbSub.textContent = t("deskWinThirdSub");
        crossWin.classList.add("hidden");
      } else {
        scbEyebrow.textContent = t("deskWinNativeDesktop");
        scbPin.classList.remove("hidden");
        scbSub.textContent = t("deskWinWaitingSub");
        crossWin.classList.add("hidden");
      }
    }
  }

  function applyScenarioPreset(mode) {
    state.scenario = mode;
    if (mode === "extend") {
      state.remoteActive = false;
      state.appView = "stage";
      state.stack = ["Studio PC", "MacBook Pro"];
    } else if (mode === "stack") {
      state.remoteActive = false;
      state.appView = "stage";
      state.stack = ["Studio PC", "MacBook Pro", "ThinkPad X1"];
    } else if (mode === "remote") {
      state.remoteActive = true;
      state.appView = "stage";
      state.topBarPinnedHover = false;
    } else if (mode === "settings") {
      state.remoteActive = false;
      state.appView = "settings";
      state.settingsTab = "disp";
    }
    renderDeskSandbox();
  }

  function bindEvents() {
    const langSel = document.getElementById("langSwitcher");
    langSel.value = state.locale;
    langSel.addEventListener("change", (e) => {
      state.locale = e.target.value;
      applyStaticTranslations();
      renderDeskSandbox();
    });

    document.querySelectorAll(".scenario-tab").forEach((btn) => {
      btn.addEventListener("click", () => {
        applyScenarioPreset(btn.getAttribute("data-scenario"));
      });
    });

    document.getElementById("miniExtendBtn").addEventListener("click", () => {
      state.remoteActive = false;
      if (state.stack.includes("MacBook Pro")) {
        state.stack = state.stack.filter((d) => d !== "MacBook Pro");
      } else {
        state.stack.push("MacBook Pro");
      }
      state.scenario = state.stack.length >= 3 ? "stack" : "extend";
      renderDeskSandbox();
    });

    document.getElementById("miniRemoteBtn").addEventListener("click", () => {
      applyScenarioPreset("remote");
    });

    document.getElementById("miniPlacementBtn").addEventListener("click", () => {
      state.placementRight = !state.placementRight;
      renderDeskSandbox();
    });

    document.getElementById("miniGearBtn").addEventListener("click", () => {
      state.appView = state.appView === "settings" ? "stage" : "settings";
      if (state.appView === "settings") state.scenario = "settings";
      renderDeskSandbox();
    });

    document.getElementById("miniBackBtn").addEventListener("click", () => {
      state.appView = "stage";
      state.scenario = state.remoteActive ? "remote" : "extend";
      renderDeskSandbox();
    });

    document.getElementById("miniSettingsSeg").addEventListener("click", (e) => {
      const btn = e.target.closest("[data-mset]");
      if (btn) {
        state.settingsTab = btn.getAttribute("data-mset");
        renderMiniSettings();
      }
    });

    document.getElementById("miniSetContent").addEventListener("click", (e) => {
      const sw = e.target.closest("[data-toggle-key]");
      if (!sw) return;
      const k = sw.getAttribute("data-toggle-key");
      if (k === "share") state.shareMonitorOn = !state.shareMonitorOn;
      if (k === "swap") state.swapKeysOn = !state.swapKeysOn;
      if (k === "aspect") state.aspectFill = !state.aspectFill;
      renderDeskSandbox();
    });

    document.getElementById("simThirdLaptopBtn").addEventListener("click", () => {
      if (!state.stack.includes("MacBook Pro")) {
        state.stack.push("MacBook Pro");
      }
      if (!state.stack.includes("ThinkPad X1")) {
        state.stack.push("ThinkPad X1");
      }
      state.scenario = "stack";
      renderDeskSandbox();
    });

    document.getElementById("simPopTopBtn").addEventListener("click", () => {
      if (state.stack.length > 1) {
        state.stack.pop();
      }
      renderDeskSandbox();
    });

    // Auto-hiding dark frosted top bar on top-edge hover in Remote Control mode
    const viewport = document.getElementById("studioMonitorViewport");
    const floatBar = document.getElementById("simFloatingBar");
    viewport.addEventListener("mousemove", (e) => {
      if (!state.remoteActive) return;
      const rect = viewport.getBoundingClientRect();
      const relY = e.clientY - rect.top;
      if (relY <= 34) {
        state.topBarPinnedHover = true;
        floatBar.classList.add("visible");
      } else if (relY > 74 && !floatBar.matches(":hover")) {
        state.topBarPinnedHover = false;
        floatBar.classList.remove("visible");
      }
    });
    viewport.addEventListener("mouseleave", () => {
      if (!state.remoteActive) return;
      state.topBarPinnedHover = false;
      floatBar.classList.remove("visible");
    });

    document.getElementById("simToggleAspectBtn").addEventListener("click", () => {
      state.aspectFill = !state.aspectFill;
      renderDeskSandbox();
    });

    document.getElementById("simEndRemoteBtn").addEventListener("click", () => {
      applyScenarioPreset("extend");
    });

    document.getElementById("simDropFileBtn").addEventListener("click", () => {
      const toast = document.getElementById("simTransferToast");
      toast.textContent = t("deskTransferring");
      toast.classList.remove("hidden");
      clearTimeout(state.transferTimer);
      state.transferTimer = setTimeout(() => {
        toast.classList.add("hidden");
      }, 2800);
    });

    // Horizontal cross-bezel drag for the demo Sketch window
    const dragWin = document.getElementById("crossDragWindow");
    const rig = document.getElementById("dualRig");
    let dragging = false;
    let startX = 0;
    let startY = 0;
    let origLeft = 0;
    let origTop = 0;

    dragWin.addEventListener("pointerdown", (e) => {
      if (window.innerWidth <= 920) return;
      dragging = true;
      dragWin.setPointerCapture(e.pointerId);
      startX = e.clientX;
      startY = e.clientY;
      origLeft = dragWin.offsetLeft;
      origTop = dragWin.offsetTop;
    });

    dragWin.addEventListener("pointermove", (e) => {
      if (!dragging) return;
      const rigRect = rig.getBoundingClientRect();
      const nextLeft = Math.max(12, Math.min(rigRect.width - dragWin.offsetWidth - 12, origLeft + (e.clientX - startX)));
      const nextTop = Math.max(28, Math.min(rigRect.height - dragWin.offsetHeight - 16, origTop + (e.clientY - startY)));
      dragWin.style.left = nextLeft + "px";
      dragWin.style.top = nextTop + "px";
    });

    const stopDrag = () => {
      dragging = false;
    };
    dragWin.addEventListener("pointerup", stopDrag);
    dragWin.addEventListener("pointercancel", stopDrag);
  }

  applyStaticTranslations();
  bindEvents();
  renderDeskSandbox();
})();
