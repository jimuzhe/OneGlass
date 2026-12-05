const {
  app,
  BrowserWindow,
  Menu,
  nativeTheme,
  ipcMain,
  desktopCapturer,
  screen,
  globalShortcut,
  powerSaveBlocker,
  session,
  clipboard,
  systemPreferences,
  shell,
  dialog,
  nativeImage
} = require('electron');
const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const { ConfigStore } = require('./configStore');
const { NativeBridge } = require('./nativeBridge');
const { LanHubServer, getLocalIPv4Interfaces } = require('./lanHubServer');
const { FileTransferService } = require('./fileTransferService');
const { resolveLocale, translate } = require('../shared/i18n');

// Keep high-FPS WebRTC media pipelines unthrottled and unlock GPU hardware encoders on hybrid laptops
app.commandLine.appendSwitch('disable-renderer-backgrounding');
app.commandLine.appendSwitch('disable-background-timer-throttling');
app.commandLine.appendSwitch('autoplay-policy', 'no-user-gesture-required');
app.commandLine.appendSwitch('ignore-gpu-blocklist');
app.commandLine.appendSwitch('enable-gpu-rasterization');
app.commandLine.appendSwitch('enable-zero-copy');
app.commandLine.appendSwitch('enable-accelerated-video-encode');
app.commandLine.appendSwitch('enable-accelerated-video-decode');
if (process.platform === 'win32') {
  app.commandLine.appendSwitch(
    'enable-features',
    'AllowDirectXCapturer,MediaFoundationD3D11VideoCapture'
  );
}

let configStore = null;
let nativeBridge = null;
let lanHub = null;
let fileTransferService = null;
let mainWindow = null;
let savedCompactBounds = null;
const stageWindows = new Map(); // String(monitorId) -> { win, ready, pendingMessages }
let powerSaveId = null;
let pendingDisplayCaptureSource = null;
let pendingAudioLoopbackMode = 'none'; // 'none' | 'loopback' | 'loopbackWithMute'
let activeOutboundRemote = null; // { targetPeerId, sessionId }
let activeOutboundExtend = null; // { hostId, monitorId }

function cleanupActiveOutboundSessions() {
  if (activeOutboundRemote && lanHub) {
    try {
      lanHub.sendToPeer(activeOutboundRemote.targetPeerId, {
        type: 'remote_stop',
        sessionId: activeOutboundRemote.sessionId
      });
    } catch (_) {}
    activeOutboundRemote = null;
  }
  if (activeOutboundExtend && lanHub) {
    try {
      lanHub.sendToPeer(activeOutboundExtend.hostId, {
        type: 'extend_leave',
        monitorId: activeOutboundExtend.monitorId,
        deviceId: configStore ? configStore.data.deviceId : ''
      });
    } catch (_) {}
    activeOutboundExtend = null;
  }
  if (process.platform === 'darwin' && nativeBridge) {
    nativeBridge.destroyVirtualDisplay().catch(() => {});
  }
  if (process.platform === 'win32' && nativeBridge) {
    nativeBridge.setRemoteCursorSuppressed(false);
  }
}

function isDebugBuild() {
  return !app.isPackaged || process.env.ONEGLASS_DEBUG === '1';
}

function getActiveLocale() {
  const pref = configStore && configStore.data ? configStore.data.language : 'system';
  let sysLoc = 'en';
  try {
    sysLoc = app.getLocale() || 'en';
  } catch (_) {}
  return resolveLocale(pref, sysLoc);
}

function tMain(key, vars) {
  return translate(getActiveLocale(), key, vars);
}

function getFormattedMonitors() {
  const primary = screen.getPrimaryDisplay();
  const all = screen.getAllDisplays();
  return all.map((d, idx) => {
    let physBounds = {
      x: Math.round(d.bounds.x * (d.scaleFactor || 1)),
      y: Math.round(d.bounds.y * (d.scaleFactor || 1)),
      width: Math.round(d.size.width * (d.scaleFactor || 1)),
      height: Math.round(d.size.height * (d.scaleFactor || 1))
    };
    if (process.platform === 'win32' && typeof screen.dipToScreenRect === 'function') {
      try {
        physBounds = screen.dipToScreenRect(null, d.bounds);
      } catch (_) {}
    }
    const baseName = d.internal
      ? tMain('builtInScreen')
      : all.length > 1
      ? tMain('monitorItem', { n: idx + 1 })
      : tMain('externalMonitor');
    const fallbackLabel = `${baseName} (${d.size.width}×${d.size.height})`;
    return {
      id: d.id,
      label: d.label || fallbackLabel,
      width: d.size.width,
      height: d.size.height,
      pixelWidth: physBounds.width,
      pixelHeight: physBounds.height,
      x: d.bounds.x,
      y: d.bounds.y,
      physX: physBounds.x,
      physY: physBounds.y,
      physW: physBounds.width,
      physH: physBounds.height,
      scaleFactor: d.scaleFactor || 1,
      internal: Boolean(d.internal),
      isPrimary: d.id === primary.id
    };
  });
}

function sendToMainRenderer(channel, payload) {
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.webContents.send(channel, payload);
  }
}

function sendToStageRenderer(monitorId, channel, payload) {
  let record = monitorId !== undefined && monitorId !== null ? stageWindows.get(String(monitorId)) : null;
  if (!record && stageWindows.size === 1) {
    record = [...stageWindows.values()][0];
  }
  if (!record || !record.win || record.win.isDestroyed()) return;
  if (record.ready) {
    record.win.webContents.send(channel, payload);
  } else {
    record.pendingMessages.push({ channel, payload });
  }
}

function getWindowsTitleBarOverlay() {
  const isDark = Boolean(nativeTheme && nativeTheme.shouldUseDarkColors);
  return {
    color: '#00000000',
    symbolColor: isDark ? '#f5f5f7' : '#1d1d1f',
    height: 44
  };
}

function createMainWindow() {
  const iconFile = path.join(
    __dirname,
    '..',
    '..',
    'assets',
    process.platform === 'win32' ? 'icon.ico' : 'icon.png'
  );
  const isDark = Boolean(nativeTheme && nativeTheme.shouldUseDarkColors);
  const winOpts = {
    width: 760,
    height: 520,
    minWidth: 620,
    minHeight: 460,
    title: 'OneGlass',
    icon: iconFile,
    autoHideMenuBar: true,
    titleBarStyle: process.platform === 'darwin' ? 'hiddenInset' : 'hidden',
    backgroundColor: process.platform === 'darwin' ? '#00000000' : isDark ? '#1c1c1e' : '#f5f5f7',
    webPreferences: {
      preload: path.join(__dirname, '..', 'preload', 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      backgroundThrottling: false
    }
  };

  if (process.platform === 'darwin') {
    winOpts.vibrancy = 'under-window';
    winOpts.visualEffectState = 'active';
    winOpts.trafficLightPosition = { x: 16, y: 14 };
  } else if (process.platform === 'win32') {
    winOpts.titleBarOverlay = getWindowsTitleBarOverlay();
  }

  mainWindow = new BrowserWindow(winOpts);
  if (process.platform !== 'darwin') {
    mainWindow.setMenuBarVisibility(false);
    mainWindow.removeMenu();
  }

  mainWindow.webContents.setBackgroundThrottling(false);
  mainWindow.loadFile(path.join(__dirname, '..', 'renderer', 'index.html'));

  mainWindow.on('enter-full-screen', () => {
    sendToMainRenderer('window:fullscreen-changed', { isFullScreen: true });
  });
  mainWindow.on('leave-full-screen', () => {
    sendToMainRenderer('window:fullscreen-changed', { isFullScreen: false });
  });

  mainWindow.on('close', () => {
    cleanupActiveOutboundSessions();
  });

  mainWindow.on('closed', () => {
    mainWindow = null;
  });
}

function openOrUpdateStageWindow({ monitorId, owner, monitor, displayStack }) {
  const displays = screen.getAllDisplays();
  const targetDisplay =
    displays.find((d) => String(d.id) === String(monitorId ?? (monitor && monitor.id))) ||
    displays.find((d) => !d.internal) ||
    screen.getPrimaryDisplay();

  const key = String(targetDisplay.id);
  const bounds = targetDisplay.bounds;
  let record = stageWindows.get(key);

  if (!record || !record.win || record.win.isDestroyed()) {
    const win = new BrowserWindow({
      x: bounds.x,
      y: bounds.y,
      width: bounds.width,
      height: bounds.height,
      frame: false,
      fullscreen: true,
      alwaysOnTop: true,
      skipTaskbar: false,
      backgroundColor: '#05070A',
      webPreferences: {
        preload: path.join(__dirname, '..', 'preload', 'preload.js'),
        contextIsolation: true,
        nodeIntegration: false,
        backgroundThrottling: false
      }
    });

    record = { win, ready: false, pendingMessages: [], monitorId: targetDisplay.id };
    stageWindows.set(key, record);

    if (process.platform !== 'darwin') {
      win.setMenuBarVisibility(false);
      win.removeMenu();
    }

    win.setAlwaysOnTop(true, 'screen-saver');
    win.webContents.setBackgroundThrottling(false);
    win.loadFile(path.join(__dirname, '..', 'renderer', 'stage.html'));

    win.webContents.once('did-finish-load', () => {
      sendToStageRenderer(key, 'stage:owner-changed', { owner, monitor, displayStack });
    });

    win.on('closed', () => {
      stageWindows.delete(key);
    });
  } else {
    record.win.setBounds(bounds);
    if (!record.win.isFullScreen()) {
      record.win.setFullScreen(true);
    }
    record.win.show();
    record.win.focus();
    sendToStageRenderer(key, 'stage:owner-changed', { owner, monitor, displayStack });
  }
}

function closeStageWindow(monitorId = null) {
  const keys =
    monitorId !== null && monitorId !== undefined
      ? [String(monitorId)]
      : [...stageWindows.keys()];
  for (const key of keys) {
    const record = stageWindows.get(key);
    if (record && record.win && !record.win.isDestroyed()) {
      record.win.setFullScreen(false);
      record.win.close();
    }
    stageWindows.delete(key);
  }
}

function ensureMainWindowVisibleOnPrimary() {
  setTimeout(() => {
    if (!mainWindow || mainWindow.isDestroyed()) return;
    try {
      const primary = screen.getPrimaryDisplay();
      const wa = primary.workArea;
      const b = mainWindow.getBounds();
      const outOfBounds =
        b.x + b.width < wa.x + 40 ||
        b.x > wa.x + wa.width - 40 ||
        b.y + b.height < wa.y + 40 ||
        b.y > wa.y + wa.height - 40;
      if (outOfBounds) {
        mainWindow.setPosition(
          Math.round(wa.x + (wa.width - b.width) / 2),
          Math.round(wa.y + (wa.height - b.height) / 2),
          false
        );
      }
    } catch (_) {}
  }, 180);
}

async function resolveCaptureSource({ targetDisplayId, excludeDisplayId }) {
  for (let attempt = 0; attempt < 18; attempt++) {
    const sources = await desktopCapturer.getSources({
      types: ['screen'],
      thumbnailSize: { width: 0, height: 0 }
    });

    if (sources.length > 0) {
      if (targetDisplayId !== undefined && targetDisplayId !== null) {
        const exact = sources.find((s) => String(s.display_id) === String(targetDisplayId));
        if (exact) {
          pendingDisplayCaptureSource = exact;
          return { ok: true, sourceId: exact.id, displayId: exact.display_id, name: exact.name };
        }
        // Fallback when OS creates a secondary virtual screen whose display_id is non-primary
        if (attempt >= 8 && sources.length > 1) {
          const nonMain = sources.find((s) => String(s.display_id) !== String(excludeDisplayId || '1'));
          if (nonMain) {
            pendingDisplayCaptureSource = nonMain;
            return { ok: true, sourceId: nonMain.id, displayId: nonMain.display_id, name: nonMain.name };
          }
        }
      } else {
        const chosen = sources[0];
        pendingDisplayCaptureSource = chosen;
        return { ok: true, sourceId: chosen.id, displayId: chosen.display_id, name: chosen.name };
      }
    }

    await new Promise((r) => setTimeout(r, 160));
  }

  return { ok: false, errorCode: 'ERR_NO_CAPTURE_SOURCE', error: tMain('ERR_NO_CAPTURE_SOURCE') };
}

function wireLanHubEvents() {
  lanHub.on('peers-updated', (peers) => {
    sendToMainRenderer('hub:peers-updated', peers);
  });

  lanHub.on('local-stack-updated', (payload) => {
    sendToMainRenderer('hub:local-stack-updated', payload);
    if (payload && payload.monitorStacks) {
      for (const [mId, st] of Object.entries(payload.monitorStacks)) {
        sendToStageRenderer(mId, 'stage:stack-updated', st);
      }
    }
  });

  lanHub.on('host-stack-sync', (payload) => {
    sendToMainRenderer('hub:host-stack-sync', payload);
  });

  lanHub.on('config-changed', (profile) => {
    sendToMainRenderer('hub:config-changed', profile);
  });

  lanHub.on('host-stage-activate', (info) => {
    openOrUpdateStageWindow(info);
    sendToMainRenderer('hub:stage-status', { active: true, ...info });
  });

  lanHub.on('host-stage-restore-local', (info) => {
    closeStageWindow(info && info.monitorId);
    sendToMainRenderer('hub:stage-status', { active: false, ...info });
  });

  lanHub.on('extend-state-changed', async (msg) => {
    if (msg.status === 'released') {
      await nativeBridge.destroyVirtualDisplay();
      ensureMainWindowVisibleOnPrimary();
    }
    sendToMainRenderer('hub:extend-state', msg);
  });

  lanHub.on('remote-session-requested', (req) => {
    // Restore local desktop on the target monitor if an extend stage overlay is currently covering it
    const targetMon = lanHub._resolveTargetMonitor(req.monitorId);
    if (targetMon && stageWindows.has(String(targetMon.id))) {
      lanHub.activateStackMemberOnHost(configStore.data.deviceId, targetMon.id);
    } else if (!req.monitorId && stageWindows.size > 0) {
      lanHub.activateStackMemberOnHost(configStore.data.deviceId, null);
    }
    sendToMainRenderer('hub:remote-session-requested', req);
  });

  lanHub.on('remote-session-stopped', (info) => {
    sendToMainRenderer('hub:remote-session-stopped', info);
  });

  lanHub.on('remote-stream-reconfig', (info) => {
    sendToMainRenderer('hub:remote-stream-reconfig', info);
  });

  lanHub.on('peer-disconnected', (info) => {
    if (process.platform === 'win32' && nativeBridge) {
      nativeBridge.setRemoteCursorSuppressed(false);
    }
    sendToMainRenderer('hub:peer-disconnected', info);
    for (const k of stageWindows.keys()) {
      sendToStageRenderer(k, 'stage:peer-disconnected', info);
    }
  });

  lanHub.on('webrtc-signal', (sig) => {
    if (sig.targetContext === 'stage') {
      sendToStageRenderer(sig.targetMonitorId, 'webrtc:signal', sig);
    } else {
      sendToMainRenderer('webrtc:signal', sig);
    }
  });

  lanHub.on('remote-pointer-event', ({ payload }) => {
    if (payload) {
      nativeBridge.injectInput(payload);
    }
  });
}

function registerIpcHandlers() {
  async function getAccuratePermissions() {
    if (process.platform !== 'darwin') {
      return { ok: true, accessibility: true, screenCapture: true };
    }
    const screenCapture = systemPreferences.getMediaAccessStatus('screen') === 'granted';
    const accessibility = systemPreferences.isTrustedAccessibilityClient(false);
    return { ok: true, accessibility, screenCapture };
  }

  ipcMain.handle('hub:get-bootstrap', async () => {
    const perms = await getAccuratePermissions();
    let sysLoc = 'en';
    try {
      sysLoc = app.getLocale() || 'en';
    } catch (_) {}
    return {
      profile: configStore.getPublicProfile(isDebugBuild()),
      systemLocale: sysLoc,
      wsPort: lanHub.wsPort,
      interfaces: getLocalIPv4Interfaces(),
      monitors: getFormattedMonitors(),
      peers: lanHub.getPeersSnapshot(),
      localStack: lanHub.getDisplayStack(),
      localMonitorStacks: lanHub.getMonitorStacksObject(),
      permissions: perms,
      isFullScreen: Boolean(mainWindow && !mainWindow.isDestroyed() && mainWindow.isFullScreen())
    };
  });

  ipcMain.handle('hub:update-settings', async (_, patch) => {
    const updated = configStore.updateSettings({ ...(patch || {}), _isDebugBuild: isDebugBuild() });
    lanHub.syncHostIdentity();
    const activeLoc = getActiveLocale();
    for (const k of stageWindows.keys()) {
      sendToStageRenderer(k, 'stage:locale-changed', { locale: activeLoc });
    }
    return updated;
  });

  ipcMain.handle('hub:open-external', async (_, { url }) => {
    const target = String(url || '').trim();
    if (/^(https:\/\/|mailto:)/i.test(target)) {
      await shell.openExternal(target);
      return { ok: true };
    }
    return { ok: false };
  });

  ipcMain.handle('hub:regenerate-pin', async () => {
    const pin = configStore.regeneratePin();
    return { pinCode: pin };
  });

  ipcMain.handle('hub:remove-trusted-peer', async (_, peerId) => {
    configStore.removeTrustedPeer(peerId);
    lanHub.emit('peers-updated', lanHub.getPeersSnapshot());
    return configStore.getPublicProfile(isDebugBuild());
  });

  ipcMain.handle('hub:add-manual-ip', async (_, { ip, port }) => {
    return lanHub.addManualPeerByIp(ip, port);
  });

  ipcMain.handle('hub:refresh-discovery', async () => {
    lanHub.broadcastBeaconNow();
    return lanHub.getPeersSnapshot();
  });

  ipcMain.handle('hub:check-permissions', async () => {
    return getAccuratePermissions();
  });

  ipcMain.handle('hub:request-permissions', async (_, type) => {
    if (process.platform !== 'darwin') {
      return { ok: true, accessibility: true, screenCapture: true };
    }
    const screenBefore = systemPreferences.getMediaAccessStatus('screen') === 'granted';
    const axBefore = systemPreferences.isTrustedAccessibilityClient(false);

    if ((type === 'all' || type === 'accessibility') && !axBefore) {
      systemPreferences.isTrustedAccessibilityClient(true);
    }
    if ((type === 'all' || type === 'screenCapture') && !screenBefore) {
      try {
        // Trigger macOS TCC Screen Recording registration for the main .app bundle
        await desktopCapturer.getSources({ types: ['screen'], thumbnailSize: { width: 16, height: 16 } });
      } catch (_) {}
      if (systemPreferences.getMediaAccessStatus('screen') !== 'granted') {
        shell.openExternal('x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture').catch(() => {});
      }
    }
    return getAccuratePermissions();
  });

  // 4-digit PIN Pairing Flow
  ipcMain.handle('hub:pair-with-peer', async (_, { peerId, pin }) => {
    try {
      const ws = await lanHub.ensureConnectedSocket(peerId);
      const requestId = crypto.randomUUID();
      const myProfile = configStore.getPublicProfile();

      return await new Promise((resolve) => {
        const timeout = setTimeout(() => {
          lanHub.removeListener('pair-result', onResult);
          resolve({ ok: false, errorCode: 'ERR_PAIR_TIMEOUT', error: tMain('ERR_PAIR_TIMEOUT') });
        }, 5000);

        function onResult(msg) {
          if (msg.requestId !== requestId) return;
          clearTimeout(timeout);
          lanHub.removeListener('pair-result', onResult);
          if (msg.ok && msg.sharedSecret) {
            configStore.addTrustedPeer(peerId, {
              deviceName: msg.hostDeviceName || 'Trusted Host',
              platform: msg.hostPlatform || 'unknown',
              sharedSecret: msg.sharedSecret
            });
            // Re-send authenticated hello immediately
            lanHub._sendHello(ws, peerId);
            lanHub.emit('peers-updated', lanHub.getPeersSnapshot());
          }
          resolve(msg);
        }

        lanHub.on('pair-result', onResult);
        ws.send(
          JSON.stringify({
            type: 'pair_request',
            requestId,
            pin: String(pin || '').trim(),
            deviceId: myProfile.deviceId,
            deviceName: myProfile.deviceName,
            platform: myProfile.platform
          })
        );
      });
    } catch (err) {
      return { ok: false, error: err.message };
    }
  });

  // Extended Display: Request joining Host's Display Stack on a specific monitor
  ipcMain.handle('extend:join-host', async (_, { hostId, monitorId }) => {
    try {
      const ws = await lanHub.ensureConnectedSocket(hostId);
      const myProfile = configStore.getPublicProfile();

      return await new Promise((resolve) => {
        const timer = setTimeout(() => {
          cleanup();
          resolve({ ok: false, errorCode: 'ERR_JOIN_TIMEOUT', error: tMain('ERR_JOIN_TIMEOUT') });
        }, 5000);

        const onMsg = (raw) => {
          try {
            const msg = JSON.parse(raw.toString('utf8'));
            if (msg.type === 'auth_required') {
              cleanup();
              resolve({ ok: false, authRequired: true });
            } else if (msg.type === 'extend_rejected') {
              cleanup();
              resolve({ ok: false, error: msg.error });
            } else if (msg.type === 'extend_state' && msg.status === 'active') {
              cleanup();
              activeOutboundExtend = { hostId, monitorId: msg.monitorId ?? monitorId ?? null };
              resolve({
                ok: true,
                monitorId: msg.monitorId,
                hostMonitor: msg.hostMonitor,
                displayStack: msg.displayStack,
                monitorStacks: msg.monitorStacks
              });
            }
          } catch (_) {}
        };

        function cleanup() {
          clearTimeout(timer);
          ws.off('message', onMsg);
        }

        ws.on('message', onMsg);
        ws.send(
          JSON.stringify({
            type: 'extend_join',
            monitorId: monitorId !== undefined ? monitorId : null,
            deviceId: myProfile.deviceId,
            deviceName: myProfile.deviceName,
            platform: myProfile.platform
          })
        );
      });
    } catch (err) {
      return { ok: false, error: err.message };
    }
  });

  ipcMain.handle('extend:prepare-virtual-screen', async (_, opts) => {
    const mergedOpts = { ...(configStore.data.extendOptions || {}), ...(opts || {}) };
    const displayMode = mergedOpts.displayMode || (process.platform === 'darwin' ? 'extend' : 'mirror');
    const placement = mergedOpts.placement || 'right';
    const allDisplays = screen.getAllDisplays();
    const mainDisp = screen.getPrimaryDisplay();
    const builtinOrMain = allDisplays.find((d) => d.internal) || mainDisp;

    // Mode 1: Direct Screen Mirror (zero virtual screen, works identically on Mac & Windows)
    if (displayMode === 'mirror') {
      if (process.platform === 'darwin') {
        await nativeBridge.destroyVirtualDisplay();
      }
      const targetDisp = builtinOrMain || mainDisp;
      const cap = await resolveCaptureSource({
        targetDisplayId: targetDisp ? targetDisp.id : null
      });
      const physW = Math.round((targetDisp.size.width || 1920) * (targetDisp.scaleFactor || 1));
      const physH = Math.round((targetDisp.size.height || 1080) * (targetDisp.scaleFactor || 1));
      return {
        ...cap,
        virtualDisplay: null,
        displayMode: 'mirror',
        placement,
        captureWidth: Math.min(physW, 3840),
        captureHeight: Math.min(physH, 2400)
      };
    }

    if (process.platform === 'darwin') {
      const vd = await nativeBridge.createVirtualDisplay({
        ...mergedOpts,
        displayMode,
        placement
      });
      if (!vd.ok) return vd;
      const cap = await resolveCaptureSource({
        targetDisplayId: vd.displayId,
        excludeDisplayId: builtinOrMain ? builtinOrMain.id : mainDisp.id
      });
      if (displayMode === 'second_only' && mainWindow && !mainWindow.isDestroyed() && vd.bounds) {
        try {
          const cur = mainWindow.getBounds();
          mainWindow.setPosition(
            Math.round(vd.bounds.x + (vd.bounds.w - cur.width) / 2),
            Math.round(vd.bounds.y + (vd.bounds.h - cur.height) / 2),
            false
          );
        } catch (_) {}
      }
      return {
        ...cap,
        virtualDisplay: vd,
        displayMode,
        placement,
        captureWidth: mergedOpts.width || 2560,
        captureHeight: mergedOpts.height || 1440
      };
    } else {
      const secondaryDisp = allDisplays.find((d) => d.id !== mainDisp.id);
      const chosenDisp = displayMode === 'extend' && secondaryDisp ? secondaryDisp : mainDisp;
      const cap = await resolveCaptureSource({ targetDisplayId: chosenDisp ? chosenDisp.id : null });
      const physW = Math.round((chosenDisp.size.width || 1920) * (chosenDisp.scaleFactor || 1));
      const physH = Math.round((chosenDisp.size.height || 1080) * (chosenDisp.scaleFactor || 1));
      return {
        ...cap,
        virtualDisplay: null,
        displayMode: secondaryDisp && displayMode === 'extend' ? 'extend' : 'mirror',
        placement,
        captureWidth: physW,
        captureHeight: physH
      };
    }
  });

  ipcMain.handle('extend:apply-topology', async (_, { displayMode, placement }) => {
    if (process.platform !== 'darwin' || displayMode === 'mirror' || !nativeBridge.virtualDisplayId) {
      return { ok: false, requiresStreamRestart: true };
    }
    const res = await nativeBridge.configureVirtualTopology({ displayMode, placement });
    if (res && res.ok && mainWindow && !mainWindow.isDestroyed()) {
      if (displayMode === 'second_only' && res.bounds) {
        try {
          const cur = mainWindow.getBounds();
          mainWindow.setPosition(
            Math.round(res.bounds.x + (res.bounds.w - cur.width) / 2),
            Math.round(res.bounds.y + (res.bounds.h - cur.height) / 2),
            false
          );
        } catch (_) {}
      } else {
        ensureMainWindowVisibleOnPrimary();
      }
    }
    return res;
  });

  ipcMain.handle('extend:leave-host', async (_, { hostId, monitorId }) => {
    activeOutboundExtend = null;
    if (hostId) {
      lanHub.sendToPeer(hostId, {
        type: 'extend_leave',
        monitorId: monitorId !== undefined ? monitorId : null,
        deviceId: configStore.data.deviceId
      });
    }
    await nativeBridge.destroyVirtualDisplay();
    ensureMainWindowVisibleOnPrimary();
    return { ok: true };
  });

  // Host Stack Controls
  ipcMain.handle('stack:activate-member', async (_, { deviceId, monitorId }) => {
    lanHub.activateStackMemberOnHost(deviceId, monitorId);
    return { ok: true, stack: lanHub.getDisplayStack(monitorId), monitorStacks: lanHub.getMonitorStacksObject() };
  });

  ipcMain.handle('stack:pop-top', async (event, payload) => {
    let targetMonId = payload && payload.monitorId !== undefined ? payload.monitorId : null;
    if (targetMonId === null) {
      for (const [k, rec] of stageWindows.entries()) {
        if (rec.win && !rec.win.isDestroyed() && rec.win.webContents.id === event.sender.id) {
          targetMonId = k;
          break;
        }
      }
    }
    lanHub.popTopExternalFromHost(targetMonId);
    return { ok: true, stack: lanHub.getDisplayStack(targetMonId), monitorStacks: lanHub.getMonitorStacksObject() };
  });

  // Remote Control Flow
  ipcMain.handle('remote:request-start', async (_, { targetPeerId, sessionId, monitorId, streamAudio, muteTargetSpeakers, fps, bitrateMbps }) => {
    try {
      const ws = await lanHub.ensureConnectedSocket(targetPeerId);
      const myProfile = configStore.getPublicProfile();

      return await new Promise((resolve) => {
        const timer = setTimeout(() => {
          ws.off('message', onMsg);
          activeOutboundRemote = { targetPeerId, sessionId };
          resolve({ ok: true, pendingOffer: true });
        }, 900);

        const onMsg = (raw) => {
          try {
            const msg = JSON.parse(raw.toString('utf8'));
            if (msg.type === 'auth_required') {
              clearTimeout(timer);
              ws.off('message', onMsg);
              resolve({ ok: false, authRequired: true });
            } else if (msg.type === 'webrtc_signal' && msg.sessionId === sessionId) {
              clearTimeout(timer);
              ws.off('message', onMsg);
              activeOutboundRemote = { targetPeerId, sessionId };
              resolve({ ok: true });
            }
          } catch (_) {}
        };

        ws.on('message', onMsg);
        ws.send(
          JSON.stringify({
            type: 'remote_start',
            sessionId,
            monitorId: monitorId || null,
            fps: Number(fps) || 120,
            bitrateMbps: Number(bitrateMbps) || 60,
            streamAudio: streamAudio !== false,
            muteTargetSpeakers: muteTargetSpeakers !== false,
            deviceId: myProfile.deviceId,
            deviceName: myProfile.deviceName
          })
        );
      });
    } catch (err) {
      return { ok: false, error: err.message };
    }
  });

  ipcMain.handle('remote:stop', async (_, { targetPeerId, sessionId }) => {
    if (activeOutboundRemote && activeOutboundRemote.sessionId === sessionId) {
      activeOutboundRemote = null;
    }
    if (targetPeerId) {
      lanHub.sendToPeer(targetPeerId, { type: 'remote_stop', sessionId });
    }
    return { ok: true };
  });

  ipcMain.handle('remote:reconfig-stream', async (_, { targetPeerId, sessionId, fps, bitrateMbps }) => {
    if (targetPeerId) {
      lanHub.sendToPeer(targetPeerId, {
        type: 'stream_reconfig',
        sessionId,
        fps: Number(fps) || 120,
        bitrateMbps: Number(bitrateMbps) || 60
      });
    }
    return { ok: true };
  });

  ipcMain.handle('capture:prepare-monitor', async (_, { monitorId, audioLoopbackMode }) => {
    pendingAudioLoopbackMode = audioLoopbackMode || 'none';
    const monitors = getFormattedMonitors();
    const chosen =
      monitors.find((m) => String(m.id) === String(monitorId)) ||
      monitors.find((m) => String(m.id) === String(configStore.data.hostMonitorId)) ||
      monitors.find((m) => !m.internal) ||
      monitors[0];

    const cap = await resolveCaptureSource({
      targetDisplayId: chosen ? chosen.id : null
    });
    return { ...cap, monitor: chosen };
  });

  // WebRTC Signaling Relay
  ipcMain.on('webrtc:send-signal', async (_, payload) => {
    const { toPeerId, ...rest } = payload;
    try {
      await lanHub.ensureConnectedSocket(toPeerId);
      lanHub.sendToPeer(toPeerId, {
        type: 'webrtc_signal',
        ...rest
      });
    } catch (err) {
      console.warn('[WebRTC Signal] Failed to deliver signal:', err.message);
    }
  });

  // Fast Local Native Input Execution (called when DataChannel message arrives)
  ipcMain.on('input:apply-local', (_, payload) => {
    if (payload) {
      nativeBridge.injectInput(payload);
    }
  });

  ipcMain.on('input:send-ws-fallback', (_, { toPeerId, payload }) => {
    lanHub.sendToPeer(toPeerId, { type: 'pointer_event', payload });
  });

  ipcMain.on('stage:notify-ready', (event) => {
    for (const rec of stageWindows.values()) {
      if (rec.win && !rec.win.isDestroyed() && rec.win.webContents.id === event.sender.id) {
        rec.ready = true;
        for (const item of rec.pendingMessages) {
          rec.win.webContents.send(item.channel, item.payload);
        }
        rec.pendingMessages = [];
        break;
      }
    }
  });

  ipcMain.handle('window:set-posture', (_, mode) => {
    if (!mainWindow || mainWindow.isDestroyed()) return false;
    if (mode === 'workspace') {
      if (!mainWindow.isFullScreen()) {
        savedCompactBounds = mainWindow.getBounds();
        const disp = screen.getDisplayMatching(savedCompactBounds);
        const wa = disp.workArea;
        const targetW = Math.min(1260, Math.round(wa.width * 0.86));
        const idealH = Math.round((targetW * 9) / 16) + 44;
        const targetH = Math.min(idealH, Math.round(wa.height * 0.88));
        const targetX = Math.round(wa.x + (wa.width - targetW) / 2);
        const targetY = Math.round(wa.y + (wa.height - targetH) / 2);
        mainWindow.setBounds({ x: targetX, y: targetY, width: targetW, height: targetH }, true);
      }
    } else if (mode === 'compact') {
      const targetCompact = savedCompactBounds;
      savedCompactBounds = null;
      if (mainWindow.isFullScreen()) {
        mainWindow.once('leave-full-screen', () => {
          if (targetCompact && mainWindow && !mainWindow.isDestroyed()) {
            setTimeout(() => {
              if (mainWindow && !mainWindow.isDestroyed()) {
                mainWindow.setBounds(targetCompact, true);
              }
            }, 60);
          }
        });
        mainWindow.setFullScreen(false);
      } else if (targetCompact) {
        mainWindow.setBounds(targetCompact, true);
      }
    }
    return true;
  });

  ipcMain.handle('window:toggle-fullscreen', () => {
    if (!mainWindow || mainWindow.isDestroyed()) return false;
    const next = !mainWindow.isFullScreen();
    mainWindow.setFullScreen(next);
    return next;
  });

  ipcMain.handle('audio:mac-tap-start', async (_, { muteLocal }) => {
    return nativeBridge.startAudioTap({ muteLocal });
  });

  ipcMain.handle('audio:mac-tap-stop', async () => {
    return nativeBridge.stopAudioTap();
  });

  ipcMain.handle('cursor:set-remote-suppressed', (_, { suppressed }) => {
    if (nativeBridge) {
      nativeBridge.setRemoteCursorSuppressed(Boolean(suppressed));
    }
    return { ok: true };
  });

  ipcMain.on('cursor:pulse-keepalive', () => {
    if (nativeBridge) {
      nativeBridge.pulseRemoteCursorKeepalive();
    }
  });

  ipcMain.handle('clipboard:write', (_, text) => {
    clipboard.writeText(String(text || ''));
    return true;
  });

  ipcMain.handle('clipboard:read', () => {
    return clipboard.readText();
  });

  ipcMain.handle('file:pick-and-send', async (_, { targetPeerId }) => {
    if (!mainWindow || mainWindow.isDestroyed() || !fileTransferService) {
      return { ok: false, canceled: true };
    }
    const res = await dialog.showOpenDialog(mainWindow, {
      title: tMain('dialogPickFilesTitle'),
      properties: ['openFile', 'multiSelections']
    });
    if (res.canceled || !res.filePaths || res.filePaths.length === 0) {
      return { ok: false, canceled: true };
    }
    try {
      return await fileTransferService.sendFilesToPeer(targetPeerId, res.filePaths);
    } catch (err) {
      return { ok: false, error: err.message };
    }
  });

  ipcMain.handle('file:send-paths', async (_, { targetPeerId, filePaths }) => {
    if (!fileTransferService) return { ok: false, errorCode: 'ERR_CONNECT_FAILED', error: tMain('ERR_CONNECT_FAILED') };
    try {
      return await fileTransferService.sendFilesToPeer(targetPeerId, filePaths);
    } catch (err) {
      return { ok: false, error: err.message };
    }
  });

  ipcMain.handle('file:list-remote', async (_, { targetPeerId, rootKey, subPath }) => {
    if (!fileTransferService) return { ok: false, errorCode: 'ERR_CONNECT_FAILED', error: tMain('ERR_CONNECT_FAILED') };
    return fileTransferService.listRemoteDirectory(targetPeerId, rootKey, subPath);
  });

  ipcMain.handle('file:pull-remote', async (_, { targetPeerId, rootKey, relPath }) => {
    if (!fileTransferService) return { ok: false, errorCode: 'ERR_CONNECT_FAILED', error: tMain('ERR_CONNECT_FAILED') };
    return fileTransferService.pullRemoteFile(targetPeerId, rootKey, relPath);
  });

  ipcMain.handle('file:show-in-folder', (_, { filePath }) => {
    if (filePath && fs.existsSync(filePath)) {
      shell.showItemInFolder(filePath);
      return { ok: true };
    }
    return { ok: false };
  });
}

function setupDevLiveReload() {
  if (app.isPackaged) return;

  const dockIconPath = path.join(__dirname, '..', '..', 'assets', 'icon-1024.png');
  const applyDockIcon = () => {
    if (process.platform === 'darwin' && app.dock && fs.existsSync(dockIconPath)) {
      try {
        app.dock.setIcon(nativeImage.createFromPath(dockIconPath));
      } catch (_) {}
    }
  };
  applyDockIcon();

  let reloadTimer = null;
  const triggerReload = (changedFile) => {
    if (reloadTimer) clearTimeout(reloadTimer);
    reloadTimer = setTimeout(() => {
      if (changedFile && changedFile.includes('icon')) {
        applyDockIcon();
      }
      if (mainWindow && !mainWindow.isDestroyed()) {
        mainWindow.webContents.reloadIgnoringCache();
      }
    }, 80);
  };

  for (const dir of [
    path.join(__dirname, '..', 'renderer'),
    path.join(__dirname, '..', '..', 'assets')
  ]) {
    if (fs.existsSync(dir)) {
      fs.watch(dir, (_, filename) => triggerReload(filename || ''));
    }
  }
}

app.whenReady().then(async () => {
  app.setName('OneGlass');
  if (process.platform !== 'darwin') {
    Menu.setApplicationMenu(null);
  }
  if (process.platform === 'win32' && nativeTheme) {
    nativeTheme.on('updated', () => {
      if (mainWindow && !mainWindow.isDestroyed() && typeof mainWindow.setTitleBarOverlay === 'function') {
        try {
          mainWindow.setTitleBarOverlay(getWindowsTitleBarOverlay());
        } catch (_) {}
      }
    });
  }
  // Support getDisplayMedia fallback if a platform build prefers it over chromeMediaSource
  session.defaultSession.setDisplayMediaRequestHandler((request, callback) => {
    const buildStreams = (videoSource) => {
      const streams = { video: videoSource };
      if (request.audioRequested && process.platform === 'win32' && pendingAudioLoopbackMode !== 'none') {
        streams.audio = pendingAudioLoopbackMode;
      }
      return streams;
    };

    if (pendingDisplayCaptureSource) {
      callback(buildStreams(pendingDisplayCaptureSource));
    } else {
      desktopCapturer.getSources({ types: ['screen'] }).then((sources) => {
        callback(buildStreams(sources[0]));
      });
    }
  });

  powerSaveId = powerSaveBlocker.start('prevent-display-sleep');
  configStore = new ConfigStore(app.getPath('userData'));
  nativeBridge = new NativeBridge();
  nativeBridge.onAudioPcmPacket = (packetBuf) => {
    sendToMainRenderer('audio:pcm-chunk', packetBuf);
  };
  nativeBridge.onCursorShapeChanged = (shape) => {
    sendToMainRenderer('cursor:local-shape-changed', { shape });
  };
  nativeBridge.start();

  lanHub = new LanHubServer({
    configStore,
    getMonitorsFn: getFormattedMonitors
  });

  fileTransferService = new FileTransferService({
    configStore,
    lanHub,
    getDownloadsDirFn: () => app.getPath('downloads'),
    getRootDirsFn: () => ({
      downloads: app.getPath('downloads'),
      desktop: app.getPath('desktop'),
      documents: app.getPath('documents')
    }),
    onProgress: (info) => sendToMainRenderer('file:transfer-progress', info),
    onReceivedFile: (info) => sendToMainRenderer('file:received', info)
  });
  lanHub.fileHttpHandler = (req, res) => fileTransferService.handleHttpRequest(req, res);

  wireLanHubEvents();
  registerIpcHandlers();
  await lanHub.start();

  createMainWindow();
  setupDevLiveReload();

  // Emergency hotkey on Display Host: Ctrl+Alt+Shift+Q (or Cmd+Alt+Shift+Q) immediately pops/restores host desktop
  globalShortcut.register('CommandOrControl+Alt+Shift+Q', () => {
    if (lanHub) {
      lanHub.popTopExternalFromHost();
    }
  });

  screen.on('display-added', () => lanHub && lanHub.broadcastBeaconNow());
  screen.on('display-removed', () => lanHub && lanHub.broadcastBeaconNow());
  screen.on('display-metrics-changed', () => lanHub && lanHub.broadcastBeaconNow());
});

app.on('activate', () => {
  if (BrowserWindow.getAllWindows().length === 0) {
    createMainWindow();
  setupDevLiveReload();
  }
});

app.on('before-quit', async () => {
  cleanupActiveOutboundSessions();
  globalShortcut.unregisterAll();
  if (powerSaveId !== null && powerSaveBlocker.isStarted(powerSaveId)) {
    powerSaveBlocker.stop(powerSaveId);
  }
  if (lanHub) lanHub.stop();
  if (nativeBridge) await nativeBridge.stop();
});

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') {
    app.quit();
  }
});
