(function () {
  const api = window.lanHubAPI;
  const { LanStreamSender, LanStreamReceiver, computeNormalizedVideoCoords } = window.LanWebRTCEngine;
  const { APP_LINKS, resolveLocale, translate, applyDomTranslations } = window.OneGlassI18n;

  document.body.classList.add(`platform-${api.platform}`);

  const state = {
    profile: null,
    systemLocale: '',
    wsPort: 42890,
    interfaces: [],
    monitors: [],
    peers: [],
    localStack: [],
    localMonitorStacks: {},
    permissions: { accessibility: true, screenCapture: true },

    activePage: 'stage', // 'onboarding' | 'stage' | 'settings'
    onboardingStep: 0,   // 0: Screen Recording, 1: Accessibility

    selectedHostId: null,
    selectedMonitorByHost: {},

    extendHostId: null,
    extendMonitorId: null,
    extendHostName: '',
    extendStatus: 'idle',
    extendSender: null,
    extendLiveFps: 120,
    extendStats: null,
    extendAudioOnDisplay: true,
    activeExtendMode: api.platform === 'darwin' ? 'extend' : 'mirror',

    remoteTarget: null,
    remoteMonitorId: null,
    remoteSessionId: null,
    remoteReceiver: null,
    remoteStats: null,
    remoteFitActual: false,
    remoteHideLocalCursor: false,
    remotePointerActive: false,
    remoteCursorShape: 'default',
    remoteSwapCmdCtrl: true,
    remoteAudioMuted: false,
    remoteFileRoot: 'downloads',
    remoteFileSubPath: '',
    lastSavedFilePath: '',

    inboundRemoteSenders: new Map(),
    earlySignals: new Map(),
    pendingPinAction: null
  };

  const els = {
    hostTabs: document.getElementById('hostTabs'),
    backFromSettingsBtn: document.getElementById('backFromSettingsBtn'),
    topbarPageTitle: document.getElementById('topbarPageTitle'),
    pinHeaderBadge: document.getElementById('pinHeaderBadge'),
    selfNameLabel: document.getElementById('selfNameLabel'),
    selfPinBadge: document.getElementById('selfPinBadge'),
    openSettingsBtn: document.getElementById('openSettingsBtn'),

    onboardingPageView: document.getElementById('onboardingPageView'),
    obMockCategoryLabel: document.getElementById('obMockCategoryLabel'),
    obMockSwitch: document.getElementById('obMockSwitch'),
    obTitle: document.getElementById('obTitle'),
    obSubtitle: document.getElementById('obSubtitle'),
    obPrimaryBtn: document.getElementById('obPrimaryBtn'),
    obPrevBtn: document.getElementById('obPrevBtn'),
    obSkipBtn: document.getElementById('obSkipBtn'),

    stagePageView: document.getElementById('stagePageView'),
    settingsPageView: document.getElementById('settingsPageView'),

    stageMonitorTabs: document.getElementById('stageMonitorTabs'),
    monitorScreen: document.getElementById('monitorScreen'),
    searchingRing: document.getElementById('searchingRing'),
    screenEyebrow: document.getElementById('screenEyebrow'),
    screenHeadline: document.getElementById('screenHeadline'),
    screenPinHero: document.getElementById('screenPinHero'),
    screenPinDigits: document.getElementById('screenPinDigits'),
    screenCaption: document.getElementById('screenCaption'),
    queueCapsule: document.getElementById('queueCapsule'),
    queueCapsuleText: document.getElementById('queueCapsuleText'),
    primaryActions: document.getElementById('primaryActions'),
    stageQuickParams: document.getElementById('stageQuickParams'),
    stageModeQuickSelect: document.getElementById('stageModeQuickSelect'),
    stagePlacementDot: document.getElementById('stagePlacementDot'),
    stagePlacementQuickSelect: document.getElementById('stagePlacementQuickSelect'),
    stageTelemetryDot: document.getElementById('stageTelemetryDot'),
    stageNetStatusBar: document.getElementById('stageNetStatusBar'),

    peripheralFooter: document.getElementById('peripheralFooter'),
    peripheralList: document.getElementById('peripheralList'),

    deviceNameInput: document.getElementById('deviceNameInput'),
    languageSelect: document.getElementById('languageSelect'),
    isDisplayHostToggle: document.getElementById('isDisplayHostToggle'),
    hostMonitorRow: document.getElementById('hostMonitorRow'),
    hostMonitorSelect: document.getElementById('hostMonitorSelect'),
    localIpSummary: document.getElementById('localIpSummary'),
    extendModeSelect: document.getElementById('extendModeSelect'),
    extendPlacementRow: document.getElementById('extendPlacementRow'),
    extendPlacementSelect: document.getElementById('extendPlacementSelect'),
    extendResRow: document.getElementById('extendResRow'),
    extendResSelect: document.getElementById('extendResSelect'),
    fpsSelect: document.getElementById('fpsSelect'),
    bitrateSelect: document.getElementById('bitrateSelect'),
    swapCtrlCmdToggle: document.getElementById('swapCtrlCmdToggle'),
    playAudioOnDisplayToggle: document.getElementById('playAudioOnDisplayToggle'),
    streamTargetAudioToggle: document.getElementById('streamTargetAudioToggle'),
    muteTargetSpeakersToggle: document.getElementById('muteTargetSpeakersToggle'),
    settingsPinValue: document.getElementById('settingsPinValue'),
    regenPinBtn: document.getElementById('regenPinBtn'),
    requirePinToggle: document.getElementById('requirePinToggle'),
    manualIpInput: document.getElementById('manualIpInput'),
    addManualIpBtn: document.getElementById('addManualIpBtn'),

    aboutVersionValue: document.getElementById('aboutVersionValue'),
    aboutLicenseValue: document.getElementById('aboutLicenseValue'),
    openBuyoutBtn: document.getElementById('openBuyoutBtn'),
    reopenOnboardingRow: document.getElementById('reopenOnboardingRow'),
    reopenOnboardingBtn: document.getElementById('reopenOnboardingBtn'),
    debugLicenseSection: document.getElementById('debugLicenseSection'),
    debugLicenseSeg: document.getElementById('debugLicenseSeg'),

    proBuyoutModal: document.getElementById('proBuyoutModal'),
    confirmBuyoutBtn: document.getElementById('confirmBuyoutBtn'),
    restorePurchaseBtn: document.getElementById('restorePurchaseBtn'),
    closeBuyoutBtn: document.getElementById('closeBuyoutBtn'),

    remoteViewerOverlay: document.getElementById('remoteViewerOverlay'),
    remoteTitlebar: document.getElementById('remoteTitlebar'),
    remoteTargetTitle: document.getElementById('remoteTargetTitle'),
    remoteMonitorSeg: document.getElementById('remoteMonitorSeg'),
    remoteNetStatusBtn: document.getElementById('remoteNetStatusBtn'),
    remoteNetDot: document.getElementById('remoteNetDot'),
    remoteNetSummary: document.getElementById('remoteNetSummary'),
    remoteAudioToggleBtn: document.getElementById('remoteAudioToggleBtn'),
    remoteFitToggleBtn: document.getElementById('remoteFitToggleBtn'),
    remoteFileBtn: document.getElementById('remoteFileBtn'),
    remoteFileMenu: document.getElementById('remoteFileMenu'),
    sendLocalFilesBtn: document.getElementById('sendLocalFilesBtn'),
    remoteFileUpBtn: document.getElementById('remoteFileUpBtn'),
    remoteFileRootRow: document.getElementById('remoteFileRootRow'),
    remoteFilePathBar: document.getElementById('remoteFilePathBar'),
    remoteFileList: document.getElementById('remoteFileList'),
    remoteDropOverlay: document.getElementById('remoteDropOverlay'),
    remoteDropTitle: document.getElementById('remoteDropTitle'),
    remoteMoreKeysBtn: document.getElementById('remoteMoreKeysBtn'),
    remoteKeysMenu: document.getElementById('remoteKeysMenu'),
    remoteSettingsBtn: document.getElementById('remoteSettingsBtn'),
    remoteSettingsMenu: document.getElementById('remoteSettingsMenu'),
    tuningGradeDot: document.getElementById('tuningGradeDot'),
    tuningGradeText: document.getElementById('tuningGradeText'),
    tmRtt: document.getElementById('tmRtt'),
    tmFps: document.getElementById('tmFps'),
    tmMbps: document.getElementById('tmMbps'),
    tmResLoss: document.getElementById('tmResLoss'),
    remoteMenuBackdrop: document.getElementById('remoteMenuBackdrop'),
    remoteCursorModeBtn: document.getElementById('remoteCursorModeBtn'),
    remoteCmdSwapBtn: document.getElementById('remoteCmdSwapBtn'),
    remoteFullscreenBtn: document.getElementById('remoteFullscreenBtn'),
    closeRemoteBtn: document.getElementById('closeRemoteBtn'),
    remoteVideo: document.getElementById('remoteVideo'),

    pinModal: document.getElementById('pinModal'),
    pinModalTitle: document.getElementById('pinModalTitle'),
    pinModalDesc: document.getElementById('pinModalDesc'),
    pinInputGroup: document.getElementById('pinInputGroup'),
    pinErrorMsg: document.getElementById('pinErrorMsg'),
    cancelPinBtn: document.getElementById('cancelPinBtn'),

    toastContainer: document.getElementById('toastContainer'),
    fileTransferHud: document.getElementById('fileTransferHud'),
    fthTitle: document.getElementById('fthTitle'),
    fthMeta: document.getElementById('fthMeta'),
    fthBarTrack: document.getElementById('fthBarTrack'),
    fthBarFill: document.getElementById('fthBarFill'),
    fthActions: document.getElementById('fthActions'),
    fthRevealBtn: document.getElementById('fthRevealBtn'),
    fthDismissBtn: document.getElementById('fthDismissBtn')
  };

  function currentLocale() {
    return resolveLocale(state.profile ? state.profile.language : 'system', state.systemLocale);
  }

  function t(key, vars) {
    return translate(currentLocale(), key, vars);
  }

  function localizeError(res, fallbackKey = 'ERR_CONNECT_FAILED') {
    if (res && res.errorCode) {
      return t(res.errorCode);
    }
    if (res && res.error) {
      return res.error;
    }
    return t(fallbackKey);
  }

  function isProActive() {
    if (!state.profile || !state.profile.licenseState) return true;
    return Boolean(state.profile.licenseState.isProActive);
  }

  function openBuyoutModal() {
    if (els.proBuyoutModal) {
      els.proBuyoutModal.classList.remove('hidden');
    }
  }

  function closeBuyoutModal() {
    if (els.proBuyoutModal) {
      els.proBuyoutModal.classList.add('hidden');
    }
  }

  function showToast(msg) {
    const div = document.createElement('div');
    div.className = 'apple-toast';
    div.textContent = msg;
    els.toastContainer.appendChild(div);
    setTimeout(() => {
      div.style.opacity = '0';
      div.style.transition = 'opacity 0.22s ease';
      setTimeout(() => div.remove(), 240);
    }, 2500);
  }

  function escapeHtml(str) {
    return String(str || '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  function getCleanLanIps() {
    const addrs = (state.interfaces || []).map((i) => i.address);
    const realLan = addrs.filter((ip) => !ip.startsWith('198.18.') && !ip.startsWith('169.254.'));
    return realLan.length > 0 ? realLan : addrs;
  }

  function getAvailableDisplayHosts() {
    const list = [];
    const remoteHosts = state.peers.filter((p) => p.isDisplayHost);
    for (const h of remoteHosts) {
      list.push({ kind: 'remote', id: h.deviceId, peer: h });
    }
    if (state.profile && state.profile.isDisplayHost) {
      list.push({ kind: 'self', id: state.profile.deviceId });
    }
    return list;
  }

  function formatQueueChain(stack) {
    if (!Array.isArray(stack) || stack.length <= 1) return '';
    const reversed = stack.slice().reverse();
    const top = reversed[0];
    const rest = reversed.slice(1).map((item) => item.deviceName).join(' → ');
    return t('queueChain', { top: top.deviceName, rest });
  }

  // =========================================================================
  // Step-by-Step Illustrated Onboarding (Auto-advance + Manual Fallback)
  // =========================================================================
  let onboardingPollTimer = null;
  let lastObScreenGranted = false;
  let lastObAxGranted = false;

  function stopOnboardingPolling() {
    if (onboardingPollTimer) {
      clearInterval(onboardingPollTimer);
      onboardingPollTimer = null;
    }
  }

  function renderOnboardingStep() {
    if (state.activePage !== 'onboarding') return;
    const isStep0 = state.onboardingStep === 0;
    const scOk = Boolean(state.permissions && state.permissions.screenCapture);
    const axOk = Boolean(state.permissions && state.permissions.accessibility);
    const currentGranted = isStep0 ? scOk : axOk;

    els.obMockCategoryLabel.textContent = isStep0 ? t('obMockScreenRow') : t('obMockAxRow');
    els.obMockSwitch.classList.toggle('is-on', true);
    els.obTitle.textContent = isStep0 ? t('obStep1Title') : t('obStep2Title');
    els.obSubtitle.textContent = isStep0 ? t('obStep1Hint') : t('obStep2Hint');

    if (currentGranted) {
      els.obPrimaryBtn.textContent = isStep0 ? t('obNextStep') : t('obFinish');
    } else {
      els.obPrimaryBtn.textContent = t('obOpenSettings');
    }

    els.obPrevBtn.textContent = t('obPrevStep');
    els.obPrevBtn.classList.toggle('hidden', isStep0);
    els.obSkipBtn.textContent = isStep0 ? t('obSkipNext') : t('obSkipFinish');
  }

  async function completeOnboarding() {
    stopOnboardingPolling();
    state.profile = await api.updateSettings({ onboardingCompleted: true });
    switchPageView('stage');
  }

  function startOnboardingWizard(initialStep = 0) {
    state.onboardingStep = initialStep;
    lastObScreenGranted = Boolean(state.permissions && state.permissions.screenCapture);
    lastObAxGranted = Boolean(state.permissions && state.permissions.accessibility);
    switchPageView('onboarding');

    stopOnboardingPolling();
    onboardingPollTimer = setInterval(async () => {
      if (state.activePage !== 'onboarding') {
        stopOnboardingPolling();
        return;
      }
      const nextPerms = await api.checkPermissions();
      state.permissions = nextPerms;

      if (state.onboardingStep === 0 && !lastObScreenGranted && nextPerms.screenCapture) {
        lastObScreenGranted = true;
        state.onboardingStep = 1;
        lastObAxGranted = Boolean(nextPerms.accessibility);
        renderOnboardingStep();
        if (nextPerms.accessibility) {
          await completeOnboarding();
        }
        return;
      }

      if (state.onboardingStep === 1 && !lastObAxGranted && nextPerms.accessibility) {
        lastObAxGranted = true;
        await completeOnboarding();
        return;
      }

      lastObScreenGranted = Boolean(nextPerms.screenCapture);
      lastObAxGranted = Boolean(nextPerms.accessibility);
      renderOnboardingStep();
    }, 900);
  }

  // =========================================================================
  // Display Mode Metadata & Pro Lock Labels
  // =========================================================================
  function getDisplayModeMeta(rawMode) {
    let mode =
      api.platform !== 'darwin' && (rawMode === 'main' || rawMode === 'second_only')
        ? 'mirror'
        : rawMode || (api.platform === 'darwin' ? 'extend' : 'mirror');

    if (!isProActive() && (mode === 'main' || mode === 'second_only')) {
      mode = 'extend';
    }

    if (mode === 'main') {
      return {
        mode: 'main',
        shortLabel: t('modeMain'),
        joinBtnText: t('joinMain'),
        leaveBtnText: t('leaveMain'),
        activeEyebrow: t('activeMain')
      };
    }
    if (mode === 'second_only') {
      return {
        mode: 'second_only',
        shortLabel: t('modeSecondOnly'),
        joinBtnText: t('joinSecondOnly'),
        leaveBtnText: t('leaveSecondOnly'),
        activeEyebrow: t('activeSecondOnly')
      };
    }
    if (mode === 'mirror') {
      return {
        mode: 'mirror',
        shortLabel: t('modeMirror'),
        joinBtnText: t('joinMirror'),
        leaveBtnText: t('leaveMirror'),
        activeEyebrow: t('activeMirror')
      };
    }
    return {
      mode: 'extend',
      shortLabel: t('modeExtend'),
      joinBtnText: t('joinExtend'),
      leaveBtnText: t('leaveExtend'),
      activeEyebrow: t('activeExtend')
    };
  }

  function syncModeAndProLabels() {
    const proTag = isProActive() ? '' : ' · Pro';

    if (api.platform === 'darwin') {
      const modeItems = [
        { val: 'extend', text: t('modeExtend') },
        { val: 'main', text: `${t('modeMain')}${proTag}` },
        { val: 'second_only', text: `${t('modeSecondOnly')}${proTag}` },
        { val: 'mirror', text: t('modeMirror') }
      ];
      for (const sel of [els.stageModeQuickSelect, els.extendModeSelect]) {
        if (!sel) continue;
        const prev = sel.value;
        sel.innerHTML = modeItems
          .map((m) => `<option value="${m.val}">${escapeHtml(m.text)}</option>`)
          .join('');
        if (modeItems.some((m) => m.val === prev)) sel.value = prev;
      }
    } else {
      const hasSecondary = (state.monitors || []).length > 1;
      const winItems = hasSecondary
        ? [
            { val: 'mirror', text: t('modeMirror') },
            { val: 'extend', text: t('modeExtend') }
          ]
        : [{ val: 'mirror', text: t('modeMirror') }];
      for (const sel of [els.stageModeQuickSelect, els.extendModeSelect]) {
        if (!sel) continue;
        const prev = sel.value;
        sel.innerHTML = winItems
          .map((m) => `<option value="${m.val}">${escapeHtml(m.text)}</option>`)
          .join('');
        if (winItems.some((m) => m.val === prev)) sel.value = prev;
      }
    }

    if (els.fpsSelect) {
      const prevFps = els.fpsSelect.value;
      const fpsItems = [
        { val: '120', text: `${t('fps120')}${proTag}` },
        { val: '90', text: `${t('fps90')}${proTag}` },
        { val: '60', text: t('fps60') },
        { val: '30', text: t('fps30') }
      ];
      els.fpsSelect.innerHTML = fpsItems
        .map((x) => `<option value="${x.val}">${escapeHtml(x.text)}</option>`)
        .join('');
      if (fpsItems.some((x) => x.val === prevFps)) els.fpsSelect.value = prevFps;
    }

    if (els.bitrateSelect) {
      const prevBr = els.bitrateSelect.value;
      const brItems = [
        { val: '35', text: t('br35') },
        { val: '60', text: t('br60') },
        { val: '100', text: `${t('br100')}${proTag}` },
        { val: '15', text: t('br15') }
      ];
      els.bitrateSelect.innerHTML = brItems
        .map((x) => `<option value="${x.val}">${escapeHtml(x.text)}</option>`)
        .join('');
      if (brItems.some((x) => x.val === prevBr)) els.bitrateSelect.value = prevBr;
    }
  }

  // =========================================================================
  // Render UI
  // =========================================================================
  function renderAll() {
    const p = state.profile;
    if (!p) return;

    applyDomTranslations(document, currentLocale());
    syncModeAndProLabels();

    els.selfNameLabel.textContent = p.deviceName;
    els.selfPinBadge.textContent = p.pinCode;

    if (state.activePage === 'onboarding') {
      els.hostTabs.classList.add('hidden');
      els.pinHeaderBadge.classList.add('hidden');
      renderOnboardingStep();
      return;
    }

    const hosts = getAvailableDisplayHosts();
    const isSettingsOpen = state.activePage === 'settings';
    if (hosts.length > 1 && !isSettingsOpen) {
      if (!hosts.some((h) => h.id === state.selectedHostId)) {
        state.selectedHostId = hosts[0].id;
      }
      els.hostTabs.classList.remove('hidden');
      els.hostTabs.innerHTML = hosts
        .map((h) => {
          const label = h.kind === 'self' ? `${p.deviceName} (${t('selfSuffix')})` : h.peer.deviceName;
          return `<button class="host-tab ${h.id === state.selectedHostId ? 'active' : ''}" data-select-host="${escapeHtml(h.id)}">${escapeHtml(label)}</button>`;
        })
        .join('');
    } else {
      els.hostTabs.classList.add('hidden');
      if (hosts.length === 1) state.selectedHostId = hosts[0].id;
      else if (hosts.length === 0) state.selectedHostId = null;
    }

    const currentHost = hosts.find((h) => h.id === state.selectedHostId) || hosts[0] || null;
    renderCenterStage(currentHost);

    const heroPinShown = !els.screenPinHero.classList.contains('hidden');
    const showHeaderPin = Boolean(p.requirePinPairing) && !isSettingsOpen && !heroPinShown;
    els.pinHeaderBadge.classList.toggle('hidden', !showHeaderPin);

    renderPeripheralFooter();
    renderSettingsSheetValues();
    syncRemoteDynamicLabels();
  }

  function sortMonitorsExternalFirst(monitors) {
    return (monitors || []).slice().sort((a, b) => (a.internal ? 1 : 0) - (b.internal ? 1 : 0));
  }

  function shortMonitorTitle(mon, idx, total) {
    if (mon.internal) return `${t('builtInScreen')} · ${mon.width}×${mon.height}`;
    if (total <= 1) return `${mon.width} × ${mon.height}`;
    return `${t('monitorItem', { n: idx + 1 })} · ${mon.width}×${mon.height}`;
  }

  function getSelectedMonitorForHost(hostId, rawMonitors) {
    const ordered = sortMonitorsExternalFirst(rawMonitors);
    if (ordered.length === 0) {
      return { ordered: [], chosen: { id: 'default', width: 2560, height: 1440, internal: false } };
    }
    const chosenId = state.selectedMonitorByHost[hostId];
    let chosen = ordered.find((m) => String(m.id) === String(chosenId));
    if (!chosen) {
      chosen = ordered[0];
      state.selectedMonitorByHost[hostId] = chosen.id;
    }
    return { ordered, chosen };
  }

  function renderMonitorSelectorBar(hostId, orderedMonitors, chosenMonitorId, monitorStacksMap) {
    if (!els.stageMonitorTabs) return;
    if (!orderedMonitors || orderedMonitors.length <= 1) {
      els.stageMonitorTabs.classList.add('hidden');
      els.stageMonitorTabs.innerHTML = '';
      return;
    }
    els.stageMonitorTabs.classList.remove('hidden');
    els.stageMonitorTabs.innerHTML = orderedMonitors
      .map((m, idx) => {
        const mStack = (monitorStacksMap && monitorStacksMap[String(m.id)]) || [];
        const top = mStack[mStack.length - 1];
        const isBusy = top && top.role === 'extend';
        const activeCls = String(m.id) === String(chosenMonitorId) ? 'active' : '';
        return `
          <button class="monitor-seg-pill ${activeCls}" data-select-monitor="${escapeHtml(m.id)}" data-host-id="${escapeHtml(hostId)}">
            ${isBusy ? '<span class="seg-live-dot"></span>' : ''}
            <span>${escapeHtml(shortMonitorTitle(m, idx, orderedMonitors.length))}</span>
          </button>
        `;
      })
      .join('');
  }

  function syncQuickParamsSelectValues() {
    if (!state.profile) return;
    const ext = state.profile.extendOptions || {};
    const { mode } = getDisplayModeMeta(ext.displayMode);
    const placement = ext.placement || 'right';

    if (els.stageModeQuickSelect && document.activeElement !== els.stageModeQuickSelect) {
      if ([...els.stageModeQuickSelect.options].some((o) => o.value === mode)) {
        els.stageModeQuickSelect.value = mode;
      }
    }
    if (els.stagePlacementQuickSelect && document.activeElement !== els.stagePlacementQuickSelect) {
      if ([...els.stagePlacementQuickSelect.options].some((o) => o.value === placement)) {
        els.stagePlacementQuickSelect.value = placement;
      }
    }

    const showPlacement = api.platform === 'darwin' && (mode === 'extend' || mode === 'main');
    if (els.stagePlacementQuickSelect) {
      els.stagePlacementQuickSelect.classList.toggle('hidden', !showPlacement);
    }
    if (els.stagePlacementDot) {
      els.stagePlacementDot.classList.toggle('hidden', !showPlacement);
    }
  }

  function renderStageNetTelemetry(host, isOccupiedByMe) {
    if (!els.stageNetStatusBar) return;
    if (!host) {
      els.stageNetStatusBar.textContent = '';
      if (els.stageTelemetryDot) els.stageTelemetryDot.classList.add('hidden');
      return;
    }
    if (els.stageTelemetryDot) els.stageTelemetryDot.classList.remove('hidden');

    if (isOccupiedByMe && state.extendStatus === 'active' && state.extendStats) {
      const st = state.extendStats;
      const lvl = st.gradeLevel || 'excellent';
      const rttVal = st.rttMs > 0 ? st.rttMs : '<1';
      els.stageNetStatusBar.innerHTML = `
        <span class="net-dot ${escapeHtml(lvl)}"></span>
        <span>${escapeHtml(t('latencyVal', { ms: rttVal }))} · ${st.fps || state.extendLiveFps}FPS · ${st.mbps !== undefined ? st.mbps : '--'}M</span>
      `;
      return;
    }

    const rtt = typeof host.latencyMs === 'number' ? host.latencyMs : null;
    const lvl = rtt === null || rtt < 16 ? 'excellent' : rtt < 45 ? 'good' : 'fair';
    const rttStr = rtt !== null ? t('latencyVal', { ms: rtt }) : t('directReady');
    const trustStr = host.trusted || !host.requirePinPairing ? t('pairedReady') : t('pinNeeded');

    els.stageNetStatusBar.innerHTML = `
      <span class="net-dot ${lvl}"></span>
      <span>${escapeHtml(rttStr)} · ${escapeHtml(trustStr)}</span>
    `;
  }

  function renderCenterStage(hostItem) {
    const p = state.profile;

    if (!hostItem) {
      if (els.stageMonitorTabs) els.stageMonitorTabs.classList.add('hidden');
      if (els.stageQuickParams) els.stageQuickParams.classList.add('hidden');
      els.monitorScreen.className = 'monitor-screen is-searching';
      els.searchingRing.classList.remove('hidden');
      els.screenPinHero.classList.add('hidden');
      els.screenEyebrow.textContent = '';
      els.screenHeadline.textContent = t('searchingTitle');
      els.screenCaption.textContent = t('searchingCaption');
      els.queueCapsule.classList.add('hidden');
      els.primaryActions.innerHTML = `
        <button class="btn-primary" data-stage-action="refresh">${escapeHtml(t('rescan'))}</button>
        <button class="text-quiet-link" data-stage-action="manual-ip">${escapeHtml(t('connectByIpLink'))}</button>
      `;
      return;
    }

    els.searchingRing.classList.add('hidden');

    if (hostItem.kind === 'self') {
      if (els.stageQuickParams) els.stageQuickParams.classList.add('hidden');
      const { ordered, chosen: mon } = getSelectedMonitorForHost(p.deviceId, state.monitors);
      renderMonitorSelectorBar(p.deviceId, ordered, mon.id, state.localMonitorStacks);

      const stack =
        (state.localMonitorStacks && state.localMonitorStacks[String(mon.id)]) ||
        state.localStack ||
        [];
      const topOwner = stack[stack.length - 1] || {};
      const isOccupied = topOwner.role === 'extend';

      els.monitorScreen.className = `monitor-screen ${isOccupied ? 'is-extending' : ''}`;
      if (isOccupied) {
        els.screenPinHero.classList.add('hidden');
        els.screenEyebrow.textContent = t('extendingEyebrow');
        els.screenHeadline.textContent = topOwner.deviceName;
        els.screenCaption.textContent = t('returnAfterExit', { w: mon.width, h: mon.height });
        els.queueCapsule.classList.remove('hidden');
        els.queueCapsuleText.textContent = formatQueueChain(stack);
        els.primaryActions.innerHTML = `
          <button class="btn-destructive" data-stage-action="host-pop" data-monitor-id="${escapeHtml(mon.id)}">${escapeHtml(t('switchBackPrev'))}</button>
        `;
      } else {
        els.screenEyebrow.textContent = mon.internal ? t('selfBuiltinReady') : t('selfScreenReady');
        els.screenHeadline.textContent = p.deviceName;
        if (p.requirePinPairing) {
          els.screenPinDigits.textContent = p.pinCode;
          els.screenPinHero.classList.remove('hidden');
        } else {
          els.screenPinHero.classList.add('hidden');
        }
        els.screenCaption.textContent = t('waitingConnect', { w: mon.width, h: mon.height });
        els.queueCapsule.classList.add('hidden');
        els.primaryActions.innerHTML = '';
      }
      return;
    }

    els.screenPinHero.classList.add('hidden');

    const host = hostItem.peer;
    const { ordered, chosen: mon } = getSelectedMonitorForHost(host.deviceId, host.monitors);
    renderMonitorSelectorBar(host.deviceId, ordered, mon.id, host.monitorStacks);

    const perMonStack = host.monitorStacks && host.monitorStacks[String(mon.id)];
    const stack =
      perMonStack && perMonStack.length > 0
        ? perMonStack
        : host.displayStack && host.displayStack.length > 0 && ordered.length <= 1
        ? host.displayStack
        : [{ deviceId: host.deviceId, deviceName: host.deviceName, role: 'host-desktop' }];
    const topOwner = stack[stack.length - 1] || {};
    const isOccupiedByMe =
      state.extendHostId === host.deviceId &&
      state.extendStatus !== 'idle' &&
      (ordered.length <= 1 || String(state.extendMonitorId) === String(mon.id));
    const isOccupiedByAnyone = topOwner.role === 'extend';

    els.monitorScreen.className = `monitor-screen ${isOccupiedByAnyone ? 'is-extending' : ''}`;

    const extCfg = (p && p.extendOptions) || {};
    const modeMeta = getDisplayModeMeta(isOccupiedByMe ? state.activeExtendMode : extCfg.displayMode);

    if (isOccupiedByMe) {
      els.screenEyebrow.textContent =
        state.extendStatus === 'parked' ? t('parkedEyebrow') : modeMeta.activeEyebrow;
      els.screenHeadline.textContent =
        state.extendStatus === 'parked' ? t('showingDevice', { name: topOwner.deviceName }) : host.deviceName;
      els.screenCaption.textContent =
        state.extendStatus === 'connecting'
          ? t('connectingCaption')
          : t('liveConnectedCaption', { w: mon.width, h: mon.height, fps: state.extendLiveFps });
    } else if (isOccupiedByAnyone) {
      els.screenEyebrow.textContent = t('hostMonitorTitle', { name: host.deviceName });
      els.screenHeadline.textContent = t('showingDevice', { name: topOwner.deviceName });
      els.screenCaption.textContent = t('switchOnConnect', { w: mon.width, h: mon.height });
    } else {
      els.screenEyebrow.textContent = t('availableDisplay');
      els.screenHeadline.textContent = host.deviceName;
      els.screenCaption.textContent = t('showingDesktop', { w: mon.width, h: mon.height });
    }

    const chainText = formatQueueChain(stack);
    if (chainText) {
      els.queueCapsule.classList.remove('hidden');
      els.queueCapsuleText.textContent = chainText;
    } else {
      els.queueCapsule.classList.add('hidden');
    }

    // Single Primary CTA: only the main display connection button uses primary highlight
    const primaryBtnHtml = isOccupiedByMe
      ? `<button class="btn-destructive" data-stage-action="leave-extend" data-peer-id="${escapeHtml(host.deviceId)}" data-monitor-id="${escapeHtml(mon.id)}">${escapeHtml(modeMeta.leaveBtnText)}</button>`
      : `<button class="btn-primary" data-stage-action="join-extend" data-peer-id="${escapeHtml(host.deviceId)}" data-monitor-id="${escapeHtml(mon.id)}">${escapeHtml(modeMeta.joinBtnText)}</button>`;

    const audioRouteBtnHtml =
      isOccupiedByMe && state.extendStatus === 'active'
        ? `<button class="btn-secondary" data-stage-action="toggle-extend-audio">
             ${escapeHtml(state.extendAudioOnDisplay ? t('audioDisplay') : t('audioLocal'))}
           </button>`
        : '';

    els.primaryActions.innerHTML = `
      ${primaryBtnHtml}
      ${audioRouteBtnHtml}
      <button class="btn-secondary" data-stage-action="remote-control" data-peer-id="${escapeHtml(host.deviceId)}" data-monitor-id="${escapeHtml(mon.id)}">${escapeHtml(t('remoteControl'))}</button>
    `;

    renderStageNetTelemetry(host, isOccupiedByMe);
    if (els.stageQuickParams) {
      els.stageQuickParams.classList.remove('hidden');
      syncQuickParamsSelectValues();
    }
  }

  function renderPeripheralFooter() {
    const otherLaptops = state.peers.filter((peer) => !peer.isDisplayHost);
    if (otherLaptops.length === 0) {
      els.peripheralFooter.classList.add('hidden');
      return;
    }
    els.peripheralFooter.classList.remove('hidden');
    els.peripheralList.innerHTML = otherLaptops
      .map(
        (peer) => `
        <button class="peer-chip" data-stage-action="remote-control" data-peer-id="${escapeHtml(peer.deviceId)}">
          <span class="status-dot"></span>
          <span>${escapeHtml(peer.deviceName)}</span>
          <span style="color: var(--text-tertiary);">· ${escapeHtml(t('remoteControl'))}</span>
        </button>
      `
      )
      .join('');
  }

  function renderSettingsSheetValues() {
    const p = state.profile;
    if (!p) return;

    if (document.activeElement !== els.deviceNameInput) {
      els.deviceNameInput.value = p.deviceName;
    }
    if (els.languageSelect && document.activeElement !== els.languageSelect) {
      els.languageSelect.value = p.language || 'system';
    }
    els.isDisplayHostToggle.checked = Boolean(p.isDisplayHost);
    els.hostMonitorRow.classList.toggle('hidden', !p.isDisplayHost || state.monitors.length <= 1);
    els.hostMonitorSelect.innerHTML = state.monitors
      .map(
        (m, idx) =>
          `<option value="${m.id}" ${String(p.hostMonitorId) === String(m.id) ? 'selected' : ''}>${escapeHtml(shortMonitorTitle(m, idx, state.monitors.length))}</option>`
      )
      .join('');

    const ips = getCleanLanIps();
    els.localIpSummary.textContent = ips.length > 0 ? ips.join(', ') : t('noLan');

    const ext = p.extendOptions || {};
    const { mode: cleanMode } = getDisplayModeMeta(ext.displayMode);
    if (els.extendModeSelect && [...els.extendModeSelect.options].some((o) => o.value === cleanMode)) {
      els.extendModeSelect.value = cleanMode;
    }
    if (els.extendPlacementSelect && [...els.extendPlacementSelect.options].some((o) => o.value === String(ext.placement || 'right'))) {
      els.extendPlacementSelect.value = String(ext.placement || 'right');
    }
    if (els.extendPlacementRow) {
      const showPos = api.platform === 'darwin' && (cleanMode === 'extend' || cleanMode === 'main');
      els.extendPlacementRow.classList.toggle('hidden', !showPos);
    }
    if (els.extendResRow) {
      const showRes = api.platform === 'darwin' && cleanMode !== 'mirror';
      els.extendResRow.classList.toggle('hidden', !showRes);
    }

    const resKey = `${ext.width || 2560}x${ext.height || 1440}_${ext.hiDPI !== false ? 'hidpi' : '1x'}`;
    if ([...els.extendResSelect.options].some((o) => o.value === resKey)) {
      els.extendResSelect.value = resKey;
    }

    const effectiveFps = !isProActive() && (ext.fps || 120) > 60 ? 60 : ext.fps || 120;
    const effectiveBr = !isProActive() && (ext.bitrateMbps || 35) > 60 ? 60 : ext.bitrateMbps || 35;

    if (els.fpsSelect && [...els.fpsSelect.options].some((o) => o.value === String(effectiveFps))) {
      els.fpsSelect.value = String(effectiveFps);
    }
    if ([...els.bitrateSelect.options].some((o) => o.value === String(effectiveBr))) {
      els.bitrateSelect.value = String(effectiveBr);
    }
    els.swapCtrlCmdToggle.checked = ext.swapCtrlCmd !== false;
    if (els.playAudioOnDisplayToggle) {
      els.playAudioOnDisplayToggle.checked = ext.playAudioOnDisplay !== false;
    }
    const rem = p.remoteOptions || {};
    if (els.streamTargetAudioToggle) {
      els.streamTargetAudioToggle.checked = rem.streamTargetAudio !== false;
    }
    if (els.muteTargetSpeakersToggle) {
      els.muteTargetSpeakersToggle.checked = rem.muteTargetSpeakers !== false;
    }
    els.settingsPinValue.textContent = p.pinCode || '0000';
    els.requirePinToggle.checked = Boolean(p.requirePinPairing);

    // About & License Status
    if (els.aboutVersionValue) {
      els.aboutVersionValue.textContent = p.appVersion || '1.1.0';
    }
    const lic = p.licenseState || { status: 'pro', daysLeft: 0, isProActive: true };
    if (els.aboutLicenseValue) {
      if (lic.status === 'pro') {
        els.aboutLicenseValue.textContent = t('statusPro');
      } else if (lic.status === 'trial') {
        els.aboutLicenseValue.textContent = t('statusTrial', { days: lic.daysLeft || 14 });
      } else {
        els.aboutLicenseValue.textContent = t('statusExpired');
      }
    }
    if (els.openBuyoutBtn) {
      els.openBuyoutBtn.classList.toggle('hidden', lic.status === 'pro');
    }
    if (els.reopenOnboardingRow) {
      els.reopenOnboardingRow.classList.toggle('hidden', api.platform !== 'darwin');
    }

    // DEBUG-ONLY License State Switcher (Automatically stripped/hidden in Release builds)
    if (els.debugLicenseSection) {
      const showDebug = Boolean(p.isDebugBuild);
      els.debugLicenseSection.classList.toggle('hidden', !showDebug);
      if (showDebug && els.debugLicenseSeg) {
        els.debugLicenseSeg.querySelectorAll('[data-debug-tier]').forEach((btn) => {
          btn.classList.toggle('active', btn.dataset.debugTier === lic.status);
        });
      }
    }
  }

  // =========================================================================
  // 4-Digit PIN Sheet
  // =========================================================================
  function openPinModal(peer, onPairedCallback) {
    state.pendingPinAction = { peer, onPairedCallback, busy: false };
    els.pinModalTitle.textContent = t('pinModalTitle', { name: peer.deviceName });
    els.pinModalDesc.textContent = t('pinModalDesc');
    els.pinErrorMsg.textContent = '';

    const inputs = [...els.pinInputGroup.querySelectorAll('.pin-box')];
    inputs.forEach((inp) => {
      inp.value = '';
      inp.disabled = false;
    });
    els.pinModal.classList.remove('hidden');
    setTimeout(() => inputs[0].focus(), 40);
  }

  function closePinModal() {
    els.pinModal.classList.add('hidden');
    state.pendingPinAction = null;
  }

  async function tryVerifyPin() {
    if (!state.pendingPinAction || state.pendingPinAction.busy) return;
    const inputs = [...els.pinInputGroup.querySelectorAll('.pin-box')];
    const pin = inputs.map((i) => i.value.trim()).join('');
    if (pin.length !== 4) return;

    state.pendingPinAction.busy = true;
    inputs.forEach((i) => { i.disabled = true; });
    els.pinErrorMsg.textContent = '';

    const { peer, onPairedCallback } = state.pendingPinAction;
    const res = await api.pairWithPeer(peer.deviceId, pin);

    if (!res || !res.ok) {
      if (state.pendingPinAction) state.pendingPinAction.busy = false;
      inputs.forEach((i) => {
        i.disabled = false;
        i.value = '';
      });
      els.pinErrorMsg.textContent = localizeError(res, 'ERR_INVALID_PIN');
      inputs[0].focus();
      return;
    }

    const cb = onPairedCallback;
    closePinModal();
    if (cb) cb();
  }

  // =========================================================================
  // Core Actions: Display Modes & Remote Control
  // =========================================================================
  async function startExtendToHost(hostId, monitorId = null) {
    const host = state.peers.find((p) => p.deviceId === hostId);
    if (!host) return;

    const chosenMonId =
      monitorId !== null && monitorId !== undefined
        ? monitorId
        : state.selectedMonitorByHost[hostId] ?? null;

    if (
      state.extendHostId &&
      (state.extendHostId !== hostId || String(state.extendMonitorId) !== String(chosenMonId))
    ) {
      await stopExtendToHost();
    }

    state.extendStatus = 'connecting';
    state.extendHostId = hostId;
    state.extendMonitorId = chosenMonId;
    state.extendHostName = host.deviceName;
    renderAll();

    const joinRes = await api.joinHostExtend(hostId, chosenMonId);
    if (!joinRes || !joinRes.ok) {
      state.extendStatus = 'idle';
      state.extendHostId = null;
      state.extendMonitorId = null;
      renderAll();

      if (joinRes && joinRes.authRequired) {
        openPinModal(host, () => startExtendToHost(hostId, chosenMonId));
      } else {
        showToast(localizeError(joinRes, 'ERR_CONNECT_FAILED'));
      }
      return;
    }

    if (joinRes.monitorId !== undefined && joinRes.monitorId !== null) {
      state.extendMonitorId = joinRes.monitorId;
    }
    await activateOutboundExtendStream(hostId);
  }

  async function syncMacAudioTapLifecycle() {
    if (api.platform !== 'darwin') return;
    const needExtendTap = state.extendStatus === 'active' && state.extendSender && state.extendAudioOnDisplay;
    let needRemoteTap = false;
    let muteRemoteLocal = true;
    for (const s of state.inboundRemoteSenders.values()) {
      if (s._wantsMacPcmAudio) {
        needRemoteTap = true;
        muteRemoteLocal = Boolean(s._muteLocalSpeakers);
        break;
      }
    }

    if (needExtendTap) {
      await api.startMacAudioTap(true);
    } else if (needRemoteTap) {
      await api.startMacAudioTap(muteRemoteLocal);
    } else {
      await api.stopMacAudioTap();
    }
  }

  async function activateOutboundExtendStream(hostId) {
    if (state.extendSender) {
      state.extendSender.stop();
      state.extendSender = null;
    }

    const rawOpts = (state.profile && state.profile.extendOptions) || {};
    const { mode: effectiveMode } = getDisplayModeMeta(rawOpts.displayMode);
    const effectiveFps = !isProActive() && (rawOpts.fps || 120) > 60 ? 60 : rawOpts.fps || 120;
    const effectiveBr = !isProActive() && (rawOpts.bitrateMbps || 35) > 60 ? 60 : rawOpts.bitrateMbps || 35;

    const extOpts = {
      ...rawOpts,
      displayMode: effectiveMode,
      fps: effectiveFps,
      bitrateMbps: effectiveBr
    };
    state.extendAudioOnDisplay = extOpts.playAudioOnDisplay !== false;

    if (api.platform === 'win32') {
      await api.prepareMonitorCapture(null, state.extendAudioOnDisplay ? 'loopbackWithMute' : 'none');
    }

    const prep = await api.prepareVirtualScreen(extOpts);
    if (!prep || !prep.ok) {
      showToast(localizeError(prep, 'ERR_NO_CAPTURE_SOURCE'));
      state.permissions = await api.checkPermissions();
      await stopExtendToHost();
      return;
    }

    state.activeExtendMode = prep.displayMode || effectiveMode;
    state.extendStatus = 'active';
    renderAll();

    const inputTarget = state.activeExtendMode === 'mirror' ? 'primary' : 'virtual';
    const sessionId = `extend:${state.profile.deviceId}:${Date.now()}`;
    const sender = new LanStreamSender({
      sessionId,
      sessionKind: 'extend',
      toPeerId: hostId,
      targetContext: 'stage',
      targetMonitorId: state.extendMonitorId,
      sourceId: prep.sourceId,
      width: prep.captureWidth || extOpts.width || 2560,
      height: prep.captureHeight || extOpts.height || 1440,
      fps: effectiveFps,
      bitrateMbps: effectiveBr,
      includeNativeAudio: api.platform === 'win32' && state.extendAudioOnDisplay,
      onInputMessage: (inputMsg) => {
        if (inputMsg && inputMsg.kind === 'clipboard_text' && typeof inputMsg.text === 'string') {
          api.writeClipboard(inputMsg.text);
          return;
        }
        const swap = state.profile?.extendOptions?.swapCtrlCmd !== false;
        api.applyLocalInput({
          ...inputMsg,
          target: inputTarget,
          swapCtrlCmd: inputMsg.swapCtrlCmd !== undefined ? inputMsg.swapCtrlCmd : swap
        });
      },
      onStats: (st) => {
        if (state.extendStatus === 'active') {
          if (st.fps > 0) state.extendLiveFps = st.fps;
          state.extendStats = st;
          const curHost = state.peers.find((h) => h.deviceId === state.extendHostId);
          if (curHost) {
            renderStageNetTelemetry(curHost, true);
          }
          if (els.screenCaption && st.fps > 0) {
            const w = st.width || extOpts.width || 2560;
            const h = st.height || extOpts.height || 1440;
            els.screenCaption.textContent = t('liveConnectedCaption', { w, h, fps: st.fps });
          }
        }
      }
    });

    state.extendSender = sender;
    try {
      await sender.start();
      await syncMacAudioTapLifecycle();
    } catch (_) {
      showToast(t('screenPermRequiredToast'));
      state.permissions = await api.checkPermissions();
      await stopExtendToHost();
    }
  }

  async function stopExtendToHost(skipNotifyHost = false) {
    const prevHostId = state.extendHostId;
    const prevMonId = state.extendMonitorId;
    state.extendStatus = 'idle';
    state.extendHostId = null;
    state.extendMonitorId = null;
    state.extendHostName = '';
    state.extendStats = null;

    if (state.extendSender) {
      state.extendSender.stop();
      state.extendSender = null;
    }

    await syncMacAudioTapLifecycle();
    await api.leaveHostExtend(skipNotifyHost ? null : prevHostId, prevMonId);
    renderAll();
  }

  // =========================================================================
  // Remote Control Menus, File Transfer & Fullscreen Toolbar
  // =========================================================================
  let fsHideTimer = null;

  function clearFsToolbarTimer() {
    if (fsHideTimer) {
      clearTimeout(fsHideTimer);
      fsHideTimer = null;
    }
  }

  function isAnyRemoteMenuOpen() {
    const keysOpen = els.remoteKeysMenu && !els.remoteKeysMenu.classList.contains('hidden');
    const settingsOpen = els.remoteSettingsMenu && !els.remoteSettingsMenu.classList.contains('hidden');
    const fileOpen = els.remoteFileMenu && !els.remoteFileMenu.classList.contains('hidden');
    return Boolean(keysOpen || settingsOpen || fileOpen);
  }

  function closeAllRemoteMenus() {
    if (els.remoteKeysMenu) els.remoteKeysMenu.classList.add('hidden');
    if (els.remoteSettingsMenu) els.remoteSettingsMenu.classList.add('hidden');
    if (els.remoteFileMenu) els.remoteFileMenu.classList.add('hidden');
    if (els.remoteMenuBackdrop) els.remoteMenuBackdrop.classList.add('hidden');
    if (els.remoteMoreKeysBtn) els.remoteMoreKeysBtn.classList.remove('is-active');
    if (els.remoteSettingsBtn) els.remoteSettingsBtn.classList.remove('is-active');
    if (els.remoteNetStatusBtn) els.remoteNetStatusBtn.classList.remove('is-active');
    if (els.remoteFileBtn) els.remoteFileBtn.classList.remove('is-active');
  }

  function syncRemoteDynamicLabels() {
    if (els.remoteCursorModeBtn) {
      const zeroLagOn = !state.remoteHideLocalCursor;
      els.remoteCursorModeBtn.textContent = zeroLagOn ? t('zeroLagCursorOn') : t('zeroLagCursorOff');
    }
    if (els.remoteCmdSwapBtn) {
      els.remoteCmdSwapBtn.textContent = state.remoteSwapCmdCtrl ? t('cmdSwapOn') : t('cmdSwapOff');
    }
    syncRemoteAudioBtnUi();
    syncRemoteFitBtnUi();
  }

  function formatByteSize(bytes) {
    const n = Number(bytes || 0);
    if (n < 1024) return `${n} B`;
    if (n < 1048576) return `${(n / 1024).toFixed(1)} KB`;
    if (n < 1073741824) return `${(n / 1048576).toFixed(1)} MB`;
    return `${(n / 1073741824).toFixed(2)} GB`;
  }

  let hudAutoHideTimer = null;

  function updateFileTransferHud(info) {
    if (!els.fileTransferHud || !info) return;
    if (hudAutoHideTimer) {
      clearTimeout(hudAutoHideTimer);
      hudAutoHideTimer = null;
    }

    els.fileTransferHud.classList.remove('hidden');
    const name = info.fileName || '';

    if (info.status === 'transferring') {
      const key = info.direction === 'send' ? 'sendingFile' : info.direction === 'pull' ? 'pullingFile' : 'receivingFile';
      els.fthTitle.textContent = t(key, { name });
      const spd = info.speedMBps > 0 ? `${info.speedMBps} MB/s · ` : '';
      els.fthMeta.textContent = `${spd}${info.percent || 0}%`;
      els.fthBarTrack.classList.remove('hidden');
      els.fthBarFill.style.width = `${Math.max(2, Math.min(100, info.percent || 0))}%`;
      els.fthActions.classList.add('hidden');
    } else if (info.status === 'done') {
      const key = info.direction === 'send' ? 'sentDone' : info.direction === 'pull' ? 'pulledDone' : 'receivedDone';
      els.fthTitle.textContent = t(key, { name });
      els.fthMeta.textContent = formatByteSize(info.total || info.transferred || 0);
      els.fthBarFill.style.width = '100%';
      if (info.savedPath) {
        state.lastSavedFilePath = info.savedPath;
        els.fthBarTrack.classList.add('hidden');
        els.fthActions.classList.remove('hidden');
        els.fthRevealBtn.textContent = api.platform === 'darwin' ? t('revealInFinder') : t('revealInFolder');
        hudAutoHideTimer = setTimeout(() => {
          els.fileTransferHud.classList.add('hidden');
        }, 9000);
      } else {
        els.fthActions.classList.add('hidden');
        hudAutoHideTimer = setTimeout(() => {
          els.fileTransferHud.classList.add('hidden');
        }, 3000);
      }
    } else if (info.status === 'error') {
      els.fthTitle.textContent = t('transferFailed', { name });
      els.fthMeta.textContent = info.error || '';
      els.fthBarTrack.classList.add('hidden');
      els.fthActions.classList.add('hidden');
      hudAutoHideTimer = setTimeout(() => {
        els.fileTransferHud.classList.add('hidden');
      }, 4200);
    }
  }

  async function refreshRemoteFileBrowser() {
    if (!els.remoteFileList || !state.remoteTarget) return;
    const rootKey = state.remoteFileRoot || 'downloads';
    const subPath = state.remoteFileSubPath || '';

    if (els.remoteFileRootRow) {
      els.remoteFileRootRow.querySelectorAll('[data-file-root]').forEach((btn) => {
        btn.classList.toggle('active', btn.dataset.fileRoot === rootKey);
      });
    }
    if (els.remoteFileUpBtn) {
      els.remoteFileUpBtn.classList.toggle('hidden', !subPath);
    }
    if (els.remoteFilePathBar) {
      els.remoteFilePathBar.textContent = subPath ? `/${subPath}` : '';
      els.remoteFilePathBar.classList.toggle('hidden', !subPath);
    }

    els.remoteFileList.innerHTML = `<div class="file-empty-tip">${escapeHtml(t('loadingDir'))}</div>`;
    const res = await api.listRemoteFiles(state.remoteTarget.deviceId, rootKey, subPath);
    if (!res || !res.ok) {
      els.remoteFileList.innerHTML = `<div class="file-empty-tip">${escapeHtml(localizeError(res, 'ERR_DIR_NOT_FOUND'))}</div>`;
      return;
    }

    const entries = res.entries || [];
    if (entries.length === 0) {
      els.remoteFileList.innerHTML = `<div class="file-empty-tip">${escapeHtml(t('emptyDir'))}</div>`;
      return;
    }

    els.remoteFileList.innerHTML = entries
      .map((item) => {
        if (item.isDir) {
          return `
            <div class="file-row is-dir" data-enter-dir="${escapeHtml(item.relPath)}">
              <div class="file-row-main">
                <span class="file-row-icon">
                  <svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor" stroke="none">
                    <path d="M10 4H4a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-8l-2-2z"></path>
                  </svg>
                </span>
                <div class="file-row-info">
                  <span class="file-row-name">${escapeHtml(item.name)}</span>
                </div>
              </div>
              <span class="file-row-size">${escapeHtml(t('openFolder'))}</span>
            </div>
          `;
        }
        return `
          <div class="file-row">
            <div class="file-row-main" title="${escapeHtml(item.name)}">
              <span class="file-row-icon">
                <svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path>
                  <polyline points="14 2 14 8 20 8"></polyline>
                </svg>
              </span>
              <div class="file-row-info">
                <span class="file-row-name">${escapeHtml(item.name)}</span>
                <span class="file-row-size">${formatByteSize(item.size)}</span>
              </div>
            </div>
            <button class="file-pull-btn" data-pull-rel="${escapeHtml(item.relPath)}">${escapeHtml(t('pullBtn'))}</button>
          </div>
        `;
      })
      .join('');
  }

  function syncRemoteTelemetryUi(st) {
    if (!st) {
      if (els.remoteNetDot) els.remoteNetDot.className = 'net-dot excellent';
      if (els.remoteNetSummary) {
        const peerRtt =
          state.remoteTarget && typeof state.remoteTarget.latencyMs === 'number'
            ? `${state.remoteTarget.latencyMs}ms`
            : '--';
        els.remoteNetSummary.textContent = t('netConnecting', { rtt: peerRtt });
      }
      return;
    }

    const lvl = st.gradeLevel || 'excellent';
    const lblKey = st.gradeLabel || (lvl === 'fair' ? 'netFair' : lvl === 'good' ? 'netGood' : 'netExcellent');
    const lbl = t(lblKey);
    const rttTxt = st.rttMs > 0 ? `${st.rttMs}ms` : '<1ms';
    const fpsTxt = st.fps ? `${st.fps}` : '--';
    const mbpsTxt = st.mbps !== undefined ? `${st.mbps}` : '--';

    if (els.remoteNetDot) els.remoteNetDot.className = `net-dot ${lvl}`;
    if (els.remoteNetSummary) {
      els.remoteNetSummary.textContent = t('netReadySummary', { rtt: rttTxt, fps: fpsTxt, mbps: mbpsTxt });
    }
    if (els.tuningGradeDot) els.tuningGradeDot.className = `net-dot ${lvl}`;
    if (els.tuningGradeText) els.tuningGradeText.textContent = lbl;
    if (els.tmRtt) els.tmRtt.textContent = st.rttMs > 0 ? `${st.rttMs} ms` : '<1.0 ms';
    if (els.tmFps) els.tmFps.textContent = `${st.fps || 0}`;
    if (els.tmMbps) els.tmMbps.textContent = `${st.mbps !== undefined ? st.mbps : 0}M`;
    if (els.tmResLoss) {
      const resPart = st.width && st.height ? `${st.width}×${st.height}` : '--';
      els.tmResLoss.textContent = `${resPart} · ${t('lossVal', { pct: st.lossPct !== undefined ? st.lossPct : 0 })}`;
    }
  }

  function releaseRemoteTargetCursor() {
    if (state.remotePointerActive) {
      state.remotePointerActive = false;
      if (state.remoteReceiver) {
        state.remoteReceiver.sendInput({ kind: 'set_cursor_suppressed', suppressed: false });
      }
    }
  }

  function syncRemoteMenuBackdrop() {
    const open = isAnyRemoteMenuOpen();
    if (els.remoteMenuBackdrop) {
      els.remoteMenuBackdrop.classList.toggle('hidden', !open);
    }
    if (open) {
      releaseRemoteTargetCursor();
      if (els.remoteVideo) {
        els.remoteVideo.classList.remove('cursor-hidden');
      }
    }
  }

  function syncRemoteQualityMenuUi() {
    if (!els.remoteSettingsMenu) return;
    const rem = (state.profile && state.profile.remoteOptions) || {};
    const curBitrate = String(!isProActive() && (rem.bitrateMbps || 35) > 60 ? 60 : rem.bitrateMbps || 35);
    const curFps = String(!isProActive() && (rem.fps || 120) > 60 ? 60 : rem.fps || 120);
    els.remoteSettingsMenu.querySelectorAll('[data-remote-bitrate]').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.remoteBitrate === curBitrate);
    });
    els.remoteSettingsMenu.querySelectorAll('[data-remote-fps]').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.remoteFps === curFps);
    });
  }

  function revealFsToolbar(autoHideMs = 0) {
    if (!els.remoteTitlebar || !document.body.classList.contains('is-fullscreen')) return;
    clearFsToolbarTimer();
    els.remoteTitlebar.classList.add('fs-visible');
    els.remoteVideo.classList.remove('cursor-hidden');
    if (autoHideMs > 0) {
      fsHideTimer = setTimeout(() => {
        if (
          document.body.classList.contains('is-fullscreen') &&
          !els.remoteTitlebar.matches(':hover') &&
          !isAnyRemoteMenuOpen()
        ) {
          els.remoteTitlebar.classList.remove('fs-visible');
        }
      }, autoHideMs);
    }
  }

  function scheduleHideFsToolbar(delayMs = 500) {
    if (!els.remoteTitlebar || !document.body.classList.contains('is-fullscreen')) return;
    clearFsToolbarTimer();
    fsHideTimer = setTimeout(() => {
      if (
        document.body.classList.contains('is-fullscreen') &&
        !els.remoteTitlebar.matches(':hover') &&
        !isAnyRemoteMenuOpen()
      ) {
        els.remoteTitlebar.classList.remove('fs-visible');
      }
    }, delayMs);
  }

  function syncFullscreenState(isFs) {
    const active = Boolean(isFs);
    document.body.classList.toggle('is-fullscreen', active);
    if (els.remoteFullscreenBtn) {
      const enterIcon = els.remoteFullscreenBtn.querySelector('.icon-fs-enter');
      const exitIcon = els.remoteFullscreenBtn.querySelector('.icon-fs-exit');
      if (enterIcon) enterIcon.classList.toggle('hidden', active);
      if (exitIcon) exitIcon.classList.toggle('hidden', !active);
      els.remoteFullscreenBtn.classList.toggle('is-active', active);
      els.remoteFullscreenBtn.title = active ? t('exitFullscreen') : t('enterFullscreen');
    }
    if (active) {
      revealFsToolbar(2300);
    } else {
      clearFsToolbarTimer();
      if (els.remoteTitlebar) {
        els.remoteTitlebar.classList.remove('fs-visible');
      }
    }
  }

  function syncRemoteAudioBtnUi() {
    if (!els.remoteAudioToggleBtn) return;
    const onIcon = els.remoteAudioToggleBtn.querySelector('.icon-vol-on');
    const offIcon = els.remoteAudioToggleBtn.querySelector('.icon-vol-off');
    if (onIcon) onIcon.classList.toggle('hidden', state.remoteAudioMuted);
    if (offIcon) offIcon.classList.toggle('hidden', !state.remoteAudioMuted);
    els.remoteAudioToggleBtn.classList.toggle('is-muted', state.remoteAudioMuted);
    els.remoteAudioToggleBtn.title = state.remoteAudioMuted ? t('audioOffTip') : t('audioOnTip');
  }

  function syncRemoteFitBtnUi() {
    if (!els.remoteFitToggleBtn) return;
    els.remoteFitToggleBtn.classList.toggle('is-active', state.remoteFitActual);
    els.remoteFitToggleBtn.title = state.remoteFitActual ? t('fitActualTip') : t('fitWindowTip');
  }

  function updateRemoteMonitorSwitchUi(peer, activeMonitorId) {
    if (!els.remoteMonitorSeg) return;
    const ordered = sortMonitorsExternalFirst(peer && peer.monitors);
    if (ordered.length <= 1) {
      els.remoteMonitorSeg.classList.add('hidden');
      els.remoteMonitorSeg.innerHTML = '';
      return;
    }
    const activeIdx = Math.max(0, ordered.findIndex((m) => String(m.id) === String(activeMonitorId)));
    els.remoteMonitorSeg.innerHTML = ordered
      .map((m, i) => {
        const isAct = i === activeIdx;
        const tip = shortMonitorTitle(m, i, ordered.length);
        return `<button class="remote-seg-item ${isAct ? 'active' : ''}" data-remote-mon="${escapeHtml(m.id)}" title="${escapeHtml(tip)}">${escapeHtml(t('screenTab', { n: i + 1 }))}</button>`;
      })
      .join('');
    els.remoteMonitorSeg.classList.remove('hidden');
  }

  async function startRemoteControl(peerId, requestedMonitorId = null, keepWorkspaceOpen = false) {
    const peer = state.peers.find((p) => p.deviceId === peerId);
    if (!peer) return;

    const orderedMons = sortMonitorsExternalFirst(peer.monitors);
    const chosenMonId =
      requestedMonitorId !== null && requestedMonitorId !== undefined
        ? requestedMonitorId
        : state.selectedMonitorByHost[peerId] ?? (orderedMons[0] ? orderedMons[0].id : null);

    if (
      state.extendHostId === peerId &&
      state.extendStatus === 'active' &&
      (orderedMons.length <= 1 || String(state.extendMonitorId) === String(chosenMonId))
    ) {
      await stopExtendToHost(false);
    }

    if (state.remoteReceiver) {
      state.remoteReceiver.stop();
      state.remoteReceiver = null;
    }
    if (keepWorkspaceOpen && state.remoteTarget && state.remoteSessionId) {
      await api.stopRemoteControl(state.remoteTarget.deviceId, state.remoteSessionId);
    }

    const sessionId = `remote:${state.profile.deviceId}:${Date.now()}`;
    state.remoteTarget = peer;
    state.remoteMonitorId = chosenMonId;
    state.remoteSessionId = sessionId;

    const remOpts = (state.profile && state.profile.remoteOptions) || {};
    const streamAudio = remOpts.streamTargetAudio !== false;
    const muteTarget = remOpts.muteTargetSpeakers !== false;
    const rawFps = Number(remOpts.fps) || 120;
    const rawBr = Number(remOpts.bitrateMbps) || 35;
    const reqFps = !isProActive() && rawFps > 60 ? 60 : rawFps;
    const reqBitrate = !isProActive() && rawBr > 60 ? 60 : rawBr;

    if (!keepWorkspaceOpen) {
      state.remoteAudioMuted = !streamAudio;
    }
    syncRemoteDynamicLabels();
    syncRemoteQualityMenuUi();

    state.remoteStats = null;
    state.remoteCursorShape = 'default';
    if (els.remoteVideo) {
      els.remoteVideo.style.cursor = 'default';
    }
    syncRemoteTelemetryUi(null);

    state.remoteReceiver = new LanStreamReceiver({
      sessionId,
      sessionKind: 'remote',
      fromPeerId: peerId,
      replyContext: 'main',
      videoElement: els.remoteVideo,
      initialAudioMuted: state.remoteAudioMuted,
      onCursorShape: (shape) => {
        if (state.remoteSessionId === sessionId) {
          state.remoteCursorShape = shape || 'default';
          if (els.remoteVideo && !state.remoteHideLocalCursor) {
            els.remoteVideo.style.cursor = state.remoteCursorShape;
          }
        }
      },
      onStats: (st) => {
        if (state.remoteSessionId === sessionId) {
          state.remoteStats = st;
          syncRemoteTelemetryUi(st);
        }
      }
    });

    const res = await api.requestRemoteControl(
      peerId,
      sessionId,
      chosenMonId,
      streamAudio,
      muteTarget,
      reqFps,
      reqBitrate
    );

    if (!res || !res.ok) {
      state.remoteReceiver.stop();
      state.remoteReceiver = null;
      state.remoteTarget = null;
      state.remoteMonitorId = null;
      state.remoteSessionId = null;

      if (res && res.authRequired) {
        openPinModal(peer, () => startRemoteControl(peerId, chosenMonId, keepWorkspaceOpen));
      } else {
        showToast(localizeError(res, 'ERR_CONNECT_FAILED'));
      }
      return;
    }

    const buffered = state.earlySignals.get(sessionId) || [];
    state.earlySignals.delete(sessionId);
    for (const sig of buffered) {
      await state.remoteReceiver.handleSignal(sig);
    }

    if (!keepWorkspaceOpen) {
      await api.setWindowPosture('workspace');
    }

    els.remoteTargetTitle.textContent = peer.deviceName;
    updateRemoteMonitorSwitchUi(peer, chosenMonId);
    closeAllRemoteMenus();
    els.remoteViewerOverlay.classList.remove('hidden');
    els.remoteVideo.focus();

    const clipText = await api.readClipboard();
    if (clipText && state.remoteReceiver) {
      setTimeout(() => {
        if (state.remoteReceiver) {
          state.remoteReceiver.sendInput({ kind: 'clipboard_text', text: clipText });
        }
      }, 600);
    }
  }

  async function closeRemoteControl() {
    if (state.remoteReceiver) {
      state.remoteReceiver.sendInput({ kind: 'set_cursor_suppressed', suppressed: false });
      state.remoteReceiver.sendInput({ kind: 'reset_modifiers' });
      state.remoteReceiver.stop();
      state.remoteReceiver = null;
    }
    state.remotePointerActive = false;
    if (state.remoteTarget && state.remoteSessionId) {
      await api.stopRemoteControl(state.remoteTarget.deviceId, state.remoteSessionId);
    }
    state.remoteTarget = null;
    state.remoteSessionId = null;
    state.remoteStats = null;
    state.remoteCursorShape = 'default';
    state.remoteFileSubPath = '';
    if (els.remoteDropOverlay) els.remoteDropOverlay.classList.add('hidden');
    syncFullscreenState(false);
    els.remoteVideo.classList.remove('cursor-hidden');
    els.remoteVideo.style.cursor = 'default';
    closeAllRemoteMenus();
    els.remoteViewerOverlay.classList.add('hidden');

    await api.setWindowPosture('compact');
  }

  async function syncInboundRemoteCursorSuppression() {
    if (api.platform !== 'win32' || !api.setRemoteCursorSuppressed) return;
    let wantSuppress = false;
    for (const s of state.inboundRemoteSenders.values()) {
      if (Boolean(s._suppressLocalCursor)) {
        wantSuppress = true;
        break;
      }
    }
    await api.setRemoteCursorSuppressed(wantSuppress);
  }

  async function handleInboundRemoteSessionRequest({
    controllerId,
    sessionId,
    monitorId,
    fps,
    bitrateMbps: requestedBitrateMbps,
    streamAudio = true,
    muteTargetSpeakers = true
  }) {
    const winAudioMode =
      !streamAudio ? 'none' : muteTargetSpeakers ? 'loopbackWithMute' : 'loopback';
    const prep = await api.prepareMonitorCapture(monitorId, winAudioMode);
    if (!prep || !prep.ok) {
      showToast(t('screenPermRequiredToast'));
      return;
    }

    const mon = prep.monitor || { width: 2560, height: 1440, pixelWidth: 2560, pixelHeight: 1440, x: 0, y: 0, scaleFactor: 1 };
    const multiMonitor = state.monitors.length > 1;
    const targetFps = Number(fps) || state.profile?.remoteOptions?.fps || 120;
    const bitrateMbps = Number(requestedBitrateMbps) || state.profile?.remoteOptions?.bitrateMbps || 35;

    const sender = new LanStreamSender({
      sessionId,
      sessionKind: 'remote',
      toPeerId: controllerId,
      targetContext: 'main',
      sourceId: prep.sourceId,
      width: mon.pixelWidth || mon.width || 2560,
      height: mon.pixelHeight || mon.height || 1440,
      fps: targetFps,
      bitrateMbps,
      includeNativeAudio: api.platform === 'win32' && Boolean(streamAudio),
      onInputMessage: (msg) => {
        if (msg && msg.kind === 'clipboard_text' && typeof msg.text === 'string') {
          api.writeClipboard(msg.text);
          return;
        }
        if (msg && msg.kind === 'set_cursor_suppressed') {
          sender._suppressLocalCursor = Boolean(msg.suppressed);
          syncInboundRemoteCursorSuppression();
          return;
        }
        if (msg && msg.kind === 'cursor_heartbeat') {
          if (sender._suppressLocalCursor && api.pulseRemoteCursorKeepalive) {
            api.pulseRemoteCursorKeepalive();
          }
          return;
        }
        api.applyLocalInput({
          ...msg,
          displayId: mon.id,
          hasBounds: multiMonitor,
          monitorX: mon.physX !== undefined ? mon.physX : (mon.x || 0) * (mon.scaleFactor || 1),
          monitorY: mon.physY !== undefined ? mon.physY : (mon.y || 0) * (mon.scaleFactor || 1),
          monitorW: mon.physW !== undefined ? mon.physW : (mon.width || 2560) * (mon.scaleFactor || 1),
          monitorH: mon.physH !== undefined ? mon.physH : (mon.height || 1440) * (mon.scaleFactor || 1)
        });
      },
      onStateChange: (st) => {
        if (st === 'disconnected' || st === 'failed' || st === 'closed') {
          sender.stop();
          state.inboundRemoteSenders.delete(sessionId);
          syncMacAudioTapLifecycle();
          syncInboundRemoteCursorSuppression();
        }
      }
    });

    sender._wantsMacPcmAudio = api.platform === 'darwin' && Boolean(streamAudio);
    sender._muteLocalSpeakers = Boolean(muteTargetSpeakers);
    sender._suppressLocalCursor = false;
    state.inboundRemoteSenders.set(sessionId, sender);
    try {
      await sender.start();
      await syncMacAudioTapLifecycle();
      await syncInboundRemoteCursorSuppression();
    } catch (_) {
      sender.stop();
      state.inboundRemoteSenders.delete(sessionId);
      await syncMacAudioTapLifecycle();
      await syncInboundRemoteCursorSuppression();
    }
  }

  // =========================================================================
  // Viewport Input & Page Navigation
  // =========================================================================
  function setupRemoteViewportInput() {
    const vid = els.remoteVideo;
    let lastClientX = null;
    let lastClientY = null;
    let lastActiveMoveTs = 0;
    let wakeAccumDist = 0;
    let lastSendTs = 0;
    let pendingCoords = null;
    let trailTimer = 0;

    // Heartbeat pulses remote cursor suppression ONLY while pointer is actively inside <video> and window is focused
    setInterval(() => {
      if (
        state.remoteReceiver &&
        state.remotePointerActive &&
        !state.remoteHideLocalCursor &&
        !els.remoteViewerOverlay.classList.contains('hidden') &&
        !isAnyRemoteMenuOpen() &&
        document.hasFocus()
      ) {
        state.remoteReceiver.sendInput({ kind: 'cursor_heartbeat' });
      }
    }, 850);

    function flushPointerMove() {
      trailTimer = 0;
      if (!pendingCoords || !state.remoteReceiver) return;
      const { nx, ny } = pendingCoords;
      pendingCoords = null;
      lastSendTs = performance.now();
      state.remoteReceiver.sendInput({ kind: 'mousemove', nx, ny });
    }

    vid.addEventListener('pointermove', (ev) => {
      if (!state.remoteReceiver || isAnyRemoteMenuOpen()) {
        vid.classList.remove('cursor-hidden');
        releaseRemoteTargetCursor();
        return;
      }
      const c = computeNormalizedVideoCoords(ev, vid);
      const inFsWakeZone = document.body.classList.contains('is-fullscreen') && ev.clientY <= 44;
      vid.classList.toggle(
        'cursor-hidden',
        Boolean(state.remoteHideLocalCursor) && c.inside && !c.nearEdge && !inFsWakeZone
      );
      if (!c.inside) {
        releaseRemoteTargetCursor();
        return;
      }

      if (lastClientX !== null && ev.clientX === lastClientX && ev.clientY === lastClientY) {
        return;
      }
      const dx = lastClientX !== null ? ev.clientX - lastClientX : 0;
      const dy = lastClientY !== null ? ev.clientY - lastClientY : 0;
      lastClientX = ev.clientX;
      lastClientY = ev.clientY;

      // Ignore tiny < 3px desk vibration after > 900ms idle so physical mouse on controlled PC is never interrupted
      const now = performance.now();
      if (now - lastActiveMoveTs > 900) {
        wakeAccumDist += Math.hypot(dx, dy);
        if (wakeAccumDist < 3) return;
        wakeAccumDist = 0;
      }
      lastActiveMoveTs = now;

      if (!state.remoteHideLocalCursor && !state.remotePointerActive) {
        state.remotePointerActive = true;
        state.remoteReceiver.sendInput({ kind: 'set_cursor_suppressed', suppressed: true });
      }

      if (now - lastSendTs >= 4) {
        if (trailTimer) {
          clearTimeout(trailTimer);
          trailTimer = 0;
        }
        pendingCoords = null;
        lastSendTs = now;
        state.remoteReceiver.sendInput({ kind: 'mousemove', nx: c.nx, ny: c.ny });
      } else {
        pendingCoords = { nx: c.nx, ny: c.ny };
        if (!trailTimer) {
          trailTimer = setTimeout(flushPointerMove, 4);
        }
      }
    });

    vid.addEventListener('pointerleave', () => {
      vid.classList.remove('cursor-hidden');
      releaseRemoteTargetCursor();
    });

    window.addEventListener('blur', () => {
      vid.classList.remove('cursor-hidden');
      releaseRemoteTargetCursor();
    });

    window.addEventListener('beforeunload', () => {
      releaseRemoteTargetCursor();
    });

    document.addEventListener('pointermove', (ev) => {
      if (ev.target !== vid && vid.classList.contains('cursor-hidden')) {
        vid.classList.remove('cursor-hidden');
      }
    });

    vid.addEventListener('pointerdown', (ev) => {
      if (isAnyRemoteMenuOpen()) {
        closeAllRemoteMenus();
        return;
      }
      vid.focus();
      if (!state.remoteReceiver) return;
      const c = computeNormalizedVideoCoords(ev, vid);
      if (!c.inside) return;
      ev.preventDefault();
      if (trailTimer) {
        clearTimeout(trailTimer);
        trailTimer = 0;
      }
      pendingCoords = null;
      state.remoteReceiver.sendInput({
        kind: 'mousedown',
        nx: c.nx,
        ny: c.ny,
        button: ev.button,
        clickCount: ev.detail || 1
      });
    });

    vid.addEventListener('pointerup', (ev) => {
      if (!state.remoteReceiver) return;
      const c = computeNormalizedVideoCoords(ev, vid);
      ev.preventDefault();
      state.remoteReceiver.sendInput({
        kind: 'mouseup',
        nx: c.nx,
        ny: c.ny,
        button: ev.button,
        clickCount: ev.detail || 1
      });
    });

    vid.addEventListener('contextmenu', (ev) => ev.preventDefault());

    vid.addEventListener(
      'wheel',
      (ev) => {
        if (!state.remoteReceiver) return;
        ev.preventDefault();
        state.remoteReceiver.sendInput({
          kind: 'wheel',
          dx: Math.round(ev.deltaX),
          dy: Math.round(ev.deltaY)
        });
      },
      { passive: false }
    );

    window.addEventListener('keydown', (ev) => {
      if (els.proBuyoutModal && !els.proBuyoutModal.classList.contains('hidden') && ev.key === 'Escape') {
        closeBuyoutModal();
        return;
      }
      if (state.activePage === 'settings' && ev.key === 'Escape') {
        switchPageView('stage');
        return;
      }
      if (!els.pinModal.classList.contains('hidden') && ev.key === 'Escape') {
        closePinModal();
        return;
      }
      if (els.remoteViewerOverlay.classList.contains('hidden') || !state.remoteReceiver) return;
      if (document.activeElement && document.activeElement.tagName === 'INPUT') return;
      ev.preventDefault();
      state.remoteReceiver.sendInput({
        kind: 'keydown',
        code: ev.code,
        swapCmdCtrl: state.remoteSwapCmdCtrl,
        swapCtrlCmd: state.remoteSwapCmdCtrl
      });
    });

    window.addEventListener('keyup', (ev) => {
      if (els.remoteViewerOverlay.classList.contains('hidden') || !state.remoteReceiver) return;
      if (document.activeElement && document.activeElement.tagName === 'INPUT') return;
      ev.preventDefault();
      state.remoteReceiver.sendInput({
        kind: 'keyup',
        code: ev.code,
        swapCmdCtrl: state.remoteSwapCmdCtrl,
        swapCtrlCmd: state.remoteSwapCmdCtrl
      });
    });
  }

  function switchPageView(target) {
    state.activePage = target;
    const isSettings = target === 'settings';
    const isOnboarding = target === 'onboarding';
    const isStage = target === 'stage';

    if (!isOnboarding) {
      stopOnboardingPolling();
    }

    if (isSettings || isOnboarding) {
      if (!els.remoteViewerOverlay.classList.contains('hidden')) {
        releaseRemoteTargetCursor();
        els.remoteViewerOverlay.classList.add('hidden');
        els.remoteVideo.classList.remove('cursor-hidden');
      }
    } else if (isStage && state.remoteTarget && state.remoteReceiver) {
      els.remoteViewerOverlay.classList.remove('hidden');
      els.remoteVideo.focus();
    }

    els.onboardingPageView.classList.toggle('hidden', !isOnboarding);
    els.stagePageView.classList.toggle('hidden', !isStage);
    els.settingsPageView.classList.toggle('hidden', !isSettings);

    els.backFromSettingsBtn.classList.toggle('hidden', !isSettings);
    els.topbarPageTitle.classList.toggle('hidden', !isSettings);
    els.openSettingsBtn.classList.toggle('active', isSettings);

    renderAll();
  }

  function bindUiEvents() {
    const copySelfPin = () => {
      if (state.profile && state.profile.pinCode) {
        api.writeClipboard(state.profile.pinCode);
        showToast(t('copiedPinToast', { pin: state.profile.pinCode }));
      }
    };
    els.pinHeaderBadge.addEventListener('click', copySelfPin);
    els.screenPinHero.addEventListener('click', copySelfPin);

    els.openSettingsBtn.addEventListener('click', () => {
      switchPageView(state.activePage === 'settings' ? 'stage' : 'settings');
    });

    els.backFromSettingsBtn.addEventListener('click', () => {
      switchPageView('stage');
    });

    // Step-by-step Onboarding Buttons
    els.obPrimaryBtn.addEventListener('click', async () => {
      const scOk = Boolean(state.permissions && state.permissions.screenCapture);
      const axOk = Boolean(state.permissions && state.permissions.accessibility);

      if (state.onboardingStep === 0) {
        if (scOk) {
          state.onboardingStep = 1;
          renderOnboardingStep();
        } else {
          state.permissions = await api.requestPermissions('screenCapture');
          renderOnboardingStep();
        }
      } else {
        if (axOk) {
          await completeOnboarding();
        } else {
          state.permissions = await api.requestPermissions('accessibility');
          renderOnboardingStep();
        }
      }
    });

    els.obPrevBtn.addEventListener('click', () => {
      if (state.onboardingStep > 0) {
        state.onboardingStep = 0;
        renderOnboardingStep();
      }
    });

    els.obSkipBtn.addEventListener('click', async () => {
      if (state.onboardingStep === 0) {
        state.onboardingStep = 1;
        renderOnboardingStep();
      } else {
        await completeOnboarding();
      }
    });

    if (els.reopenOnboardingBtn) {
      els.reopenOnboardingBtn.addEventListener('click', () => {
        startOnboardingWizard(0);
      });
    }

    // Buyout & External Compliance Links
    if (els.openBuyoutBtn) {
      els.openBuyoutBtn.addEventListener('click', openBuyoutModal);
    }
    if (els.closeBuyoutBtn) {
      els.closeBuyoutBtn.addEventListener('click', closeBuyoutModal);
    }
    if (els.confirmBuyoutBtn) {
      els.confirmBuyoutBtn.addEventListener('click', async () => {
        state.profile = await api.updateSettings({
          license: { tier: 'pro', debugOverride: null }
        });
        closeBuyoutModal();
        renderAll();
        showToast(t('proUnlockedToast'));
      });
    }
    if (els.restorePurchaseBtn) {
      els.restorePurchaseBtn.addEventListener('click', async () => {
        state.profile = await api.checkPermissions().then(() =>
          api.updateSettings({ license: { debugOverride: null } })
        );
        closeBuyoutModal();
        renderAll();
        showToast(t('proRestoredToast'));
      });
    }

    document.addEventListener('click', (ev) => {
      const linkBtn = ev.target.closest('[data-open-link]');
      if (linkBtn) {
        const key = linkBtn.dataset.openLink;
        if (APP_LINKS[key]) {
          api.openExternal(APP_LINKS[key]);
        }
      }
    });

    // DEBUG License Switcher (Dev / Debug Only)
    if (els.debugLicenseSeg) {
      els.debugLicenseSeg.addEventListener('click', async (ev) => {
        const btn = ev.target.closest('[data-debug-tier]');
        if (!btn) return;
        const tier = btn.dataset.debugTier;
        state.profile = await api.updateSettings({
          license: { debugOverride: tier }
        });
        renderAll();
      });
    }

    // Settings Inputs
    const commitDeviceName = async () => {
      const name = els.deviceNameInput.value.trim();
      if (!name || (state.profile && name === state.profile.deviceName)) return;
      state.profile = await api.updateSettings({ deviceName: name });
      renderAll();
    };
    els.deviceNameInput.addEventListener('blur', commitDeviceName);
    els.deviceNameInput.addEventListener('keydown', (ev) => {
      if (ev.key === 'Enter') els.deviceNameInput.blur();
    });

    if (els.languageSelect) {
      els.languageSelect.addEventListener('change', async () => {
        state.profile = await api.updateSettings({ language: els.languageSelect.value });
        renderAll();
      });
    }

    els.isDisplayHostToggle.addEventListener('change', async () => {
      state.profile = await api.updateSettings({ isDisplayHost: els.isDisplayHostToggle.checked });
      renderAll();
    });

    els.hostMonitorSelect.addEventListener('change', async () => {
      state.profile = await api.updateSettings({ hostMonitorId: els.hostMonitorSelect.value });
      renderAll();
    });

    const saveStreamOptions = async () => {
      const requestedMode = els.extendModeSelect
        ? els.extendModeSelect.value
        : state.profile?.extendOptions?.displayMode || (api.platform === 'darwin' ? 'extend' : 'mirror');
      const requestedFps = Number(els.fpsSelect ? els.fpsSelect.value : 120) || 120;
      const requestedBr = Number(els.bitrateSelect.value) || 35;

      if (!isProActive() && (requestedMode === 'main' || requestedMode === 'second_only' || requestedFps > 60 || requestedBr > 60)) {
        renderSettingsSheetValues();
        openBuyoutModal();
        return;
      }

      const placement = els.extendPlacementSelect
        ? els.extendPlacementSelect.value
        : state.profile?.extendOptions?.placement || 'right';
      const [dims, mode] = els.extendResSelect.value.split('_');
      const [w, h] = dims.split('x').map(Number);
      const hiDPI = mode === 'hidpi';
      const swapCtrlCmd = els.swapCtrlCmdToggle.checked;
      const playAudioOnDisplay = els.playAudioOnDisplayToggle ? els.playAudioOnDisplayToggle.checked : true;
      const streamTargetAudio = els.streamTargetAudioToggle ? els.streamTargetAudioToggle.checked : true;
      const muteTargetSpeakers = els.muteTargetSpeakersToggle ? els.muteTargetSpeakersToggle.checked : true;

      const prevMode = state.activeExtendMode;
      state.extendAudioOnDisplay = playAudioOnDisplay;
      state.profile = await api.updateSettings({
        extendOptions: {
          displayMode: requestedMode,
          placement,
          width: w,
          height: h,
          hiDPI,
          fps: requestedFps,
          bitrateMbps: requestedBr,
          swapCtrlCmd,
          playAudioOnDisplay
        },
        remoteOptions: {
          fps: requestedFps,
          bitrateMbps: requestedBr,
          swapCmdCtrl: swapCtrlCmd,
          streamTargetAudio,
          muteTargetSpeakers
        }
      });

      if (state.extendStatus === 'active' && state.extendHostId) {
        const bothVirtual = prevMode !== 'mirror' && requestedMode !== 'mirror' && api.platform === 'darwin';
        if (bothVirtual) {
          const topRes = await api.applyExtendTopology(requestedMode, placement);
          if (topRes && topRes.ok) {
            state.activeExtendMode = requestedMode;
          } else {
            await activateOutboundExtendStream(state.extendHostId);
          }
        } else if (prevMode !== requestedMode) {
          await activateOutboundExtendStream(state.extendHostId);
        } else if (state.extendSender) {
          await state.extendSender.applyLiveQuality({ fps: requestedFps, bitrateMbps: requestedBr });
        }
      }

      await syncMacAudioTapLifecycle();
      renderAll();
    };
    if (els.extendModeSelect) els.extendModeSelect.addEventListener('change', saveStreamOptions);
    if (els.extendPlacementSelect) els.extendPlacementSelect.addEventListener('change', saveStreamOptions);
    els.extendResSelect.addEventListener('change', saveStreamOptions);
    if (els.fpsSelect) els.fpsSelect.addEventListener('change', saveStreamOptions);
    els.bitrateSelect.addEventListener('change', saveStreamOptions);
    els.swapCtrlCmdToggle.addEventListener('change', saveStreamOptions);
    if (els.playAudioOnDisplayToggle) els.playAudioOnDisplayToggle.addEventListener('change', saveStreamOptions);
    if (els.streamTargetAudioToggle) els.streamTargetAudioToggle.addEventListener('change', saveStreamOptions);
    if (els.muteTargetSpeakersToggle) els.muteTargetSpeakersToggle.addEventListener('change', saveStreamOptions);

    // Home Stage Inline Mode & Placement Quick Switcher
    const applyStageQuickTopology = async () => {
      if (!state.profile) return;
      const curExt = state.profile.extendOptions || {};
      const nextMode = els.stageModeQuickSelect ? els.stageModeQuickSelect.value : curExt.displayMode;
      const nextPos = els.stagePlacementQuickSelect ? els.stagePlacementQuickSelect.value : curExt.placement || 'right';

      if (!isProActive() && (nextMode === 'main' || nextMode === 'second_only')) {
        syncQuickParamsSelectValues();
        openBuyoutModal();
        return;
      }

      const prevMode = state.activeExtendMode;
      state.profile = await api.updateSettings({
        extendOptions: { ...curExt, displayMode: nextMode, placement: nextPos }
      });
      renderAll();

      if (state.extendStatus === 'active' && state.extendHostId) {
        const bothVirtual = prevMode !== 'mirror' && nextMode !== 'mirror' && api.platform === 'darwin';
        if (bothVirtual) {
          const topRes = await api.applyExtendTopology(nextMode, nextPos);
          if (topRes && topRes.ok) {
            state.activeExtendMode = nextMode;
            renderAll();
            showToast(t('switchedModeToast', { mode: getDisplayModeMeta(nextMode).shortLabel }));
            return;
          }
        }
        await activateOutboundExtendStream(state.extendHostId);
        showToast(t('switchedModeToast', { mode: getDisplayModeMeta(nextMode).shortLabel }));
      }
    };
    if (els.stageModeQuickSelect) {
      els.stageModeQuickSelect.addEventListener('change', applyStageQuickTopology);
    }
    if (els.stagePlacementQuickSelect) {
      els.stagePlacementQuickSelect.addEventListener('change', applyStageQuickTopology);
    }

    els.regenPinBtn.addEventListener('click', async () => {
      const res = await api.regeneratePin();
      if (res && res.pinCode) {
        state.profile.pinCode = res.pinCode;
        renderAll();
      }
    });

    els.requirePinToggle.addEventListener('change', async () => {
      state.profile = await api.updateSettings({ requirePinPairing: els.requirePinToggle.checked });
      renderAll();
    });

    const triggerManualConnect = async () => {
      const raw = els.manualIpInput.value.trim();
      if (!raw) return;
      const [ip, port] = raw.split(':');
      const res = await api.addManualIp(ip, port ? Number(port) : undefined);
      if (res && res.ok) {
        els.manualIpInput.value = '';
        switchPageView('stage');
        showToast(t('connectedPeerToast', { name: res.peer.deviceName }));
      } else {
        showToast(localizeError(res, 'ERR_CONNECT_FAILED'));
      }
    };
    els.addManualIpBtn.addEventListener('click', triggerManualConnect);
    els.manualIpInput.addEventListener('keydown', (ev) => {
      if (ev.key === 'Enter') triggerManualConnect();
    });

    // Delegated Stage Clicks
    document.addEventListener('click', async (ev) => {
      const monPill = ev.target.closest('[data-select-monitor]');
      if (monPill) {
        state.selectedMonitorByHost[monPill.dataset.hostId] = monPill.dataset.selectMonitor;
        renderAll();
        return;
      }

      const tabBtn = ev.target.closest('[data-select-host]');
      if (tabBtn) {
        state.selectedHostId = tabBtn.dataset.selectHost;
        renderAll();
        return;
      }

      const actEl = ev.target.closest('[data-stage-action]');
      if (!actEl) return;
      const act = actEl.dataset.stageAction;
      const pid = actEl.dataset.peerId;
      const mid = actEl.dataset.monitorId !== undefined ? actEl.dataset.monitorId : null;

      if (act === 'join-extend') {
        startExtendToHost(pid, mid);
      } else if (act === 'leave-extend') {
        stopExtendToHost(false);
      } else if (act === 'toggle-extend-audio') {
        state.extendAudioOnDisplay = !state.extendAudioOnDisplay;
        state.profile = await api.updateSettings({
          extendOptions: { playAudioOnDisplay: state.extendAudioOnDisplay }
        });
        await syncMacAudioTapLifecycle();
        renderAll();
        showToast(state.extendAudioOnDisplay ? t('audioToDisplayToast') : t('audioToLocalToast'));
      } else if (act === 'remote-control') {
        startRemoteControl(pid, mid, false);
      } else if (act === 'host-pop') {
        const res = await api.popTopStackMember(mid);
        if (res) {
          if (res.stack) state.localStack = res.stack;
          if (res.monitorStacks) state.localMonitorStacks = res.monitorStacks;
          renderAll();
        }
      } else if (act === 'refresh') {
        state.peers = await api.refreshDiscovery();
        renderAll();
        showToast(t('rescanningToast'));
      } else if (act === 'manual-ip') {
        switchPageView('settings');
        setTimeout(() => els.manualIpInput.focus(), 60);
      }
    });

    // PIN Inputs
    const pinInputs = [...els.pinInputGroup.querySelectorAll('.pin-box')];
    pinInputs.forEach((inp, idx) => {
      inp.addEventListener('input', () => {
        inp.value = inp.value.replace(/\D/g, '').slice(0, 1);
        if (inp.value && idx < pinInputs.length - 1) {
          pinInputs[idx + 1].focus();
        }
        if (pinInputs.every((box) => box.value.length === 1)) {
          tryVerifyPin();
        }
      });
      inp.addEventListener('paste', (ev) => {
        const pasted = (ev.clipboardData.getData('text') || '').replace(/\D/g, '').slice(0, 4);
        if (pasted.length > 0) {
          ev.preventDefault();
          pasted.split('').forEach((ch, i) => {
            if (pinInputs[i]) pinInputs[i].value = ch;
          });
          if (pasted.length === 4) tryVerifyPin();
        }
      });
      inp.addEventListener('keydown', (ev) => {
        if (ev.key === 'Backspace' && !inp.value && idx > 0) {
          pinInputs[idx - 1].focus();
        }
      });
    });

    els.cancelPinBtn.addEventListener('click', closePinModal);

    // Remote Toolbar Controls
    if (els.remoteMonitorSeg) {
      els.remoteMonitorSeg.addEventListener('click', async (ev) => {
        const segBtn = ev.target.closest('[data-remote-mon]');
        if (!segBtn || !state.remoteTarget) return;
        const nextId = segBtn.dataset.remoteMon;
        if (String(nextId) === String(state.remoteMonitorId)) return;
        state.selectedMonitorByHost[state.remoteTarget.deviceId] = nextId;
        await startRemoteControl(state.remoteTarget.deviceId, nextId, true);
      });
    }

    if (els.remoteAudioToggleBtn) {
      els.remoteAudioToggleBtn.addEventListener('click', () => {
        state.remoteAudioMuted = !state.remoteAudioMuted;
        if (state.remoteReceiver) {
          state.remoteReceiver.setAudioMuted(state.remoteAudioMuted);
        }
        syncRemoteAudioBtnUi();
        els.remoteVideo.focus();
      });
    }

    els.remoteFitToggleBtn.addEventListener('click', () => {
      state.remoteFitActual = !state.remoteFitActual;
      els.remoteVideo.classList.toggle('fit-actual', state.remoteFitActual);
      syncRemoteFitBtnUi();
      els.remoteVideo.focus();
    });

    if (els.remoteFileBtn) {
      els.remoteFileBtn.addEventListener('click', (ev) => {
        ev.stopPropagation();
        if (!isProActive()) {
          closeAllRemoteMenus();
          syncRemoteMenuBackdrop();
          openBuyoutModal();
          return;
        }
        const willOpen = els.remoteFileMenu.classList.contains('hidden');
        closeAllRemoteMenus();
        if (willOpen) {
          els.remoteFileMenu.classList.remove('hidden');
          els.remoteFileBtn.classList.add('is-active');
          refreshRemoteFileBrowser();
        }
        syncRemoteMenuBackdrop();
      });
    }

    if (els.sendLocalFilesBtn) {
      els.sendLocalFilesBtn.addEventListener('click', async () => {
        if (!state.remoteTarget) return;
        const targetId = state.remoteTarget.deviceId;
        closeAllRemoteMenus();
        syncRemoteMenuBackdrop();
        const res = await api.pickAndSendFiles(targetId);
        if (res && !res.ok && !res.canceled) {
          showToast(localizeError(res, 'ERR_CONNECT_FAILED'));
        }
        els.remoteVideo.focus();
      });
    }

    if (els.remoteFileRootRow) {
      els.remoteFileRootRow.addEventListener('click', (ev) => {
        const rootBtn = ev.target.closest('[data-file-root]');
        if (!rootBtn) return;
        state.remoteFileRoot = rootBtn.dataset.fileRoot;
        state.remoteFileSubPath = '';
        refreshRemoteFileBrowser();
      });
    }

    if (els.remoteFileUpBtn) {
      els.remoteFileUpBtn.addEventListener('click', () => {
        if (!state.remoteFileSubPath) return;
        const parts = state.remoteFileSubPath.split('/').filter(Boolean);
        parts.pop();
        state.remoteFileSubPath = parts.join('/');
        refreshRemoteFileBrowser();
      });
    }

    if (els.remoteFileList) {
      els.remoteFileList.addEventListener('click', async (ev) => {
        const pullBtn = ev.target.closest('[data-pull-rel]');
        if (pullBtn && state.remoteTarget) {
          const relPath = pullBtn.dataset.pullRel;
          const targetId = state.remoteTarget.deviceId;
          const rootKey = state.remoteFileRoot || 'downloads';
          closeAllRemoteMenus();
          syncRemoteMenuBackdrop();
          const res = await api.pullRemoteFile(targetId, rootKey, relPath);
          if (!res || !res.ok) {
            showToast(localizeError(res, 'ERR_FILE_NOT_FOUND'));
          }
          els.remoteVideo.focus();
          return;
        }
        const dirRow = ev.target.closest('[data-enter-dir]');
        if (dirRow) {
          state.remoteFileSubPath = dirRow.dataset.enterDir || '';
          refreshRemoteFileBrowser();
        }
      });
    }

    if (els.fthRevealBtn) {
      els.fthRevealBtn.addEventListener('click', () => {
        if (state.lastSavedFilePath) {
          api.showFileInFolder(state.lastSavedFilePath);
        }
      });
    }
    if (els.fthDismissBtn) {
      els.fthDismissBtn.addEventListener('click', () => {
        if (els.fileTransferHud) els.fileTransferHud.classList.add('hidden');
      });
    }

    // Drag & Drop File Transfer onto Remote Workspace
    let dragOverlayTimer = null;
    window.addEventListener('dragover', (ev) => {
      ev.preventDefault();
      if (els.remoteViewerOverlay.classList.contains('hidden') || !state.remoteTarget) return;
      const hasFiles = ev.dataTransfer && Array.from(ev.dataTransfer.types || []).includes('Files');
      if (!hasFiles) return;
      ev.dataTransfer.dropEffect = 'copy';
      if (els.remoteDropTitle && state.remoteTarget) {
        els.remoteDropTitle.textContent = t('dropOverlayTitle', { name: state.remoteTarget.deviceName });
      }
      if (els.remoteDropOverlay) els.remoteDropOverlay.classList.remove('hidden');
      if (dragOverlayTimer) clearTimeout(dragOverlayTimer);
      dragOverlayTimer = setTimeout(() => {
        if (els.remoteDropOverlay) els.remoteDropOverlay.classList.add('hidden');
      }, 180);
    });

    window.addEventListener('dragleave', (ev) => {
      if (!ev.relatedTarget && els.remoteDropOverlay) {
        els.remoteDropOverlay.classList.add('hidden');
      }
    });

    window.addEventListener('drop', async (ev) => {
      ev.preventDefault();
      if (dragOverlayTimer) {
        clearTimeout(dragOverlayTimer);
        dragOverlayTimer = null;
      }
      if (els.remoteDropOverlay) els.remoteDropOverlay.classList.add('hidden');
      if (els.remoteViewerOverlay.classList.contains('hidden') || !state.remoteTarget) return;

      if (!isProActive()) {
        openBuyoutModal();
        return;
      }

      const droppedFiles = Array.from((ev.dataTransfer && ev.dataTransfer.files) || []);
      if (droppedFiles.length === 0) return;

      const paths = droppedFiles.map((f) => api.getPathForFile(f)).filter(Boolean);
      if (paths.length === 0) {
        showToast(t('ERR_SELECT_VALID_FILE'));
        return;
      }

      const res = await api.sendDroppedFiles(state.remoteTarget.deviceId, paths);
      if (res && !res.ok) {
        showToast(localizeError(res, 'ERR_CONNECT_FAILED'));
      }
    });

    els.remoteMoreKeysBtn.addEventListener('click', (ev) => {
      ev.stopPropagation();
      const willOpen = els.remoteKeysMenu.classList.contains('hidden');
      closeAllRemoteMenus();
      if (willOpen) {
        els.remoteKeysMenu.classList.remove('hidden');
        els.remoteMoreKeysBtn.classList.add('is-active');
      }
      syncRemoteMenuBackdrop();
    });

    const toggleTuningPopover = (ev) => {
      ev.stopPropagation();
      const willOpen = els.remoteSettingsMenu.classList.contains('hidden');
      closeAllRemoteMenus();
      if (willOpen) {
        syncRemoteQualityMenuUi();
        syncRemoteTelemetryUi(state.remoteStats);
        els.remoteSettingsMenu.classList.remove('hidden');
        if (els.remoteSettingsBtn) els.remoteSettingsBtn.classList.add('is-active');
        if (els.remoteNetStatusBtn) els.remoteNetStatusBtn.classList.add('is-active');
      }
      syncRemoteMenuBackdrop();
    };

    if (els.remoteSettingsBtn) {
      els.remoteSettingsBtn.addEventListener('click', toggleTuningPopover);
    }
    if (els.remoteNetStatusBtn) {
      els.remoteNetStatusBtn.addEventListener('click', toggleTuningPopover);
    }

    if (els.remoteMenuBackdrop) {
      els.remoteMenuBackdrop.addEventListener('click', () => {
        closeAllRemoteMenus();
        els.remoteVideo.focus();
      });
    }

    document.addEventListener('click', (ev) => {
      if (
        isAnyRemoteMenuOpen() &&
        !ev.target.closest('.toolbar-dropdown-wrap') &&
        !ev.target.closest('#remoteNetStatusBtn')
      ) {
        closeAllRemoteMenus();
      }
    });

    if (els.remoteCursorModeBtn) {
      els.remoteCursorModeBtn.addEventListener('click', () => {
        state.remoteHideLocalCursor = !state.remoteHideLocalCursor;
        const zeroLagOn = !state.remoteHideLocalCursor;
        els.remoteCursorModeBtn.textContent = zeroLagOn ? t('zeroLagCursorOn') : t('zeroLagCursorOff');
        if (zeroLagOn) {
          els.remoteVideo.classList.remove('cursor-hidden');
          els.remoteVideo.style.cursor = state.remoteCursorShape || 'default';
        }
        state.remotePointerActive = false;
        if (!zeroLagOn && state.remoteReceiver) {
          state.remoteReceiver.sendInput({
            kind: 'set_cursor_suppressed',
            suppressed: false
          });
        }
        closeAllRemoteMenus();
        els.remoteVideo.focus();
      });
    }

    els.remoteCmdSwapBtn.addEventListener('click', () => {
      state.remoteSwapCmdCtrl = !state.remoteSwapCmdCtrl;
      els.remoteCmdSwapBtn.textContent = state.remoteSwapCmdCtrl ? t('cmdSwapOn') : t('cmdSwapOff');
      closeAllRemoteMenus();
      els.remoteVideo.focus();
    });

    document.querySelectorAll('[data-combo]').forEach((btn) => {
      btn.addEventListener('click', () => {
        if (state.remoteReceiver) {
          state.remoteReceiver.sendInput({ kind: 'combo', combo: btn.dataset.combo });
        }
        closeAllRemoteMenus();
        els.remoteVideo.focus();
      });
    });

    if (els.remoteSettingsMenu) {
      els.remoteSettingsMenu.addEventListener('click', async (ev) => {
        if (ev.target.closest('[data-remote-open-settings]')) {
          closeAllRemoteMenus();
          if (document.body.classList.contains('is-fullscreen')) {
            const isFs = await api.toggleWindowFullscreen();
            syncFullscreenState(isFs);
          }
          switchPageView('settings');
          return;
        }
        const bBtn = ev.target.closest('[data-remote-bitrate]');
        const fBtn = ev.target.closest('[data-remote-fps]');
        if (!bBtn && !fBtn) return;

        const curExt = (state.profile && state.profile.extendOptions) || {};
        const curRem = (state.profile && state.profile.remoteOptions) || {};
        const nextBitrate = bBtn ? Number(bBtn.dataset.remoteBitrate) : Number(curRem.bitrateMbps || 35);
        const nextFps = fBtn ? Number(fBtn.dataset.remoteFps) : Number(curRem.fps || 120);

        if (!isProActive() && (nextFps > 60 || nextBitrate > 60)) {
          closeAllRemoteMenus();
          syncRemoteMenuBackdrop();
          openBuyoutModal();
          return;
        }

        state.profile = await api.updateSettings({
          extendOptions: { ...curExt, bitrateMbps: nextBitrate, fps: nextFps },
          remoteOptions: { ...curRem, bitrateMbps: nextBitrate, fps: nextFps }
        });
        syncRemoteQualityMenuUi();
        renderSettingsSheetValues();

        if (state.remoteTarget && state.remoteSessionId) {
          await api.reconfigureRemoteStream(
            state.remoteTarget.deviceId,
            state.remoteSessionId,
            nextFps,
            nextBitrate
          );
          showToast(t('switchedQualityToast', { fps: nextFps, mbps: nextBitrate }));
        }
      });
    }

    els.remoteFullscreenBtn.addEventListener('click', async () => {
      const isFs = await api.toggleWindowFullscreen();
      syncFullscreenState(isFs);
      els.remoteVideo.focus();
    });

    window.addEventListener('mousemove', (ev) => {
      if (!document.body.classList.contains('is-fullscreen')) return;
      if (els.remoteViewerOverlay.classList.contains('hidden')) return;
      if (ev.clientY <= 44) {
        revealFsToolbar(0);
      } else if (ev.clientY > 82 && els.remoteTitlebar && !els.remoteTitlebar.matches(':hover')) {
        if (els.remoteTitlebar.classList.contains('fs-visible')) {
          scheduleHideFsToolbar(450);
        }
      }
    });

    if (els.remoteTitlebar) {
      els.remoteTitlebar.addEventListener('mouseenter', () => {
        if (document.body.classList.contains('is-fullscreen')) {
          clearFsToolbarTimer();
          els.remoteTitlebar.classList.add('fs-visible');
        }
      });
      els.remoteTitlebar.addEventListener('mouseleave', (ev) => {
        if (document.body.classList.contains('is-fullscreen') && ev.clientY > 44) {
          scheduleHideFsToolbar(450);
        }
      });
    }

    els.closeRemoteBtn.addEventListener('click', closeRemoteControl);

    window.addEventListener('focus', async () => {
      if (api.platform === 'darwin') {
        state.permissions = await api.checkPermissions();
        renderAll();
      }
    });
  }

  function subscribeIpcEvents() {
    api.onPeersUpdated((peers) => {
      state.peers = peers || [];
      renderAll();
    });

    api.onLocalStackUpdated((payload) => {
      if (Array.isArray(payload)) {
        state.localStack = payload;
      } else if (payload) {
        if (payload.displayStack) state.localStack = payload.displayStack;
        if (payload.monitorStacks) state.localMonitorStacks = payload.monitorStacks;
      }
      renderAll();
    });

    api.onHostStackSync(({ hostId, displayStack, monitorStacks }) => {
      const host = state.peers.find((p) => p.deviceId === hostId);
      if (host) {
        host.displayStack = displayStack;
        if (monitorStacks) host.monitorStacks = monitorStacks;
        renderAll();
      }
    });

    api.onConfigChanged((profile) => {
      state.profile = profile;
      renderAll();
    });

    if (api.onFullscreenChanged) {
      api.onFullscreenChanged(({ isFullScreen }) => {
        syncFullscreenState(isFullScreen);
      });
    }

    api.onExtendState(async (msg) => {
      if (msg.hostId && state.extendHostId && msg.hostId !== state.extendHostId) return;

      if (msg.status === 'parked') {
        state.extendStatus = 'parked';
        if (state.extendSender) state.extendSender.setPaused(true);
        if (api.platform === 'darwin' && (state.activeExtendMode === 'second_only' || state.activeExtendMode === 'main')) {
          await api.applyExtendTopology('extend', state.profile?.extendOptions?.placement || 'right');
        }
        await syncMacAudioTapLifecycle();
        renderAll();
      } else if (msg.status === 'active' && state.extendHostId) {
        if (state.extendStatus === 'parked') {
          await activateOutboundExtendStream(state.extendHostId);
        }
      } else if (msg.status === 'released') {
        if (state.extendStatus !== 'idle') {
          await stopExtendToHost(true);
        }
      }
    });

    api.onRemoteSessionRequested((req) => {
      handleInboundRemoteSessionRequest(req);
    });

    api.onRemoteSessionStopped(({ sessionId }) => {
      const sender = state.inboundRemoteSenders.get(sessionId);
      if (sender) {
        sender.stop();
        state.inboundRemoteSenders.delete(sessionId);
        syncMacAudioTapLifecycle();
        syncInboundRemoteCursorSuppression();
      }
    });

    if (api.onLocalCursorShapeChanged) {
      api.onLocalCursorShapeChanged(({ shape }) => {
        for (const sender of state.inboundRemoteSenders.values()) {
          sender.sendControlMessage({ kind: 'cursor_shape', shape: shape || 'default' });
        }
      });
    }

    if (api.onRemoteStreamReconfig) {
      api.onRemoteStreamReconfig(({ sessionId, fps, bitrateMbps }) => {
        const sender = state.inboundRemoteSenders.get(sessionId);
        if (sender && typeof sender.applyLiveQuality === 'function') {
          sender.applyLiveQuality({ fps, bitrateMbps });
        }
      });
    }

    if (api.onFileTransferProgress) {
      api.onFileTransferProgress((info) => {
        updateFileTransferHud(info);
      });
    }

    if (api.onFileReceived) {
      api.onFileReceived((info) => {
        if (info && info.savedPath) {
          state.lastSavedFilePath = info.savedPath;
        }
      });
    }

    api.onAudioPcmChunk((chunk) => {
      if (state.extendStatus === 'active' && state.extendSender && state.extendAudioOnDisplay) {
        state.extendSender.sendPcmAudio(chunk);
      }
      for (const sender of state.inboundRemoteSenders.values()) {
        if (sender._wantsMacPcmAudio) {
          sender.sendPcmAudio(chunk);
        }
      }
    });

    api.onPeerDisconnected(({ peerId }) => {
      if (state.extendHostId === peerId && state.extendStatus !== 'idle') {
        stopExtendToHost(true);
      }
      if (state.remoteTarget && state.remoteTarget.deviceId === peerId) {
        closeRemoteControl();
      }
      let removedSender = false;
      for (const [sid, s] of state.inboundRemoteSenders.entries()) {
        if (s.toPeerId === peerId) {
          s.stop();
          state.inboundRemoteSenders.delete(sid);
          removedSender = true;
        }
      }
      if (removedSender) {
        syncMacAudioTapLifecycle();
      }
      syncInboundRemoteCursorSuppression();
    });

    api.onWebRTCSignal(async (sig) => {
      if (state.extendSender && sig.sessionId === state.extendSender.sessionId) {
        await state.extendSender.handleSignal(sig);
        return;
      }
      if (state.inboundRemoteSenders.has(sig.sessionId)) {
        await state.inboundRemoteSenders.get(sig.sessionId).handleSignal(sig);
        return;
      }
      if (state.remoteReceiver && sig.sessionId === state.remoteSessionId) {
        await state.remoteReceiver.handleSignal(sig);
        return;
      }
      if (sig.sessionId) {
        if (!state.earlySignals.has(sig.sessionId)) {
          state.earlySignals.set(sig.sessionId, []);
        }
        state.earlySignals.get(sig.sessionId).push(sig);
      }
    });
  }

  async function init() {
    bindUiEvents();
    setupRemoteViewportInput();
    subscribeIpcEvents();

    const boot = await api.getBootstrap();
    state.profile = boot.profile;
    state.systemLocale = boot.systemLocale || '';
    state.wsPort = boot.wsPort;
    state.interfaces = boot.interfaces || [];
    state.monitors = boot.monitors || [];
    state.peers = boot.peers || [];
    state.localStack = boot.localStack || [];
    state.localMonitorStacks = boot.localMonitorStacks || {};
    state.permissions = boot.permissions || { accessibility: true, screenCapture: true };
    syncFullscreenState(Boolean(boot.isFullScreen));

    // Automatically enter step-by-step illustrated Onboarding on macOS first launch if permissions are missing
    const needsMacOnboarding =
      api.platform === 'darwin' &&
      !state.profile.onboardingCompleted &&
      (!state.permissions.screenCapture || !state.permissions.accessibility);

    if (needsMacOnboarding) {
      const startStep = state.permissions.screenCapture ? 1 : 0;
      startOnboardingWizard(startStep);
    } else {
      renderAll();
    }
  }

  init();
})();
