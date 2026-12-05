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
    // Strictly privacy-desensitized generic device label: never read os.hostname() or OS username
    const suffix = String(crypto.randomInt(10, 99));
    return process.platform === 'win32' ? `Windows PC ${suffix}` : `MacBook ${suffix}`;
  }

  _generatePin() {
    return String(crypto.randomInt(1000, 10000));
  }

  _load() {
    const defaults = {
      schemaVersion: 6,
      deviceId: crypto.randomUUID(),
      deviceName: this._defaultDeviceName(),
      language: 'system', // 'system' | 'zh-Hans' | 'zh-Hant' | 'en' | 'ja'
      onboardingCompleted: process.platform !== 'darwin',
      license: {
        tier: 'trial', // 'trial' | 'pro'
        trialStartedAt: Date.now(),
        trialDays: 14,
        debugOverride: null // 'pro' | 'trial' | 'expired' | null (honored only in DEBUG builds)
      },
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
          license: { ...defaults.license, ...(parsed.license || {}) },
          extendOptions: { ...defaults.extendOptions, ...(parsed.extendOptions || {}) },
          remoteOptions: { ...defaults.remoteOptions, ...(parsed.remoteOptions || {}) },
          trustedPeers: parsed.trustedPeers || {}
        };
        if (!merged.language) {
          merged.language = 'system';
        }
        if (!merged.extendOptions.displayMode) {
          merged.extendOptions.displayMode = process.platform === 'darwin' ? 'extend' : 'mirror';
        }
        if (!merged.extendOptions.placement) {
          merged.extendOptions.placement = 'right';
        }
        if (!parsed.schemaVersion || parsed.schemaVersion < 6) {
          merged.schemaVersion = 6;
          // Grandfather existing installations as permanently unlocked so existing devices never expire
          merged.license = {
            ...merged.license,
            tier: 'pro',
            debugOverride: null
          };
          merged.extendOptions.fps = merged.extendOptions.fps || 120;
          merged.extendOptions.bitrateMbps = merged.extendOptions.bitrateMbps || 35;
          if (merged.extendOptions.playAudioOnDisplay === undefined) {
            merged.extendOptions.playAudioOnDisplay = true;
          }
          merged.remoteOptions.fps = merged.remoteOptions.fps || 120;
          merged.remoteOptions.bitrateMbps = merged.remoteOptions.bitrateMbps || 35;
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

  getEffectiveLicense(isDebugBuild = false) {
    const lic = this.data.license || { tier: 'trial', trialStartedAt: Date.now(), trialDays: 14 };
    if (isDebugBuild && lic.debugOverride) {
      if (lic.debugOverride === 'pro') {
        return { status: 'pro', daysLeft: 0, isProActive: true, debugOverride: 'pro' };
      }
      if (lic.debugOverride === 'trial') {
        return { status: 'trial', daysLeft: 14, isProActive: true, debugOverride: 'trial' };
      }
      if (lic.debugOverride === 'expired') {
        return { status: 'expired', daysLeft: 0, isProActive: false, debugOverride: 'expired' };
      }
    }
    if (lic.tier === 'pro') {
      return { status: 'pro', daysLeft: 0, isProActive: true, debugOverride: null };
    }
    const totalMs = (lic.trialDays || 14) * 86400000;
    const remainMs = (lic.trialStartedAt || Date.now()) + totalMs - Date.now();
    const daysLeft = Math.max(0, Math.ceil(remainMs / 86400000));
    if (daysLeft > 0) {
      return { status: 'trial', daysLeft, isProActive: true, debugOverride: null };
    }
    return { status: 'expired', daysLeft: 0, isProActive: false, debugOverride: null };
  }

  getPublicProfile(isDebugBuild = false) {
    return {
      deviceId: this.data.deviceId,
      deviceName: this.data.deviceName,
      language: this.data.language || 'system',
      onboardingCompleted: Boolean(this.data.onboardingCompleted),
      licenseState: this.getEffectiveLicense(isDebugBuild),
      isDebugBuild: Boolean(isDebugBuild),
      appVersion: '1.1.0',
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
    if (typeof patch.language === 'string') {
      this.data.language = patch.language;
    }
    if (typeof patch.onboardingCompleted === 'boolean') {
      this.data.onboardingCompleted = patch.onboardingCompleted;
    }
    if (patch.license && typeof patch.license === 'object') {
      this.data.license = { ...(this.data.license || {}), ...patch.license };
    }
    if (patch.extendOptions && typeof patch.extendOptions === 'object') {
      this.data.extendOptions = { ...this.data.extendOptions, ...patch.extendOptions };
    }
    if (patch.remoteOptions && typeof patch.remoteOptions === 'object') {
      this.data.remoteOptions = { ...this.data.remoteOptions, ...patch.remoteOptions };
    }
    this.save();
    return this.getPublicProfile(Boolean(patch._isDebugBuild));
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
