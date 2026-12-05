(function () {
  const api = window.lanHubAPI;
  const { LanStreamSender, LanStreamReceiver, computeNormalizedVideoCoords } = window.LanWebRTCEngine;

  document.body.classList.add(`platform-${api.platform}`);

  const state = {
    profile: null,
    wsPort: 42890,
    interfaces: [],
    monitors: [],
    peers: [],
    localStack: [],
    localMonitorStacks: {},
    permissions: { accessibility: true, screenCapture: true },

    // Selected host & per-host selected monitor (auto-prefers external displays)
    selectedHostId: null,
    selectedMonitorByHost: {},

    // Outbound Extended Display session (Mac -> Host Monitor)
    extendHostId: null,
    extendMonitorId: null,
    extendHostName: '',
    extendStatus: 'idle', // 'idle' | 'connecting' | 'active' | 'parked'
    extendSender: null,
    extendLiveFps: 120,
    extendStats: null,
    extendAudioOnDisplay: true,
    activeExtendMode: api.platform === 'darwin' ? 'extend' : 'mirror',

    // Active Remote Control Workspace
    remoteTarget: null,
    remoteMonitorId: null,
    remoteSessionId: null,
    remoteReceiver: null,
    remoteStats: null,
    remoteFitActual: false,
    remoteHideLocalCursor: false,
    remoteCursorShape: 'default',
    remoteSwapCmdCtrl: true,
    remoteAudioMuted: false,
    remoteFileRoot: 'downloads',
    remoteFileSubPath: '',
    lastSavedFilePath: '',

    // Inbound Remote Control Senders
    inboundRemoteSenders: new Map(),

    // Buffer early WebRTC signals by sessionId to prevent LAN sub-ms race conditions
    earlySignals: new Map(),

    // Pending PIN callback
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

    stagePageView: document.getElementById('stagePageView'),
    settingsPageView: document.getElementById('settingsPageView'),

    permissionStrip: document.getElementById('permissionStrip'),
    permissionStripText: document.getElementById('permissionStripText'),
    grantPermissionBtn: document.getElementById('grantPermissionBtn'),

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
    stageNetStatusBar: document.getElementById('stageNetStatusBar'),
    primaryActions: document.getElementById('primaryActions'),
    stageQuickParams: document.getElementById('stageQuickParams'),
    stageModeQuickSelect: document.getElementById('stageModeQuickSelect'),
    stagePlacementQuickPill: document.getElementById('stagePlacementQuickPill'),
    stagePlacementQuickSelect: document.getElementById('stagePlacementQuickSelect'),
    stageResQuickPill: document.getElementById('stageResQuickPill'),
    stageResQuickSelect: document.getElementById('stageResQuickSelect'),
    stageFpsQuickSelect: document.getElementById('stageFpsQuickSelect'),
    stageBitrateQuickSelect: document.getElementById('stageBitrateQuickSelect'),

    peripheralFooter: document.getElementById('peripheralFooter'),
    peripheralList: document.getElementById('peripheralList'),

    deviceNameInput: document.getElementById('deviceNameInput'),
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
    tuningCodecBadge: document.getElementById('tuningCodecBadge'),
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

  function showToast(msg) {
    const div = document.createElement('div');
    div.className = 'apple-toast';
    div.textContent = msg;
    els.toastContainer.appendChild(div);
    setTimeout(() => {
      div.style.opacity = '0';
      div.style.transition = 'opacity 0.22s ease';
      setTimeout(() => div.remove(), 240);
    }, 2600);
  }

  function escapeHtml(str) {
    return String(str || '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  // Prefer real private LAN IPv4s (192.168 / 10 / 172.16-31) over proxy TUN addresses (198.18.*)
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
    return `${top.deviceName} 使用中 · 退出后回到 ${rest}`;
  }

  // =========================================================================
  // Render UI (Strictly following P0 -> P3 Hierarchy)
  // =========================================================================
  function renderAll() {
    const p = state.profile;
    if (!p) return;

    // Top-right Self Identity
    els.selfNameLabel.textContent = p.deviceName;
    els.selfPinBadge.textContent = p.pinCode;

    // P1 Conditional macOS Permission Strip (Completely hidden once granted!)
    if (api.platform === 'darwin') {
      const scOk = Boolean(state.permissions && state.permissions.screenCapture);
      const axOk = Boolean(state.permissions && state.permissions.accessibility);
      if (!scOk || !axOk) {
        els.permissionStrip.classList.remove('hidden');
        const missing = !scOk && !axOk ? '屏幕录制与辅助功能' : !scOk ? '屏幕录制' : '辅助功能';
        els.permissionStripText.textContent = `首次使用需开启「${missing}」权限`;
      } else {
        els.permissionStrip.classList.add('hidden');
      }
    } else {
      els.permissionStrip.classList.add('hidden');
    }

    // Determine active Display Host for P0 Center Stage
    const hosts = getAvailableDisplayHosts();
    const isSettingsOpen = !els.settingsPageView.classList.contains('hidden');
    if (hosts.length > 1 && !isSettingsOpen) {
      if (!hosts.some((h) => h.id === state.selectedHostId)) {
        state.selectedHostId = hosts[0].id;
      }
      els.hostTabs.classList.remove('hidden');
      els.hostTabs.innerHTML = hosts
        .map((h) => {
          const label = h.kind === 'self' ? `${p.deviceName} (本机)` : h.peer.deviceName;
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

    // Show topbar PIN badge ONLY when PIN is enabled AND not already shown on Settings page or center monitor hero!
    const heroPinShown = !els.screenPinHero.classList.contains('hidden');
    const showHeaderPin = Boolean(p.requirePinPairing) && !isSettingsOpen && !heroPinShown;
    els.pinHeaderBadge.classList.toggle('hidden', !showHeaderPin);

    renderPeripheralFooter();
    renderSettingsSheetValues();
  }

  function sortMonitorsExternalFirst(monitors) {
    return (monitors || []).slice().sort((a, b) => (a.internal ? 1 : 0) - (b.internal ? 1 : 0));
  }

  function shortMonitorTitle(mon, idx, total) {
    if (mon.internal) return `内置屏幕 · ${mon.width}×${mon.height}`;
    if (total <= 1) return `${mon.width} × ${mon.height}`;
    return `显示器 ${idx + 1} · ${mon.width}×${mon.height}`;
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

  function getDisplayModeMeta(rawMode) {
    const mode =
      api.platform !== 'darwin' && (rawMode === 'main' || rawMode === 'second_only')
        ? 'mirror'
        : rawMode || (api.platform === 'darwin' ? 'extend' : 'mirror');

    if (mode === 'main') {
      return {
        mode: 'main',
        shortLabel: '设为主屏',
        joinBtnText: '作为主显示器接入',
        leaveBtnText: '退出主显示器',
        activeEyebrow: '大屏已设为主显示器'
      };
    }
    if (mode === 'second_only') {
      return {
        mode: 'second_only',
        shortLabel: '仅第二屏幕',
        joinBtnText: '仅第二屏幕接入',
        leaveBtnText: '恢复本机屏并退出',
        activeEyebrow: '仅第二屏幕独占运行中'
      };
    }
    if (mode === 'mirror') {
      return {
        mode: 'mirror',
        shortLabel: '镜像复制',
        joinBtnText: '镜像本机屏幕接入',
        leaveBtnText: '停止屏幕镜像',
        activeEyebrow: '正在镜像本机屏幕'
      };
    }
    return {
      mode: 'extend',
      shortLabel: '扩展副屏',
      joinBtnText: '作为扩展副屏接入',
      leaveBtnText: '退出扩展副屏',
      activeEyebrow: '正在扩展本机副屏'
    };
  }

  function syncPlatformDisplayModeOptions() {
    if (api.platform === 'darwin') return;
    const hasSecondary = (state.monitors || []).length > 1;
    const winOptionsHtml = hasSecondary
      ? '<option value="mirror">镜像复制主屏</option><option value="extend">投射第二屏幕</option>'
      : '<option value="mirror">镜像复制主屏</option>';
    if (els.stageModeQuickSelect && els.stageModeQuickSelect.dataset.winSynced !== String(hasSecondary)) {
      els.stageModeQuickSelect.innerHTML = winOptionsHtml;
      els.stageModeQuickSelect.dataset.winSynced = String(hasSecondary);
    }
    if (els.extendModeSelect && els.extendModeSelect.dataset.winSynced !== String(hasSecondary)) {
      els.extendModeSelect.innerHTML = winOptionsHtml;
      els.extendModeSelect.dataset.winSynced = String(hasSecondary);
    }
  }

  function syncQuickParamsSelectValues() {
    if (!state.profile) return;
    syncPlatformDisplayModeOptions();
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
    const showRes = api.platform === 'darwin' && mode !== 'mirror';
    if (els.stagePlacementQuickPill) {
      els.stagePlacementQuickPill.classList.toggle('hidden', !showPlacement);
    }
    if (els.stageResQuickPill) {
      els.stageResQuickPill.classList.toggle('hidden', !showRes);
    }

    const resKey = `${ext.width || 2560}x${ext.height || 1440}_${ext.hiDPI !== false ? 'hidpi' : '1x'}`;
    if (els.stageResQuickSelect && document.activeElement !== els.stageResQuickSelect) {
      if ([...els.stageResQuickSelect.options].some((o) => o.value === resKey)) {
        els.stageResQuickSelect.value = resKey;
      }
    }
    if (els.stageFpsQuickSelect && document.activeElement !== els.stageFpsQuickSelect) {
      const fVal = String(ext.fps || 120);
      if ([...els.stageFpsQuickSelect.options].some((o) => o.value === fVal)) {
        els.stageFpsQuickSelect.value = fVal;
      }
    }
    if (els.stageBitrateQuickSelect && document.activeElement !== els.stageBitrateQuickSelect) {
      const bVal = String(ext.bitrateMbps || 60);
      if ([...els.stageBitrateQuickSelect.options].some((o) => o.value === bVal)) {
        els.stageBitrateQuickSelect.value = bVal;
      }
    }
  }

  function renderStageNetTelemetry(host, isOccupiedByMe) {
    if (!els.stageNetStatusBar) return;
    if (!host) {
      els.stageNetStatusBar.classList.add('hidden');
      return;
    }

    if (isOccupiedByMe && state.extendStatus === 'active' && state.extendStats) {
      const st = state.extendStats;
      const lvl = st.gradeLevel || 'excellent';
      const lbl = st.gradeLabel || '连接极佳';
      const rttTxt = st.rttMs > 0 ? `${st.rttMs} ms` : '<1 ms';
      const resTxt = st.width && st.height ? `${st.width}×${st.height}` : '';
      els.stageNetStatusBar.innerHTML = `
        <span class="net-dot ${escapeHtml(lvl)}"></span>
        <strong>${escapeHtml(lbl)}</strong>
        <span class="net-sep">·</span>
        <span>延迟 ${escapeHtml(rttTxt)}</span>
        <span class="net-sep">·</span>
        <span>${st.fps || state.extendLiveFps} FPS</span>
        <span class="net-sep">·</span>
        <span>${st.mbps !== undefined ? st.mbps : '--'} Mbps</span>
        ${resTxt ? `<span class="net-sep">·</span><span>${escapeHtml(resTxt)}</span>` : ''}
        <span class="net-sep">·</span>
        <span>丢包 ${st.lossPct !== undefined ? st.lossPct : 0}%</span>
      `;
      els.stageNetStatusBar.classList.remove('hidden');
      return;
    }

    const rtt = typeof host.latencyMs === 'number' ? host.latencyMs : null;
    const lvl = rtt === null || rtt < 16 ? 'excellent' : rtt < 45 ? 'good' : 'fair';
    const lbl = rtt === null || rtt < 16 ? '网络极佳' : rtt < 45 ? '连接良好' : '信号一般';
    const rttStr = rtt !== null ? `延迟 ${rtt} ms` : '局域网直连在线';
    const trustStr = host.trusted || !host.requirePinPairing ? '已配对就绪' : '首次需 4 位连接码';

    els.stageNetStatusBar.innerHTML = `
      <span class="net-dot ${lvl}"></span>
      <strong>${lbl}</strong>
      <span class="net-sep">·</span>
      <span>${escapeHtml(rttStr)}</span>
      <span class="net-sep">·</span>
      <span>${trustStr}</span>
    `;
    els.stageNetStatusBar.classList.remove('hidden');
  }

  function renderCenterStage(hostItem) {
    const p = state.profile;

    // Case C: No Display Host online yet -> Serene Searching Stage
    if (!hostItem) {
      if (els.stageMonitorTabs) els.stageMonitorTabs.classList.add('hidden');
      if (els.stageNetStatusBar) els.stageNetStatusBar.classList.add('hidden');
      if (els.stageQuickParams) els.stageQuickParams.classList.add('hidden');
      els.monitorScreen.className = 'monitor-screen is-searching';
      els.searchingRing.classList.remove('hidden');
      els.screenPinHero.classList.add('hidden');
      els.screenEyebrow.textContent = '';
      els.screenHeadline.textContent = '正在寻找共享显示器';
      els.screenCaption.textContent = '请在常连显示器的 Windows 电脑上打开 OneGlass';
      els.queueCapsule.classList.add('hidden');
      els.primaryActions.innerHTML = `
        <button class="btn-secondary" data-stage-action="refresh">重新扫描</button>
        <button class="text-action-link" data-stage-action="manual-ip">通过 IP 手动连接…</button>
      `;
      return;
    }

    els.searchingRing.classList.add('hidden');

    // Case B: Viewing Self as the Display Host (e.g., on the Windows laptop itself)
    if (hostItem.kind === 'self') {
      if (els.stageNetStatusBar) els.stageNetStatusBar.classList.add('hidden');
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
        els.screenEyebrow.textContent = '拓展屏幕投射中';
        els.screenHeadline.textContent = topOwner.deviceName;
        els.screenCaption.textContent = `${mon.width} × ${mon.height} · 退出后自动恢复`;
        els.queueCapsule.classList.remove('hidden');
        els.queueCapsuleText.textContent = formatQueueChain(stack);
        els.primaryActions.innerHTML = `
          <button class="btn-destructive" data-stage-action="host-pop" data-monitor-id="${escapeHtml(mon.id)}">切回上一画面</button>
        `;
      } else {
        els.screenEyebrow.textContent = mon.internal ? '本机内置屏幕已就绪' : '本机显示器已就绪';
        els.screenHeadline.textContent = p.deviceName;
        if (p.requirePinPairing) {
          els.screenPinDigits.textContent = p.pinCode;
          els.screenPinHero.classList.remove('hidden');
        } else {
          els.screenPinHero.classList.add('hidden');
        }
        els.screenCaption.textContent = `${mon.width} × ${mon.height} · 等待接入`;
        els.queueCapsule.classList.add('hidden');
        els.primaryActions.innerHTML = '';
      }
      return;
    }

    els.screenPinHero.classList.add('hidden');

    // Case A: Viewing Remote Display Host (Daily workflow on MacBook Pro / Air!)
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
        state.extendStatus === 'parked' ? '已在后台排队保留布局' : modeMeta.activeEyebrow;
      els.screenHeadline.textContent = state.extendStatus === 'parked' ? `当前显示 ${topOwner.deviceName}` : host.deviceName;
      els.screenCaption.textContent =
        state.extendStatus === 'connecting'
          ? '正在握手建立高清画面…'
          : `${mon.width} × ${mon.height} · ${state.extendLiveFps}Hz 流畅连接中`;
    } else if (isOccupiedByAnyone) {
      els.screenEyebrow.textContent = `${ host.deviceName } 的显示器`;
      els.screenHeadline.textContent = `正在显示 ${topOwner.deviceName}`;
      els.screenCaption.textContent = `${mon.width} × ${mon.height} · 接入后将切换至本机`;
    } else {
      els.screenEyebrow.textContent = '可用共享显示器';
      els.screenHeadline.textContent = host.deviceName;
      els.screenCaption.textContent = `${mon.width} × ${mon.height} · 当前显示桌面`;
    }

    // P1 Queue Breadcrumb only when someone is extending
    const chainText = formatQueueChain(stack);
    if (chainText) {
      els.queueCapsule.classList.remove('hidden');
      els.queueCapsuleText.textContent = chainText;
    } else {
      els.queueCapsule.classList.add('hidden');
    }

    // P0 Crisp Primary Actions (with live Audio Output toggle when extending)
    const primaryBtnHtml = isOccupiedByMe
      ? `<button class="btn-destructive" data-stage-action="leave-extend" data-peer-id="${escapeHtml(host.deviceId)}" data-monitor-id="${escapeHtml(mon.id)}">${escapeHtml(modeMeta.leaveBtnText)}</button>`
      : `<button class="btn-primary" data-stage-action="join-extend" data-peer-id="${escapeHtml(host.deviceId)}" data-monitor-id="${escapeHtml(mon.id)}">${escapeHtml(modeMeta.joinBtnText)}</button>`;

    const audioRouteBtnHtml =
      isOccupiedByMe && state.extendStatus === 'active'
        ? `<button class="btn-secondary" data-stage-action="toggle-extend-audio" title="切换音频输出设备">
             ${state.extendAudioOnDisplay ? '声音：显示器' : '声音：本机'}
           </button>`
        : '';

    els.primaryActions.innerHTML = `
      ${primaryBtnHtml}
      ${audioRouteBtnHtml}
      <button class="btn-secondary" data-stage-action="remote-control" data-peer-id="${escapeHtml(host.deviceId)}" data-monitor-id="${escapeHtml(mon.id)}">远程控制</button>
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
        <button class="peer-chip" data-stage-action="remote-control" data-peer-id="${escapeHtml(peer.deviceId)}" title="点击远程控制 ${escapeHtml(peer.deviceName)}">
          <span class="status-dot"></span>
          <span>${escapeHtml(peer.deviceName)}</span>
          <span style="color: var(--text-tertiary);">· 远程控制</span>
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
    els.isDisplayHostToggle.checked = Boolean(p.isDisplayHost);
    els.hostMonitorRow.classList.toggle('hidden', !p.isDisplayHost || state.monitors.length <= 1);
    els.hostMonitorSelect.innerHTML = state.monitors
      .map(
        (m) =>
          `<option value="${m.id}" ${String(p.hostMonitorId) === String(m.id) ? 'selected' : ''}>${escapeHtml(m.label)} (${m.width}×${m.height})</option>`
      )
      .join('');

    const ips = getCleanLanIps();
    els.localIpSummary.textContent = ips.length > 0 ? ips.join(', ') : '未连接局域网';

    const ext = p.extendOptions || {};
    syncPlatformDisplayModeOptions();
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
    if (els.fpsSelect && [...els.fpsSelect.options].some((o) => o.value === String(ext.fps || 120))) {
      els.fpsSelect.value = String(ext.fps || 120);
    }
    if ([...els.bitrateSelect.options].some((o) => o.value === String(ext.bitrateMbps || 60))) {
      els.bitrateSelect.value = String(ext.bitrateMbps || 60);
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
  }

  // =========================================================================
  // Zero-Click 4-Digit PIN Sheet (Auto-submits immediately on 4th digit)
  // =========================================================================
  function openPinModal(peer, onPairedCallback) {
    state.pendingPinAction = { peer, onPairedCallback, busy: false };
    els.pinModalTitle.textContent = `连接「${peer.deviceName}」`;
    els.pinModalDesc.textContent = `输入「${peer.deviceName}」右上角显示的 4 位配对码，验证一次后永久免密连接。`;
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
      els.pinErrorMsg.textContent = (res && res.error) || '配对码有误，请重输';
      inputs[0].focus();
      return;
    }

    const cb = onPairedCallback;
    closePinModal();
    if (cb) cb();
  }

  // =========================================================================
  // Core Actions: Extended Screen & Remote Control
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
        showToast((joinRes && joinRes.error) || '连接显示器失败');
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

    const extOpts = (state.profile && state.profile.extendOptions) || {
      displayMode: api.platform === 'darwin' ? 'extend' : 'mirror',
      placement: 'right',
      width: 2560,
      height: 1440,
      hiDPI: true,
      fps: 120,
      bitrateMbps: 60,
      swapCtrlCmd: true,
      playAudioOnDisplay: true
    };
    state.extendAudioOnDisplay = extOpts.playAudioOnDisplay !== false;

    if (api.platform === 'win32') {
      await api.prepareMonitorCapture(null, state.extendAudioOnDisplay ? 'loopbackWithMute' : 'none');
    }

    const prep = await api.prepareVirtualScreen(extOpts);
    if (!prep || !prep.ok) {
      showToast((prep && prep.error) || '需要开启屏幕录制权限');
      state.permissions = await api.checkPermissions();
      await stopExtendToHost();
      return;
    }

    state.activeExtendMode = prep.displayMode || extOpts.displayMode || 'extend';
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
      fps: extOpts.fps || 120,
      bitrateMbps: extOpts.bitrateMbps || 60,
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
            els.screenCaption.textContent = `${w} × ${h} · ${st.fps}Hz 超清连接中`;
          }
        }
      }
    });

    state.extendSender = sender;
    try {
      await sender.start();
      await syncMacAudioTapLifecycle();
    } catch (err) {
      showToast('画面启动失败，请确认已开启屏幕录制权限');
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

    const dirLabel =
      info.direction === 'send' ? '正在发送' : info.direction === 'pull' ? '正在取回' : '正在接收';
    const doneLabel =
      info.direction === 'send' ? '已发送至对方下载' : info.direction === 'pull' ? '已取回至本机下载' : '已收到文件';

    els.fileTransferHud.classList.remove('hidden');

    if (info.status === 'transferring') {
      els.fthTitle.textContent = `${dirLabel} · ${info.fileName || '文件'}`;
      const spd = info.speedMBps > 0 ? `${info.speedMBps} MB/s · ` : '';
      els.fthMeta.textContent = `${spd}${info.percent || 0}%`;
      els.fthBarTrack.classList.remove('hidden');
      els.fthBarFill.style.width = `${Math.max(2, Math.min(100, info.percent || 0))}%`;
      els.fthActions.classList.add('hidden');
    } else if (info.status === 'done') {
      els.fthTitle.textContent = `${doneLabel} · ${info.fileName || ''}`;
      els.fthMeta.textContent = formatByteSize(info.total || info.transferred || 0);
      els.fthBarFill.style.width = '100%';
      if (info.savedPath) {
        state.lastSavedFilePath = info.savedPath;
        els.fthBarTrack.classList.add('hidden');
        els.fthActions.classList.remove('hidden');
        els.fthRevealBtn.textContent = api.platform === 'darwin' ? '在访达中显示' : '打开所在文件夹';
        hudAutoHideTimer = setTimeout(() => {
          els.fileTransferHud.classList.add('hidden');
        }, 9000);
      } else {
        els.fthActions.classList.add('hidden');
        hudAutoHideTimer = setTimeout(() => {
          els.fileTransferHud.classList.add('hidden');
        }, 3200);
      }
    } else if (info.status === 'error') {
      els.fthTitle.textContent = `传输失败 · ${info.fileName || ''}`;
      els.fthMeta.textContent = info.error || '重试';
      els.fthBarTrack.classList.add('hidden');
      els.fthActions.classList.add('hidden');
      hudAutoHideTimer = setTimeout(() => {
        els.fileTransferHud.classList.add('hidden');
      }, 4500);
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

    els.remoteFileList.innerHTML = '<div class="file-empty-tip">正在读取远端目录…</div>';
    const res = await api.listRemoteFiles(state.remoteTarget.deviceId, rootKey, subPath);
    if (!res || !res.ok) {
      els.remoteFileList.innerHTML = `<div class="file-empty-tip">${escapeHtml((res && res.error) || '无法读取目录（请确保对方已更新最新版）')}</div>`;
      return;
    }

    const entries = res.entries || [];
    if (entries.length === 0) {
      els.remoteFileList.innerHTML = '<div class="file-empty-tip">此文件夹为空</div>';
      return;
    }

    els.remoteFileList.innerHTML = entries
      .map((item) => {
        if (item.isDir) {
          return `
            <div class="file-row is-dir" data-enter-dir="${escapeHtml(item.relPath)}" title="点击进入文件夹 ${escapeHtml(item.name)}">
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
              <span class="file-row-size">打开 ›</span>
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
            <button class="file-pull-btn" data-pull-rel="${escapeHtml(item.relPath)}">取回</button>
          </div>
        `;
      })
      .join('');
  }

  function syncRemoteTelemetryUi(st) {
    if (!st) {
      if (els.remoteNetDot) els.remoteNetDot.className = 'net-dot excellent';
      if (els.remoteNetSummary) {
        const peerRtt = state.remoteTarget && typeof state.remoteTarget.latencyMs === 'number'
          ? `${state.remoteTarget.latencyMs}ms`
          : '直连';
        els.remoteNetSummary.textContent = `连接中 · ${peerRtt}`;
      }
      return;
    }

    const lvl = st.gradeLevel || 'excellent';
    const lbl = st.gradeLabel || '连接极佳';
    const rttTxt = st.rttMs > 0 ? `${st.rttMs}ms` : '<1ms';
    const fpsTxt = st.fps ? `${st.fps}FPS` : '--FPS';
    const mbpsTxt = st.mbps !== undefined ? `${st.mbps}M` : '--M';

    if (els.remoteNetDot) els.remoteNetDot.className = `net-dot ${lvl}`;
    if (els.remoteNetSummary) {
      els.remoteNetSummary.textContent = `${lbl.replace('连接', '')} ${rttTxt} · ${fpsTxt} · ${mbpsTxt}`;
    }
    if (els.tuningGradeDot) els.tuningGradeDot.className = `net-dot ${lvl}`;
    if (els.tuningGradeText) els.tuningGradeText.textContent = `${lbl} · 局域网直连`;
    if (els.tuningCodecBadge) els.tuningCodecBadge.textContent = st.codec || 'VP9';
    if (els.tmRtt) els.tmRtt.textContent = st.rttMs > 0 ? `${st.rttMs} ms` : '<1.0 ms';
    if (els.tmFps) els.tmFps.textContent = `${st.fps || 0} FPS`;
    if (els.tmMbps) els.tmMbps.textContent = `${st.mbps !== undefined ? st.mbps : 0} Mbps`;
    if (els.tmResLoss) {
      const resPart = st.width && st.height ? `${st.width}×${st.height}` : '--';
      els.tmResLoss.textContent = `${resPart} · ${st.lossPct !== undefined ? st.lossPct : 0}%`;
    }
  }

  function syncRemoteMenuBackdrop() {
    const open = isAnyRemoteMenuOpen();
    if (els.remoteMenuBackdrop) {
      els.remoteMenuBackdrop.classList.toggle('hidden', !open);
    }
    if (open && els.remoteVideo) {
      els.remoteVideo.classList.remove('cursor-hidden');
    }
  }

  function syncRemoteQualityMenuUi() {
    if (!els.remoteSettingsMenu) return;
    const rem = (state.profile && state.profile.remoteOptions) || {};
    const curBitrate = String(rem.bitrateMbps || 60);
    const curFps = String(rem.fps || 120);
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
      els.remoteFullscreenBtn.title = active ? '退出全屏模式' : '进入全屏模式';
    }
    if (active) {
      // Briefly show floating toolbar at top-center so user immediately sees where it lives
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
    els.remoteAudioToggleBtn.title = state.remoteAudioMuted
      ? '受控端声音：已静音（点击开启声音）'
      : '受控端声音：已开启（点击静音）';
  }

  function syncRemoteFitBtnUi() {
    if (!els.remoteFitToggleBtn) return;
    els.remoteFitToggleBtn.classList.toggle('is-active', state.remoteFitActual);
    els.remoteFitToggleBtn.title = state.remoteFitActual
      ? '画面缩放：1:1 原始大小（点击切换自适应窗口）'
      : '画面缩放：自适应窗口（点击切换 1:1 原始大小）';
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
        const tip = `${m.label || (m.internal ? '内置屏幕' : `显示器 ${i + 1}`)} (${m.width}×${m.height})`;
        return `<button class="remote-seg-item ${isAct ? 'active' : ''}" data-remote-mon="${escapeHtml(m.id)}" title="${escapeHtml(tip)}">屏幕 ${i + 1}</button>`;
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
    const reqFps = Number(remOpts.fps) || 120;
    const reqBitrate = Number(remOpts.bitrateMbps) || 60;
    if (!keepWorkspaceOpen) {
      state.remoteAudioMuted = !streamAudio;
    }
    syncRemoteAudioBtnUi();
    syncRemoteFitBtnUi();
    syncRemoteQualityMenuUi();

    state.remoteStats = null;
    state.remoteCursorShape = 'default';
    if (els.remoteVideo) {
      els.remoteVideo.style.cursor = 'default';
    }
    syncRemoteTelemetryUi(null);

    // Create LanStreamReceiver BEFORE sending remote_start so sub-millisecond LAN offers are never missed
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
        showToast((res && res.error) || '远程控制连接失败');
      }
      return;
    }

    // Replay any signals that arrived while requestRemoteControl was awaiting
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

    // Sync local text clipboard to remote target automatically on session start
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
      state.remoteReceiver.sendInput({ kind: 'reset_modifiers' });
      state.remoteReceiver.stop();
      state.remoteReceiver = null;
    }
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

    // Restore compact Transient window posture
    await api.setWindowPosture('compact');
  }

  async function syncInboundRemoteCursorSuppression() {
    if (api.platform !== 'win32' || !api.setRemoteCursorSuppressed) return;
    let wantSuppress = false;
    for (const s of state.inboundRemoteSenders.values()) {
      if (s._suppressLocalCursor !== false) {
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
      showToast('被远控需开启本机屏幕录制权限');
      return;
    }

    const mon = prep.monitor || { width: 2560, height: 1440, pixelWidth: 2560, pixelHeight: 1440, x: 0, y: 0, scaleFactor: 1 };
    const multiMonitor = state.monitors.length > 1;
    const targetFps = Number(fps) || state.profile?.remoteOptions?.fps || 120;
    const bitrateMbps = Number(requestedBitrateMbps) || state.profile?.remoteOptions?.bitrateMbps || 60;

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
    sender._suppressLocalCursor = true;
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
  // Input & Event Wiring
  // =========================================================================
  function setupRemoteViewportInput() {
    const vid = els.remoteVideo;
    let lastClientX = null;
    let lastClientY = null;
    let lastSendTs = 0;
    let pendingCoords = null;
    let trailTimer = 0;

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
        return;
      }
      const c = computeNormalizedVideoCoords(ev, vid);
      const inFsWakeZone = document.body.classList.contains('is-fullscreen') && ev.clientY <= 44;
      // Hide local cursor strictly inside active video interior so ONLY ONE cursor appears,
      // while auto-restoring visible local cursor 18px before reaching top toolbar or borders!
      vid.classList.toggle(
        'cursor-hidden',
        Boolean(state.remoteHideLocalCursor) && c.inside && !c.nearEdge && !inFsWakeZone
      );
      if (!c.inside) return;

      // Filter zero-movement synthetic pointermove events
      if (lastClientX !== null && ev.clientX === lastClientX && ev.clientY === lastClientY) {
        return;
      }
      lastClientX = ev.clientX;
      lastClientY = ev.clientY;

      // Leading-edge 0ms dispatch (up to 250Hz) — eliminates 8-16ms rAF trailing VSync delay!
      const now = performance.now();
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
    });

    // Guarantee local OS cursor is immediately restored whenever pointer moves anywhere outside the video element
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
      if (!els.settingsPageView.classList.contains('hidden') && ev.key === 'Escape') {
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
    const showSettings = target === 'settings';
    if (showSettings) {
      renderSettingsSheetValues();
      if (!els.remoteViewerOverlay.classList.contains('hidden')) {
        els.remoteViewerOverlay.classList.add('hidden');
        els.remoteVideo.classList.remove('cursor-hidden');
      }
    } else if (state.remoteTarget && state.remoteReceiver) {
      els.remoteViewerOverlay.classList.remove('hidden');
      els.remoteVideo.focus();
    }
    els.stagePageView.classList.toggle('hidden', showSettings);
    els.settingsPageView.classList.toggle('hidden', !showSettings);
    els.backFromSettingsBtn.classList.toggle('hidden', !showSettings);
    els.topbarPageTitle.classList.toggle('hidden', !showSettings);
    els.openSettingsBtn.classList.toggle('active', showSettings);
    renderAll();
  }

  function bindUiEvents() {
    const copySelfPin = () => {
      if (state.profile && state.profile.pinCode) {
        api.writeClipboard(state.profile.pinCode);
        showToast(`已复制连接码 ${state.profile.pinCode}`);
      }
    };
    els.pinHeaderBadge.addEventListener('click', copySelfPin);
    els.screenPinHero.addEventListener('click', copySelfPin);

    els.openSettingsBtn.addEventListener('click', () => {
      const isAlreadyOpen = !els.settingsPageView.classList.contains('hidden');
      switchPageView(isAlreadyOpen ? 'stage' : 'settings');
    });

    els.backFromSettingsBtn.addEventListener('click', () => {
      switchPageView('stage');
    });

    els.grantPermissionBtn.addEventListener('click', async () => {
      state.permissions = await api.requestPermissions('all');
      renderAll();
      setTimeout(async () => {
        state.permissions = await api.checkPermissions();
        renderAll();
      }, 2000);
    });

    // Auto-save device name on blur or Enter (No "Save" button excise!)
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

    els.isDisplayHostToggle.addEventListener('change', async () => {
      state.profile = await api.updateSettings({ isDisplayHost: els.isDisplayHostToggle.checked });
      renderAll();
    });

    els.hostMonitorSelect.addEventListener('change', async () => {
      state.profile = await api.updateSettings({ hostMonitorId: els.hostMonitorSelect.value });
      renderAll();
    });

    const saveStreamOptions = async () => {
      const displayMode = els.extendModeSelect
        ? els.extendModeSelect.value
        : state.profile?.extendOptions?.displayMode || (api.platform === 'darwin' ? 'extend' : 'mirror');
      const placement = els.extendPlacementSelect
        ? els.extendPlacementSelect.value
        : state.profile?.extendOptions?.placement || 'right';
      const [dims, mode] = els.extendResSelect.value.split('_');
      const [w, h] = dims.split('x').map(Number);
      const hiDPI = mode === 'hidpi';
      const fps = Number(els.fpsSelect ? els.fpsSelect.value : 120) || 120;
      const bitrateMbps = Number(els.bitrateSelect.value) || 35;
      const swapCtrlCmd = els.swapCtrlCmdToggle.checked;
      const playAudioOnDisplay = els.playAudioOnDisplayToggle ? els.playAudioOnDisplayToggle.checked : true;
      const streamTargetAudio = els.streamTargetAudioToggle ? els.streamTargetAudioToggle.checked : true;
      const muteTargetSpeakers = els.muteTargetSpeakersToggle ? els.muteTargetSpeakersToggle.checked : true;

      const prevMode = state.activeExtendMode;
      state.extendAudioOnDisplay = playAudioOnDisplay;
      state.profile = await api.updateSettings({
        extendOptions: {
          displayMode,
          placement,
          width: w,
          height: h,
          hiDPI,
          fps,
          bitrateMbps,
          swapCtrlCmd,
          playAudioOnDisplay
        },
        remoteOptions: { fps, bitrateMbps, swapCmdCtrl: swapCtrlCmd, streamTargetAudio, muteTargetSpeakers }
      });

      if (state.extendStatus === 'active' && state.extendHostId) {
        const bothVirtual = prevMode !== 'mirror' && displayMode !== 'mirror' && api.platform === 'darwin';
        if (bothVirtual) {
          const topRes = await api.applyExtendTopology(displayMode, placement);
          if (topRes && topRes.ok) {
            state.activeExtendMode = displayMode;
          } else {
            await activateOutboundExtendStream(state.extendHostId);
          }
        } else if (prevMode !== displayMode) {
          await activateOutboundExtendStream(state.extendHostId);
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

    // Quick inline stream parameter controls directly on the Display Connection Page
    const applyQuickStageParams = async (changeKind = 'quality') => {
      if (!state.profile) return;
      const curExt = state.profile.extendOptions || {};
      const curRem = state.profile.remoteOptions || {};
      const displayMode = els.stageModeQuickSelect
        ? els.stageModeQuickSelect.value
        : curExt.displayMode || (api.platform === 'darwin' ? 'extend' : 'mirror');
      const placement = els.stagePlacementQuickSelect
        ? els.stagePlacementQuickSelect.value
        : curExt.placement || 'right';
      const [dims, mode] = (els.stageResQuickSelect ? els.stageResQuickSelect.value : '2560x1440_hidpi').split('_');
      const [w, h] = dims.split('x').map(Number);
      const hiDPI = mode === 'hidpi';
      const fps = Number(els.stageFpsQuickSelect ? els.stageFpsQuickSelect.value : 120) || 120;
      const bitrateMbps = Number(els.stageBitrateQuickSelect ? els.stageBitrateQuickSelect.value : 60) || 60;

      const prevMode = state.activeExtendMode;
      state.profile = await api.updateSettings({
        extendOptions: { ...curExt, displayMode, placement, width: w, height: h, hiDPI, fps, bitrateMbps },
        remoteOptions: { ...curRem, fps, bitrateMbps }
      });
      renderAll();

      if (state.extendStatus === 'active' && state.extendHostId) {
        if (changeKind === 'topology') {
          const bothVirtual = prevMode !== 'mirror' && displayMode !== 'mirror' && api.platform === 'darwin';
          if (bothVirtual) {
            const topRes = await api.applyExtendTopology(displayMode, placement);
            if (topRes && topRes.ok) {
              state.activeExtendMode = displayMode;
              renderAll();
              const meta = getDisplayModeMeta(displayMode);
              showToast(`已实时切换为「${meta.shortLabel}」`);
              return;
            }
          }
          await activateOutboundExtendStream(state.extendHostId);
          const meta = getDisplayModeMeta(displayMode);
          showToast(`已切换为「${meta.shortLabel}」`);
        } else if (changeKind === 'res') {
          await activateOutboundExtendStream(state.extendHostId);
          showToast(`已切换外接屏分辨率至 ${w}×${h}`);
        } else if (state.extendSender) {
          await state.extendSender.applyLiveQuality({ fps, bitrateMbps });
          showToast(`已实时切换至 ${fps}Hz · ${bitrateMbps}Mbps`);
        }
      }
    };
    if (els.stageModeQuickSelect) {
      els.stageModeQuickSelect.addEventListener('change', () => applyQuickStageParams('topology'));
    }
    if (els.stagePlacementQuickSelect) {
      els.stagePlacementQuickSelect.addEventListener('change', () => applyQuickStageParams('topology'));
    }
    if (els.stageResQuickSelect) {
      els.stageResQuickSelect.addEventListener('change', () => applyQuickStageParams('res'));
    }
    if (els.stageFpsQuickSelect) {
      els.stageFpsQuickSelect.addEventListener('change', () => applyQuickStageParams('quality'));
    }
    if (els.stageBitrateQuickSelect) {
      els.stageBitrateQuickSelect.addEventListener('change', () => applyQuickStageParams('quality'));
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
        showToast(`已连接 ${res.peer.deviceName}`);
      } else {
        showToast((res && res.error) || '连接超时，请确认对方已打开应用');
      }
    };
    els.addManualIpBtn.addEventListener('click', triggerManualConnect);
    els.manualIpInput.addEventListener('keydown', (ev) => {
      if (ev.key === 'Enter') triggerManualConnect();
    });

    // Delegated clicks on Center Stage, Host Tabs & Multi-Monitor Pills
    document.addEventListener('click', async (ev) => {
      const monPill = ev.target.closest('[data-select-monitor]');
      if (monPill) {
        const hId = monPill.dataset.hostId;
        state.selectedMonitorByHost[hId] = monPill.dataset.selectMonitor;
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
        showToast(state.extendAudioOnDisplay ? '已切换至显示器播放音频' : '已切换回本机扬声器播放');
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
        showToast('正在重新搜索局域网…');
      } else if (act === 'manual-ip') {
        switchPageView('settings');
        setTimeout(() => els.manualIpInput.focus(), 60);
      }
    });

    // PIN auto-advance & automatic verification on 4th digit!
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

    // Remote Workspace Native Titlebar Controls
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
          showToast(res.error || '发送文件失败');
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
            showToast((res && res.error) || '取回文件失败');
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

    // Drag & Drop local files directly onto the Remote Control window
    let dragOverlayTimer = null;
    window.addEventListener('dragover', (ev) => {
      ev.preventDefault();
      if (els.remoteViewerOverlay.classList.contains('hidden') || !state.remoteTarget) return;
      const hasFiles = ev.dataTransfer && Array.from(ev.dataTransfer.types || []).includes('Files');
      if (!hasFiles) return;
      ev.dataTransfer.dropEffect = 'copy';
      if (els.remoteDropTitle && state.remoteTarget) {
        els.remoteDropTitle.textContent = `松手发送至「${state.remoteTarget.deviceName}」下载目录`;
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

      const droppedFiles = Array.from((ev.dataTransfer && ev.dataTransfer.files) || []);
      if (droppedFiles.length === 0) return;

      const paths = droppedFiles.map((f) => api.getPathForFile(f)).filter(Boolean);
      if (paths.length === 0) {
        showToast('未能读取拖拽文件路径');
        return;
      }

      const res = await api.sendDroppedFiles(state.remoteTarget.deviceId, paths);
      if (res && !res.ok) {
        showToast(res.error || '发送文件失败');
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
        els.remoteCursorModeBtn.textContent = `零延迟本机真光标：${zeroLagOn ? '已开启' : '已关闭'}`;
        if (zeroLagOn) {
          els.remoteVideo.classList.remove('cursor-hidden');
          els.remoteVideo.style.cursor = state.remoteCursorShape || 'default';
        }
        if (state.remoteReceiver) {
          state.remoteReceiver.sendInput({
            kind: 'set_cursor_suppressed',
            suppressed: zeroLagOn
          });
        }
        closeAllRemoteMenus();
        els.remoteVideo.focus();
      });
    }

    els.remoteCmdSwapBtn.addEventListener('click', () => {
      state.remoteSwapCmdCtrl = !state.remoteSwapCmdCtrl;
      els.remoteCmdSwapBtn.textContent = `⌘ 映射为 Ctrl：${state.remoteSwapCmdCtrl ? '已开启' : '已关闭'}`;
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
        const nextBitrate = bBtn ? Number(bBtn.dataset.remoteBitrate) : Number(curRem.bitrateMbps || 60);
        const nextFps = fBtn ? Number(fBtn.dataset.remoteFps) : Number(curRem.fps || 120);

        state.profile = await api.updateSettings({
          extendOptions: { ...curExt, bitrateMbps: nextBitrate, fps: nextFps },
          remoteOptions: { ...curRem, bitrateMbps: nextBitrate, fps: nextFps }
        });
        syncRemoteQualityMenuUi();
        syncQuickParamsSelectValues();
        renderSettingsSheetValues();

        if (state.remoteTarget && state.remoteSessionId) {
          await api.reconfigureRemoteStream(
            state.remoteTarget.deviceId,
            state.remoteSessionId,
            nextFps,
            nextBitrate
          );
          showToast(`已实时调整为 ${nextFps}Hz · ${nextBitrate}Mbps`);
        }
      });
    }

    els.remoteFullscreenBtn.addEventListener('click', async () => {
      const isFs = await api.toggleWindowFullscreen();
      syncFullscreenState(isFs);
      els.remoteVideo.focus();
    });

    // Top-edge hover reveal for Fullscreen floating toolbar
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

    // Re-check permissions automatically whenever user returns to app from macOS System Settings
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
      // Buffer early remote signals in case offer arrives before receiver finishes initializing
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
    state.wsPort = boot.wsPort;
    state.interfaces = boot.interfaces || [];
    state.monitors = boot.monitors || [];
    state.peers = boot.peers || [];
    state.localStack = boot.localStack || [];
    state.localMonitorStacks = boot.localMonitorStacks || {};
    state.permissions = boot.permissions || { accessibility: true, screenCapture: true };
    syncFullscreenState(Boolean(boot.isFullScreen));

    renderAll();
  }

  init();
})();
