import Foundation
import AppKit
import CoreGraphics

extension AppController {
    func promptPin(for peer: PeerSnapshot, onPaired: @escaping () -> Void) {
        pinTargetPeer = peer
        pinErrorText = ""
        pendingPinCallback = onPaired
        showPinSheet = true
    }

    func verifyPinCode(_ pin: String) async {
        guard let peer = pinTargetPeer, pin.count == 4 else { return }
        guard let conn = controlServer.connectOrReuse(peerId: peer.deviceId, ip: peer.ip, port: peer.ctrlPort) else {
            pinErrorText = t("ERR_CONNECT_FAILED")
            return
        }
        let reqId = UUID().uuidString.lowercased()
        conn.sendJSON([
            "type": "pair_request",
            "requestId": reqId,
            "pin": pin,
            "deviceId": configStore.data.deviceId,
            "deviceName": configStore.data.deviceName,
            "platform": "darwin"
        ])

        let (ok, secret, errCode) = await withCheckedContinuation { (cont: CheckedContinuation<(Bool, String?, String?), Never>) in
            pendingPairContinuations[reqId] = cont
            DispatchQueue.main.asyncAfter(deadline: .now() + 5.0) { [weak self] in
                if let c = self?.pendingPairContinuations.removeValue(forKey: reqId) {
                    c.resume(returning: (false, nil, "ERR_PAIR_TIMEOUT"))
                }
            }
        }

        if ok, let sharedSecret = secret {
            configStore.data.trustedPeers[peer.deviceId] = TrustedPeerRecord(
                deviceId: peer.deviceId,
                deviceName: peer.deviceName,
                platform: peer.platform,
                sharedSecret: sharedSecret,
                pairedAt: Int64(Date().timeIntervalSince1970 * 1000)
            )
            configStore.save()
            controlServer.sendHello(on: conn, targetPeerId: peer.deviceId)
            if let idx = peers.firstIndex(where: { $0.deviceId == peer.deviceId }) {
                peers[idx].trusted = true
            }
            let cb = pendingPinCallback
            showPinSheet = false
            pendingPinCallback = nil
            cb?()
        } else {
            pinErrorText = t(errCode ?? "ERR_INVALID_PIN")
        }
    }

    // MARK: - Outbound Extend / Main / SecondOnly / Mirror Session

    func startExtendSession(host: PeerSnapshot, monitorId: String?) async {
        let chosenMon = monitorId ?? selectedMonitorByHost[host.deviceId] ?? host.monitors.first?.id ?? "1"
        if !(await verifyScreenCaptureLive()) {
            requestPermissionsSheet { [weak self] in
                Task { @MainActor [weak self] in
                    await self?.startExtendSession(host: host, monitorId: chosenMon)
                }
            }
            return
        }
        if extendHostId != nil && (extendHostId != host.deviceId || extendMonitorId != chosenMon) {
            await stopExtendSession()
        }

        guard let conn = controlServer.connectOrReuse(peerId: host.deviceId, ip: host.ip, port: host.ctrlPort) else {
            showToast(t("ERR_CONNECT_FAILED"))
            return
        }

        extendStatus = "connecting"
        extendHostId = host.deviceId
        extendMonitorId = chosenMon

        let sid = "extend:\(configStore.data.deviceId):\(Int64(Date().timeIntervalSince1970 * 1000))"
        outboundExtendSessionHash = fnv1aHash32(sid)
        outboundExtendDest = (ip: host.ip, port: host.mediaPort)
        outboundExtendConn = conn
        mediaUDP.sendPunch(toIP: host.ip, toPort: host.mediaPort)

        let ts = Int64(Date().timeIntervalSince1970 * 1000)
        let sig = configStore.computeHmac(peerId: host.deviceId, timestampMs: ts) ?? ""
        conn.sendJSON([
            "type": "extend_join",
            "sessionId": sid,
            "monitorId": chosenMon,
            "mediaPort": Int(mediaUDP.boundPort),
            "fillScreen": configStore.data.extendOptions.adaptiveAspectFill,
            "deviceId": configStore.data.deviceId,
            "deviceName": configStore.data.deviceName,
            "platform": "darwin",
            "ts": ts,
            "sig": sig
        ])

        let (joined, authRequired, errKey) = await withCheckedContinuation { (cont: CheckedContinuation<(Bool, Bool, String?), Never>) in
            pendingExtendJoinContinuation = cont
            DispatchQueue.main.asyncAfter(deadline: .now() + 5.0) { [weak self] in
                if let c = self?.pendingExtendJoinContinuation {
                    self?.pendingExtendJoinContinuation = nil
                    c.resume(returning: (false, false, "ERR_JOIN_TIMEOUT"))
                }
            }
        }

        if !joined {
            extendStatus = "idle"
            extendHostId = nil
            extendMonitorId = nil
            outboundExtendSessionHash = 0
            if authRequired {
                promptPin(for: host) { [weak self] in
                    Task { @MainActor [weak self] in
                        await self?.startExtendSession(host: host, monitorId: chosenMon)
                    }
                }
            } else {
                showToast(t(errKey ?? "ERR_CONNECT_FAILED"))
            }
            return
        }

        await launchOutboundExtendCapture()
    }

    func launchOutboundExtendCapture() async {
        await outboundCapture.stop()
        outboundEncoder.stop()

        let ext = configStore.data.extendOptions
        let pro = licenseState.isProActive
        let mode = (!pro && (ext.displayMode == "main" || ext.displayMode == "second_only")) ? "extend" : ext.displayMode
        let fps = (!pro && ext.fps > 60) ? 60 : ext.fps
        let br = (!pro && ext.bitrateMbps > 60) ? 60 : ext.bitrateMbps

        var targetDisplayID: CGDirectDisplayID = CGMainDisplayID()
        var capW = ext.width
        var capH = ext.height

        if ext.adaptiveAspectFill,
           mode != "mirror",
           let hostPeer = peers.first(where: { $0.deviceId == extendHostId }),
           let targetMon = hostPeer.monitors.first(where: { $0.id == extendMonitorId }) ?? hostPeer.monitors.first,
           targetMon.width >= 640,
           targetMon.height >= 360 {
            let aspect = Double(targetMon.width) / Double(targetMon.height)
            let baseW = Double(max(1280, min(2560, ext.width)))
            var w = Int(baseW) & ~1
            var h = Int((Double(w) / aspect).rounded()) & ~1
            if h > 1600 {
                h = 1600
                w = Int((Double(h) * aspect).rounded()) & ~1
            }
            capW = max(1280, w)
            capH = max(720, h)
        }

        if mode == "mirror" {
            OGDestroyVirtualDisplay()
            targetDisplayID = CGMainDisplayID()
            let b = CGDisplayBounds(targetDisplayID)
            let rawW = Double(b.width) * 2.0
            let rawH = Double(b.height) * 2.0
            let scale = min(1.0, min(2560.0 / max(1.0, rawW), 1600.0 / max(1.0, rawH)))
            capW = Int(rawW * scale) & ~1
            capH = Int(rawH * scale) & ~1
        } else {
            var virtID: UInt32 = 0
            var virtBounds = CGRect.zero
            let created = OGCreateOrUpdateVirtualDisplay(
                UInt32(capW),
                UInt32(capH),
                60.0,
                ext.hiDPI,
                mode,
                ext.placement,
                &virtID,
                &virtBounds
            )
            if !created || virtID == 0 {
                showToast(t("ERR_NO_CAPTURE_SOURCE"))
                await stopExtendSession()
                return
            }
            targetDisplayID = virtID
            try? await Task.sleep(nanoseconds: 160_000_000)
        }

        // Respect H.264 Level 5.1 macroblock rate limit so Windows CMSH264DecoderMFT decodes 2K flawlessly
        let safeFps = (capW * capH > 1920 * 1088) ? min(60, fps) : fps
        activeExtendMode = mode
        extendLiveFps = safeFps
        extendStatus = "active"

        let sHash = outboundExtendSessionHash
        outboundEncoder.configure(width: capW, height: capH, fps: safeFps, bitrateMbps: br)
        outboundEncoder.onEncodedAnnexB = { [weak self] annexB, isKey in
            guard let self = self else { return }
            if let c = self.outboundExtendConn {
                if !c.sendVideoFrame(sessionHash: sHash, annexB: annexB, isKeyframe: isKey) {
                    self.outboundEncoder.requestKeyframe()
                }
            } else if let dst = self.outboundExtendDest {
                self.mediaUDP.sendVideoAnnexB(sessionHash: sHash, annexB: annexB, isKeyframe: isKey, toIP: dst.ip, toPort: dst.port)
            }
        }
        outboundCapture.onFrame = { [weak self] pix, pts in
            self?.outboundEncoder.encode(pixelBuffer: pix, pts: pts)
        }

        do {
            try await outboundCapture.start(displayID: targetDisplayID, width: capW, height: capH, fps: safeFps, showsCursor: true)
            syncSystemAudioTap()
        } catch {
            await stopExtendSession()
            if !(await verifyScreenCaptureLive()) {
                requestPermissionsSheet()
            } else {
                showToast(t("ERR_NO_CAPTURE_SOURCE"))
            }
        }
    }

    func applyLiveExtendTopologyChange() async {
        guard extendStatus == "active", extendHostId != nil else { return }
        let ext = configStore.data.extendOptions
        if activeExtendMode != "mirror" && ext.displayMode != "mirror" {
            var b = CGRect.zero
            if OGConfigureVirtualTopology(ext.displayMode, ext.placement, &b) {
                activeExtendMode = ext.displayMode
                showToast(t("switchedModeToast", ["mode": t(modeTitleKey(ext.displayMode))]))
                return
            }
        }
        await launchOutboundExtendCapture()
    }

    func stopExtendSession(notifyHost: Bool = true) async {
        let prevHost = extendHostId
        let prevMon = extendMonitorId
        extendStatus = "idle"
        extendHostId = nil
        extendMonitorId = nil
        outboundExtendSessionHash = 0
        outboundExtendDest = nil
        outboundExtendConn = nil

        await outboundCapture.stop()
        outboundEncoder.stop()
        OGDestroyVirtualDisplay()
        syncSystemAudioTap()

        if notifyHost, let hid = prevHost {
            controlServer.sendToPeer(hid, message: [
                "type": "extend_leave",
                "deviceId": configStore.data.deviceId,
                "monitorId": prevMon ?? ""
            ])
        }
    }

    // MARK: - Outbound Remote Control (Mac controlling Remote Peer)

    func startRemoteControlSession(peer: PeerSnapshot, monitorId: String? = nil) async {
        let chosenMon = monitorId ?? selectedMonitorByHost[peer.deviceId] ?? peer.monitors.first?.id ?? "1"
        if extendHostId == peer.deviceId && extendStatus == "active" {
            await stopExtendSession(notifyHost: true)
        }
        if let oldPeer = remoteTarget, let oldSid = remoteSessionId {
            controlServer.sendToPeer(oldPeer.deviceId, message: ["type": "remote_stop", "sessionId": oldSid])
        }

        guard let conn = controlServer.connectOrReuse(peerId: peer.deviceId, ip: peer.ip, port: peer.ctrlPort) else {
            showToast(t("ERR_CONNECT_FAILED"))
            return
        }

        if peer.requirePin && !peer.trusted {
            promptPin(for: peer) { [weak self] in
                Task { @MainActor [weak self] in
                    if let updated = self?.peers.first(where: { $0.deviceId == peer.deviceId }) {
                        await self?.startRemoteControlSession(peer: updated, monitorId: chosenMon)
                    }
                }
            }
            return
        }

        let sid = "remote:\(configStore.data.deviceId):\(Int64(Date().timeIntervalSince1970 * 1000))"
        activeRemoteSessionHash = fnv1aHash32(sid)
        remoteTarget = peer
        remoteSessionId = sid
        remoteMonitorId = chosenMon
        remoteCursorShape = "default"
        remoteFitActual = configStore.data.remoteOptions.adaptiveAspectFill
        remoteRenderer.setScaleFitActual(remoteFitActual)
        remoteRenderer.flush()
        enterImmersiveRemoteWindow()

        let rem = configStore.data.remoteOptions
        let pro = licenseState.isProActive
        let fps = (!pro && rem.fps > 60) ? 60 : rem.fps
        let br = (!pro && rem.bitrateMbps > 60) ? 60 : rem.bitrateMbps
        // Always start Remote Control muted by default to prevent surprise desk audio feedback
        remoteAudioMuted = true
        audioPlayer.muted = true
        mediaUDP.sendPunch(toIP: peer.ip, toPort: peer.mediaPort)

        let ts = Int64(Date().timeIntervalSince1970 * 1000)
        let sig = configStore.computeHmac(peerId: peer.deviceId, timestampMs: ts) ?? ""
        conn.sendJSON([
            "type": "remote_start",
            "sessionId": sid,
            "monitorId": chosenMon,
            "mediaPort": Int(mediaUDP.boundPort),
            "fps": fps,
            "bitrateMbps": br,
            "streamAudio": false,
            "muteTargetSpeakers": rem.muteTargetSpeakers,
            "deviceId": configStore.data.deviceId,
            "deviceName": configStore.data.deviceName,
            "ts": ts,
            "sig": sig
        ])

        if let clip = NSPasteboard.general.string(forType: .string), !clip.isEmpty {
            conn.sendJSON(["type": "clipboard_sync", "text": clip])
        }
    }

    func stopRemoteControlSession() {
        if let peer = remoteTarget, let sid = remoteSessionId {
            controlServer.sendToPeer(peer.deviceId, message: ["type": "input_event", "kind": "reset_modifiers"])
            controlServer.sendToPeer(peer.deviceId, message: ["type": "remote_stop", "sessionId": sid])
        }
        activeRemoteSessionHash = 0
        remoteTarget = nil
        remoteSessionId = nil
        remoteCursorShape = "default"
        remoteRenderer.flush()
        audioPlayer.stop()
        NSCursor.arrow.set()
        exitImmersiveRemoteWindow()
    }

    func enterImmersiveRemoteWindow() {
        guard NSApp != nil, let win = NSApplication.shared.windows.first(where: { $0.canBecomeMain && $0.level == .normal }) else { return }
        win.standardWindowButton(.closeButton)?.isHidden = true
        win.standardWindowButton(.miniaturizeButton)?.isHidden = true
        win.standardWindowButton(.zoomButton)?.isHidden = true
        if !win.styleMask.contains(.fullScreen) {
            remoteAutoEnteredFullscreen = true
            win.toggleFullScreen(nil)
        }
    }

    func exitImmersiveRemoteWindow() {
        guard NSApp != nil, let win = NSApplication.shared.windows.first(where: { $0.canBecomeMain && $0.level == .normal }) else { return }
        win.standardWindowButton(.closeButton)?.isHidden = false
        win.standardWindowButton(.miniaturizeButton)?.isHidden = false
        win.standardWindowButton(.zoomButton)?.isHidden = false
        if remoteAutoEnteredFullscreen {
            remoteAutoEnteredFullscreen = false
            if win.styleMask.contains(.fullScreen) {
                win.toggleFullScreen(nil)
            }
        }
    }

    func sendRemotePointerMove(nx: Double, ny: Double) {
        guard let peer = remoteTarget, activeRemoteSessionHash != 0 else { return }
        mediaUDP.sendPointerMove(sessionHash: activeRemoteSessionHash, isVirtual: false, nx: nx, ny: ny, toIP: peer.ip, toPort: peer.mediaPort)
        controlServer.connection(for: peer.deviceId)?.sendPointerMove(sessionHash: activeRemoteSessionHash, isVirtual: false, nx: nx, ny: ny)
    }

    func sendRemoteInputEvent(_ payload: [String: Any]) {
        guard let peer = remoteTarget else { return }
        var msg = payload
        msg["type"] = "input_event"
        controlServer.sendToPeer(peer.deviceId, message: msg)
    }

    func reconfigureRemoteQuality(fps: Int, bitrateMbps: Int) {
        guard let peer = remoteTarget, let sid = remoteSessionId else { return }
        configStore.data.remoteOptions.fps = fps
        configStore.data.remoteOptions.bitrateMbps = bitrateMbps
        configStore.data.extendOptions.fps = fps
        configStore.data.extendOptions.bitrateMbps = bitrateMbps
        configStore.save()
        controlServer.sendToPeer(peer.deviceId, message: [
            "type": "stream_reconfig",
            "sessionId": sid,
            "fps": fps,
            "bitrateMbps": bitrateMbps
        ])
        showToast(t("switchedQualityToast", ["fps": String(fps), "mbps": String(bitrateMbps)]))
    }

    // MARK: - Audio Tap Sync

    func syncSystemAudioTap() {
        let wantExtendAudio = extendStatus == "active" && configStore.data.extendOptions.playAudioOnDisplay
        let wantInboundAudio = inboundRemoteSessionId != nil && inboundAudioActive

        if !wantExtendAudio && !wantInboundAudio {
            OGStopSystemAudioTap()
            return
        }

        let muteLocal = wantExtendAudio ? true : configStore.data.remoteOptions.muteTargetSpeakers
        _ = OGStartSystemAudioTap(muteLocal) { [weak self] pcmPtr, frames, sampleRate in
            guard let self = self else { return }
            if self.outboundExtendSessionHash != 0 {
                if let c = self.outboundExtendConn {
                    c.sendAudioPacket(sessionHash: self.outboundExtendSessionHash, pcmPtr: pcmPtr, stereoFrames: Int(frames), sampleRate: Int(sampleRate))
                } else if let dst = self.outboundExtendDest {
                    self.mediaUDP.sendAudioStereoInt16(
                        sessionHash: self.outboundExtendSessionHash,
                        pcmPtr: pcmPtr,
                        stereoFrames: Int(frames),
                        sampleRate: Int(sampleRate),
                        toIP: dst.ip,
                        toPort: dst.port
                    )
                }
            }
            if self.inboundRemoteSessionHash != 0 {
                if let c = self.inboundRemoteConn {
                    c.sendAudioPacket(sessionHash: self.inboundRemoteSessionHash, pcmPtr: pcmPtr, stereoFrames: Int(frames), sampleRate: Int(sampleRate))
                } else if let dst = self.inboundRemoteDest {
                    self.mediaUDP.sendAudioStereoInt16(
                        sessionHash: self.inboundRemoteSessionHash,
                        pcmPtr: pcmPtr,
                        stereoFrames: Int(frames),
                        sampleRate: Int(sampleRate),
                        toIP: dst.ip,
                        toPort: dst.port
                    )
                }
            }
        }
    }

    // MARK: - Control Channel Dispatch

    func handleControlMessage(conn: PeerControlConnection, msg: [String: Any]) {
        guard let type = msg["type"] as? String else { return }

        switch type {
        case "hello":
            let peerId = (msg["deviceId"] as? String) ?? ""
            let ts = (msg["ts"] as? Int64) ?? Int64((msg["ts"] as? Int) ?? 0)
            let sig = (msg["sig"] as? String) ?? ""
            conn.authenticated = configStore.verifyPeerHmac(peerId: peerId, timestampMs: ts, sigHex: sig)
            if !peerId.isEmpty {
                controlServer.registerConnection(conn, for: peerId)
            }
            conn.sendJSON([
                "type": "hello_ack",
                "deviceId": configStore.data.deviceId,
                "deviceName": configStore.data.deviceName,
                "platform": "darwin",
                "trusted": conn.authenticated
            ])

        case "hello_ack":
            if let pid = msg["deviceId"] as? String, !pid.isEmpty {
                controlServer.registerConnection(conn, for: pid)
                let isTrusted = (msg["trusted"] as? Bool) ?? false
                if isTrusted {
                    conn.authenticated = true
                } else if configStore.data.trustedPeers[pid] != nil {
                    conn.authenticated = false
                    configStore.data.trustedPeers.removeValue(forKey: pid)
                    configStore.save()
                    if let idx = peers.firstIndex(where: { $0.deviceId == pid }) {
                        peers[idx].trusted = false
                    }
                }
            }

        case "pair_request":
            let reqId = (msg["requestId"] as? String) ?? ""
            let pin = (msg["pin"] as? String) ?? ""
            let peerId = (msg["deviceId"] as? String) ?? ""
            let peerName = (msg["deviceName"] as? String) ?? "Peer"
            let peerPlat = (msg["platform"] as? String) ?? "win32"

            if pin != configStore.data.pinCode {
                conn.sendJSON(["type": "pair_result", "ok": false, "requestId": reqId, "errorCode": "ERR_INVALID_PIN"])
                return
            }
            let secret = (0..<32).map { _ in String(format: "%02x", UInt8.random(in: 0...255)) }.joined()
            configStore.data.trustedPeers[peerId] = TrustedPeerRecord(
                deviceId: peerId,
                deviceName: peerName,
                platform: peerPlat,
                sharedSecret: secret,
                pairedAt: Int64(Date().timeIntervalSince1970 * 1000)
            )
            configStore.save()
            conn.authenticated = true
            controlServer.registerConnection(conn, for: peerId)
            conn.sendJSON([
                "type": "pair_result",
                "ok": true,
                "requestId": reqId,
                "sharedSecret": secret,
                "hostDeviceId": configStore.data.deviceId,
                "hostDeviceName": configStore.data.deviceName,
                "hostPlatform": "darwin"
            ])

        case "pair_result":
            let reqId = (msg["requestId"] as? String) ?? ""
            let ok = (msg["ok"] as? Bool) ?? false
            let secret = msg["sharedSecret"] as? String
            let errCode = msg["errorCode"] as? String
            if let cont = pendingPairContinuations.removeValue(forKey: reqId) {
                cont.resume(returning: (ok, secret, errCode))
            }

        case "auth_required":
            if let pid = conn.peerId, !pid.isEmpty {
                conn.authenticated = false
                if configStore.data.trustedPeers.removeValue(forKey: pid) != nil {
                    configStore.save()
                }
                if let idx = peers.firstIndex(where: { $0.deviceId == pid }) {
                    peers[idx].trusted = false
                }
            }
            if let cont = pendingExtendJoinContinuation {
                pendingExtendJoinContinuation = nil
                cont.resume(returning: (false, true, "ERR_AUTH_REQUIRED"))
                return
            }
            if let target = remoteTarget, (conn.peerId == nil || conn.peerId == target.deviceId) {
                let savedMon = remoteMonitorId
                stopRemoteControlSession()
                var updatedTarget = target
                updatedTarget.trusted = false
                promptPin(for: updatedTarget) { [weak self] in
                    Task { @MainActor [weak self] in
                        if let fresh = self?.peers.first(where: { $0.deviceId == updatedTarget.deviceId }) {
                            await self?.startRemoteControlSession(peer: fresh, monitorId: savedMon)
                        }
                    }
                }
            }

        case "remote_error":
            let code = (msg["errorCode"] as? String) ?? "ERR_NO_CAPTURE_SOURCE"
            stopRemoteControlSession()
            showToast(t(code))

        case "extend_rejected":
            if let cont = pendingExtendJoinContinuation {
                pendingExtendJoinContinuation = nil
                cont.resume(returning: (false, false, (msg["errorCode"] as? String) ?? "ERR_NOT_DISPLAY_HOST"))
            }

        case "extend_state":
            let status = (msg["status"] as? String) ?? ""
            if status == "active" {
                if let cont = pendingExtendJoinContinuation {
                    pendingExtendJoinContinuation = nil
                    cont.resume(returning: (true, false, nil))
                } else if extendStatus == "parked" {
                    Task { await launchOutboundExtendCapture() }
                }
            } else if status == "parked" {
                extendStatus = "parked"
                Task { await outboundCapture.stop() }
                if activeExtendMode == "second_only" || activeExtendMode == "main" {
                    var b = CGRect.zero
                    _ = OGConfigureVirtualTopology("extend", configStore.data.extendOptions.placement, &b)
                }
                syncSystemAudioTap()
            } else if status == "released" {
                Task { await stopExtendSession(notifyHost: false) }
            }

        case "extend_join":
            if !conn.authenticated {
                let inPid = (msg["deviceId"] as? String) ?? conn.peerId ?? ""
                let inTs = (msg["ts"] as? Int64) ?? Int64((msg["ts"] as? Int) ?? 0)
                let inSig = (msg["sig"] as? String) ?? ""
                if !inPid.isEmpty && configStore.verifyPeerHmac(peerId: inPid, timestampMs: inTs, sigHex: inSig) {
                    conn.authenticated = true
                    controlServer.registerConnection(conn, for: inPid)
                }
            }
            if !conn.authenticated && configStore.data.requirePinPairing {
                conn.sendJSON(["type": "auth_required"])
                return
            }
            if !configStore.data.isDisplayHost {
                conn.sendJSON(["type": "extend_rejected", "errorCode": "ERR_NOT_DISPLAY_HOST"])
                return
            }
            let pid = conn.peerId ?? (msg["deviceId"] as? String) ?? ""
            let pname = (msg["deviceName"] as? String) ?? "Peer"
            let pplat = (msg["platform"] as? String) ?? "win32"
            let monId = (msg["monitorId"] as? String) ?? monitors.first?.id ?? "1"
            let sid = (msg["sessionId"] as? String) ?? ""
            if let fs = msg["fillScreen"] as? Bool {
                stageRenderer.setScaleFitActual(fs)
            } else {
                stageRenderer.setScaleFitActual(configStore.data.extendOptions.adaptiveAspectFill)
            }
            handleHostStackPush(peerId: pid, peerName: pname, platform: pplat, monitorId: monId, sessionId: sid)

        case "extend_fill":
            if let fs = msg["fillScreen"] as? Bool {
                stageRenderer.setScaleFitActual(fs)
            }

        case "extend_leave":
            let pid = conn.peerId ?? (msg["deviceId"] as? String) ?? ""
            handleHostStackRemove(peerId: pid)

        case "remote_start":
            if !conn.authenticated {
                let inPid = (msg["deviceId"] as? String) ?? conn.peerId ?? ""
                let inTs = (msg["ts"] as? Int64) ?? Int64((msg["ts"] as? Int) ?? 0)
                let inSig = (msg["sig"] as? String) ?? ""
                if !inPid.isEmpty && configStore.verifyPeerHmac(peerId: inPid, timestampMs: inTs, sigHex: inSig) {
                    conn.authenticated = true
                    controlServer.registerConnection(conn, for: inPid)
                }
            }
            if !conn.authenticated && configStore.data.requirePinPairing {
                conn.sendJSON(["type": "auth_required"])
                return
            }
            let sid = (msg["sessionId"] as? String) ?? ""
            let monId = (msg["monitorId"] as? String) ?? monitors.first?.id ?? "1"
            let mPort = UInt16((msg["mediaPort"] as? Int) ?? 42891)
            let fps = (msg["fps"] as? Int) ?? 120
            let br = (msg["bitrateMbps"] as? Int) ?? 35
            let streamAud = (msg["streamAudio"] as? Bool) ?? true
            Task {
                await startInboundRemoteSender(
                    conn: conn,
                    remoteIP: conn.remoteIP,
                    mediaPort: mPort,
                    sessionId: sid,
                    monitorId: monId,
                    fps: fps,
                    bitrateMbps: br,
                    streamAudio: streamAud
                )
            }

        case "remote_stop":
            Task { await stopInboundRemoteSender() }

        case "remote_audio":
            let en = (msg["enabled"] as? Bool) ?? false
            inboundAudioActive = en
            syncSystemAudioTap()

        case "stream_reconfig":
            let fps = min(60, max(15, (msg["fps"] as? Int) ?? 60))
            let br = (msg["bitrateMbps"] as? Int) ?? 60
            let chosen = monitors.first(where: { UInt32($0.id) == inboundRemoteMonitorId }) ?? monitors.first
            let rawW = Double(chosen?.physW ?? 2560)
            let rawH = Double(chosen?.physH ?? 1600)
            let maxW = br >= 60 ? 2880.0 : 2560.0
            let maxH = br >= 60 ? 1880.0 : 1664.0
            let scale = min(1.0, min(maxW / max(1.0, rawW), maxH / max(1.0, rawH)))
            let w = max(640, Int(rawW * scale) & ~1)
            let h = max(360, Int(rawH * scale) & ~1)
            inboundRemoteEncoder.configure(width: w, height: h, fps: fps, bitrateMbps: br)
            inboundRemoteEncoder.requestKeyframe()
            Task { await inboundRemoteCapture.update(width: w, height: h, fps: fps) }

        case "request_idr":
            outboundEncoder.requestKeyframe()
            outboundCapture.reemitLatestFrameNow()
            inboundRemoteEncoder.requestKeyframe()
            inboundRemoteCapture.reemitLatestFrameNow()

        case "cursor_shape":
            if let shape = msg["shape"] as? String {
                remoteCursorShape = shape
                applyRemoteNSCursor(shape)
            }

        case "clipboard_sync":
            if let txt = msg["text"] as? String, !txt.isEmpty {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(txt, forType: .string)
            }

        case "input_event":
            let kind = (msg["kind"] as? String) ?? ""
            let nx = (msg["nx"] as? Double) ?? 0.5
            let ny = (msg["ny"] as? Double) ?? 0.5
            let isVirt = (msg["target"] as? String) == "virtual"
            let monTarget = isVirt ? 0 : inboundRemoteMonitorId

            switch kind {
            case "mousedown", "mouseup":
                let btn = (msg["button"] as? Int) ?? 0
                let clicks = (msg["clickCount"] as? Int) ?? 1
                OGInjectMouseButton(monTarget, isVirt, nx, ny, Int32(btn), kind == "mousedown", Int32(clicks))
            case "wheel":
                let dx = Int32((msg["dx"] as? Int) ?? 0)
                let dy = Int32((msg["dy"] as? Int) ?? 0)
                OGInjectScrollWheel(dx, dy)
            case "keydown", "keyup":
                let code = (msg["code"] as? String) ?? ""
                let swap = (msg["swapCtrlCmd"] as? Bool) ?? true
                OGInjectKeyCode(code, kind == "keydown", swap)
            case "combo":
                let combo = (msg["combo"] as? String) ?? ""
                switch combo {
                case "alt_tab":
                    OGInjectKeyCode("MetaLeft", true, false)
                    OGInjectKeyCode("Tab", true, false)
                    OGInjectKeyCode("Tab", false, false)
                    OGInjectKeyCode("MetaLeft", false, false)
                case "win_d":
                    OGInjectKeyCode("F11", true, false)
                    OGInjectKeyCode("F11", false, false)
                case "task_mgr":
                    OGInjectKeyCode("MetaLeft", true, false)
                    OGInjectKeyCode("AltLeft", true, false)
                    OGInjectKeyCode("Escape", true, false)
                    OGInjectKeyCode("Escape", false, false)
                    OGInjectKeyCode("AltLeft", false, false)
                    OGInjectKeyCode("MetaLeft", false, false)
                default:
                    break
                }
            case "reset_modifiers":
                OGResetInputModifiers()
            default:
                break
            }

        default:
            break
        }
    }

    private func startInboundRemoteSender(conn: PeerControlConnection, remoteIP: String, mediaPort: UInt16, sessionId: String, monitorId: String, fps: Int, bitrateMbps: Int, streamAudio: Bool) async {
        await stopInboundRemoteSender()
        let chosen = monitors.first(where: { $0.id == monitorId }) ?? monitors.first
        let dispID = UInt32(chosen?.id ?? "0") ?? CGMainDisplayID()
        let rawW = Double(chosen?.physW ?? 2560)
        let rawH = Double(chosen?.physH ?? 1600)
        let maxW = bitrateMbps >= 60 ? 2880.0 : 2560.0
        let maxH = bitrateMbps >= 60 ? 1880.0 : 1664.0
        let scale = min(1.0, min(maxW / max(1.0, rawW), maxH / max(1.0, rawH)))
        let w = max(640, Int(rawW * scale) & ~1)
        let h = max(360, Int(rawH * scale) & ~1)
        let safeFps = min(60, max(15, fps))

        inboundRemoteSessionId = sessionId
        inboundRemoteSessionHash = fnv1aHash32(sessionId)
        inboundRemoteDest = (ip: remoteIP, port: mediaPort)
        inboundRemoteConn = conn
        inboundRemoteMonitorId = dispID
        inboundAudioActive = streamAudio
        mediaUDP.sendPunch(toIP: remoteIP, toPort: mediaPort)

        let sHash = inboundRemoteSessionHash
        inboundRemoteEncoder.configure(width: w, height: h, fps: safeFps, bitrateMbps: bitrateMbps)
        inboundRemoteEncoder.onEncodedAnnexB = { [weak self] annexB, isKey in
            guard let self = self else { return }
            if let c = self.inboundRemoteConn {
                if !c.sendVideoFrame(sessionHash: sHash, annexB: annexB, isKeyframe: isKey) {
                    self.inboundRemoteEncoder.requestKeyframe()
                }
            } else if let dst = self.inboundRemoteDest {
                self.mediaUDP.sendVideoAnnexB(sessionHash: sHash, annexB: annexB, isKeyframe: isKey, toIP: dst.ip, toPort: dst.port)
            }
        }
        inboundRemoteCapture.onFrame = { [weak self] pix, pts in
            self?.inboundRemoteEncoder.encode(pixelBuffer: pix, pts: pts)
        }
        do {
            try await inboundRemoteCapture.start(displayID: dispID, width: w, height: h, fps: safeFps)
            syncSystemAudioTap()
        } catch {
            conn.sendJSON(["type": "remote_error", "errorCode": "ERR_NO_CAPTURE_SOURCE"])
            refreshPermissions()
            if !screenGranted && NSApp != nil {
                requestPermissionsSheet()
                NSApplication.shared.activate(ignoringOtherApps: true)
            }
            showToast(t("screenPermRequiredToast"))
        }
    }

    private func stopInboundRemoteSender() async {
        inboundRemoteSessionId = nil
        inboundRemoteSessionHash = 0
        inboundRemoteDest = nil
        inboundRemoteConn = nil
        inboundAudioActive = false
        await inboundRemoteCapture.stop()
        inboundRemoteEncoder.stop()
        OGResetInputModifiers()
        syncSystemAudioTap()
    }

    // MARK: - Host Per-Monitor LIFO Stack

    private func handleHostStackPush(peerId: String, peerName: String, platform: String, monitorId: String, sessionId: String) {
        for k in localMonitorStacks.keys {
            localMonitorStacks[k]?.removeAll(where: { $0.deviceId == peerId && $0.role == "extend" })
        }
        var stack = localMonitorStacks[monitorId] ?? [
            StackMember(deviceId: configStore.data.deviceId, deviceName: configStore.data.deviceName, platform: "darwin", role: "host")
        ]
        if stack.count >= 2 {
            let prevTop = stack[stack.count - 1]
            if prevTop.role == "extend" {
                controlServer.sendToPeer(prevTop.deviceId, message: ["type": "extend_state", "status": "parked", "monitorId": monitorId])
            }
        }
        stack.append(StackMember(deviceId: peerId, deviceName: peerName, platform: platform, role: "extend"))
        localMonitorStacks[monitorId] = stack

        let sHash = fnv1aHash32(sessionId)
        hostStackSessionHashes[peerId] = sHash
        activeStageSessionHash = sHash
        activeStageOwnerPeerId = peerId
        stageRenderer.flush()
        if let mon = monitors.first(where: { $0.id == monitorId }) ?? monitors.first {
            onOpenStageWindow?(mon)
        }
        controlServer.sendToPeer(peerId, message: ["type": "extend_state", "status": "active", "monitorId": monitorId])
        discovery.broadcastNow()
    }

    func popHostTopExternal(monitorId: String? = nil) {
        let key = monitorId ?? localMonitorStacks.keys.first ?? "1"
        guard var stack = localMonitorStacks[key], stack.count > 1 else { return }
        let popped = stack.removeLast()
        hostStackSessionHashes.removeValue(forKey: popped.deviceId)
        localMonitorStacks[key] = stack
        controlServer.sendToPeer(popped.deviceId, message: ["type": "extend_state", "status": "released", "monitorId": key])
        reconcileHostTop(monitorId: key)
    }

    private func handleHostStackRemove(peerId: String) {
        hostStackSessionHashes.removeValue(forKey: peerId)
        for k in Array(localMonitorStacks.keys) {
            if localMonitorStacks[k]?.contains(where: { $0.deviceId == peerId }) == true {
                localMonitorStacks[k]?.removeAll(where: { $0.deviceId == peerId && $0.role == "extend" })
                reconcileHostTop(monitorId: k)
            }
        }
    }

    private func reconcileHostTop(monitorId: String) {
        guard let stack = localMonitorStacks[monitorId], let top = stack.last else { return }
        if top.role == "extend" {
            activeStageOwnerPeerId = top.deviceId
            activeStageSessionHash = hostStackSessionHashes[top.deviceId] ?? 0
            stageRenderer.flush()
            controlServer.sendToPeer(top.deviceId, message: ["type": "extend_state", "status": "active", "monitorId": monitorId])
        } else {
            activeStageSessionHash = 0
            activeStageOwnerPeerId = nil
            onCloseStageWindow?()
        }
        discovery.broadcastNow()
    }

    func handlePeerDisconnected(_ peerId: String) {
        handleHostStackRemove(peerId: peerId)
        if extendHostId == peerId && extendStatus != "idle" {
            Task { await stopExtendSession(notifyHost: false) }
        }
        if remoteTarget?.deviceId == peerId {
            stopRemoteControlSession()
        }
    }

    func modeTitleKey(_ mode: String) -> String {
        switch mode {
        case "main": return "modeMain"
        case "second_only": return "modeSecondOnly"
        case "mirror": return "modeMirror"
        default: return "modeExtend"
        }
    }

    func applyRemoteNSCursor(_ shape: String) {
        switch shape {
        case "text": NSCursor.iBeam.set()
        case "pointer": NSCursor.pointingHand.set()
        case "ew-resize": NSCursor.resizeLeftRight.set()
        case "ns-resize": NSCursor.resizeUpDown.set()
        case "crosshair": NSCursor.crosshair.set()
        case "not-allowed": NSCursor.operationNotAllowed.set()
        default: NSCursor.arrow.set()
        }
    }
}
