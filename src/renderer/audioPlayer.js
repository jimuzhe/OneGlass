// Low-latency WebAudio stereo playback helper for LAN display and remote desktop sessions
(function () {
  class LanPcmAudioPlayer {
    constructor() {
      this.ctx = null;
      this.gainNode = null;
      this.muted = false;
      this.nextPlayTime = 0;
    }

    _ensureContext(sampleRate) {
      if (!this.ctx) {
        const AudioCtx = window.AudioContext || window.webkitAudioContext;
        this.ctx = new AudioCtx({
          latencyHint: 'interactive',
          sampleRate: sampleRate || 48000
        });
        this.gainNode = this.ctx.createGain();
        this.gainNode.gain.value = this.muted ? 0 : 1;
        this.gainNode.connect(this.ctx.destination);
      }
      if (this.ctx.state === 'suspended') {
        this.ctx.resume().catch(() => {});
      }
    }

    setMuted(muted) {
      this.muted = Boolean(muted);
      if (this.gainNode && this.ctx) {
        this.gainNode.gain.setValueAtTime(this.muted ? 0 : 1, this.ctx.currentTime);
      }
    }

    playChunk(arrayBuffer) {
      if (this.muted || !arrayBuffer || arrayBuffer.byteLength <= 12) return;
      const view = new DataView(arrayBuffer);
      // Verify 'LSAU' header
      if (
        view.getUint8(0) !== 0x4c ||
        view.getUint8(1) !== 0x53 ||
        view.getUint8(2) !== 0x41 ||
        view.getUint8(3) !== 0x55
      ) {
        return;
      }

      const sampleRate = view.getUint32(4, true) || 48000;
      const channels = view.getUint16(8, true) || 2;
      const frames = view.getUint16(10, true);
      if (!frames || arrayBuffer.byteLength < 12 + frames * channels * 2) return;

      this._ensureContext(sampleRate);

      const audioBuf = this.ctx.createBuffer(channels, frames, sampleRate);
      const ch0 = audioBuf.getChannelData(0);
      const ch1 = channels > 1 ? audioBuf.getChannelData(1) : null;
      const samples = new Int16Array(arrayBuffer, 12, frames * channels);

      if (channels === 2 && ch1) {
        for (let i = 0; i < frames; i++) {
          ch0[i] = samples[i * 2] / 32768.0;
          ch1[i] = samples[i * 2 + 1] / 32768.0;
        }
      } else {
        for (let i = 0; i < frames; i++) {
          ch0[i] = samples[i] / 32768.0;
        }
      }

      const now = this.ctx.currentTime;
      if (this.nextPlayTime < now + 0.005) {
        this.nextPlayTime = now + 0.022;
      } else if (this.nextPlayTime > now + 0.075) {
        this.nextPlayTime = now + 0.025;
      }

      const src = this.ctx.createBufferSource();
      src.buffer = audioBuf;
      src.connect(this.gainNode);
      src.start(this.nextPlayTime);
      this.nextPlayTime += audioBuf.duration;
    }

    close() {
      if (this.ctx) {
        try { this.ctx.close(); } catch (_) {}
        this.ctx = null;
        this.gainNode = null;
      }
    }
  }

  window.LanPcmAudioPlayer = LanPcmAudioPlayer;
})();
