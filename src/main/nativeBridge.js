const { spawn } = require('child_process');
const dgram = require('dgram');
const path = require('path');
const fs = require('fs');
const readline = require('readline');

class NativeBridge {
  constructor() {
    this.proc = null;
    this.reqSeq = 1;
    this.pending = new Map();
    this.readyInfo = null;
    this.virtualDisplayId = null;
    this.isStopping = false;

    this.audioUdpSocket = null;
    this.audioUdpPort = 0;
    this.audioTapActive = false;
    this.onAudioPcmPacket = null;

    this.cursorSuppressed = false;
    this.cursorKeepaliveTimer = null;
    this.onCursorShapeChanged = null;
  }

  _resolveBinaryPath() {
    const binName = process.platform === 'win32' ? 'win-helper.exe' : 'mac-helper';
    const candidates = [
      process.resourcesPath ? path.join(process.resourcesPath, 'bin', binName) : null,
      process.resourcesPath ? path.join(process.resourcesPath, 'native', 'bin', binName) : null,
      path.join(__dirname, '..', '..', 'native', 'bin', binName)
    ].filter(Boolean);

    for (const p of candidates) {
      if (fs.existsSync(p)) return p;
    }
    return null;
  }

  async _ensureAudioUdpSocket() {
    if (this.audioUdpSocket && this.audioUdpPort > 0) {
      return this.audioUdpPort;
    }
    return new Promise((resolve, reject) => {
      const sock = dgram.createSocket('udp4');
      sock.once('error', reject);
      sock.on('message', (msg) => {
        if (this.onAudioPcmPacket && msg.length > 12) {
          this.onAudioPcmPacket(msg);
        }
      });
      sock.bind(0, '127.0.0.1', () => {
        this.audioUdpSocket = sock;
        this.audioUdpPort = sock.address().port;
        resolve(this.audioUdpPort);
      });
    });
  }

  start() {
    if (this.proc) return;
    const binPath = this._resolveBinaryPath();
    if (!binPath) {
      console.warn('[NativeBridge] Helper binary not found for platform:', process.platform);
      return;
    }

    try {
      if (process.platform !== 'win32') {
        try {
          fs.chmodSync(binPath, 0o755);
        } catch (_) {}
      }

      this.proc = spawn(binPath, [], {
        stdio: ['pipe', 'pipe', 'pipe'],
        windowsHide: true
      });

      const rl = readline.createInterface({ input: this.proc.stdout });
      rl.on('line', (line) => {
        if (!line.trim()) return;
        try {
          const msg = JSON.parse(line);
          if (msg.event === 'ready') {
            this.readyInfo = msg;
            return;
          }
          if (msg.event === 'cursor_shape') {
            if (this.onCursorShapeChanged) {
              this.onCursorShapeChanged(msg.shape || 'default');
            }
            return;
          }
          if (msg.id !== undefined && msg.id !== null && this.pending.has(msg.id)) {
            const { resolve, timer } = this.pending.get(msg.id);
            clearTimeout(timer);
            this.pending.delete(msg.id);
            resolve(msg);
          }
        } catch (err) {
          console.error('[NativeBridge] Parse stdout error:', err.message);
        }
      });

      this.proc.stderr.on('data', (chunk) => {
        console.warn('[NativeBridge stderr]', chunk.toString().trim());
      });

      this.proc.on('exit', (code) => {
        this.proc = null;
        this.virtualDisplayId = null;
        this.audioTapActive = false;
        for (const [, { reject, timer }] of this.pending.entries()) {
          clearTimeout(timer);
          reject(new Error(`Native helper exited (${code})`));
        }
        this.pending.clear();

        if (!this.isStopping) {
          setTimeout(() => this.start(), 1200);
        }
      });
    } catch (err) {
      console.error('[NativeBridge] Failed to spawn helper:', err.message);
    }
  }

  call(action, payload = {}, timeoutMs = 5000) {
    if (!this.proc || !this.proc.stdin.writable) {
      this.start();
    }
    if (!this.proc || !this.proc.stdin.writable) {
      return Promise.resolve({ ok: false, error: 'Native helper unavailable' });
    }

    const id = this.reqSeq++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        resolve({ ok: false, error: `Native helper timeout (${action})` });
      }, timeoutMs);

      this.pending.set(id, { resolve, reject, timer });
      const msg = JSON.stringify({ ...payload, id, action }) + '\n';
      this.proc.stdin.write(msg);
    });
  }

  injectInput(payload) {
    if (!this.proc || !this.proc.stdin.writable) return;
    try {
      this.proc.stdin.write(JSON.stringify({ ...payload, action: 'inject_input' }) + '\n');
    } catch (_) {}
  }

  setRemoteCursorSuppressed(suppressed) {
    if (process.platform !== 'win32') return;
    const want = Boolean(suppressed);
    this.cursorSuppressed = want;

    if (this.cursorKeepaliveTimer) {
      clearInterval(this.cursorKeepaliveTimer);
      this.cursorKeepaliveTimer = null;
    }

    if (!this.proc || !this.proc.stdin.writable) {
      if (want) this.start();
    }
    if (this.proc && this.proc.stdin.writable) {
      try {
        this.proc.stdin.write(JSON.stringify({ action: 'set_cursor_hidden', hidden: want }) + '\n');
      } catch (_) {}
    }

    if (want) {
      this.cursorKeepaliveTimer = setInterval(() => {
        if (!this.cursorSuppressed) return;
        if (this.proc && this.proc.stdin.writable) {
          try {
            this.proc.stdin.write('{"action":"cursor_keepalive"}\n');
          } catch (_) {}
        }
      }, 1000);
    }
  }

  async createVirtualDisplay(opts = {}) {
    if (process.platform !== 'darwin') {
      return { ok: false, error: 'Virtual display creation is macOS-specific' };
    }
    const res = await this.call('create_virtual_display', {
      width: opts.width || 2560,
      height: opts.height || 1440,
      refreshRate: 60,
      hiDPI: opts.hiDPI !== false,
      name: opts.name || 'OneGlass Display',
      displayMode: opts.displayMode || 'extend',
      placement: opts.placement || 'right'
    }, 6000);

    if (res && res.ok && res.displayId) {
      this.virtualDisplayId = res.displayId;
    }
    return res;
  }

  async configureVirtualTopology({ displayMode = 'extend', placement = 'right' } = {}) {
    if (process.platform !== 'darwin' || !this.virtualDisplayId) {
      return { ok: false };
    }
    return this.call('configure_virtual_topology', { displayMode, placement }, 3500);
  }

  async destroyVirtualDisplay() {
    if (process.platform !== 'darwin') return { ok: true };
    this.virtualDisplayId = null;
    if (this.audioTapActive) {
      await this.stopAudioTap();
    }
    if (!this.proc) return { ok: true };
    return this.call('destroy_virtual_display', {}, 3000);
  }

  async startAudioTap({ muteLocal = true } = {}) {
    if (process.platform !== 'darwin') {
      return { ok: false, error: 'CoreAudio tap is macOS-specific' };
    }
    try {
      const udpPort = await this._ensureAudioUdpSocket();
      const res = await this.call('start_audio_tap', { udpPort, muteLocal: Boolean(muteLocal) }, 4000);
      this.audioTapActive = Boolean(res && res.ok);
      return res;
    } catch (err) {
      return { ok: false, error: err.message };
    }
  }

  async stopAudioTap() {
    if (process.platform !== 'darwin') return { ok: true };
    this.audioTapActive = false;
    if (!this.proc) return { ok: true };
    return this.call('stop_audio_tap', {}, 2500);
  }

  async checkPermissions() {
    if (process.platform !== 'darwin') {
      return { ok: true, accessibility: true, screenCapture: true };
    }
    return this.call('check_permissions', {}, 2500);
  }

  async requestPermissions(type = 'all') {
    if (process.platform !== 'darwin') {
      return { ok: true, accessibility: true, screenCapture: true };
    }
    return this.call('request_permissions', { type }, 3000);
  }

  async stop() {
    this.isStopping = true;
    if (process.platform === 'win32' && this.cursorSuppressed) {
      this.setRemoteCursorSuppressed(false);
    }
    if (process.platform === 'darwin') {
      try {
        if (this.audioTapActive) await this.stopAudioTap();
        if (this.virtualDisplayId) await this.destroyVirtualDisplay();
      } catch (_) {}
    }
    if (this.audioUdpSocket) {
      try { this.audioUdpSocket.close(); } catch (_) {}
      this.audioUdpSocket = null;
      this.audioUdpPort = 0;
    }
    if (this.proc) {
      try {
        this.proc.stdin.end();
        this.proc.kill();
      } catch (_) {}
      this.proc = null;
    }
  }
}

module.exports = { NativeBridge };
