const fs = require('fs');
const path = require('path');
const os = require('os');
const crypto = require('crypto');

class ConfigStore {
  constructor(userDataPath) {
    this.filePath = path.join(userDataPath, 'lanscreen-config.json');
    if (!fs.existsSync(this.filePath)) {
      const legacyPath = path.join(path.dirname(userDataPath), 'LanScreen Hub', 'lanscreen-config.json');
      try {
        if (fs.existsSync(legacyPath)) {
          fs.mkdirSync(userDataPath, { recursive: true });
          fs.copyFileSync(legacyPath, this.filePath);
        }
      } catch (_) {}
    }
    this.data = this._load();
  }

  _defaultDeviceName() {
    const raw = os.hostname().replace(/\.local$/i, '').replace(/[-_]+/g, ' ').trim();
    if (raw) return raw;
    return process.platform === 'win32' ? 'Windows Workstation' : 'MacBook';
  }

  _generatePin() {
    return String(crypto.randomInt(1000, 10000));
  }

  _load() {
    const defaults = {
      schemaVersion: 5,
      deviceId: crypto.randomUUID(),
      deviceName: this._defaultDeviceName(),
      // Windows defaults to Display Host since it is permanently wired to the monitor
      isDisplayHost: process.platform === 'win32',
      hostMonitorId: null,
      pinCode: this._generatePin(),
      requirePinPairing: true,
      trustedPeers: {}, // peerId -> { deviceId, deviceName, platform, sharedSecret, pairedAt }
      manualHosts: [],  // list of { ip, port } for corporate AP-isolated networks
      extendOptions: {
        displayMode: process.platform === 'darwin' ? 'extend' : 'mirror',
        placement: 'right',
        width: 2560,
        height: 1440,
        hiDPI: true,
        fps: 120,
        bitrateMbps: 35,
        swapCtrlCmd: true,
        playAudioOnDisplay: true
      },
      remoteOptions: {
        fps: 120,
        bitrateMbps: 35,
        swapCmdCtrl: true,
        streamTargetAudio: true,
        muteTargetSpeakers: true
      }
    };

    try {
      if (fs.existsSync(this.filePath)) {
        const parsed = JSON.parse(fs.readFileSync(this.filePath, 'utf8'));
        const merged = {
          ...defaults,
          ...parsed,
          extendOptions: { ...defaults.extendOptions, ...(parsed.extendOptions || {}) },
          remoteOptions: { ...defaults.remoteOptions, ...(parsed.remoteOptions || {}) },
          trustedPeers: parsed.trustedPeers || {}
        };
        if (!merged.extendOptions.displayMode) {
          merged.extendOptions.displayMode = process.platform === 'darwin' ? 'extend' : 'mirror';
        }
        if (!merged.extendOptions.placement) {
          merged.extendOptions.placement = 'right';
        }
        if (!parsed.schemaVersion || parsed.schemaVersion < 5) {
          merged.schemaVersion = 5;
          merged.extendOptions.fps = merged.extendOptions.fps || 120;
          merged.extendOptions.bitrateMbps = 35;
          if (merged.extendOptions.playAudioOnDisplay === undefined) {
            merged.extendOptions.playAudioOnDisplay = true;
          }
          merged.remoteOptions.fps = merged.remoteOptions.fps || 120;
          merged.remoteOptions.bitrateMbps = 35;
          if (merged.remoteOptions.streamTargetAudio === undefined) {
            merged.remoteOptions.streamTargetAudio = true;
          }
          if (merged.remoteOptions.muteTargetSpeakers === undefined) {
            merged.remoteOptions.muteTargetSpeakers = true;
          }
          this._saveData(merged);
        }
        return merged;
      }
    } catch (err) {
      console.error('[ConfigStore] Failed to load config, using defaults:', err.message);
    }

    this._saveData(defaults);
    return defaults;
  }

  _saveData(data) {
    try {
      fs.mkdirSync(path.dirname(this.filePath), { recursive: true });
      fs.writeFileSync(this.filePath, JSON.stringify(data, null, 2), 'utf8');
    } catch (err) {
      console.error('[ConfigStore] Save failed:', err.message);
    }
  }

  save() {
    this._saveData(this.data);
  }

  getPublicProfile() {
    return {
      deviceId: this.data.deviceId,
      deviceName: this.data.deviceName,
      platform: process.platform,
      arch: process.arch,
      isDisplayHost: this.data.isDisplayHost,
      hostMonitorId: this.data.hostMonitorId,
      pinCode: this.data.pinCode,
      requirePinPairing: this.data.requirePinPairing,
      trustedPeers: Object.values(this.data.trustedPeers).map((p) => ({
        deviceId: p.deviceId,
        deviceName: p.deviceName,
        platform: p.platform,
        pairedAt: p.pairedAt
      })),
      manualHosts: this.data.manualHosts,
      extendOptions: this.data.extendOptions,
      remoteOptions: this.data.remoteOptions
    };
  }

  updateSettings(patch) {
    if (typeof patch.deviceName === 'string' && patch.deviceName.trim()) {
      this.data.deviceName = patch.deviceName.trim().slice(0, 40);
    }
    if (typeof patch.isDisplayHost === 'boolean') {
      this.data.isDisplayHost = patch.isDisplayHost;
    }
    if (patch.hostMonitorId !== undefined) {
      this.data.hostMonitorId = patch.hostMonitorId;
    }
    if (typeof patch.requirePinPairing === 'boolean') {
      this.data.requirePinPairing = patch.requirePinPairing;
    }
    if (patch.extendOptions && typeof patch.extendOptions === 'object') {
      this.data.extendOptions = { ...this.data.extendOptions, ...patch.extendOptions };
    }
    if (patch.remoteOptions && typeof patch.remoteOptions === 'object') {
      this.data.remoteOptions = { ...this.data.remoteOptions, ...patch.remoteOptions };
    }
    this.save();
    return this.getPublicProfile();
  }

  regeneratePin() {
    this.data.pinCode = this._generatePin();
    this.save();
    return this.data.pinCode;
  }

  addTrustedPeer(peerId, info) {
    this.data.trustedPeers[peerId] = {
      deviceId: peerId,
      deviceName: info.deviceName || 'Peer',
      platform: info.platform || 'unknown',
      sharedSecret: info.sharedSecret,
      pairedAt: Date.now()
    };
    this.save();
  }

  removeTrustedPeer(peerId) {
    delete this.data.trustedPeers[peerId];
    this.save();
  }

  getTrustedPeer(peerId) {
    return this.data.trustedPeers[peerId] || null;
  }

  addManualHost(ip, port = 42890) {
    const cleanIp = String(ip || '').trim();
    if (!cleanIp) return;
    if (!this.data.manualHosts.some((h) => h.ip === cleanIp && h.port === Number(port))) {
      this.data.manualHosts.push({ ip: cleanIp, port: Number(port) || 42890 });
      this.save();
    }
  }

  removeManualHost(ip) {
    this.data.manualHosts = this.data.manualHosts.filter((h) => h.ip !== ip);
    this.save();
  }
}

module.exports = { ConfigStore };
