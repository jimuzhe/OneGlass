import Foundation
import AppKit
import Combine
import CoreGraphics
import CryptoKit
import ScreenCaptureKit
import UniformTypeIdentifiers

final class LockedStacksCache: @unchecked Sendable {
    private let lock = NSLock()
    private var rawDict: [String: [[String: String]]] = [:]
    private var rawMonitors: [[String: Any]] = []
    private var peerIPs: [String] = []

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

    func updateMonitors(_ mons: [[String: Any]]) {
        lock.lock()
        rawMonitors = mons
        lock.unlock()
    }

    func updatePeerIPs(_ ips: [String]) {
        lock.lock()
        peerIPs = ips
        lock.unlock()
    }

    func snapshot() -> [String: [[String: String]]] {
        lock.lock()
        defer { lock.unlock() }
        return rawDict
    }

    func snapshotMonitors() -> [[String: Any]] {
        lock.lock()
        defer { lock.unlock() }
        return rawMonitors
    }

    func snapshotPeerIPs() -> [String] {
        lock.lock()
        defer { lock.unlock() }
        return peerIPs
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
    @Published var remoteFitActual: Bool = false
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

    @Published var showWifiGuideSheet: Bool = false
    @Published var showPermissionsSheet: Bool = false
    @Published var requireAxInSheet: Bool = false
    @Published var toastMessage: String? = nil
    @Published var updateCheckState: String = "idle" // "idle" | "checking" | "upToDate" | "available" | "downloading" | "installing"
    @Published var updateDownloadPercent: Int = 0
    @Published var latestAvailableVersion: String? = nil
    @Published var clamshellAwakeActive: Bool = false
    @Published var displayAudioVolume: Double = 0.75
    @Published var displayAudioMuted: Bool = false
    var lastNonZeroDisplayVolume: Double = 0.75
    @Published var extendHostPeeked: Bool = false
    @Published var stageHostPeeked: Bool = false
    var lastPasteboardChangeCount: Int = NSPasteboard.general.changeCount
    var lastSyncedClipboardText: String = ""

    var isArmingClamshellGuard: Bool = false
    var wasPhysicalDisplayOnline: Bool = true
    var inboundRemoteUsesVirtualDisplay: Bool = false
    private let clamshellAuthQueue = DispatchQueue(label: "com.oneglass.clamshell.auth", qos: .userInitiated)

    private var liveScreenVerified: Bool = false
    var userDidOpenScreenSettings: Bool = false
    var promptedAxForCurrentSession: Bool = false
    private var appActiveObserver: NSObjectProtocol? = nil
    private var screenParamsObserver: NSObjectProtocol? = nil
    var pendingPermissionAction: (() -> Void)? = nil

    var peerLastSeen: [String: Date] = [:]
    var lastPingSentAt: [String: TimeInterval] = [:]
    var lastPongAt: [String: TimeInterval] = [:]
    var lastSocketProbeAt: [String: TimeInterval] = [:]
    private let rttProbeQueue = DispatchQueue(label: "com.oneglass.rtt.probe", qos: .utility, attributes: .concurrent)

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
    var onShowStagePeekChanged: ((Bool) -> Void)?

    init(customConfigDir: URL? = nil) {
        OGInstallSignalCleanupHandlers()
        let store = ConfigStore(customDir: customConfigDir)
        self.configStore = store
        let ft = FileTransferManager(configStore: store)
        self.fileTransfer = ft
        self.controlServer = ControlServer(configStore: store, fileManager: ft)
        self.locale = I18nCatalog.resolveLocale(store.data.language)
        self.remoteSwapCmdCtrl = store.data.remoteOptions.swapCmdCtrl
        let remoteFill = store.data.remoteOptions.fillScreen
        self.remoteFitActual = remoteFill
        self.remoteRenderer.setScaleFitActual(remoteFill)
        self.stageRenderer.setScaleFitActual(store.data.extendOptions.adaptiveAspectFill)
    }

    func setAdaptiveAspectFill(_ enabled: Bool, showFeedback: Bool = false) {
        configStore.data.extendOptions.adaptiveAspectFill = enabled
        configStore.save()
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

    func setRemoteFillScreen(_ enabled: Bool, showFeedback: Bool = false) {
        configStore.data.remoteOptions.fillScreen = enabled
        configStore.save()
        remoteFitActual = enabled
        remoteRenderer.setScaleFitActual(enabled)
        if showFeedback {
            showToast(t(enabled ? "fillModeOnToast" : "fillModeOffToast"))
        }
        objectWillChange.send()
    }

    func setDisplayAudioVolume(_ value: Double) {
        let clamped = max(0.0, min(1.0, value))
        let muted = clamped <= 0.005
        if clamped > 0.05 {
            lastNonZeroDisplayVolume = clamped
        }
        if abs(displayAudioVolume - clamped) >= 0.002 {
            displayAudioVolume = clamped
        }
        if displayAudioMuted != muted {
            displayAudioMuted = muted
        }
        OGSetEffectiveOutputVolume(Float(clamped), muted)
    }

    func toggleDisplayAudioMute() {
        if displayAudioMuted || displayAudioVolume <= 0.005 {
            let restore = max(0.15, lastNonZeroDisplayVolume)
            setDisplayAudioVolume(restore)
        } else {
            displayAudioMuted = true
            OGSetEffectiveOutputVolume(Float(displayAudioVolume), true)
        }
    }

    func ensureDisplayAudioUnmutedWhenActivated() {
        if displayAudioMuted || displayAudioVolume <= 0.005 {
            let restore = max(0.25, lastNonZeroDisplayVolume)
            setDisplayAudioVolume(restore)
        }
    }

    func setLaunchAtLogin(_ enabled: Bool) {
        let agentsDir = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/LaunchAgents", isDirectory: true)
        let plistURL = agentsDir.appendingPathComponent("com.oneglass.app.plist")
        if enabled {
            try? FileManager.default.createDirectory(at: agentsDir, withIntermediateDirectories: true)
            let execPath = Bundle.main.executablePath ?? "/Applications/OneGlass.app/Contents/MacOS/OneGlass"
            let plistDict: [String: Any] = [
                "Label": "com.oneglass.app",
                "ProgramArguments": [execPath, "--background"],
                "RunAtLoad": true,
                "ProcessType": "Interactive"
            ]
            if let data = try? PropertyListSerialization.data(fromPropertyList: plistDict, format: .xml, options: 0) {
                try? data.write(to: plistURL, options: .atomic)
            }
        } else {
            try? FileManager.default.removeItem(at: plistURL)
        }
        configStore.data.launchAtLogin = enabled
        configStore.save()
        showToast(t(enabled ? "launchAtLoginOnToast" : "launchAtLoginOffToast"))
        objectWillChange.send()
    }

    func pollAndBroadcastClipboardIfNeeded() {
        let curCount = NSPasteboard.general.changeCount
        guard curCount != lastPasteboardChangeCount else { return }
        lastPasteboardChangeCount = curCount
        guard configStore.data.syncClipboard else { return }

        var targets = Set<String>()
        if let hid = extendHostId, extendStatus == "active" || extendStatus == "parked" {
            targets.insert(hid)
        }
        if let owner = activeStageOwnerPeerId, activeStageSessionHash != 0 {
            targets.insert(owner)
        }
        if let rem = remoteTarget, remoteSessionId != nil {
            targets.insert(rem.deviceId)
        }
        if let inPid = inboundRemoteConn?.peerId, inboundRemoteSessionId != nil, !inPid.isEmpty {
            targets.insert(inPid)
        }
        guard !targets.isEmpty else { return }
        guard let txt = NSPasteboard.general.string(forType: .string),
              !txt.isEmpty,
              txt.utf8.count <= 262_144,
              txt != lastSyncedClipboardText else { return }

        lastSyncedClipboardText = txt
        for pid in targets {
            controlServer.sendToPeer(pid, message: ["type": "clipboard_sync", "text": txt])
        }
    }

    func pickAndSendFiles(to peer: PeerSnapshot) {
        if peer.requirePin && !peer.trusted {
            promptPin(for: peer) { [weak self] in
                Task { @MainActor [weak self] in
                    if let updated = self?.peers.first(where: { $0.deviceId == peer.deviceId }) {
                        self?.pickAndSendFiles(to: updated)
                    }
                }
            }
            return
        }
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = true
        panel.title = t("dialogPickFilesTitle")
        if panel.runModal() == .OK, !panel.urls.isEmpty {
            let urls = panel.urls
            Task {
                await fileTransfer.sendFiles(to: peer, fileURLs: urls)
            }
        }
    }

    func sendDroppedProviders(_ providers: [NSItemProvider], to peer: PeerSnapshot) -> Bool {
        if peer.requirePin && !peer.trusted {
            promptPin(for: peer) { [weak self] in
                Task { @MainActor [weak self] in
                    if let updated = self?.peers.first(where: { $0.deviceId == peer.deviceId }) {
                        _ = self?.sendDroppedProviders(providers, to: updated)
                    }
                }
            }
            return true
        }
        Task {
            var urls: [URL] = []
            for prov in providers {
                if let item = try? await prov.loadItem(forTypeIdentifier: UTType.fileURL.identifier),
                   let data = item as? Data,
                   let u = URL(dataRepresentation: data, relativeTo: nil) {
                    urls.append(u)
                }
            }
            if !urls.isEmpty {
                await fileTransfer.sendFiles(to: peer, fileURLs: urls)
            }
        }
        return true
    }

    var hasActiveStreamingOrControlSession: Bool {
        extendStatus == "active"
            || extendStatus == "connecting"
            || remoteSessionId != nil
            || activeStageSessionHash != 0
            || inboundRemoteSessionId != nil
    }

    func setPreventClamshellSleep(_ enabled: Bool) {
        let dir = configStore.clamshellGuardDirPath
        if !enabled {
            configStore.data.preventClamshellSleep = false
            configStore.save()
            OGSetClamshellSessionActive(dir, false)
            OGDisarmClamshellGuard(dir)
            if clamshellAwakeActive { clamshellAwakeActive = false }
            showToast(t("clamshellDisabledToast"))
            objectWillChange.send()
            return
        }

        if isArmingClamshellGuard { return }
        if OGIsClamshellGuardArmed(dir) {
            configStore.data.preventClamshellSleep = true
            configStore.save()
            syncPowerAndClamshellState()
            showToast(t("clamshellEnabledToast"))
            objectWillChange.send()
            return
        }

        isArmingClamshellGuard = true
        configStore.data.preventClamshellSleep = true
        objectWillChange.send()

        clamshellAuthQueue.async { [weak self] in
            let ok = OGEnsureClamshellGuardArmed(dir)
            Task { @MainActor [weak self] in
                guard let self = self else { return }
                self.isArmingClamshellGuard = false
                if ok {
                    self.configStore.data.preventClamshellSleep = true
                    self.configStore.save()
                    self.syncPowerAndClamshellState()
                    self.showToast(self.t("clamshellEnabledToast"))
                } else {
                    self.configStore.data.preventClamshellSleep = false
                    self.configStore.save()
                    OGDisarmClamshellGuard(dir)
                    if self.clamshellAwakeActive { self.clamshellAwakeActive = false }
                    self.showToast(self.t("clamshellAuthCancelledToast"))
                }
                self.objectWillChange.send()
            }
        }
    }

    func syncPowerAndClamshellState() {
        let active = hasActiveStreamingOrControlSession
        OGSetIdleSleepAssertion(active, "OneGlass Active Session")

        let dir = configStore.clamshellGuardDirPath
        let wantClamshell = active && configStore.data.preventClamshellSleep
        if !wantClamshell {
            OGSetClamshellSessionActive(dir, false)
            if clamshellAwakeActive {
                clamshellAwakeActive = false
            }
            return
        }

        if OGIsClamshellGuardArmed(dir) {
            OGSetClamshellSessionActive(dir, true)
            if !clamshellAwakeActive {
                clamshellAwakeActive = true
            }
        } else if !isArmingClamshellGuard && NSApp != nil {
            isArmingClamshellGuard = true
            clamshellAuthQueue.async { [weak self] in
                let ok = OGEnsureClamshellGuardArmed(dir)
                Task { @MainActor [weak self] in
                    guard let self = self else { return }
                    self.isArmingClamshellGuard = false
                    if ok {
                        self.syncPowerAndClamshellState()
                    } else {
                        self.configStore.data.preventClamshellSleep = false
                        self.configStore.save()
                        OGDisarmClamshellGuard(dir)
                        if self.clamshellAwakeActive { self.clamshellAwakeActive = false }
                        self.showToast(self.t("clamshellAuthCancelledToast"))
                        self.objectWillChange.send()
                    }
                }
            }
        }
    }

    func t(_ key: String, _ vars: [String: String] = [:]) -> String {
        I18nCatalog.tr(locale, key, vars)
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
        wasPhysicalDisplayOnline = OGHasOnlinePhysicalDisplay()
        var initMuted: ObjCBool = false
        let initVol = Double(OGGetEffectiveOutputVolume(&initMuted))
        displayAudioVolume = initVol
        displayAudioMuted = initMuted.boolValue
        if initVol > 0.05 {
            lastNonZeroDisplayVolume = initVol
        }
        OGStartSystemVolumeMonitor { [weak self] vol, isMuted in
            guard let self = self else { return }
            let nextV = Double(vol)
            if abs(self.displayAudioVolume - nextV) >= 0.005 {
                self.displayAudioVolume = nextV
            }
            if self.displayAudioMuted != isMuted {
                self.displayAudioMuted = isMuted
            }
            if nextV > 0.05 {
                self.lastNonZeroDisplayVolume = nextV
            }
        }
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
        discovery.knownUnicastIPs = { [weak self] in
            self?.stacksCache.snapshotPeerIPs() ?? []
        }

        discovery.onBeaconReceived = { [weak self] dict, senderIP in
            Task { @MainActor [weak self] in
                self?.ingestPeerDict(dict, fallbackIP: senderIP)
            }
        }
        if enableDiscovery {
            discovery.start()
            DispatchQueue.main.asyncAfter(deadline: .now() + 4.0) { [weak self] in
                self?.checkForUpdates(manual: false)
            }
        }

        statsTimer = Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.tickTelemetryAndPrunePeers()
            }
        }

        if screenParamsObserver == nil {
            screenParamsObserver = NotificationCenter.default.addObserver(
                forName: NSApplication.didChangeScreenParametersNotification,
                object: nil,
                queue: .main
            ) { [weak self] _ in
                Task { @MainActor [weak self] in
                    self?.handleScreenParametersChanged()
                }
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
        if let sObs = screenParamsObserver {
            NotificationCenter.default.removeObserver(sObs)
            screenParamsObserver = nil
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
        OGStopSystemVolumeMonitor()
        OGDestroyVirtualDisplay()
        OGSetIdleSleepAssertion(false, "")
        OGDisarmClamshellGuard(configStore.clamshellGuardDirPath)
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
        let neutralMons = OGListFormattedMonitors("Built-in", "External")
        stacksCache.updateMonitors(neutralMons)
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
        if monitors != parsed {
            monitors = parsed
        }
        let nextIPs = DiscoveryService.localIPv4Addresses().map { $0.address }
        if lanIPs != nextIPs {
            lanIPs = nextIPs
        }
    }

    private func ensureBaseHostStacks() {
        let ids = monitors.isEmpty ? ["1"] : monitors.map { $0.id }
        for mid in ids {
            if localMonitorStacks[mid] == nil || localMonitorStacks[mid]?.isEmpty == true {
                localMonitorStacks[mid] = [
                    StackMember(deviceId: configStore.data.deviceId, deviceName: configStore.data.deviceName, platform: "darwin", role: "host")
                ]
            }
        }
    }

    nonisolated private func buildBeaconOrInfoDict() -> [String: Any] {
        let data = configStore.data
        var rawMons = stacksCache.snapshotMonitors()
        if rawMons.isEmpty {
            rawMons = OGListFormattedMonitors("Built-in", "External")
            stacksCache.updateMonitors(rawMons)
        }
        return [
            "magic": "ONEGLASS_V2",
            "deviceId": data.deviceId,
            "deviceName": data.deviceName,
            "platform": "darwin",
            "ctrlPort": Int(controlServer.boundPort),
            "mediaPort": Int(mediaUDP.boundPort),
            "isDisplayHost": data.isDisplayHost,
            "requirePin": data.requirePinPairing,
            "aiControlEnabled": data.allowRemoteAiControl,
            "monitors": rawMons,
            "monitorStacks": stacksCache.snapshot()
        ]
    }

    private func ingestPeerDict(_ dict: [String: Any], fallbackIP: String) {
        guard let devId = dict["deviceId"] as? String, devId != configStore.data.deviceId else { return }
        let now = Date()
        peerLastSeen[devId] = now

        let name = (dict["deviceName"] as? String) ?? "Peer"
        let plat = (dict["platform"] as? String) ?? "win32"
        let cPort = UInt16((dict["ctrlPort"] as? Int) ?? 42890)
        let mPort = UInt16((dict["mediaPort"] as? Int) ?? 42891)
        let isHost = (dict["isDisplayHost"] as? Bool) ?? false
        let reqPin = (dict["requirePin"] as? Bool) ?? true
        let aiEnabled = (dict["aiControlEnabled"] as? Bool) ?? false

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
            let cur = peers[idx]
            let nextMons = mons.isEmpty ? cur.monitors : mons
            let nextStacks = stacks.isEmpty ? cur.monitorStacks : stacks
            let changed = cur.deviceName != name
                || cur.platform != plat
                || cur.ip != fallbackIP
                || cur.ctrlPort != cPort
                || cur.mediaPort != mPort
                || cur.isDisplayHost != isHost
                || cur.requirePin != reqPin
                || cur.trusted != trusted
                || cur.aiControlEnabled != aiEnabled
                || cur.monitors != nextMons
                || cur.monitorStacks != nextStacks
            if changed {
                var updated = cur
                updated.deviceName = name
                updated.platform = plat
                updated.ip = fallbackIP
                updated.ctrlPort = cPort
                updated.mediaPort = mPort
                updated.isDisplayHost = isHost
                updated.requirePin = reqPin
                updated.trusted = trusted
                updated.aiControlEnabled = aiEnabled
                updated.monitors = nextMons
                updated.monitorStacks = nextStacks
                updated.lastSeen = now
                peers[idx] = updated
                stacksCache.updatePeerIPs(peers.map { $0.ip })
                persistLivePeersCache()
            }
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
                aiControlEnabled: aiEnabled,
                latencyMs: nil,
                monitors: mons,
                monitorStacks: stacks,
                lastSeen: now
            )
            peers.append(snap)
            stacksCache.updatePeerIPs(peers.map { $0.ip })
            persistLivePeersCache()
            probePeerRTT(snap, nowSec: ProcessInfo.processInfo.systemUptime)
        }
    }

    func persistLivePeersCache() {
        let items: [[String: Any]] = peers.map { p in
            [
                "deviceId": p.deviceId,
                "deviceName": p.deviceName,
                "platform": p.platform,
                "ip": p.ip,
                "ctrlPort": Int(p.ctrlPort),
                "trusted": p.trusted,
                "aiControlEnabled": p.aiControlEnabled,
                "monitors": p.monitors.map { m in
                    ["id": m.id, "name": m.name, "width": m.width, "height": m.height, "physW": m.physW, "physH": m.physH]
                }
            ]
        }
        if let d = try? JSONSerialization.data(withJSONObject: ["updatedAt": Int64(Date().timeIntervalSince1970 * 1000), "peers": items], options: [.prettyPrinted]) {
            try? d.write(to: configStore.livePeersURL, options: .atomic)
        }
    }

    func copyMcpConfigToClipboard() {
        let execPath = Bundle.main.executablePath ?? "/Applications/OneGlass.app/Contents/MacOS/OneGlass"
        let snippet = """
        {
          "mcpServers": {
            "oneglass": {
              "command": "\(execPath)",
              "args": ["--mcp"]
            }
          }
        }
        """
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(snippet, forType: .string)
        showToast(t("copiedMcpConfigToast"))
    }

    func copyCliExampleToClipboard() {
        let execPath = Bundle.main.executablePath ?? "/Applications/OneGlass.app/Contents/MacOS/OneGlass"
        let cmd = "\"\(execPath)\" cli peers"
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(cmd, forType: .string)
        showToast(t("copiedCliExampleToast"))
    }

    func applyPeerLatency(deviceId: String, rttMs: Int) {
        let clean = max(1, rttMs)
        guard let idx = peers.firstIndex(where: { $0.deviceId == deviceId }) else { return }
        if let old = peers[idx].latencyMs, abs(old - clean) < 2 {
            return
        }
        peers[idx].latencyMs = clean
    }

    private func probePeerRTT(_ peer: PeerSnapshot, nowSec: TimeInterval) {
        let pid = peer.deviceId
        if let conn = controlServer.connection(for: pid) {
            if nowSec - (lastPingSentAt[pid] ?? 0) >= 2.0 {
                lastPingSentAt[pid] = nowSec
                let t0 = Int64(bitPattern: DispatchTime.now().uptimeNanoseconds)
                conn.sendJSON(["type": "ping", "t0": t0])
            }
            // If peer supports control-channel pong (or hasn't timed out yet), never open extra TCP sockets!
            let lastPong = lastPongAt[pid] ?? 0
            if lastPong > 0 && (nowSec - lastPong) < 9.0 {
                return
            }
            if peer.latencyMs != nil && (nowSec - (lastSocketProbeAt[pid] ?? 0)) < 10.0 {
                return
            }
        } else {
            let appVisible = (NSApp?.isActive == true)
            if peer.latencyMs != nil && (!appVisible || (nowSec - (lastSocketProbeAt[pid] ?? 0)) < 6.0) {
                return
            }
        }

        lastSocketProbeAt[pid] = nowSec
        let ip = peer.ip
        let port = peer.ctrlPort
        rttProbeQueue.async { [weak self] in
            guard let rtt = Self.posixHttpPingMs(ip: ip, port: port) else { return }
            Task { @MainActor [weak self] in
                self?.applyPeerLatency(deviceId: pid, rttMs: rtt)
            }
        }
    }

    nonisolated private static func posixHttpPingMs(ip: String, port: UInt16) -> Int? {
        let fd = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP)
        guard fd >= 0 else { return nil }
        defer { close(fd) }

        var yes: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &yes, socklen_t(MemoryLayout<Int32>.size))
        setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &yes, socklen_t(MemoryLayout<Int32>.size))
        var tv = timeval(tv_sec: 1, tv_usec: 200_000)
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))

        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = port.bigEndian
        guard inet_pton(AF_INET, ip, &addr.sin_addr) == 1 else { return nil }

        let t0 = DispatchTime.now().uptimeNanoseconds
        let rc = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.connect(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard rc == 0 else { return nil }

        let req = "GET /ping HTTP/1.1\r\nHost: \(ip)\r\nConnection: close\r\n\r\n"
        let wrote = req.withCString { ptr in
            Darwin.send(fd, ptr, req.utf8.count, 0)
        }
        guard wrote > 0 else { return nil }

        var buf = [UInt8](repeating: 0, count: 256)
        let n = Darwin.recv(fd, &buf, buf.count, 0)
        guard n >= 12 else { return nil }
        let head = String(decoding: buf.prefix(16), as: UTF8.self)
        guard head.contains("200") else { return nil }
        return max(1, Int((DispatchTime.now().uptimeNanoseconds - t0) / 1_000_000))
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
        let isStreamingNow = (extendStatus == "active"
            || remoteSessionId != nil
            || activeStageSessionHash != 0
            || inboundRemoteSessionId != nil)
        discovery.setStreamingActive(isStreamingNow)
        syncPowerAndClamshellState()
        pollAndBroadcastClipboardIfNeeded()

        if remoteSessionId != nil {
            let nextMbps = (Double(rxBytesAccum * 8) / 1_000_000.0 * 10).rounded() / 10
            if remoteLiveFps != rxFramesAccum { remoteLiveFps = rxFramesAccum }
            if remoteLiveMbps != nextMbps { remoteLiveMbps = nextMbps }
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
            let nextMbps = (Double(txB * 8) / 1_000_000.0 * 10).rounded() / 10
            if extendLiveFps != txF { extendLiveFps = txF }
            if extendLiveMbps != nextMbps { extendLiveMbps = nextMbps }
        } else if extendStatus != "parked" {
            if extendLiveFps != 0 { extendLiveFps = 0 }
            if extendLiveMbps != 0.0 { extendLiveMbps = 0.0 }
        }

        let cutoff = Date().addingTimeInterval(-15.0)
        let beforeCount = peers.count
        peers.removeAll { p in
            let seen = peerLastSeen[p.deviceId] ?? p.lastSeen
            return seen < cutoff && p.deviceId != extendHostId && p.deviceId != remoteTarget?.deviceId
        }
        if peers.count != beforeCount {
            stacksCache.updatePeerIPs(peers.map { $0.ip })
        }

        let nowSec = ProcessInfo.processInfo.systemUptime
        for p in peers {
            probePeerRTT(p, nowSec: nowSec)
        }
    }

    var currentAppVersion: String {
        (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "2.0.0"
    }

    nonisolated private static func compareSemVer(_ a: String, _ b: String) -> Int {
        let pa = a.trimmingCharacters(in: CharacterSet(charactersIn: "vV ")).split(separator: ".").map { Int($0) ?? 0 }
        let pb = b.trimmingCharacters(in: CharacterSet(charactersIn: "vV ")).split(separator: ".").map { Int($0) ?? 0 }
        let count = max(pa.count, pb.count)
        for i in 0..<count {
            let va = i < pa.count ? pa[i] : 0
            let vb = i < pb.count ? pb[i] : 0
            if va != vb { return va > vb ? 1 : -1 }
        }
        return 0
    }

    func checkForUpdates(manual: Bool) {
        if updateCheckState == "checking" || updateCheckState == "downloading" || updateCheckState == "installing" { return }
        guard let url = URL(string: AppLinks.versionApi) else { return }
        if manual {
            updateCheckState = "checking"
        }
        let localVer = currentAppVersion
        Task {
            var req = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 6.0)
            req.httpMethod = "GET"
            do {
                let (data, resp) = try await URLSession.shared.data(for: req)
                guard (resp as? HTTPURLResponse)?.statusCode == 200,
                      let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any],
                      let remoteVer = obj["version"] as? String,
                      !remoteVer.isEmpty else {
                    if manual {
                        self.updateCheckState = "idle"
                        self.showToast(self.t("updateCheckFailed"))
                    }
                    return
                }
                if Self.compareSemVer(remoteVer, localVer) > 0 {
                    self.latestAvailableVersion = remoteVer
                    self.updateCheckState = "available"
                    if manual {
                        self.showToast(self.t("updateFoundToast", ["ver": remoteVer]))
                    }
                } else {
                    self.latestAvailableVersion = nil
                    self.updateCheckState = "upToDate"
                    if manual {
                        self.showToast(self.t("upToDateToast", ["ver": localVer]))
                    }
                }
            } catch {
                if manual {
                    self.updateCheckState = "idle"
                    self.showToast(self.t("updateCheckFailed"))
                }
            }
        }
    }

    nonisolated private static func shSingleQuote(_ path: String) -> String {
        "'" + path.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }

    nonisolated private static func fetchExpectedSha256(assetName: String) async -> String? {
        let urls = [
            AppLinks.sha256Sums,
            "https://github.com/jimuzhe/OneGlass/releases/latest/download/SHA256SUMS.txt"
        ]
        for raw in urls {
            guard let u = URL(string: raw) else { continue }
            var req = URLRequest(url: u, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 8.0)
            req.httpMethod = "GET"
            if let (data, resp) = try? await URLSession.shared.data(for: req),
               (resp as? HTTPURLResponse)?.statusCode == 200,
               let text = String(data: data, encoding: .utf8) {
                for line in text.split(whereSeparator: \.isNewline) {
                    let parts = line.split(whereSeparator: { $0 == " " || $0 == "\t" })
                    if parts.count >= 2 {
                        let hash = String(parts[0]).lowercased()
                        let file = String(parts[1]).trimmingCharacters(in: CharacterSet(charactersIn: "*"))
                        if file == assetName && hash.count == 64 {
                            return hash
                        }
                    }
                }
            }
        }
        return nil
    }

    nonisolated private static func runProcessStatus(_ execPath: String, _ args: [String]) -> Int32 {
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: execPath)
        proc.arguments = args
        proc.standardOutput = Pipe()
        proc.standardError = Pipe()
        do {
            try proc.run()
            proc.waitUntilExit()
            return proc.terminationStatus
        } catch {
            return -1
        }
    }

    func performInAppUpdate() {
        guard updateCheckState == "available", let targetVer = latestAvailableVersion else { return }
        updateCheckState = "downloading"
        updateDownloadPercent = 1

        let updatesRoot = configStore.fileURL.deletingLastPathComponent().appendingPathComponent("updates", isDirectory: true)
        let stagingDir = updatesRoot.appendingPathComponent("v\(targetVer)-\(Int(Date().timeIntervalSince1970))", isDirectory: true)
        let zipURL = stagingDir.appendingPathComponent("OneGlass-macOS-arm64.zip")

        Task {
            do {
                try FileManager.default.createDirectory(at: stagingDir, withIntermediateDirectories: true)
                guard let expectedSha = await Self.fetchExpectedSha256(assetName: "OneGlass-macOS-arm64.zip") else {
                    throw NSError(domain: "OneGlassUpdate", code: 1)
                }

                let downloadCandidates = [
                    AppLinks.macDownload,
                    "https://github.com/jimuzhe/OneGlass/releases/latest/download/OneGlass-macOS-arm64.zip"
                ]
                var downloaded = false
                var computedSha = ""

                for rawURL in downloadCandidates {
                    guard let dlURL = URL(string: rawURL) else { continue }
                    try? FileManager.default.removeItem(at: zipURL)
                    FileManager.default.createFile(atPath: zipURL.path, contents: nil)
                    guard let fh = try? FileHandle(forWritingTo: zipURL) else { continue }

                    var req = URLRequest(url: dlURL, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 30.0)
                    req.httpMethod = "GET"
                    do {
                        let (bytes, resp) = try await URLSession.shared.bytes(for: req)
                        guard (resp as? HTTPURLResponse)?.statusCode == 200 else {
                            try? fh.close()
                            continue
                        }
                        let totalExpected = max(resp.expectedContentLength, 1_550_000)
                        var received: Int64 = 0
                        var hasher = SHA256()
                        var chunk = Data()
                        chunk.reserveCapacity(32_768)
                        var lastReportedPct = 1

                        for try await b in bytes {
                            chunk.append(b)
                            if chunk.count >= 32_768 {
                                hasher.update(data: chunk)
                                try fh.write(contentsOf: chunk)
                                received += Int64(chunk.count)
                                chunk.removeAll(keepingCapacity: true)
                                let pct = min(99, max(1, Int((received * 100) / totalExpected)))
                                if pct >= lastReportedPct + 2 {
                                    lastReportedPct = pct
                                    self.updateDownloadPercent = pct
                                }
                            }
                        }
                        if !chunk.isEmpty {
                            hasher.update(data: chunk)
                            try fh.write(contentsOf: chunk)
                            received += Int64(chunk.count)
                        }
                        try fh.close()
                        if received > 200_000 {
                            computedSha = hasher.finalize().map { String(format: "%02x", $0) }.joined()
                            downloaded = true
                            break
                        }
                    } catch {
                        try? fh.close()
                        continue
                    }
                }

                guard downloaded, computedSha == expectedSha else {
                    throw NSError(domain: "OneGlassUpdate", code: 2)
                }

                self.updateDownloadPercent = 100
                self.updateCheckState = "installing"

                let stagedApp = stagingDir.appendingPathComponent("OneGlass.app", isDirectory: true)
                let verifiedOK = await Task.detached(priority: .userInitiated) { () -> Bool in
                    guard Self.runProcessStatus("/usr/bin/ditto", ["-x", "-k", zipURL.path, stagingDir.path]) == 0 else {
                        return false
                    }
                    let execPath = stagedApp.appendingPathComponent("Contents/MacOS/OneGlass").path
                    guard FileManager.default.isExecutableFile(atPath: execPath) else {
                        return false
                    }
                    _ = Self.runProcessStatus("/usr/bin/xattr", ["-cr", stagedApp.path])
                    guard Self.runProcessStatus("/usr/bin/codesign", ["--verify", "--deep", "--strict", stagedApp.path]) == 0 else {
                        return false
                    }
                    let plistURL = stagedApp.appendingPathComponent("Contents/Info.plist")
                    if let dict = NSDictionary(contentsOf: plistURL),
                       let bid = dict["CFBundleIdentifier"] as? String,
                       bid == "com.oneglass.app" {
                        return true
                    }
                    return false
                }.value

                guard verifiedOK else {
                    throw NSError(domain: "OneGlassUpdate", code: 3)
                }

                let currentBundlePath = Bundle.main.bundleURL.standardizedFileURL.path
                let targetAppPath: String
                if currentBundlePath.hasSuffix(".app")
                    && !currentBundlePath.hasPrefix("/Volumes/")
                    && !currentBundlePath.contains("/AppTranslocation/") {
                    targetAppPath = currentBundlePath
                } else {
                    targetAppPath = "/Applications/OneGlass.app"
                }

                let parentDir = (targetAppPath as NSString).deletingLastPathComponent
                let directWritable = FileManager.default.isWritableFile(atPath: parentDir)
                    && (!FileManager.default.fileExists(atPath: targetAppPath) || FileManager.default.isWritableFile(atPath: targetAppPath))

                let myPid = ProcessInfo.processInfo.processIdentifier
                let qTarget = Self.shSingleQuote(targetAppPath)
                let qBackup = Self.shSingleQuote(targetAppPath + ".old")
                let qStaged = Self.shSingleQuote(stagedApp.path)
                let qStageDir = Self.shSingleQuote(stagingDir.path)

                let innerSwap =
                    "i=0; while kill -0 \(myPid) 2>/dev/null && [ $i -lt 60 ]; do /bin/sleep 0.1; i=$((i+1)); done; " +
                    "/bin/rm -rf \(qBackup); " +
                    "/bin/mv \(qTarget) \(qBackup) 2>/dev/null || /bin/rm -rf \(qTarget); " +
                    "if /usr/bin/ditto \(qStaged) \(qTarget); then " +
                    "/bin/rm -rf \(qBackup) \(qStageDir); " +
                    "/usr/bin/xattr -cr \(qTarget) 2>/dev/null || true; " +
                    "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f \(qTarget) 2>/dev/null || true; " +
                    "/usr/bin/open \(qTarget); " +
                    "else /bin/mv \(qBackup) \(qTarget) 2>/dev/null || true; /usr/bin/open \(qTarget); fi"
                let detachedCmd = "( \(innerSwap) ) </dev/null >/dev/null 2>&1 &"

                let launchedHelper = await Task.detached(priority: .userInitiated) { () -> Bool in
                    if directWritable {
                        return Self.runProcessStatus("/bin/sh", ["-c", detachedCmd]) == 0
                    } else {
                        let esc = detachedCmd
                            .replacingOccurrences(of: "\\", with: "\\\\")
                            .replacingOccurrences(of: "\"", with: "\\\"")
                        let script = "do shell script \"\(esc)\" with administrator privileges"
                        return Self.runProcessStatus("/usr/bin/osascript", ["-e", script]) == 0
                    }
                }.value

                guard launchedHelper else {
                    try? FileManager.default.removeItem(at: stagingDir)
                    self.updateCheckState = "available"
                    return
                }

                self.shutdownAll()
                NSApplication.shared.terminate(nil)
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
                    Darwin.exit(0)
                }
            } catch {
                try? FileManager.default.removeItem(at: stagingDir)
                self.updateCheckState = "available"
                self.showToast(self.t("updateInstallFailedToast"))
                if let fallbackURL = URL(string: AppLinks.macDownload) {
                    NSWorkspace.shared.open(fallbackURL)
                }
            }
        }
    }
}
