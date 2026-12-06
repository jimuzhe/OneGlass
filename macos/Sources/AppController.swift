import Foundation
import AppKit
import Combine
import CoreGraphics
import ScreenCaptureKit

final class LockedStacksCache: @unchecked Sendable {
    private let lock = NSLock()
    private var rawDict: [String: [[String: String]]] = [:]

    func update(_ stacks: [String: [StackMember]]) {
        var mapped: [String: [[String: String]]] = [:]
        for (k, arr) in stacks {
            mapped[k] = arr.map { [
                "deviceId": $0.deviceId,
                "deviceName": $0.deviceName,
                "platform": $0.platform,
                "role": $0.role
            ] }
        }
        lock.lock()
        rawDict = mapped
        lock.unlock()
    }

    func snapshot() -> [String: [[String: String]]] {
        lock.lock()
        defer { lock.unlock() }
        return rawDict
    }
}

@MainActor
final class AppController: ObservableObject {
    nonisolated let configStore: ConfigStore
    let fileTransfer: FileTransferManager
    let discovery = DiscoveryService()
    nonisolated let controlServer: ControlServer
    nonisolated let mediaUDP = MediaDatagramChannel()
    nonisolated let stacksCache = LockedStacksCache()

    let remoteRenderer = AnnexBSampleLayerRenderer()
    let stageRenderer = AnnexBSampleLayerRenderer()
    let audioPlayer = PcmStreamPlayer()

    var outboundCapture = ScreenCaptureProducer()
    var outboundEncoder = HardwareH264Encoder()

    var inboundRemoteCapture = ScreenCaptureProducer()
    var inboundRemoteEncoder = HardwareH264Encoder()

    @Published var locale: String = "zh-Hans"
    @Published var activeTab: String = "stage" // "onboarding" | "stage" | "settings"
    @Published var settingsSubTab: String = "general" // "general" | "display" | "security" | "about"
    @Published var onboardingStep: Int = 0
    @Published var axGranted: Bool = true
    @Published var screenGranted: Bool = true

    @Published var monitors: [MonitorInfo] = []
    @Published var lanIPs: [String] = []
    @Published var peers: [PeerSnapshot] = []
    @Published var selectedHostId: String? = nil
    @Published var selectedMonitorByHost: [String: String] = [:]
    @Published var localMonitorStacks: [String: [StackMember]] = [:] {
        didSet {
            stacksCache.update(localMonitorStacks)
        }
    }
    var hostStackSessionHashes: [String: UInt32] = [:]

    @Published var extendStatus: String = "idle" // "idle" | "connecting" | "active" | "parked"
    @Published var extendHostId: String? = nil
    @Published var extendMonitorId: String? = nil
    @Published var activeExtendMode: String = "extend"
    @Published var extendLiveFps: Int = 0
    @Published var extendLiveMbps: Double = 0.0
    @Published var extendStreamW: Int = 0
    @Published var extendStreamH: Int = 0
    var extendLaunchGeneration: UInt64 = 0
    nonisolated let vdisplayQueue = DispatchQueue(label: "com.oneglass.vdisplay.ops", qos: .userInitiated)

    @Published var remoteTarget: PeerSnapshot? = nil
    @Published var remoteSessionId: String? = nil
    @Published var remoteMonitorId: String? = nil
    @Published var remoteCursorShape: String = "default"
    @Published var remoteFitActual: Bool = true
    @Published var remoteAudioMuted: Bool = false
    @Published var remoteSwapCmdCtrl: Bool = true
    @Published var remoteLiveFps: Int = 0
    @Published var remoteLiveMbps: Double = 0.0
    @Published var remoteIsFullscreen: Bool = false
    var remoteAutoEnteredFullscreen: Bool = false

    @Published var remoteFileRoot: String = "downloads"
    @Published var remoteFileSubPath: String = ""
    @Published var remoteFileEntries: [RemoteFileEntry] = []
    @Published var remoteFileLoading: Bool = false
    @Published var transferHud: TransferProgressInfo? = nil

    @Published var showPinSheet: Bool = false
    @Published var pinTargetPeer: PeerSnapshot? = nil
    @Published var pinErrorText: String = ""
    var pendingPinCallback: (() -> Void)? = nil
    var pendingPairContinuations: [String: CheckedContinuation<(Bool, String?, String?), Never>] = [:]
    var pendingExtendJoinContinuation: CheckedContinuation<(Bool, Bool, String?), Never>? = nil

    @Published var showBuyoutSheet: Bool = false
    @Published var showWifiGuideSheet: Bool = false
    @Published var showPermissionsSheet: Bool = false
    @Published var requireAxInSheet: Bool = false
    @Published var toastMessage: String? = nil

    private var liveScreenVerified: Bool = false
    var userDidOpenScreenSettings: Bool = false
    var promptedAxForCurrentSession: Bool = false
    private var appActiveObserver: NSObjectProtocol? = nil
    var pendingPermissionAction: (() -> Void)? = nil

    var outboundExtendSessionHash: UInt32 = 0
    var outboundExtendDest: (ip: String, port: UInt16)? = nil
    var outboundExtendConn: PeerControlConnection? = nil
    var peerMaxStreamWidth: [String: Int] = [:]

    var inboundRemoteSessionId: String? = nil
    var inboundRemoteSessionHash: UInt32 = 0
    var inboundRemoteDest: (ip: String, port: UInt16)? = nil
    var inboundRemoteConn: PeerControlConnection? = nil
    var inboundRemoteMonitorId: UInt32 = 0
    var inboundAudioActive = false

    var activeStageSessionHash: UInt32 = 0
    var activeStageOwnerPeerId: String? = nil
    var activeRemoteSessionHash: UInt32 = 0

    private var rxBytesAccum: Int = 0
    private var rxFramesAccum: Int = 0
    nonisolated(unsafe) private var txBytesAccum: Int = 0
    nonisolated(unsafe) private var txFramesAccum: Int = 0
    nonisolated private let txStatsLock = NSLock()
    private var statsTimer: Timer?
    private var onboardingTimer: Timer?

    var onOpenStageWindow: ((MonitorInfo) -> Void)?
    var onCloseStageWindow: (() -> Void)?

    var isDebugBuild: Bool {
        #if DEBUG
        return true
        #else
        return false
        #endif
    }

    init(customConfigDir: URL? = nil) {
        OGInstallSignalCleanupHandlers()
        let store = ConfigStore(customDir: customConfigDir)
        self.configStore = store
        let ft = FileTransferManager(configStore: store)
        self.fileTransfer = ft
        self.controlServer = ControlServer(configStore: store, fileManager: ft)
        self.locale = I18nCatalog.resolveLocale(store.data.language)
        self.remoteSwapCmdCtrl = store.data.remoteOptions.swapCmdCtrl
        let fill = store.data.remoteOptions.adaptiveAspectFill
        self.remoteFitActual = fill
        self.remoteRenderer.setScaleFitActual(fill)
        self.stageRenderer.setScaleFitActual(store.data.extendOptions.adaptiveAspectFill)
    }

    func setAdaptiveAspectFill(_ enabled: Bool, showFeedback: Bool = false) {
        configStore.data.extendOptions.adaptiveAspectFill = enabled
        configStore.data.remoteOptions.adaptiveAspectFill = enabled
        configStore.save()
        remoteFitActual = enabled
        remoteRenderer.setScaleFitActual(enabled)
        stageRenderer.setScaleFitActual(enabled)
        if let hid = extendHostId, extendStatus == "active" {
            controlServer.sendToPeer(hid, message: [
                "type": "extend_fill",
                "fillScreen": enabled
            ])
            Task { await launchOutboundExtendCapture() }
        }
        if showFeedback {
            showToast(t(enabled ? "fillModeOnToast" : "fillModeOffToast"))
        }
        objectWillChange.send()
    }

    func t(_ key: String, _ vars: [String: String] = [:]) -> String {
        I18nCatalog.tr(locale, key, vars)
    }

    var licenseState: EffectiveLicense {
        configStore.effectiveLicense(isDebug: isDebugBuild)
    }

    var likelyGatewayIP: String {
        if let first = lanIPs.first {
            let parts = first.split(separator: ".")
            if parts.count == 4 {
                return "\(parts[0]).\(parts[1]).\(parts[2]).1"
            }
        }
        return "192.168.1.1"
    }

    func showToast(_ msg: String) {
        toastMessage = msg
        let captured = msg
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.5) { [weak self] in
            if self?.toastMessage == captured {
                self?.toastMessage = nil
            }
        }
    }

    func startServices(ctrlPort: UInt16 = 42890, mediaPort: UInt16 = 42891, enableDiscovery: Bool = true) {
        refreshPermissions()
        refreshMonitorsAndIPs()
        ensureBaseHostStacks()

        fileTransfer.onProgress = { [weak self] info in
            Task { @MainActor [weak self] in
                guard let self = self else { return }
                self.transferHud = info
                if info.status == "done" && info.savedPath == nil {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 3.0) { [weak self] in
                        if self?.transferHud?.transferId == info.transferId {
                            self?.transferHud = nil
                        }
                    }
                }
            }
        }

        mediaUDP.start(preferredPort: mediaPort)
        controlServer.start(preferredPort: ctrlPort)

        controlServer.buildInfoDictionary = { [weak self] in
            guard let self = self else { return [:] }
            return self.buildBeaconOrInfoDict()
        }

        controlServer.onControlMessage = { [weak self] conn, msg in
            DispatchQueue.main.async { [weak self] in
                self?.handleControlMessage(conn: conn, msg: msg)
            }
        }

        controlServer.onBinaryMedia = { [weak self] pktType, flags, sHash, payload in
            guard let self = self, sHash != 0 else { return }
            if pktType == 0x01 {
                if sHash == self.activeRemoteSessionHash {
                    self.remoteRenderer.renderAnnexBFrame(payload)
                    let n = payload.count
                    Task { @MainActor [weak self] in
                        self?.rxFramesAccum += 1
                        self?.rxBytesAccum += n
                    }
                } else if sHash == self.activeStageSessionHash {
                    self.stageRenderer.renderAnnexBFrame(payload)
                }
            } else if pktType == 0x02 && payload.count > 4 {
                if sHash == self.activeRemoteSessionHash || sHash == self.activeStageSessionHash {
                    let b0 = payload.startIndex
                    let sr = (Int(payload[b0]) | (Int(payload[b0 + 1]) << 8)) * 100
                    let fr = Int(payload[b0 + 2]) | (Int(payload[b0 + 3]) << 8)
                    let pcm = payload.subdata(in: (b0 + 4)..<payload.endIndex)
                    self.audioPlayer.enqueueStereoInt16(pcm, frames: fr, sampleRate: sr)
                }
            } else if pktType == 0x03 && payload.count >= 4 {
                let b0 = payload.startIndex
                let cx = UInt16(payload[b0]) | (UInt16(payload[b0 + 1]) << 8)
                let cy = UInt16(payload[b0 + 2]) | (UInt16(payload[b0 + 3]) << 8)
                let nx = Double(cx) / 65535.0
                let ny = Double(cy) / 65535.0
                let isVirt = (flags & 0x01) != 0
                if sHash == self.outboundExtendSessionHash {
                    OGInjectMouseMove(0, isVirt, nx, ny)
                } else if sHash == self.inboundRemoteSessionHash {
                    OGInjectMouseMove(self.inboundRemoteMonitorId, false, nx, ny)
                }
            }
        }

        controlServer.onPeerDisconnected = { [weak self] pid in
            DispatchQueue.main.async { [weak self] in
                self?.handlePeerDisconnected(pid)
            }
        }

        mediaUDP.onVideoFrame = { [weak self] sHash, frameData, _, byteLen in
            guard let self = self else { return }
            if sHash == self.activeRemoteSessionHash && sHash != 0 {
                self.remoteRenderer.renderAnnexBFrame(frameData)
                Task { @MainActor [weak self] in
                    self?.rxFramesAccum += 1
                    self?.rxBytesAccum += byteLen
                }
            } else if sHash == self.activeStageSessionHash && sHash != 0 {
                self.stageRenderer.renderAnnexBFrame(frameData)
            }
        }

        mediaUDP.onNeedKeyframe = { [weak self] sHash in
            Task { @MainActor [weak self] in
                guard let self = self else { return }
                if sHash == self.activeRemoteSessionHash, let target = self.remoteTarget, let sid = self.remoteSessionId {
                    self.controlServer.sendToPeer(target.deviceId, message: ["type": "request_idr", "sessionId": sid])
                } else if sHash == self.activeStageSessionHash, let ownerId = self.activeStageOwnerPeerId {
                    self.controlServer.sendToPeer(ownerId, message: ["type": "request_idr"])
                }
            }
        }

        mediaUDP.onAudioPacket = { [weak self] sHash, pcmData, frames, sr in
            guard let self = self else { return }
            if (sHash == self.activeRemoteSessionHash || sHash == self.activeStageSessionHash) && sHash != 0 {
                self.audioPlayer.enqueueStereoInt16(pcmData, frames: frames, sampleRate: sr)
            }
        }

        mediaUDP.onPointerMove = { [weak self] sHash, isVirt, nx, ny in
            guard let self = self else { return }
            if sHash == self.outboundExtendSessionHash && sHash != 0 {
                OGInjectMouseMove(0, isVirt, nx, ny)
            } else if sHash == self.inboundRemoteSessionHash && sHash != 0 {
                OGInjectMouseMove(self.inboundRemoteMonitorId, false, nx, ny)
            }
        }

        discovery.buildBeaconPayload = { [weak self] in
            guard let self = self else { return nil }
            return try? JSONSerialization.data(withJSONObject: self.buildBeaconOrInfoDict())
        }

        discovery.onBeaconReceived = { [weak self] dict, senderIP in
            Task { @MainActor [weak self] in
                self?.ingestPeerDict(dict, fallbackIP: senderIP)
            }
        }
        if enableDiscovery {
            discovery.start()
        }

        statsTimer = Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.tickTelemetryAndPrunePeers()
            }
        }

        if appActiveObserver == nil {
            appActiveObserver = NotificationCenter.default.addObserver(
                forName: NSApplication.didBecomeActiveNotification,
                object: nil,
                queue: .main
            ) { [weak self] _ in
                Task { @MainActor [weak self] in
                    guard let self = self else { return }
                    self.refreshPermissions()
                    if self.userDidOpenScreenSettings && !self.screenGranted {
                        self.userDidOpenScreenSettings = false
                        if await self.verifyScreenCaptureLive() {
                            self.completePendingPermissionIfReady()
                        }
                    } else if self.showPermissionsSheet && self.screenGranted && (!self.requireAxInSheet || self.axGranted) {
                        self.completePendingPermissionIfReady()
                    }
                }
            }
        }
    }

    func shutdownAll() {
        statsTimer?.invalidate()
        onboardingTimer?.invalidate()
        if let obs = appActiveObserver {
            NotificationCenter.default.removeObserver(obs)
            appActiveObserver = nil
        }
        if let hostId = extendHostId {
            controlServer.sendToPeer(hostId, message: [
                "type": "extend_leave",
                "deviceId": configStore.data.deviceId,
                "monitorId": extendMonitorId ?? ""
            ])
        }
        if let rem = remoteTarget, let sid = remoteSessionId {
            controlServer.sendToPeer(rem.deviceId, message: ["type": "remote_stop", "sessionId": sid])
        }
        OGStopSystemAudioTap()
        OGDestroyVirtualDisplay()
        audioPlayer.stop()
        discovery.stop()
        controlServer.stop()
        mediaUDP.stop()
    }

    func refreshPermissions() {
        var ax: ObjCBool = false
        var sc: ObjCBool = false
        _ = OGCheckPermissions(&ax, &sc)
        axGranted = ax.boolValue
        if sc.boolValue {
            liveScreenVerified = true
        }
        screenGranted = sc.boolValue || liveScreenVerified
    }

    func verifyScreenCaptureLive() async -> Bool {
        refreshPermissions()
        if screenGranted { return true }
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
            if !content.displays.isEmpty {
                liveScreenVerified = true
                screenGranted = true
                return true
            }
        } catch {}
        return false
    }

    func openScreenCaptureSystemSettings() {
        userDidOpenScreenSettings = true
        OGRequestPermission("screenCapture")
    }

    func openAccessibilitySystemSettings() {
        OGRequestPermission("accessibility")
    }

    func requestPermissionsSheet(requireAx: Bool = false, then action: (() -> Void)? = nil) {
        pendingPermissionAction = action
        requireAxInSheet = requireAx
        refreshPermissions()
        showPermissionsSheet = true
        onboardingTimer?.invalidate()
        onboardingTimer = Timer.scheduledTimer(withTimeInterval: 0.7, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self = self else { return }
                if !self.showPermissionsSheet {
                    self.onboardingTimer?.invalidate()
                    self.onboardingTimer = nil
                    return
                }
                self.refreshPermissions()
                if self.screenGranted && (!self.requireAxInSheet || self.axGranted) {
                    self.completePendingPermissionIfReady()
                }
            }
        }
    }

    func completePendingPermissionIfReady() {
        guard screenGranted && (!requireAxInSheet || axGranted) else { return }
        onboardingTimer?.invalidate()
        onboardingTimer = nil
        requireAxInSheet = false
        configStore.data.onboardingCompleted = true
        configStore.save()
        showPermissionsSheet = false
        if let act = pendingPermissionAction {
            pendingPermissionAction = nil
            act()
        }
    }

    func dismissPermissionsSheet() {
        onboardingTimer?.invalidate()
        onboardingTimer = nil
        requireAxInSheet = false
        pendingPermissionAction = nil
        showPermissionsSheet = false
    }

    func updateLanguage(_ newPref: String) {
        configStore.data.language = newPref
        configStore.save()
        locale = I18nCatalog.resolveLocale(newPref)
        refreshMonitorsAndIPs()
    }

    func refreshMonitorsAndIPs() {
        let rawMons = OGListFormattedMonitors(t("builtInScreen"), t("externalMonitor"))
        var parsed: [MonitorInfo] = []
        for d in rawMons {
            parsed.append(MonitorInfo(
                id: (d["id"] as? String) ?? "1",
                name: (d["name"] as? String) ?? "Display",
                width: (d["width"] as? Int) ?? 1920,
                height: (d["height"] as? Int) ?? 1080,
                physX: (d["physX"] as? Int) ?? 0,
                physY: (d["physY"] as? Int) ?? 0,
                physW: (d["physW"] as? Int) ?? 1920,
                physH: (d["physH"] as? Int) ?? 1080,
                scale: (d["scale"] as? Double) ?? 1.0,
                internalScreen: (d["internal"] as? Bool) ?? false,
                primary: (d["primary"] as? Bool) ?? false
            ))
        }
        monitors = parsed
        lanIPs = DiscoveryService.localIPv4Addresses().map { $0.address }
    }

    private func ensureBaseHostStacks() {
        for m in monitors {
            if localMonitorStacks[m.id] == nil || localMonitorStacks[m.id]?.isEmpty == true {
                localMonitorStacks[m.id] = [
                    StackMember(deviceId: configStore.data.deviceId, deviceName: configStore.data.deviceName, platform: "darwin", role: "host")
                ]
            }
        }
    }

    nonisolated private func buildBeaconOrInfoDict() -> [String: Any] {
        let data = configStore.data
        let rawMons = OGListFormattedMonitors("Built-in", "External")
        return [
            "magic": "ONEGLASS_V2",
            "deviceId": data.deviceId,
            "deviceName": data.deviceName,
            "platform": "darwin",
            "ctrlPort": Int(controlServer.boundPort),
            "mediaPort": Int(mediaUDP.boundPort),
            "isDisplayHost": data.isDisplayHost,
            "requirePin": data.requirePinPairing,
            "monitors": rawMons,
            "monitorStacks": stacksCache.snapshot()
        ]
    }

    private func ingestPeerDict(_ dict: [String: Any], fallbackIP: String) {
        guard let devId = dict["deviceId"] as? String, devId != configStore.data.deviceId else { return }
        let name = (dict["deviceName"] as? String) ?? "Peer"
        let plat = (dict["platform"] as? String) ?? "win32"
        let cPort = UInt16((dict["ctrlPort"] as? Int) ?? 42890)
        let mPort = UInt16((dict["mediaPort"] as? Int) ?? 42891)
        let isHost = (dict["isDisplayHost"] as? Bool) ?? false
        let reqPin = (dict["requirePin"] as? Bool) ?? true

        var mons: [MonitorInfo] = []
        if let rawMons = dict["monitors"],
           let mData = try? JSONSerialization.data(withJSONObject: rawMons),
           let decoded = try? JSONDecoder().decode([MonitorInfo].self, from: mData) {
            mons = decoded
        }

        var stacks: [String: [StackMember]] = [:]
        if let rawStacks = dict["monitorStacks"],
           let sData = try? JSONSerialization.data(withJSONObject: rawStacks),
           let decodedS = try? JSONDecoder().decode([String: [StackMember]].self, from: sData) {
            stacks = decodedS
        }

        let trusted = !reqPin || configStore.data.trustedPeers[devId] != nil
        if let idx = peers.firstIndex(where: { $0.deviceId == devId }) {
            var updated = peers[idx]
            updated.deviceName = name
            updated.platform = plat
            updated.ip = fallbackIP
            updated.ctrlPort = cPort
            updated.mediaPort = mPort
            updated.isDisplayHost = isHost
            updated.requirePin = reqPin
            updated.trusted = trusted
            if !mons.isEmpty { updated.monitors = mons }
            if !stacks.isEmpty { updated.monitorStacks = stacks }
            updated.lastSeen = Date()
            peers[idx] = updated
        } else {
            let snap = PeerSnapshot(
                deviceId: devId,
                deviceName: name,
                platform: plat,
                ip: fallbackIP,
                ctrlPort: cPort,
                mediaPort: mPort,
                isDisplayHost: isHost,
                requirePin: reqPin,
                trusted: trusted,
                latencyMs: nil,
                monitors: mons,
                monitorStacks: stacks,
                lastSeen: Date()
            )
            peers.append(snap)
            probePeerRTT(snap)
        }
    }

    private func probePeerRTT(_ peer: PeerSnapshot) {
        guard let url = URL(string: "http://\(peer.ip):\(peer.ctrlPort)/ping") else { return }
        let t0 = DispatchTime.now().uptimeNanoseconds
        Task {
            var req = URLRequest(url: url, timeoutInterval: 1.5)
            req.httpMethod = "GET"
            if let (_, resp) = try? await URLSession.shared.data(for: req),
               (resp as? HTTPURLResponse)?.statusCode == 200 {
                let rtt = Int((DispatchTime.now().uptimeNanoseconds - t0) / 1_000_000)
                if let idx = self.peers.firstIndex(where: { $0.deviceId == peer.deviceId }) {
                    self.peers[idx].latencyMs = max(1, rtt)
                }
            }
        }
    }

    func addManualIP(_ rawInput: String) async {
        let trimmed = rawInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        let parts = trimmed.split(separator: ":")
        let host = String(parts[0])
        let port = parts.count > 1 ? (UInt16(parts[1]) ?? 42890) : 42890
        guard let url = URL(string: "http://\(host):\(port)/info") else { return }
        do {
            let (data, _) = try await URLSession.shared.data(from: url)
            if let dict = try JSONSerialization.jsonObject(with: data) as? [String: Any] {
                ingestPeerDict(dict, fallbackIP: host)
                activeTab = "stage"
                if let name = dict["deviceName"] as? String {
                    showToast(t("connectedPeerToast", ["name": name]))
                }
            }
        } catch {
            showToast(t("ERR_CONNECT_FAILED"))
        }
    }

    nonisolated func recordOutboundVideoFrame(bytes: Int) {
        txStatsLock.lock()
        txFramesAccum += 1
        txBytesAccum += bytes
        txStatsLock.unlock()
    }

    private func tickTelemetryAndPrunePeers() {
        if remoteSessionId != nil {
            remoteLiveFps = rxFramesAccum
            remoteLiveMbps = (Double(rxBytesAccum * 8) / 1_000_000.0 * 10).rounded() / 10
        }
        rxFramesAccum = 0
        rxBytesAccum = 0

        txStatsLock.lock()
        let txF = txFramesAccum
        let txB = txBytesAccum
        txFramesAccum = 0
        txBytesAccum = 0
        txStatsLock.unlock()

        if extendStatus == "active" {
            extendLiveFps = txF
            extendLiveMbps = (Double(txB * 8) / 1_000_000.0 * 10).rounded() / 10
        } else if extendStatus != "parked" {
            extendLiveFps = 0
            extendLiveMbps = 0.0
        }

        let cutoff = Date().addingTimeInterval(-9.0)
        peers.removeAll { $0.lastSeen < cutoff && $0.deviceId != extendHostId && $0.deviceId != remoteTarget?.deviceId }
        for p in peers {
            probePeerRTT(p)
        }
    }
}
