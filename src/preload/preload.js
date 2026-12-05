const { contextBridge, ipcRenderer, webUtils } = require('electron');

function subscribe(channel, fn) {
  const wrapped = (_, data) => fn(data);
  ipcRenderer.on(channel, wrapped);
  return () => ipcRenderer.removeListener(channel, wrapped);
}

contextBridge.exposeInMainWorld('lanHubAPI', {
  platform: process.platform,
  getBootstrap: () => ipcRenderer.invoke('hub:get-bootstrap'),
  updateSettings: (patch) => ipcRenderer.invoke('hub:update-settings', patch),
  openExternal: (url) => ipcRenderer.invoke('hub:open-external', { url }),
  regeneratePin: () => ipcRenderer.invoke('hub:regenerate-pin'),
  removeTrustedPeer: (peerId) => ipcRenderer.invoke('hub:remove-trusted-peer', peerId),
  addManualIp: (ip, port) => ipcRenderer.invoke('hub:add-manual-ip', { ip, port }),
  refreshDiscovery: () => ipcRenderer.invoke('hub:refresh-discovery'),
  checkPermissions: () => ipcRenderer.invoke('hub:check-permissions'),
  requestPermissions: (type) => ipcRenderer.invoke('hub:request-permissions', type),

  pairWithPeer: (peerId, pin) => ipcRenderer.invoke('hub:pair-with-peer', { peerId, pin }),

  joinHostExtend: (hostId, monitorId) => ipcRenderer.invoke('extend:join-host', { hostId, monitorId }),
  prepareVirtualScreen: (opts) => ipcRenderer.invoke('extend:prepare-virtual-screen', opts),
  applyExtendTopology: (displayMode, placement) =>
    ipcRenderer.invoke('extend:apply-topology', { displayMode, placement }),
  leaveHostExtend: (hostId, monitorId) => ipcRenderer.invoke('extend:leave-host', { hostId, monitorId }),

  activateStackMember: (deviceId, monitorId) => ipcRenderer.invoke('stack:activate-member', { deviceId, monitorId }),
  popTopStackMember: (monitorId) => ipcRenderer.invoke('stack:pop-top', { monitorId }),

  requestRemoteControl: (targetPeerId, sessionId, monitorId, streamAudio, muteTargetSpeakers, fps, bitrateMbps) =>
    ipcRenderer.invoke('remote:request-start', {
      targetPeerId,
      sessionId,
      monitorId,
      streamAudio,
      muteTargetSpeakers,
      fps,
      bitrateMbps
    }),
  stopRemoteControl: (targetPeerId, sessionId) =>
    ipcRenderer.invoke('remote:stop', { targetPeerId, sessionId }),
  reconfigureRemoteStream: (targetPeerId, sessionId, fps, bitrateMbps) =>
    ipcRenderer.invoke('remote:reconfig-stream', { targetPeerId, sessionId, fps, bitrateMbps }),
  prepareMonitorCapture: (monitorId, audioLoopbackMode) =>
    ipcRenderer.invoke('capture:prepare-monitor', { monitorId, audioLoopbackMode }),

  startMacAudioTap: (muteLocal = true) =>
    ipcRenderer.invoke('audio:mac-tap-start', { muteLocal }),
  stopMacAudioTap: () => ipcRenderer.invoke('audio:mac-tap-stop'),
  onAudioPcmChunk: (fn) => subscribe('audio:pcm-chunk', fn),

  setRemoteCursorSuppressed: (suppressed) =>
    ipcRenderer.invoke('cursor:set-remote-suppressed', { suppressed }),
  pulseRemoteCursorKeepalive: () => ipcRenderer.send('cursor:pulse-keepalive'),
  onLocalCursorShapeChanged: (fn) => subscribe('cursor:local-shape-changed', fn),

  sendWebRTCSignal: (payload) => ipcRenderer.send('webrtc:send-signal', payload),
  applyLocalInput: (payload) => ipcRenderer.send('input:apply-local', payload),
  sendFallbackInput: (toPeerId, payload) =>
    ipcRenderer.send('input:send-ws-fallback', { toPeerId, payload }),

  setWindowPosture: (mode) => ipcRenderer.invoke('window:set-posture', mode),
  toggleWindowFullscreen: () => ipcRenderer.invoke('window:toggle-fullscreen'),
  onFullscreenChanged: (fn) => subscribe('window:fullscreen-changed', fn),
  writeClipboard: (text) => ipcRenderer.invoke('clipboard:write', text),
  readClipboard: () => ipcRenderer.invoke('clipboard:read'),

  getPathForFile: (file) => {
    try {
      if (webUtils && typeof webUtils.getPathForFile === 'function') {
        const p = webUtils.getPathForFile(file);
        if (p) return p;
      }
    } catch (_) {}
    return (file && file.path) || '';
  },
  pickAndSendFiles: (targetPeerId) =>
    ipcRenderer.invoke('file:pick-and-send', { targetPeerId }),
  sendDroppedFiles: (targetPeerId, filePaths) =>
    ipcRenderer.invoke('file:send-paths', { targetPeerId, filePaths }),
  listRemoteFiles: (targetPeerId, rootKey, subPath) =>
    ipcRenderer.invoke('file:list-remote', { targetPeerId, rootKey, subPath }),
  pullRemoteFile: (targetPeerId, rootKey, relPath) =>
    ipcRenderer.invoke('file:pull-remote', { targetPeerId, rootKey, relPath }),
  showFileInFolder: (filePath) =>
    ipcRenderer.invoke('file:show-in-folder', { filePath }),
  onFileTransferProgress: (fn) => subscribe('file:transfer-progress', fn),
  onFileReceived: (fn) => subscribe('file:received', fn),

  onPeersUpdated: (fn) => subscribe('hub:peers-updated', fn),
  onLocalStackUpdated: (fn) => subscribe('hub:local-stack-updated', fn),
  onHostStackSync: (fn) => subscribe('hub:host-stack-sync', fn),
  onConfigChanged: (fn) => subscribe('hub:config-changed', fn),
  onStageStatus: (fn) => subscribe('hub:stage-status', fn),
  onExtendState: (fn) => subscribe('hub:extend-state', fn),
  onRemoteSessionRequested: (fn) => subscribe('hub:remote-session-requested', fn),
  onRemoteSessionStopped: (fn) => subscribe('hub:remote-session-stopped', fn),
  onRemoteStreamReconfig: (fn) => subscribe('hub:remote-stream-reconfig', fn),
  onPeerDisconnected: (fn) => subscribe('hub:peer-disconnected', fn),
  onWebRTCSignal: (fn) => subscribe('webrtc:signal', fn),

  // Stage fullscreen window events
  notifyStageReady: () => ipcRenderer.send('stage:notify-ready'),
  onStageOwnerChanged: (fn) => subscribe('stage:owner-changed', fn),
  onStageStackUpdated: (fn) => subscribe('stage:stack-updated', fn),
  onStagePeerDisconnected: (fn) => subscribe('stage:peer-disconnected', fn),
  onStageLocaleChanged: (fn) => subscribe('stage:locale-changed', fn)
});
