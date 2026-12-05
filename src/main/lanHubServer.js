const dgram = require('dgram');
const os = require('os');
const http = require('http');
const crypto = require('crypto');
const { EventEmitter } = require('events');
const { WebSocketServer, WebSocket } = require('ws');
const { resolveLocale, translate } = require('../shared/i18n');

const DISCOVERY_PORT = 42899;
const MULTICAST_ADDR = '239.255.42.99';
const DEFAULT_WS_PORT = 42890;

function getLocalIPv4Interfaces() {
  const nets = os.networkInterfaces();
  const list = [];
  for (const [name, addrs] of Object.entries(nets)) {
    if (!addrs) continue;
    for (const info of addrs) {
      if (info.family === 'IPv4' && !info.internal) {
        const ipParts = info.address.split('.').map(Number);
        const maskParts = info.netmask.split('.').map(Number);
        const broadcast = ipParts
          .map((octet, idx) => (octet | (~maskParts[idx] & 255)))
          .join('.');
        list.push({ name, address: info.address, netmask: info.netmask, broadcast });
      }
    }
  }
  return list;
}

class LanHubServer extends EventEmitter {
  constructor({ configStore, getMonitorsFn }) {
    super();
    this.configStore = configStore;
    this.getMonitorsFn = getMonitorsFn;

    this.wsServer = null;
    this.httpServer = null;
    this.fileHttpHandler = null;
    this.wsPort = DEFAULT_WS_PORT;
    this.udpSocket = null;
    this.beaconTimer = null;
    this.pruneTimer = null;

    // Discovered LAN devices: deviceId -> peer record
    this.peers = new Map();
    // Connected WebSockets: peerDeviceId -> ws
    this.peerSockets = new Map();
    // Outbound client connections initiated by us: peerDeviceId -> ws
    this.outboundSockets = new Map();

    // Per-monitor ownership stacks: String(monitorId) -> Array of stack entries
    // Bottom item [0] of each monitor stack is always the local host desktop itself
    this.monitorStacks = new Map();
    this._resetHostStack();
  }

  _resolveTargetMonitor(requestedMonitorId) {
    const monitors = this.getMonitorsFn ? this.getMonitorsFn() : [];
    if (requestedMonitorId !== undefined && requestedMonitorId !== null && requestedMonitorId !== '') {
      const exact = monitors.find((m) => String(m.id) === String(requestedMonitorId));
      if (exact) return exact;
    }
    return (
      monitors.find((m) => String(m.id) === String(this.configStore.data.hostMonitorId)) ||
      monitors.find((m) => !m.internal) ||
      monitors[0] ||
      { id: 'default', width: 2560, height: 1440, scaleFactor: 1 }
    );
  }

  _ensureStackForMonitor(monitorId) {
    const target = this._resolveTargetMonitor(monitorId);
    const key = String(target.id);
    const profile = this.configStore.getPublicProfile();
    if (!this.monitorStacks.has(key)) {
      this.monitorStacks.set(key, [
        {
          deviceId: profile.deviceId,
          deviceName: profile.deviceName,
          platform: profile.platform,
          role: 'host-desktop',
          monitorId: target.id,
          joinedAt: Date.now()
        }
      ]);
    } else {
      this.monitorStacks.get(key)[0].deviceName = profile.deviceName;
    }
    return { key, target, stack: this.monitorStacks.get(key) };
  }

  _resetHostStack(specificMonitorId = null) {
    if (specificMonitorId !== null && specificMonitorId !== undefined) {
      this.monitorStacks.delete(String(specificMonitorId));
      this._ensureStackForMonitor(specificMonitorId);
      return;
    }
    this.monitorStacks.clear();
    this._ensureStackForMonitor(null);
  }

  syncHostIdentity() {
    const profile = this.configStore.getPublicProfile();
    for (const stack of this.monitorStacks.values()) {
      if (stack.length > 0) stack[0].deviceName = profile.deviceName;
    }
    this._ensureStackForMonitor(null);
    this.broadcastBeaconNow();
    this._broadcastStackToAll();
  }

  getDisplayStack(monitorId = null) {
    const { stack } = this._ensureStackForMonitor(monitorId);
    return stack.slice();
  }

  getMonitorStacksObject() {
    const monitors = this.getMonitorsFn ? this.getMonitorsFn() : [];
    for (const m of monitors) {
      this._ensureStackForMonitor(m.id);
    }
    const obj = {};
    for (const [k, stack] of this.monitorStacks.entries()) {
      obj[k] = stack.slice();
    }
    return obj;
  }

  getActiveTopOwner(monitorId = null) {
    const stack = this.getDisplayStack(monitorId);
    return stack[stack.length - 1] || stack[0];
  }

  getPeersSnapshot() {
    const out = [];
    for (const peer of this.peers.values()) {
      const trusted = Boolean(this.configStore.getTrustedPeer(peer.deviceId));
      out.push({ ...peer, trusted });
    }
    return out.sort((a, b) => (b.isDisplayHost ? 1 : 0) - (a.isDisplayHost ? 1 : 0));
  }

  async start() {
    await this._startWebSocketServer(DEFAULT_WS_PORT);
    this._startUdpDiscovery();

    this.beaconTimer = setInterval(() => {
      this.broadcastBeaconNow();
      this._probeManualHosts();
      this._probePeerLatencies();
    }, 2200);

    this.pruneTimer = setInterval(() => {
      const now = Date.now();
      let changed = false;
      for (const [id, peer] of this.peers.entries()) {
        const hasLiveWs = this._getOpenSocket(id) !== null;
        if (!hasLiveWs && now - peer.lastSeen > 6500) {
          this.peers.delete(id);
          changed = true;
        }
      }
      if (changed) this.emit('peers-updated', this.getPeersSnapshot());
    }, 2500);

    this.broadcastBeaconNow();
    return { wsPort: this.wsPort };
  }

  async _startWebSocketServer(preferredPort) {
    return new Promise((resolve, reject) => {
      const server = http.createServer((req, res) => {
        if (req.url === '/ping') {
          res.writeHead(200, { 'Content-Type': 'text/plain' });
          res.end('ok');
          return;
        }
        if (req.url === '/info') {
          res.writeHead(200, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify(this._buildBeaconPayload()));
          return;
        }
        if (req.url && req.url.startsWith('/file/') && this.fileHttpHandler) {
          this.fileHttpHandler(req, res);
          return;
        }
        res.writeHead(200);
        res.end('OneGlass Active');
      });

      server.once('error', (err) => {
        if (err.code === 'EADDRINUSE' && preferredPort !== 0) {
          server.close();
          this._startWebSocketServer(0).then(resolve).catch(reject);
          return;
        }
        reject(err);
      });

      server.listen(preferredPort, '0.0.0.0', () => {
        this.httpServer = server;
        this.wsPort = server.address().port;
        this.wsServer = new WebSocketServer({ server });
        this.wsServer.on('connection', (ws, req) => this._handleIncomingSocket(ws, req));
        resolve();
      });
    });
  }

  _startUdpDiscovery() {
    try {
      const sock = dgram.createSocket({ type: 'udp4', reuseAddr: true });
      this.udpSocket = sock;

      sock.on('error', (err) => {
        console.warn('[LanHub] UDP warning:', err.message);
      });

      sock.on('message', (msg, rinfo) => {
        try {
          const data = JSON.parse(msg.toString('utf8'));
          if (data.magic !== 'LANSCREEN_HUB_V1') return;
          if (data.deviceId === this.configStore.data.deviceId) return;
          this._upsertPeerFromBeacon(data, rinfo.address);
        } catch (_) {}
      });

      sock.bind(DISCOVERY_PORT, () => {
        try {
          sock.setBroadcast(true);
          sock.setMulticastTTL(4);
          const ifaces = getLocalIPv4Interfaces();
          for (const iface of ifaces) {
            try {
              sock.addMembership(MULTICAST_ADDR, iface.address);
            } catch (_) {}
          }
        } catch (_) {}
      });
    } catch (err) {
      console.warn('[LanHub] UDP discovery unavailable:', err.message);
    }
  }

  _buildBeaconPayload() {
    const profile = this.configStore.getPublicProfile();
    const ifaces = getLocalIPv4Interfaces();
    return {
      magic: 'LANSCREEN_HUB_V1',
      deviceId: profile.deviceId,
      deviceName: profile.deviceName,
      platform: profile.platform,
      arch: profile.arch,
      wsPort: this.wsPort,
      addresses: ifaces.map((i) => i.address),
      isDisplayHost: profile.isDisplayHost,
      requirePinPairing: profile.requirePinPairing,
      monitors: this.getMonitorsFn ? this.getMonitorsFn() : [],
      displayStack: profile.isDisplayHost ? this.getDisplayStack() : [],
      monitorStacks: profile.isDisplayHost ? this.getMonitorStacksObject() : {},
      ts: Date.now()
    };
  }

  broadcastBeaconNow() {
    if (!this.udpSocket) return;
    const payload = Buffer.from(JSON.stringify(this._buildBeaconPayload()), 'utf8');
    const targets = new Set([MULTICAST_ADDR, '255.255.255.255']);
    for (const iface of getLocalIPv4Interfaces()) {
      if (iface.broadcast) targets.add(iface.broadcast);
    }
    for (const addr of targets) {
      try {
        this.udpSocket.send(payload, 0, payload.length, DISCOVERY_PORT, addr);
      } catch (_) {}
    }
  }

  _upsertPeerFromBeacon(data, sourceIp) {
    const prev = this.peers.get(data.deviceId);
    const chosenIp = sourceIp || (data.addresses && data.addresses[0]) || (prev && prev.ip);
    const record = {
      deviceId: data.deviceId,
      deviceName: data.deviceName,
      platform: data.platform,
      arch: data.arch,
      ip: chosenIp,
      addresses: data.addresses || [chosenIp].filter(Boolean),
      wsPort: data.wsPort || DEFAULT_WS_PORT,
      isDisplayHost: Boolean(data.isDisplayHost),
      requirePinPairing: Boolean(data.requirePinPairing),
      monitors: data.monitors || [],
      displayStack: data.displayStack || [],
      monitorStacks: data.monitorStacks || {},
      latencyMs: prev && typeof prev.latencyMs === 'number' ? prev.latencyMs : null,
      lastSeen: Date.now()
    };
    this.peers.set(data.deviceId, record);
    if (record.latencyMs === null && record.ip) {
      this._measureSinglePeerRtt(record);
    }
    this.emit('peers-updated', this.getPeersSnapshot());
  }

  _measureSinglePeerRtt(peer) {
    if (!peer || !peer.ip || !peer.wsPort) return;
    const t0 = process.hrtime.bigint();
    const req = http.get(`http://${peer.ip}:${peer.wsPort}/ping`, { timeout: 1500 }, (res) => {
      res.resume();
      res.on('end', () => {
        const dtMs = Number(process.hrtime.bigint() - t0) / 1e6;
        const cur = this.peers.get(peer.deviceId);
        if (cur) {
          cur.latencyMs = Number(dtMs.toFixed(1));
          this.emit('peers-updated', this.getPeersSnapshot());
        }
      });
    });
    req.on('error', () => {});
    req.on('timeout', () => req.destroy());
  }

  _probePeerLatencies() {
    for (const peer of this.peers.values()) {
      this._measureSinglePeerRtt(peer);
    }
  }

  async addManualPeerByIp(ip, port = DEFAULT_WS_PORT) {
    const cleanIp = String(ip || '').trim();
    const cleanPort = Number(port) || DEFAULT_WS_PORT;
    if (!cleanIp) return { ok: false, error: 'Invalid IP address' };

    return new Promise((resolve) => {
      const req = http.get(`http://${cleanIp}:${cleanPort}/info`, { timeout: 3000 }, (res) => {
        let body = '';
        res.on('data', (c) => { body += c; });
        res.on('end', () => {
          try {
            const data = JSON.parse(body);
            if (data && data.deviceId && data.deviceId !== this.configStore.data.deviceId) {
              this.configStore.addManualHost(cleanIp, cleanPort);
              this._upsertPeerFromBeacon(data, cleanIp);
              resolve({ ok: true, peer: this.peers.get(data.deviceId) });
              return;
            }
            resolve({ ok: false, error: 'Target is self or unrecognized' });
          } catch (e) {
            resolve({ ok: false, error: 'Invalid response from target' });
          }
        });
      });
      req.on('error', (err) => resolve({ ok: false, error: err.message }));
      req.on('timeout', () => {
        req.destroy();
        resolve({ ok: false, error: 'Connection timed out' });
      });
    });
  }

  _probeManualHosts() {
    for (const h of this.configStore.data.manualHosts || []) {
      this.addManualPeerByIp(h.ip, h.port).catch(() => {});
    }
  }

  _getOpenSocket(peerId) {
    const s1 = this.peerSockets.get(peerId);
    if (s1 && s1.readyState === WebSocket.OPEN) return s1;
    const s2 = this.outboundSockets.get(peerId);
    if (s2 && s2.readyState === WebSocket.OPEN) return s2;
    return null;
  }

  async ensureConnectedSocket(peerId) {
    const existing = this._getOpenSocket(peerId);
    if (existing) return existing;

    const peer = this.peers.get(peerId);
    if (!peer || !peer.ip) {
      throw new Error('Device is offline or unreachable on LAN');
    }

    return new Promise((resolve, reject) => {
      const url = `ws://${peer.ip}:${peer.wsPort}`;
      const ws = new WebSocket(url);
      const timer = setTimeout(() => {
        ws.terminate();
        reject(new Error('WebSocket connection timeout'));
      }, 4000);

      ws.once('open', () => {
        clearTimeout(timer);
        this._attachSocketHandlers(ws, peer.ip, true);
        this._sendHello(ws, peerId);
        this.outboundSockets.set(peerId, ws);
        resolve(ws);
      });

      ws.once('error', (err) => {
        clearTimeout(timer);
        reject(err);
      });
    });
  }

  _sendHello(ws, targetPeerId) {
    const profile = this.configStore.getPublicProfile();
    const trusted = targetPeerId ? this.configStore.getTrustedPeer(targetPeerId) : null;
    const ts = Date.now();
    let proof = null;
    if (trusted && trusted.sharedSecret) {
      proof = crypto
        .createHmac('sha256', trusted.sharedSecret)
        .update(`${profile.deviceId}:${ts}`)
        .digest('hex');
    }
    this._sendWs(ws, {
      type: 'hello',
      deviceId: profile.deviceId,
      deviceName: profile.deviceName,
      platform: profile.platform,
      wsPort: this.wsPort,
      ts,
      proof,
      beacon: this._buildBeaconPayload()
    });
  }

  _handleIncomingSocket(ws, req) {
    const remoteIp = (req.socket.remoteAddress || '').replace(/^::ffff:/, '');
    this._attachSocketHandlers(ws, remoteIp, false);
    this._sendHello(ws, null);
  }

  _attachSocketHandlers(ws, remoteIp, isOutbound) {
    ws._remoteIp = remoteIp;
    ws._peerId = null;
    ws._authenticated = false;

    ws.on('message', (raw) => {
      try {
        const msg = JSON.parse(raw.toString('utf8'));
        this._onSocketMessage(ws, msg);
      } catch (err) {
        console.warn('[LanHub] Malformed WS message:', err.message);
      }
    });

    ws.on('close', () => {
      const pid = ws._peerId;
      if (!pid) return;
      if (this.peerSockets.get(pid) === ws) this.peerSockets.delete(pid);
      if (this.outboundSockets.get(pid) === ws) this.outboundSockets.delete(pid);

      // If no remaining socket to that peer, clean up its display stack entry on Host
      if (!this._getOpenSocket(pid)) {
        this._removePeerFromDisplayStack(pid, 'disconnected');
        this.emit('peer-disconnected', { peerId: pid });
      }
    });

    ws.on('error', () => {});
  }

  _sendWs(ws, obj) {
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(JSON.stringify(obj));
    }
  }

  sendToPeer(peerId, obj) {
    const ws = this._getOpenSocket(peerId);
    if (ws) {
      this._sendWs(ws, obj);
      return true;
    }
    return false;
  }

  _isSocketAuthorized(ws) {
    if (!this.configStore.data.requirePinPairing) return true;
    if (ws._authenticated) return true;
    if (ws._peerId && this.configStore.getTrustedPeer(ws._peerId)) {
      return true;
    }
    return false;
  }

  _onSocketMessage(ws, msg) {
    switch (msg.type) {
      case 'hello': {
        ws._peerId = msg.deviceId;
        this.peerSockets.set(msg.deviceId, ws);
        if (msg.beacon) {
          this._upsertPeerFromBeacon(msg.beacon, ws._remoteIp);
        }

        const trusted = this.configStore.getTrustedPeer(msg.deviceId);
        if (trusted && trusted.sharedSecret && msg.proof) {
          const expected = crypto
            .createHmac('sha256', trusted.sharedSecret)
            .update(`${msg.deviceId}:${msg.ts}`)
            .digest('hex');
          if (expected === msg.proof) {
            ws._authenticated = true;
          }
        } else if (!this.configStore.data.requirePinPairing) {
          ws._authenticated = true;
        }

        // Reply with auth ack so the peer knows trust status immediately
        this._sendWs(ws, {
          type: 'hello_ack',
          deviceId: this.configStore.data.deviceId,
          trusted: this._isSocketAuthorized(ws),
          requirePinPairing: this.configStore.data.requirePinPairing,
          displayStack: this.getDisplayStack()
        });
        break;
      }

      case 'hello_ack': {
        ws._peerId = msg.deviceId;
        ws._authenticated = Boolean(msg.trusted);
        break;
      }

      case 'pair_request': {
        const pin = String(msg.pin || '').trim();
        const myPin = String(this.configStore.data.pinCode);
        if (pin !== myPin) {
          const loc = resolveLocale(this.configStore.data.language);
          this._sendWs(ws, {
            type: 'pair_result',
            ok: false,
            requestId: msg.requestId,
            errorCode: 'ERR_INVALID_PIN',
            error: translate(loc, 'ERR_INVALID_PIN')
          });
          return;
        }
        const sharedSecret = crypto.randomBytes(32).toString('hex');
        const peerId = ws._peerId || msg.deviceId;
        this.configStore.addTrustedPeer(peerId, {
          deviceName: msg.deviceName || 'Peer',
          platform: msg.platform || 'unknown',
          sharedSecret
        });
        ws._authenticated = true;

        const myProfile = this.configStore.getPublicProfile();
        this._sendWs(ws, {
          type: 'pair_result',
          ok: true,
          requestId: msg.requestId,
          sharedSecret,
          hostDeviceId: myProfile.deviceId,
          hostDeviceName: myProfile.deviceName,
          hostPlatform: myProfile.platform
        });
        this.emit('peers-updated', this.getPeersSnapshot());
        this.emit('config-changed', this.configStore.getPublicProfile());
        break;
      }

      case 'pair_result': {
        this.emit('pair-result', msg);
        break;
      }

      // Extended Display Stack Requests (Client -> Display Host)
      case 'extend_join': {
        if (!this._isSocketAuthorized(ws)) {
          this._sendWs(ws, { type: 'auth_required', reason: 'extend_join' });
          return;
        }
        if (!this.configStore.data.isDisplayHost) {
          const loc = resolveLocale(this.configStore.data.language);
          this._sendWs(ws, {
            type: 'extend_rejected',
            errorCode: 'ERR_NOT_DISPLAY_HOST',
            error: translate(loc, 'ERR_NOT_DISPLAY_HOST')
          });
          return;
        }
        const peerId = ws._peerId;
        const peerInfo = this.peers.get(peerId) || {};
        this._pushPeerToDisplayStack({
          deviceId: peerId,
          deviceName: msg.deviceName || peerInfo.deviceName || 'MacBook',
          platform: msg.platform || peerInfo.platform || 'darwin',
          role: 'extend',
          monitorId: msg.monitorId !== undefined ? msg.monitorId : null,
          joinedAt: Date.now()
        });
        break;
      }

      case 'extend_leave': {
        const peerId = ws._peerId || msg.deviceId;
        this._removePeerFromDisplayStack(peerId, 'user-exit', msg.monitorId);
        break;
      }

      // Remote Desktop Control Requests (Controller -> Target Machine)
      case 'remote_start': {
        if (!this._isSocketAuthorized(ws)) {
          this._sendWs(ws, { type: 'auth_required', reason: 'remote_start' });
          return;
        }
        this.emit('remote-session-requested', {
          controllerId: ws._peerId,
          controllerName: msg.deviceName || 'Remote Mac',
          sessionId: msg.sessionId,
          monitorId: msg.monitorId || null,
          fps: Number(msg.fps) || 120,
          bitrateMbps: Number(msg.bitrateMbps) || 60,
          streamAudio: msg.streamAudio !== false,
          muteTargetSpeakers: msg.muteTargetSpeakers !== false
        });
        break;
      }

      case 'remote_stop': {
        this.emit('remote-session-stopped', {
          peerId: ws._peerId,
          sessionId: msg.sessionId
        });
        break;
      }

      case 'stream_reconfig': {
        if (!this._isSocketAuthorized(ws)) return;
        this.emit('remote-stream-reconfig', {
          peerId: ws._peerId,
          sessionId: msg.sessionId,
          fps: Number(msg.fps) || 120,
          bitrateMbps: Number(msg.bitrateMbps) || 60
        });
        break;
      }

      // WebRTC Signaling Relay (Offer / Answer / ICE Candidate)
      case 'webrtc_signal': {
        this.emit('webrtc-signal', {
          fromPeerId: ws._peerId,
          ...msg
        });
        break;
      }

      // Display Stack Update Broadcast (Host -> Clients)
      case 'stack_sync': {
        const peer = this.peers.get(ws._peerId);
        if (peer) {
          peer.displayStack = msg.displayStack || [];
          if (msg.monitorStacks) peer.monitorStacks = msg.monitorStacks;
          this.emit('peers-updated', this.getPeersSnapshot());
        }
        this.emit('host-stack-sync', {
          hostId: ws._peerId,
          displayStack: msg.displayStack || [],
          monitorStacks: msg.monitorStacks || {}
        });
        break;
      }

      case 'extend_state': {
        this.emit('extend-state-changed', {
          hostId: ws._peerId,
          ...msg
        });
        break;
      }

      // Fallback low-latency input event over WS when DataChannel is still opening
      case 'pointer_event': {
        if (!this._isSocketAuthorized(ws)) return;
        this.emit('remote-pointer-event', {
          fromPeerId: ws._peerId,
          payload: msg.payload
        });
        break;
      }
    }
  }

  _pushPeerToDisplayStack(entry) {
    // If this peer was occupying another monitor on this host, release that old monitor first
    for (const [mKey, existingStack] of this.monitorStacks.entries()) {
      const targetCheck = this._resolveTargetMonitor(entry.monitorId);
      if (mKey !== String(targetCheck.id) && existingStack.some((x, i) => i > 0 && x.deviceId === entry.deviceId)) {
        this._removePeerFromDisplayStack(entry.deviceId, 'switched-monitor', mKey);
      }
    }

    const { key, target: targetMonitor, stack } = this._ensureStackForMonitor(entry.monitorId);
    entry.monitorId = targetMonitor.id;
    const prevTop = stack[stack.length - 1] || stack[0];

    const filtered = stack.filter((item, idx) => idx === 0 || item.deviceId !== entry.deviceId);
    filtered.push(entry);
    this.monitorStacks.set(key, filtered);

    if (prevTop && prevTop.role === 'extend' && prevTop.deviceId !== entry.deviceId) {
      this.sendToPeer(prevTop.deviceId, {
        type: 'extend_state',
        status: 'parked',
        monitorId: targetMonitor.id,
        displayStack: filtered.slice(),
        monitorStacks: this.getMonitorStacksObject()
      });
    }

    this.emit('host-stage-activate', {
      monitorId: targetMonitor.id,
      owner: entry,
      monitor: targetMonitor,
      displayStack: filtered.slice()
    });

    this.sendToPeer(entry.deviceId, {
      type: 'extend_state',
      status: 'active',
      monitorId: targetMonitor.id,
      hostMonitor: targetMonitor,
      displayStack: filtered.slice(),
      monitorStacks: this.getMonitorStacksObject()
    });

    this._broadcastStackToAll();
    this.broadcastBeaconNow();
  }

  _removePeerFromDisplayStack(peerId, reason = 'exit', specificMonitorId = null) {
    let anyChanged = false;
    const keysToCheck =
      specificMonitorId !== null && specificMonitorId !== undefined
        ? [String(specificMonitorId)]
        : [...this.monitorStacks.keys()];

    for (const key of keysToCheck) {
      const stack = this.monitorStacks.get(key);
      if (!stack) continue;
      const beforeLen = stack.length;
      const topBefore = stack[stack.length - 1] || stack[0];
      const wasTop = topBefore.deviceId === peerId;

      const nextStack = stack.filter((item, idx) => idx === 0 || item.deviceId !== peerId);
      if (nextStack.length === beforeLen) continue;

      anyChanged = true;
      this.monitorStacks.set(key, nextStack);
      const targetMonitor = this._resolveTargetMonitor(key);

      if (reason !== 'switched-monitor') {
        this.sendToPeer(peerId, {
          type: 'extend_state',
          status: 'released',
          reason,
          monitorId: targetMonitor.id,
          displayStack: nextStack.slice(),
          monitorStacks: this.getMonitorStacksObject()
        });
      }

      if (wasTop) {
        const nextTop = nextStack[nextStack.length - 1] || nextStack[0];
        if (nextTop.role === 'extend') {
          this.emit('host-stage-activate', {
            monitorId: targetMonitor.id,
            owner: nextTop,
            monitor: targetMonitor,
            displayStack: nextStack.slice()
          });

          this.sendToPeer(nextTop.deviceId, {
            type: 'extend_state',
            status: 'active',
            monitorId: targetMonitor.id,
            hostMonitor: targetMonitor,
            displayStack: nextStack.slice(),
            monitorStacks: this.getMonitorStacksObject()
          });
        } else {
          this.emit('host-stage-restore-local', {
            monitorId: targetMonitor.id,
            displayStack: nextStack.slice()
          });
        }
      }
    }

    if (anyChanged) {
      this._broadcastStackToAll();
      this.broadcastBeaconNow();
    }
  }

  activateStackMemberOnHost(deviceId, monitorId = null) {
    if (deviceId === this.configStore.data.deviceId) {
      const keys =
        monitorId !== null && monitorId !== undefined
          ? [String(monitorId)]
          : [...this.monitorStacks.keys()];
      for (const k of keys) {
        const stack = this.monitorStacks.get(k) || [];
        const externals = stack.slice(1);
        this._resetHostStack(k);
        for (const ext of externals) {
          this.sendToPeer(ext.deviceId, {
            type: 'extend_state',
            status: 'released',
            reason: 'host-restored',
            monitorId: k,
            displayStack: this.getDisplayStack(k),
            monitorStacks: this.getMonitorStacksObject()
          });
        }
        this.emit('host-stage-restore-local', {
          monitorId: k,
          displayStack: this.getDisplayStack(k)
        });
      }
      this._broadcastStackToAll();
      this.broadcastBeaconNow();
      return;
    }

    for (const [k, stack] of this.monitorStacks.entries()) {
      if (monitorId !== null && monitorId !== undefined && String(monitorId) !== k) continue;
      const found = stack.find((item) => item.deviceId === deviceId);
      if (found && found.role === 'extend') {
        this._pushPeerToDisplayStack(found);
        return;
      }
    }
  }

  popTopExternalFromHost(monitorId = null) {
    if (monitorId !== null && monitorId !== undefined) {
      const top = this.getActiveTopOwner(monitorId);
      if (top && top.role === 'extend') {
        this._removePeerFromDisplayStack(top.deviceId, 'host-pop', monitorId);
      }
      return;
    }
    // Pop from any occupied monitor stack
    for (const [k, stack] of this.monitorStacks.entries()) {
      const top = stack[stack.length - 1];
      if (top && top.role === 'extend') {
        this._removePeerFromDisplayStack(top.deviceId, 'host-pop', k);
        return;
      }
    }
  }

  _broadcastStackToAll() {
    const stack = this.getDisplayStack();
    const monitorStacks = this.getMonitorStacksObject();
    this.emit('local-stack-updated', { displayStack: stack, monitorStacks });
    const allIds = new Set([...this.peerSockets.keys(), ...this.outboundSockets.keys()]);
    for (const id of allIds) {
      this.sendToPeer(id, {
        type: 'stack_sync',
        displayStack: stack,
        monitorStacks
      });
    }
  }

  stop() {
    if (this.beaconTimer) clearInterval(this.beaconTimer);
    if (this.pruneTimer) clearInterval(this.pruneTimer);
    for (const ws of this.outboundSockets.values()) {
      try { ws.terminate(); } catch (_) {}
    }
    this.outboundSockets.clear();
    for (const ws of this.peerSockets.values()) {
      try { ws.terminate(); } catch (_) {}
    }
    this.peerSockets.clear();
    try {
      if (this.udpSocket) this.udpSocket.close();
    } catch (_) {}
    try {
      if (this.wsServer) this.wsServer.close();
      if (this.httpServer) this.httpServer.close();
    } catch (_) {}
  }
}

module.exports = { LanHubServer, getLocalIPv4Interfaces };
