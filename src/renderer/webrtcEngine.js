// High-Refresh Low-Latency LAN WebRTC Engine
// - Modern getDisplayMedia (WGC on Windows / ScreenCaptureKit on macOS)
// - Dual DataChannels: Unordered 0-retransmit UDP channel for mousemove + Reliable channel for clicks/keys
// - Maintain-framerate congestion profile without Wi-Fi bufferbloat min-bitrate floor
(function () {
  function boostVideoSdpBitrate(sdp, bitrateMbps) {
    // Negotiate 140 Mbps SDP ceiling so live RTCRtpSender.setParameters() can adjust
    // between 15M / 30M / 60M / 100M on the fly with zero SDP renegotiation,
    // while starting gently (~12 Mbps) and omitting min-bitrate so Wi-Fi AP queues never bloat!
    const targetKbps = Math.max(10000, Math.round((bitrateMbps || 30) * 1000));
    const sdpCeilingKbps = Math.max(140000, targetKbps);
    const startKbps = Math.min(12000, Math.round(targetKbps * 0.45));

    const lines = sdp.split('\r\n');
    const out = [];
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      out.push(line);
      if (line.startsWith('m=video')) {
        out.push(`b=AS:${sdpCeilingKbps}`);
      } else if (line.startsWith('a=fmtp:111 ') && !line.includes('sprop-stereo')) {
        out[out.length - 1] = `${line};stereo=1;sprop-stereo=1;maxaveragebitrate=160000;usedtx=0`;
      } else if (line.startsWith('a=fmtp:') && !line.startsWith('a=fmtp:111 ') && !line.includes('x-google-max-bitrate')) {
        out[out.length - 1] = `${line};x-google-start-bitrate=${startKbps};x-google-max-bitrate=${sdpCeilingKbps}`;
      }
    }
    return out.join('\r\n');
  }

  function evaluateConnectionGrade(rttMs, lossPct) {
    if (lossPct >= 2.0 || rttMs >= 45) {
      return { level: 'fair', labelKey: 'netFair' };
    }
    if (lossPct >= 0.4 || rttMs >= 16) {
      return { level: 'good', labelKey: 'netGood' };
    }
    return { level: 'excellent', labelKey: 'netExcellent' };
  }

  async function captureDesktopStream({ sourceId, width = 2560, height = 1440, fps = 120, includeAudio = false }) {
    const videoConstraints = {
      cursor: 'never',
      width: { ideal: width, max: width },
      height: { ideal: height, max: height },
      frameRate: { ideal: fps, max: fps }
    };
    if (includeAudio) {
      try {
        return await navigator.mediaDevices.getDisplayMedia({
          audio: true,
          video: videoConstraints
        });
      } catch (audioErr) {
        console.warn('[WebRTCEngine] Display audio unavailable, retrying video-only:', audioErr.message);
      }
    }
    try {
      return await navigator.mediaDevices.getDisplayMedia({
        audio: false,
        video: videoConstraints
      });
    } catch (err) {
      console.warn('[WebRTCEngine] getDisplayMedia fallback to chromeMediaSource:', err.message);
      return navigator.mediaDevices.getUserMedia({
        audio: false,
        video: {
          mandatory: {
            chromeMediaSource: 'desktop',
            chromeMediaSourceId: sourceId,
            minWidth: Math.min(1280, width),
            maxWidth: width,
            minHeight: Math.min(720, height),
            maxHeight: height,
            minFrameRate: Math.min(60, fps),
            maxFrameRate: fps
          }
        }
      });
    }
  }

  // MUST use RTCRtpReceiver.getCapabilities('video')! Passing RTCRtpSender.getCapabilities
  // includes send-only H264 640034 which causes setCodecPreferences() to throw InvalidModificationError
  // and silently fall back to single-thread VP8 (~6 FPS at 2K)!
  // With RTCRtpReceiver.getCapabilities, VP9 profile-0 negotiates cleanly at ~114 FPS (6.8ms/frame) at 2560x1440!
  function preferHardwareCodecs(transceiver) {
    try {
      if (!RTCRtpReceiver.getCapabilities || !transceiver.setCodecPreferences) return;
      const caps = RTCRtpReceiver.getCapabilities('video');
      if (!caps || !caps.codecs) return;
      const vp9Profile0 = [];
      const h264Packet1 = [];
      const rest = [];

      for (const c of caps.codecs) {
        const mime = (c.mimeType || '').toLowerCase();
        const fmtp = (c.sdpFmtpLine || '').toLowerCase();
        if (mime === 'video/vp9' && (!fmtp || fmtp.includes('profile-id=0'))) {
          vp9Profile0.push(c);
        } else if (
          mime === 'video/h264' &&
          fmtp.includes('packetization-mode=1') &&
          (fmtp.includes('42e01f') || fmtp.includes('4d001f'))
        ) {
          h264Packet1.push(c);
        } else {
          rest.push(c);
        }
      }

      const ordered = [...vp9Profile0, ...h264Packet1, ...rest];
      if (ordered.length > 0) {
        transceiver.setCodecPreferences(ordered);
      }
    } catch (err) {
      console.warn('[WebRTCEngine] setCodecPreferences warning:', err.message);
    }
  }

  class LanStreamSender {
    constructor({
      sessionId,
      sessionKind,
      toPeerId,
      targetContext,
      targetMonitorId = null,
      sourceId,
      width = 2560,
      height = 1440,
      fps = 120,
      bitrateMbps = 25,
      includeNativeAudio = false,
      onInputMessage,
      onStats,
      onStateChange
    }) {
      this.sessionId = sessionId;
      this.sessionKind = sessionKind;
      this.toPeerId = toPeerId;
      this.targetContext = targetContext || 'main';
      this.targetMonitorId = targetMonitorId;
      this.sourceId = sourceId;
      this.width = width;
      this.height = height;
      this.fps = fps;
      this.bitrateMbps = bitrateMbps;
      this.includeNativeAudio = Boolean(includeNativeAudio);
      this.onInputMessage = onInputMessage;
      this.onStats = onStats;
      this.onStateChange = onStateChange;

      this.pc = null;
      this.stream = null;
      this.videoTrack = null;
      this.videoSender = null;
      this.dataChannel = null;
      this.mouseChannel = null;
      this.pcmAudioChannel = null;
      this.statsTimer = null;
      this.paused = false;
    }

    async start() {
      this.stream = await captureDesktopStream({
        sourceId: this.sourceId,
        width: this.width,
        height: this.height,
        fps: this.fps,
        includeAudio: this.includeNativeAudio
      });

      const videoTrack = this.stream.getVideoTracks()[0];
      this.videoTrack = videoTrack;

      this.pc = new RTCPeerConnection({ iceServers: [] });

      const onChannelMsg = (ev) => {
        if (!this.onInputMessage) return;
        try {
          this.onInputMessage(JSON.parse(ev.data));
        } catch (_) {}
      };

      // Reliable ordered channel for clicks, wheel, keyboard, clipboard
      this.dataChannel = this.pc.createDataChannel('input', { ordered: true });
      this.dataChannel.onmessage = onChannelMsg;

      // Unordered zero-retransmit UDP-like channel for mousemove (prevents head-of-line stutter on Wi-Fi)
      this.mouseChannel = this.pc.createDataChannel('mouse', {
        ordered: false,
        maxRetransmits: 0
      });
      this.mouseChannel.onmessage = onChannelMsg;

      this.pcmAudioChannel = this.pc.createDataChannel('pcm-audio', {
        ordered: false,
        maxRetransmits: 0
      });
      this.pcmAudioChannel.binaryType = 'arraybuffer';

      // CRITICAL: Keep Audio and Video in SEPARATE MediaStream instances (different msid)!
      // If they share one MediaStream ID, Chromium's RtpStreamsSynchronizer forces A/V lip-sync,
      // which disables playoutDelayHint=0 and stalls video frames whenever Windows audio is silent!
      const audioTracks = this.stream.getAudioTracks();
      if (audioTracks.length > 0) {
        const isolatedAudioStream = new MediaStream([audioTracks[0]]);
        this.pc.addTrack(audioTracks[0], isolatedAudioStream);
      }

      const isolatedVideoStream = new MediaStream([videoTrack]);
      const transceiver = this.pc.addTransceiver(videoTrack, {
        direction: 'sendonly',
        streams: [isolatedVideoStream]
      });
      preferHardwareCodecs(transceiver);

      const sender = transceiver.sender;
      this.videoSender = sender;
      try {
        const params = sender.getParameters();
        // Lock 1:1 native pixel resolution on LAN so WebRTC never downscales crisp 2K/4K UI text
        params.degradationPreference = 'maintain-resolution';
        if (!params.encodings || params.encodings.length === 0) {
          params.encodings = [{}];
        }
        params.encodings[0].maxBitrate = (this.bitrateMbps || 60) * 1_000_000;
        params.encodings[0].maxFramerate = this.fps;
        params.encodings[0].scaleResolutionDownBy = 1.0;
        params.encodings[0].priority = 'high';
        params.encodings[0].networkPriority = 'high';
        await sender.setParameters(params);
      } catch (_) {}

      this.pc.onicecandidate = (ev) => {
        if (ev.candidate) {
          window.lanHubAPI.sendWebRTCSignal({
            toPeerId: this.toPeerId,
            targetContext: this.targetContext,
            targetMonitorId: this.targetMonitorId,
            sessionId: this.sessionId,
            sessionKind: this.sessionKind,
            signalType: 'candidate',
            candidate: ev.candidate.toJSON()
          });
        }
      };

      this.pc.onconnectionstatechange = () => {
        if (this.onStateChange && this.pc) {
          this.onStateChange(this.pc.connectionState);
        }
      };

      const offer = await this.pc.createOffer();
      offer.sdp = boostVideoSdpBitrate(offer.sdp, this.bitrateMbps);
      await this.pc.setLocalDescription(offer);

      window.lanHubAPI.sendWebRTCSignal({
        toPeerId: this.toPeerId,
        targetContext: this.targetContext,
        targetMonitorId: this.targetMonitorId,
        sessionId: this.sessionId,
        sessionKind: this.sessionKind,
        signalType: 'offer',
        sdp: { type: offer.type, sdp: offer.sdp }
      });

      this._startStatsLoop();
    }

    async handleSignal(sig) {
      if (!this.pc || sig.sessionId !== this.sessionId) return;
      if (sig.signalType === 'answer' && sig.sdp) {
        await this.pc.setRemoteDescription(new RTCSessionDescription(sig.sdp));
      } else if (sig.signalType === 'candidate' && sig.candidate) {
        try {
          await this.pc.addIceCandidate(new RTCIceCandidate(sig.candidate));
        } catch (_) {}
      }
    }

    async applyLiveQuality({ fps, bitrateMbps }) {
      if (fps) this.fps = Number(fps) || this.fps;
      if (bitrateMbps) this.bitrateMbps = Number(bitrateMbps) || this.bitrateMbps;

      if (this.videoTrack && typeof this.videoTrack.applyConstraints === 'function') {
        try {
          await this.videoTrack.applyConstraints({
            frameRate: { ideal: this.fps, max: this.fps }
          });
        } catch (_) {}
      }

      if (this.videoSender) {
        try {
          const params = this.videoSender.getParameters();
          params.degradationPreference = 'maintain-resolution';
          if (!params.encodings || params.encodings.length === 0) {
            params.encodings = [{}];
          }
          params.encodings[0].maxBitrate = this.bitrateMbps * 1_000_000;
          params.encodings[0].maxFramerate = this.fps;
          params.encodings[0].scaleResolutionDownBy = 1.0;
          await this.videoSender.setParameters(params);
        } catch (_) {}
      }
    }

    setPaused(paused) {
      this.paused = Boolean(paused);
      if (this.stream) {
        for (const t of this.stream.getTracks()) {
          t.enabled = !this.paused;
        }
      }
    }

    sendControlMessage(obj) {
      if (this.dataChannel && this.dataChannel.readyState === 'open') {
        try {
          this.dataChannel.send(JSON.stringify(obj));
        } catch (_) {}
      }
    }

    sendPcmAudio(packet) {
      if (this.paused || !this.pcmAudioChannel || this.pcmAudioChannel.readyState !== 'open') return;
      if (this.pcmAudioChannel.bufferedAmount > 65536) return;
      try {
        const buf = packet.buffer
          ? packet.buffer.slice(packet.byteOffset, packet.byteOffset + packet.byteLength)
          : packet;
        this.pcmAudioChannel.send(buf);
      } catch (_) {}
    }

    _startStatsLoop() {
      let lastBytes = 0;
      let lastPacketsSent = 0;
      let lastPacketsLost = 0;
      let lastTs = performance.now();
      this.statsTimer = setInterval(async () => {
        if (!this.pc || !this.onStats) return;
        try {
          const stats = await this.pc.getStats();
          let fps = 0;
          let width = 0;
          let height = 0;
          let rttMs = 0;
          let bytesSent = 0;
          let packetsSent = 0;
          let packetsLost = 0;
          let codecId = null;
          const codecsMap = new Map();

          stats.forEach((report) => {
            if (report.type === 'codec' && report.mimeType) {
              codecsMap.set(report.id, String(report.mimeType).replace(/^video\//i, '').toUpperCase());
            } else if (report.type === 'outbound-rtp' && report.kind === 'video') {
              fps = report.framesPerSecond || fps;
              width = report.frameWidth || width;
              height = report.frameHeight || height;
              bytesSent = report.bytesSent || bytesSent;
              packetsSent = report.packetsSent || packetsSent;
              codecId = report.codecId || codecId;
            } else if (report.type === 'remote-inbound-rtp' && report.kind === 'video') {
              if (report.packetsLost !== undefined) packetsLost = Math.max(0, report.packetsLost);
              if (report.roundTripTime !== undefined && !rttMs) {
                rttMs = Number((report.roundTripTime * 1000).toFixed(1));
              }
            } else if (report.type === 'candidate-pair' && report.state === 'succeeded') {
              if (report.currentRoundTripTime !== undefined) {
                rttMs = Number((report.currentRoundTripTime * 1000).toFixed(1));
              }
            }
          });

          const now = performance.now();
          const dt = Math.max(0.1, (now - lastTs) / 1000);
          const mbps = lastBytes > 0 ? (((bytesSent - lastBytes) * 8) / dt / 1_000_000) : 0;
          const deltaSent = Math.max(0, packetsSent - lastPacketsSent);
          const deltaLost = Math.max(0, packetsLost - lastPacketsLost);
          const lossPct = deltaSent + deltaLost > 0 ? Number(((deltaLost / (deltaSent + deltaLost)) * 100).toFixed(1)) : 0;

          lastBytes = bytesSent;
          lastPacketsSent = packetsSent;
          lastPacketsLost = packetsLost;
          lastTs = now;

          const codec = (codecId && codecsMap.get(codecId)) || 'VP9';
          const grade = evaluateConnectionGrade(rttMs, lossPct);

          this.onStats({
            fps: Math.round(fps),
            width,
            height,
            rttMs,
            lossPct,
            codec,
            gradeLevel: grade.level,
            gradeLabel: grade.labelKey,
            mbps: Math.max(0, Number(mbps.toFixed(1)))
          });
        } catch (_) {}
      }, 900);
    }

    stop() {
      if (this.statsTimer) clearInterval(this.statsTimer);
      if (this.mouseChannel) {
        try { this.mouseChannel.close(); } catch (_) {}
      }
      if (this.dataChannel) {
        try { this.dataChannel.close(); } catch (_) {}
      }
      if (this.pc) {
        try { this.pc.close(); } catch (_) {}
        this.pc = null;
      }
      if (this.stream) {
        for (const t of this.stream.getTracks()) {
          try { t.stop(); } catch (_) {}
        }
        this.stream = null;
      }
      if (this.pcmAudioChannel) {
        try { this.pcmAudioChannel.close(); } catch (_) {}
      }
    }
  }

  class LanStreamReceiver {
    constructor({
      sessionId,
      sessionKind,
      fromPeerId,
      replyContext = 'main',
      videoElement,
      initialAudioMuted = false,
      onCursorShape,
      onStats,
      onStateChange
    }) {
      this.sessionId = sessionId;
      this.sessionKind = sessionKind;
      this.fromPeerId = fromPeerId;
      this.replyContext = replyContext;
      this.videoElement = videoElement;
      this.audioMuted = Boolean(initialAudioMuted);
      this.nativeAudioEl = null;
      this.pcmPlayer = window.LanPcmAudioPlayer ? new window.LanPcmAudioPlayer() : null;
      if (this.pcmPlayer) this.pcmPlayer.setMuted(this.audioMuted);
      if (this.videoElement) {
        this.videoElement.muted = true;
      }
      this.onCursorShape = onCursorShape;
      this.onStats = onStats;
      this.onStateChange = onStateChange;

      this.pc = new RTCPeerConnection({ iceServers: [] });
      this.dataChannel = null;
      this.mouseChannel = null;
      this.pendingCandidates = [];
      this.remoteDescSet = false;
      this.statsTimer = null;

      this._setupPeer();
    }

    _setupPeer() {
      this.pc.ondatachannel = (ev) => {
        if (ev.channel.label === 'mouse') {
          this.mouseChannel = ev.channel;
        } else if (ev.channel.label === 'input') {
          this.dataChannel = ev.channel;
          ev.channel.onmessage = (msgEv) => {
            try {
              const data = JSON.parse(msgEv.data);
              if (data && data.kind === 'cursor_shape' && this.onCursorShape) {
                this.onCursorShape(data.shape || 'default');
              }
            } catch (_) {}
          };
        } else if (ev.channel.label === 'pcm-audio') {
          ev.channel.binaryType = 'arraybuffer';
          ev.channel.onmessage = (msgEv) => {
            if (this.pcmPlayer && msgEv.data) {
              this.pcmPlayer.playChunk(msgEv.data);
            }
          };
        }
      };

      this.pc.ontrack = (ev) => {
        if (ev.receiver) {
          if ('playoutDelayHint' in ev.receiver) {
            ev.receiver.playoutDelayHint = 0;
          }
          if ('jitterBufferTarget' in ev.receiver) {
            try { ev.receiver.jitterBufferTarget = 0; } catch (_) {}
          }
        }
        if (ev.track.kind === 'audio') {
          if (!this.nativeAudioEl) {
            this.nativeAudioEl = new Audio();
            this.nativeAudioEl.autoplay = true;
          }
          this.nativeAudioEl.srcObject = new MediaStream([ev.track]);
          this.nativeAudioEl.muted = this.audioMuted;
          this.nativeAudioEl.play().catch(() => {});
          return;
        }
        if (this.videoElement && ev.track.kind === 'video') {
          this.videoElement.srcObject = new MediaStream([ev.track]);
          this.videoElement.muted = true;
          this.videoElement.play().catch(() => {});
        }
      };

      this.pc.onicecandidate = (ev) => {
        if (ev.candidate) {
          window.lanHubAPI.sendWebRTCSignal({
            toPeerId: this.fromPeerId,
            targetContext: this.replyContext,
            sessionId: this.sessionId,
            sessionKind: this.sessionKind,
            signalType: 'candidate',
            candidate: ev.candidate.toJSON()
          });
        }
      };

      this.pc.onconnectionstatechange = () => {
        if (this.onStateChange && this.pc) {
          this.onStateChange(this.pc.connectionState);
        }
      };

      this._startStatsLoop();
    }

    async handleSignal(sig) {
      if (!this.pc) return;
      if (sig.signalType === 'offer' && sig.sdp) {
        await this.pc.setRemoteDescription(new RTCSessionDescription(sig.sdp));
        this.remoteDescSet = true;

        for (const c of this.pendingCandidates) {
          try { await this.pc.addIceCandidate(new RTCIceCandidate(c)); } catch (_) {}
        }
        this.pendingCandidates = [];

        const answer = await this.pc.createAnswer();
        answer.sdp = boostVideoSdpBitrate(answer.sdp, 120);
        await this.pc.setLocalDescription(answer);

        window.lanHubAPI.sendWebRTCSignal({
          toPeerId: this.fromPeerId,
          targetContext: this.replyContext,
          sessionId: this.sessionId,
          sessionKind: this.sessionKind,
          signalType: 'answer',
          sdp: { type: answer.type, sdp: answer.sdp }
        });
      } else if (sig.signalType === 'candidate' && sig.candidate) {
        if (!this.remoteDescSet) {
          this.pendingCandidates.push(sig.candidate);
        } else {
          try {
            await this.pc.addIceCandidate(new RTCIceCandidate(sig.candidate));
          } catch (_) {}
        }
      }
    }

    sendInput(payload) {
      // Fast-path unordered zero-retransmit channel for pointer motion
      if (payload.kind === 'mousemove' && this.mouseChannel && this.mouseChannel.readyState === 'open') {
        try {
          this.mouseChannel.send(JSON.stringify(payload));
          return;
        } catch (_) {}
      }
      if (this.dataChannel && this.dataChannel.readyState === 'open') {
        try {
          this.dataChannel.send(JSON.stringify(payload));
          return;
        } catch (_) {}
      }
      window.lanHubAPI.sendFallbackInput(this.fromPeerId, payload);
    }

    _startStatsLoop() {
      let lastBytes = 0;
      let lastPacketsRecv = 0;
      let lastPacketsLost = 0;
      let lastTs = performance.now();
      this.statsTimer = setInterval(async () => {
        if (!this.pc || !this.onStats) return;
        try {
          const stats = await this.pc.getStats();
          let fps = 0;
          let width = (this.videoElement && this.videoElement.videoWidth) || 0;
          let height = (this.videoElement && this.videoElement.videoHeight) || 0;
          let rttMs = 0;
          let jitterMs = 0;
          let bytesRecv = 0;
          let packetsRecv = 0;
          let packetsLost = 0;
          let codecId = null;
          const codecsMap = new Map();

          stats.forEach((report) => {
            if (report.type === 'codec' && report.mimeType) {
              codecsMap.set(report.id, String(report.mimeType).replace(/^video\//i, '').toUpperCase());
            } else if (report.type === 'inbound-rtp' && report.kind === 'video') {
              fps = report.framesPerSecond || fps;
              width = report.frameWidth || width;
              height = report.frameHeight || height;
              bytesRecv = report.bytesReceived || bytesRecv;
              packetsRecv = report.packetsReceived || packetsRecv;
              packetsLost = Math.max(0, report.packetsLost || 0);
              codecId = report.codecId || codecId;
              if (report.jitter !== undefined) {
                jitterMs = Number((report.jitter * 1000).toFixed(1));
              }
            } else if (report.type === 'candidate-pair' && report.state === 'succeeded') {
              if (report.currentRoundTripTime !== undefined) {
                rttMs = Number((report.currentRoundTripTime * 1000).toFixed(1));
              }
            }
          });

          const now = performance.now();
          const dt = Math.max(0.1, (now - lastTs) / 1000);
          const mbps = lastBytes > 0 ? (((bytesRecv - lastBytes) * 8) / dt / 1_000_000) : 0;
          const deltaRecv = Math.max(0, packetsRecv - lastPacketsRecv);
          const deltaLost = Math.max(0, packetsLost - lastPacketsLost);
          const lossPct = deltaRecv + deltaLost > 0 ? Number(((deltaLost / (deltaRecv + deltaLost)) * 100).toFixed(1)) : 0;

          lastBytes = bytesRecv;
          lastPacketsRecv = packetsRecv;
          lastPacketsLost = packetsLost;
          lastTs = now;

          const codec = (codecId && codecsMap.get(codecId)) || 'VP9';
          const grade = evaluateConnectionGrade(rttMs, lossPct);

          this.onStats({
            fps: Math.round(fps),
            width,
            height,
            rttMs,
            jitterMs,
            lossPct,
            codec,
            gradeLevel: grade.level,
            gradeLabel: grade.labelKey,
            mbps: Math.max(0, Number(mbps.toFixed(1)))
          });
        } catch (_) {}
      }, 900);
    }

    setAudioMuted(muted) {
      this.audioMuted = Boolean(muted);
      if (this.nativeAudioEl) {
        this.nativeAudioEl.muted = this.audioMuted;
      }
      if (this.pcmPlayer) {
        this.pcmPlayer.setMuted(this.audioMuted);
      }
    }

    stop() {
      if (this.nativeAudioEl) {
        this.nativeAudioEl.srcObject = null;
        this.nativeAudioEl = null;
      }
      if (this.pcmPlayer) {
        this.pcmPlayer.close();
        this.pcmPlayer = null;
      }
      if (this.statsTimer) clearInterval(this.statsTimer);
      if (this.mouseChannel) {
        try { this.mouseChannel.close(); } catch (_) {}
      }
      if (this.dataChannel) {
        try { this.dataChannel.close(); } catch (_) {}
      }
      if (this.pc) {
        try { this.pc.close(); } catch (_) {}
        this.pc = null;
      }
      if (this.videoElement) {
        this.videoElement.srcObject = null;
      }
    }
  }

  // Zero-layout-thrash normalized coordinate mapper with cached ResizeObserver rect
  function createVideoCoordMapper(videoEl) {
    let cachedRect = null;
    const refresh = () => {
      cachedRect = videoEl.getBoundingClientRect();
    };
    if (typeof ResizeObserver !== 'undefined') {
      const ro = new ResizeObserver(refresh);
      ro.observe(videoEl);
    }
    window.addEventListener('resize', refresh);
    videoEl.addEventListener('loadedmetadata', refresh);

    return function mapEvent(ev) {
      const rect = cachedRect && cachedRect.width > 0 ? cachedRect : (cachedRect = videoEl.getBoundingClientRect());
      const vw = videoEl.videoWidth || rect.width;
      const vh = videoEl.videoHeight || rect.height;
      if (!rect.width || !rect.height || !vw || !vh) {
        return { nx: 0.5, ny: 0.5, inside: false };
      }

      const elemRatio = rect.width / rect.height;
      const videoRatio = vw / vh;

      let renderW = rect.width;
      let renderH = rect.height;
      let offsetX = 0;
      let offsetY = 0;

      if (videoRatio > elemRatio) {
        renderH = rect.width / videoRatio;
        offsetY = (rect.height - renderH) / 2;
      } else {
        renderW = rect.height * videoRatio;
        offsetX = (rect.width - renderW) / 2;
      }

      const relX = ev.clientX - rect.left - offsetX;
      const relY = ev.clientY - rect.top - offsetY;
      const inside = relX >= 0 && relX <= renderW && relY >= 0 && relY <= renderH;
      const nearEdge =
        !inside ||
        relY <= 18 ||
        relX <= 8 ||
        relX >= renderW - 8 ||
        relY >= renderH - 8;

      return {
        nx: Math.max(0, Math.min(1, relX / renderW)),
        ny: Math.max(0, Math.min(1, relY / renderH)),
        inside,
        nearEdge
      };
    };
  }

  // Backwards-compatible one-shot helper
  function computeNormalizedVideoCoords(ev, videoEl) {
    if (!videoEl._coordMapper) {
      videoEl._coordMapper = createVideoCoordMapper(videoEl);
    }
    return videoEl._coordMapper(ev);
  }

  window.LanWebRTCEngine = {
    LanStreamSender,
    LanStreamReceiver,
    computeNormalizedVideoCoords,
    createVideoCoordMapper
  };
})();
