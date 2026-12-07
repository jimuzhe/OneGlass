import SwiftUI
import AppKit
import UniformTypeIdentifiers

struct RootContainerView: View {
    @ObservedObject var app: AppController

    var body: some View {
        ZStack {
            if app.remoteTarget != nil {
                RemoteWorkspaceView(app: app)
            } else {
                VStack(spacing: 0) {
                    TopChromeBar(app: app)
                    if app.activeTab == "settings" {
                        SettingsAndAboutView(app: app)
                    } else {
                        HomeStageView(app: app)
                    }
                }
            }

            if let hud = app.transferHud {
                VStack {
                    Spacer()
                    HStack {
                        Spacer()
                        FileTransferHudView(app: app, info: hud)
                            .padding(18)
                    }
                }
            }

            if let toast = app.toastMessage {
                VStack {
                    Spacer()
                    Text(toast)
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 7)
                        .background(Color.black.opacity(0.82), in: Capsule())
                        .padding(.bottom, 18)
                }
                .allowsHitTesting(false)
            }
        }
        .sheet(isPresented: $app.showPinSheet) {
            PinPairingSheetView(app: app)
        }
        .sheet(isPresented: $app.showBuyoutSheet) {
            BuyoutProSheetView(app: app)
        }
        .sheet(isPresented: $app.showWifiGuideSheet) {
            WifiBandwidthGuideSheetView(app: app)
        }
        .sheet(isPresented: $app.showPermissionsSheet) {
            MacPermissionsSheetView(app: app)
        }
    }
}

struct TopChromeBar: View {
    @ObservedObject var app: AppController

    var body: some View {
        HStack(spacing: 10) {
            if app.activeTab == "settings" {
                Button(action: { app.activeTab = "stage" }) {
                    HStack(spacing: 4) {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 11, weight: .semibold))
                        Text(app.t("back"))
                            .font(.system(size: 12.5, weight: .medium))
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(Color.primary.opacity(0.06), in: Capsule())
                }
                .buttonStyle(.plain)
            }

            Spacer()

            if app.activeTab == "settings" {
                Picker("", selection: $app.settingsSubTab) {
                    Text(app.t("settingsTabGeneral")).tag("general")
                    Text(app.t("settingsTabDisplay")).tag("display")
                    Text(app.t("settingsTabSecurity")).tag("security")
                    Text(app.t("about")).tag("about")
                }
                .labelsHidden()
                .pickerStyle(.segmented)
                .fixedSize()
                .controlSize(.regular)

                Spacer()
            }

            if app.activeTab == "stage" && app.configStore.data.requirePinPairing && !app.configStore.data.isDisplayHost {
                Button(action: {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(app.configStore.data.pinCode, forType: .string)
                    app.showToast(app.t("copiedPinToast", ["pin": app.configStore.data.pinCode]))
                }) {
                    HStack(spacing: 6) {
                        Text(app.t("connectionCode"))
                            .font(.system(size: 11.5))
                            .foregroundStyle(.secondary)
                        Text(app.configStore.data.pinCode)
                            .font(.system(size: 13, weight: .bold, design: .monospaced))
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 7))
                    .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(Color.primary.opacity(0.12), lineWidth: 1))
                }
                .buttonStyle(.plain)
            }

            if app.activeTab == "stage" {
                HStack(spacing: 6) {
                    Circle().fill(Color.green).frame(width: 7, height: 7)
                    Text(app.configStore.data.deviceName)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(.secondary)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 4)
                .background(Color.primary.opacity(0.05), in: Capsule())
            }

            Button(action: {
                app.activeTab = (app.activeTab == "settings") ? "stage" : "settings"
            }) {
                Image(systemName: "gearshape")
                    .font(.system(size: 14, weight: .medium))
                    .frame(width: 28, height: 28)
                    .background(app.activeTab == "settings" ? Color.accentColor : Color.primary.opacity(0.05), in: Circle())
                    .foregroundStyle(app.activeTab == "settings" ? Color.white : Color.secondary)
            }
            .buttonStyle(.plain)
        }
        .padding(.leading, 82)
        .padding(.trailing, 16)
        .frame(height: 44)
    }
}

struct HomeStageView: View {
    @ObservedObject var app: AppController
    @State private var isStageDropTargeted: Bool = false

    private var remoteHosts: [PeerSnapshot] {
        app.peers.filter { $0.isDisplayHost }
    }

    private var currentRemoteHost: PeerSnapshot? {
        if let sel = app.selectedHostId, let match = remoteHosts.first(where: { $0.deviceId == sel }) {
            return match
        }
        return remoteHosts.first
    }

    var body: some View {
        VStack(spacing: 0) {
            Spacer()

            VStack(spacing: 14) {
                if let host = currentRemoteHost {
                    remoteHostStage(host: host)
                } else if app.configStore.data.isDisplayHost {
                    selfHostStage()
                } else {
                    searchingStage()
                }
            }
            .padding(.horizontal, 28)

            Spacer()

            let otherPeers = app.peers.filter { !$0.isDisplayHost }
            if !otherPeers.isEmpty {
                Divider()
                HStack(spacing: 8) {
                    Text(app.t("otherDevices"))
                        .font(.system(size: 11.5))
                        .foregroundStyle(.tertiary)
                    ForEach(otherPeers) { peer in
                        Button(action: {
                            Task { await app.startRemoteControlSession(peer: peer) }
                        }) {
                            HStack(spacing: 6) {
                                Circle().fill(Color.green).frame(width: 6, height: 6)
                                Text(peer.deviceName).font(.system(size: 12, weight: .medium))
                                Text("· " + app.t("remoteControl")).font(.system(size: 11.5)).foregroundStyle(.secondary)
                            }
                            .padding(.horizontal, 11)
                            .padding(.vertical, 4)
                            .background(.regularMaterial, in: Capsule())
                        }
                        .buttonStyle(.plain)
                    }
                }
                .frame(height: 44)
                .padding(.horizontal, 20)
            }
        }
    }

    @ViewBuilder
    private func searchingStage() -> some View {
        MonitorSculptureCard(
            eyebrow: "",
            headline: app.t("searchingTitle"),
            pinCode: nil,
            pinLabel: app.t("connectionCode"),
            caption: app.t("searchingCaption"),
            isActive: false,
            onCopyPin: nil
        )

        HStack(spacing: 14) {
            Button(app.t("rescan")) {
                app.discovery.broadcastNow()
                app.showToast(app.t("rescanningToast"))
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)

            Button(app.t("connectByIpLink")) {
                app.activeTab = "settings"
            }
            .buttonStyle(.plain)
            .font(.system(size: 12.5))
            .foregroundStyle(.secondary)
        }
    }

    @ViewBuilder
    private func selfHostStage() -> some View {
        let mon = app.monitors.first(where: { !$0.internalScreen }) ?? app.monitors.first
        let monId = mon?.id ?? "1"
        let stack = app.localMonitorStacks[monId] ?? []
        let top = stack.last
        let occupied = top?.role == "extend"

        MonitorSculptureCard(
            eyebrow: occupied ? app.t("extendingEyebrow") : app.t("selfScreenReady"),
            headline: occupied ? (top?.deviceName ?? "") : app.configStore.data.deviceName,
            pinCode: (!occupied && app.configStore.data.requirePinPairing) ? app.configStore.data.pinCode : nil,
            pinLabel: app.t("connectionCode"),
            caption: occupied
                ? app.t("returnAfterExit", ["w": String(mon?.width ?? 2560), "h": String(mon?.height ?? 1440)])
                : app.t("waitingConnect", ["w": String(mon?.width ?? 2560), "h": String(mon?.height ?? 1440)]),
            isActive: occupied,
            onCopyPin: {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(app.configStore.data.pinCode, forType: .string)
                app.showToast(app.t("copiedPinToast", ["pin": app.configStore.data.pinCode]))
            }
        )

        if occupied {
            HStack(spacing: 10) {
                Button(action: { app.setLocalStagePeeked(!app.stageHostPeeked) }) {
                    Text(app.stageHostPeeked ? app.t("resumeExtendBtn") : app.t("stagePeekDesktop"))
                }
                .buttonStyle(.bordered)
                .controlSize(.large)

                Button(role: .destructive, action: { app.popHostTopExternal(monitorId: monId) }) {
                    Text(app.t("switchBackPrev"))
                }
                .buttonStyle(.borderedProminent)
                .tint(.red)
                .controlSize(.large)
            }
        }
    }

    @ViewBuilder
    private func remoteHostStage(host: PeerSnapshot) -> some View {
        let ordered = host.monitors.sorted { ($0.internalScreen ? 1 : 0) < ($1.internalScreen ? 1 : 0) }
        let chosenId = app.selectedMonitorByHost[host.deviceId] ?? ordered.first?.id ?? "1"
        let chosenMon = ordered.first(where: { $0.id == chosenId }) ?? ordered.first
        let w = chosenMon?.width ?? 2560
        let h = chosenMon?.height ?? 1440

        if ordered.count > 1 {
            Picker("", selection: Binding(
                get: { chosenId },
                set: { app.selectedMonitorByHost[host.deviceId] = $0 }
            )) {
                ForEach(Array(ordered.enumerated()), id: \.element.id) { idx, m in
                    Text(m.internalScreen ? app.t("builtInScreen") : app.t("monitorItem", ["n": String(idx + 1)])).tag(m.id)
                }
            }
            .labelsHidden()
            .pickerStyle(.segmented)
            .fixedSize()
        }

        let isThisHostMon = app.extendHostId == host.deviceId && (ordered.count <= 1 || app.extendMonitorId == chosenId)
        let isConnecting = isThisHostMon && app.extendStatus == "connecting"
        let isConnected = isThisHostMon && (app.extendStatus == "active" || app.extendStatus == "parked")
        let mode = (isConnecting || isConnected) ? app.activeExtendMode : app.configStore.data.extendOptions.displayMode
        let dispW = (isConnected && app.extendStreamW > 0) ? app.extendStreamW : w
        let dispH = (isConnected && app.extendStreamH > 0) ? app.extendStreamH : h

        MonitorSculptureCard(
            eyebrow: isConnecting
                ? app.t("connectingEyebrow")
                : (isConnected
                    ? (app.extendStatus == "parked"
                        ? app.t("parkedEyebrow")
                        : (app.extendHostPeeked ? app.t("peekedEyebrow") : app.t(activeModeKey(mode))))
                    : app.t("availableDisplay")),
            headline: host.deviceName,
            pinCode: nil,
            pinLabel: "",
            caption: isConnecting
                ? app.t("connectingCaption")
                : (isConnected
                    ? app.t("liveConnectedCaption", ["w": String(dispW), "h": String(dispH), "fps": String(max(app.extendLiveFps, 1))])
                    : app.t("showingDesktop", ["w": String(w), "h": String(h)])),
            isActive: isConnecting || isConnected,
            onCopyPin: nil
        )
        .overlay {
            if isStageDropTargeted {
                RoundedRectangle(cornerRadius: 12)
                    .strokeBorder(style: StrokeStyle(lineWidth: 2, dash: [7, 4]))
                    .foregroundStyle(Color.accentColor)
                    .background(Color.accentColor.opacity(0.14), in: RoundedRectangle(cornerRadius: 12))
            }
        }
        .onDrop(of: [.fileURL], isTargeted: $isStageDropTargeted) { providers in
            app.sendDroppedProviders(providers, to: host)
        }

        HStack(spacing: 10) {
            if isConnecting {
                Button(action: {
                    Task { await app.stopExtendSession(notifyHost: true) }
                }) {
                    HStack(spacing: 7) {
                        ProgressView()
                            .controlSize(.small)
                        Text(app.t("connectingBtn"))
                    }
                    .padding(.horizontal, 8)
                }
                .buttonStyle(.bordered)
                .controlSize(.large)
            } else if isConnected {
                Button(role: .destructive, action: {
                    Task { await app.stopExtendSession(notifyHost: true) }
                }) {
                    Text(app.t(leaveBtnKey(mode)))
                        .padding(.horizontal, 4)
                }
                .buttonStyle(.borderedProminent)
                .tint(.red)
                .controlSize(.large)

                if app.extendStatus == "active" {
                    if app.extendHostPeeked {
                        Button(action: { app.toggleOutboundExtendPeek() }) {
                            Text(app.t("resumeExtendBtn"))
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.large)
                    } else {
                        Button(action: { app.toggleOutboundExtendPeek() }) {
                            Text(app.t("peekHostDesktopBtn"))
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.large)
                    }
                }

                Button(action: {
                    app.configStore.data.extendOptions.playAudioOnDisplay.toggle()
                    if app.configStore.data.extendOptions.playAudioOnDisplay {
                        app.ensureDisplayAudioUnmutedWhenActivated()
                    }
                    app.configStore.save()
                    app.syncSystemAudioTap()
                    app.showToast(app.configStore.data.extendOptions.playAudioOnDisplay ? app.t("audioToDisplayToast") : app.t("audioToLocalToast"))
                    app.objectWillChange.send()
                }) {
                    HStack(spacing: 5) {
                        Image(systemName: app.configStore.data.extendOptions.playAudioOnDisplay ? "tv.and.hifispeaker.fill" : "laptopcomputer")
                            .font(.system(size: 11.5))
                        Text(app.configStore.data.extendOptions.playAudioOnDisplay ? app.t("audioDisplay") : app.t("audioLocal"))
                    }
                }
                .buttonStyle(.bordered)
                .controlSize(.large)

                Button(action: {
                    app.pickAndSendFiles(to: host)
                }) {
                    HStack(spacing: 4) {
                        Image(systemName: "arrow.up.doc")
                            .font(.system(size: 11.5))
                        Text(app.t("sendFilesShortBtn"))
                    }
                }
                .buttonStyle(.bordered)
                .controlSize(.large)
            } else {
                Button(action: {
                    Task { await app.startExtendSession(host: host, monitorId: chosenId) }
                }) {
                    Text(app.t(joinBtnKey(mode)))
                        .padding(.horizontal, 8)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
            }

            Button(action: {
                Task { await app.startRemoteControlSession(peer: host, monitorId: chosenId) }
            }) {
                Text(app.t("remoteControl"))
            }
            .buttonStyle(.bordered)
            .controlSize(.large)
        }

        if isConnected && app.configStore.data.extendOptions.playAudioOnDisplay {
            HStack(spacing: 8) {
                Button(action: { app.toggleDisplayAudioMute() }) {
                    Image(systemName: (app.displayAudioMuted || app.displayAudioVolume <= 0.005)
                        ? "speaker.slash.fill"
                        : (app.displayAudioVolume < 0.35 ? "speaker.wave.1.fill" : (app.displayAudioVolume < 0.7 ? "speaker.wave.2.fill" : "speaker.wave.3.fill")))
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle((app.displayAudioMuted || app.displayAudioVolume <= 0.005) ? .secondary : .primary)
                        .frame(width: 18)
                }
                .buttonStyle(.plain)

                Slider(
                    value: Binding(
                        get: { app.displayAudioMuted ? 0.0 : app.displayAudioVolume },
                        set: { app.setDisplayAudioVolume($0) }
                    ),
                    in: 0.0...1.0
                )
                .controlSize(.small)
                .frame(width: 136)

                Text(
                    (app.displayAudioMuted || app.displayAudioVolume <= 0.005)
                        ? "0%"
                        : "\(Int((app.displayAudioVolume * 100.0).rounded()))%"
                )
                .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                .foregroundStyle(.secondary)
                .frame(width: 36, alignment: .trailing)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 5)
            .background(Color.primary.opacity(0.045), in: Capsule())
        }

        // Inline mode/placement controls + live connection & bitrate/FPS telemetry bar
        HStack(spacing: 8) {
            Picker("", selection: Binding(
                get: { app.configStore.data.extendOptions.displayMode },
                set: { nextMode in
                    if !app.licenseState.isProActive && (nextMode == "main" || nextMode == "second_only") {
                        app.showBuyoutSheet = true
                        return
                    }
                    app.configStore.data.extendOptions.displayMode = nextMode
                    app.configStore.save()
                    app.objectWillChange.send()
                    Task { await app.applyLiveExtendTopologyChange() }
                }
            )) {
                Text(app.t("modeExtend")).tag("extend")
                Text(app.t("modeMain")).tag("main")
                Text(app.t("modeSecondOnly")).tag("second_only")
                Text(app.t("modeMirror")).tag("mirror")
            }
            .labelsHidden()
            .pickerStyle(.menu)
            .fixedSize()
            .controlSize(.small)

            let curMode = app.configStore.data.extendOptions.displayMode
            if curMode == "extend" || curMode == "main" {
                Text("·").foregroundStyle(.tertiary)
                Picker("", selection: Binding(
                    get: { app.configStore.data.extendOptions.placement },
                    set: { pos in
                        app.configStore.data.extendOptions.placement = pos
                        app.configStore.save()
                        app.objectWillChange.send()
                        Task { await app.applyLiveExtendTopologyChange() }
                    }
                )) {
                    Text(app.t("posRight")).tag("right")
                    Text(app.t("posLeft")).tag("left")
                    Text(app.t("posTop")).tag("top")
                    Text(app.t("posBottom")).tag("bottom")
                }
                .labelsHidden()
                .pickerStyle(.menu)
                .fixedSize()
                .controlSize(.small)
            }

            Text("·").foregroundStyle(.tertiary)

            if isConnecting {
                ProgressView()
                    .controlSize(.mini)
                Text(app.t("connectingCaption"))
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(Color.accentColor)
            } else if isConnected {
                HStack(spacing: 6) {
                    Circle().fill(Color.green).frame(width: 7, height: 7)
                    let rttStr = host.latencyMs != nil ? "\(host.latencyMs!)ms" : "LAN"
                    let baseSummary = app.t("extendTelemetrySummary", [
                        "fps": String(app.extendLiveFps),
                        "mbps": String(format: "%.1f", app.extendLiveMbps),
                        "rtt": rttStr
                    ])
                    Text(app.clamshellAwakeActive ? "\(baseSummary) · \(app.t("clamshellActiveInline"))" : baseSummary)
                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(.primary)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 3)
                .background(Color.green.opacity(0.11), in: Capsule())
            } else {
                Circle().fill(Color.green.opacity(0.75)).frame(width: 6, height: 6)
                Text(host.latencyMs != nil ? app.t("latencyVal", ["ms": String(host.latencyMs!)]) : app.t("directReady"))
                    .font(.system(size: 11.5))
                    .foregroundStyle(.secondary)
            }
        }
    }

    private func joinBtnKey(_ mode: String) -> String {
        switch mode {
        case "main": return "joinMain"
        case "second_only": return "joinSecondOnly"
        case "mirror": return "joinMirror"
        default: return "joinExtend"
        }
    }

    private func leaveBtnKey(_ mode: String) -> String {
        switch mode {
        case "main": return "leaveMain"
        case "second_only": return "leaveSecondOnly"
        case "mirror": return "leaveMirror"
        default: return "leaveExtend"
        }
    }

    private func activeModeKey(_ mode: String) -> String {
        switch mode {
        case "main": return "activeMain"
        case "second_only": return "activeSecondOnly"
        case "mirror": return "activeMirror"
        default: return "activeExtend"
        }
    }
}

struct MonitorSculptureCard: View {
    let eyebrow: String
    let headline: String
    let pinCode: String?
    let pinLabel: String
    let caption: String
    let isActive: Bool
    let onCopyPin: (() -> Void)?

    private var wallpaperImage: NSImage? {
        if let resURL = Bundle.main.resourceURL?.appendingPathComponent("screen-sky.jpg"),
           let img = NSImage(contentsOf: resURL) {
            return img
        }
        return nil
    }

    var body: some View {
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                ZStack {
                    if let bg = wallpaperImage {
                        Image(nsImage: bg)
                            .resizable()
                            .scaledToFill()
                    } else {
                        LinearGradient(
                            colors: [Color(red: 0.14, green: 0.52, blue: 0.88), Color(red: 0.06, green: 0.24, blue: 0.52)],
                            startPoint: .topLeading,
                            endPoint: .bottomTrailing
                        )
                    }

                    VStack(spacing: 4) {
                        if !eyebrow.isEmpty {
                            Text(eyebrow)
                                .font(.system(size: 10.5, weight: .semibold))
                                .opacity(0.72)
                        }
                        Text(headline)
                            .font(.system(size: 16, weight: .semibold))
                            .lineLimit(1)

                        if let pin = pinCode {
                            Button(action: { onCopyPin?() }) {
                                HStack(alignment: .firstTextBaseline, spacing: 7) {
                                    Text(pinLabel)
                                        .font(.system(size: 11, weight: .medium))
                                        .foregroundStyle(.secondary)
                                    Text(pin)
                                        .font(.system(size: 20, weight: .bold, design: .monospaced))
                                        .kerning(2.5)
                                }
                                .padding(.horizontal, 12)
                                .padding(.vertical, 4)
                                .background(Color.white.opacity(0.86), in: RoundedRectangle(cornerRadius: 8))
                            }
                            .buttonStyle(.plain)
                        }

                        if !caption.isEmpty {
                            Text(caption)
                                .font(.system(size: 11.5))
                                .opacity(0.82)
                        }
                    }
                    .padding(.horizontal, 20)
                    .padding(.vertical, 11)
                    .foregroundStyle(isActive ? Color.white : Color(red: 0.11, green: 0.11, blue: 0.12))
                    .background(
                        isActive
                            ? AnyShapeStyle(Color(red: 0.05, green: 0.12, blue: 0.22).opacity(0.82))
                            : AnyShapeStyle(.regularMaterial),
                        in: RoundedRectangle(cornerRadius: 12)
                    )
                }
                .frame(width: 344, height: 192)
                .clipShape(RoundedRectangle(cornerRadius: 5))

                Text("One Glass")
                    .font(.system(size: 8.5, weight: .medium))
                    .foregroundStyle(.white.opacity(0.85))
                    .frame(height: 14)
            }
            .padding(.top, 4)
            .padding(.horizontal, 4)
            .background(Color(white: 0.07), in: RoundedRectangle(cornerRadius: 10))
            .shadow(color: .black.opacity(0.18), radius: 18, y: 10)

            ZStack {
                Rectangle()
                    .fill(Color(white: 0.28))
                    .frame(width: 44, height: 38)
                Circle()
                    .fill(Color(nsColor: .windowBackgroundColor))
                    .frame(width: 16, height: 16)
            }

            Capsule()
                .fill(Color(white: 0.22))
                .frame(width: 156, height: 6)
        }
    }
}

struct RemoteWorkspaceView: View {
    @ObservedObject var app: AppController
    @State private var showFilePopover = false
    @State private var showTuningPopover = false
    @State private var isDropTargeted = false
    @State private var nearTopEdge = false
    @State private var hoveringBar = false

    private var peer: PeerSnapshot? { app.remoteTarget }

    private var isBarShown: Bool {
        nearTopEdge || hoveringBar || showFilePopover || showTuningPopover
    }

    var body: some View {
        ZStack(alignment: .top) {
            Color.black.ignoresSafeArea()

            InteractiveVideoSurface(
                renderer: app.remoteRenderer,
                isActiveInput: !showFilePopover && !showTuningPopover,
                onPointerMove: { nx, ny in
                    app.sendRemotePointerMove(nx: nx, ny: ny)
                },
                onPointerButton: { nx, ny, btn, isDown, clicks in
                    app.sendRemoteInputEvent([
                        "kind": isDown ? "mousedown" : "mouseup",
                        "nx": nx,
                        "ny": ny,
                        "button": btn,
                        "clickCount": clicks
                    ])
                },
                onScroll: { dx, dy in
                    app.sendRemoteInputEvent([
                        "kind": "wheel",
                        "dx": dx,
                        "dy": dy
                    ])
                },
                onKeyEvent: { code, isDown in
                    app.sendRemoteInputEvent([
                        "kind": isDown ? "keydown" : "keyup",
                        "code": code,
                        "swapCmdCtrl": app.remoteSwapCmdCtrl,
                        "swapCtrlCmd": app.remoteSwapCmdCtrl
                    ])
                },
                onTopEdgeHover: { isTop in
                    if isTop != nearTopEdge {
                        withAnimation(.easeOut(duration: 0.18)) {
                            nearTopEdge = isTop
                        }
                    }
                }
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .ignoresSafeArea()

            if isDropTargeted {
                RoundedRectangle(cornerRadius: 14)
                    .strokeBorder(style: StrokeStyle(lineWidth: 2, dash: [8, 5]))
                    .foregroundStyle(Color.accentColor)
                    .background(Color.accentColor.opacity(0.12), in: RoundedRectangle(cornerRadius: 14))
                    .overlay {
                        VStack(spacing: 6) {
                            Image(systemName: "arrow.up.doc")
                                .font(.system(size: 26))
                                .foregroundStyle(Color.accentColor)
                            Text(app.t("dropOverlayTitle", ["name": peer?.deviceName ?? ""]))
                                .font(.system(size: 14, weight: .semibold))
                            Text(app.t("dropOverlaySub"))
                                .font(.system(size: 12))
                                .foregroundStyle(.secondary)
                        }
                        .padding(22)
                        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 14))
                    }
                    .padding(10)
            }

            // Invisible top-edge dwell sensor so hovering top edge always reveals the floating bar
            Color.clear
                .frame(maxWidth: .infinity)
                .frame(height: 8)
                .contentShape(Rectangle())
                .allowsHitTesting(!isBarShown)
                .onHover { inside in
                    if inside {
                        withAnimation(.easeOut(duration: 0.18)) {
                            nearTopEdge = true
                        }
                    }
                }
                .ignoresSafeArea(edges: .top)

            // Floating Auto-Hiding Dark Frosted Glass Top Bar (Zero permanent white strip)
            HStack(spacing: 8) {
                Text(peer?.deviceName ?? "")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(.white)
                    .lineLimit(1)

                if let mons = peer?.monitors, mons.count > 1 {
                    let ordered = mons.sorted { ($0.internalScreen ? 1 : 0) < ($1.internalScreen ? 1 : 0) }
                    Picker("", selection: Binding(
                        get: { app.remoteMonitorId ?? ordered.first?.id ?? "1" },
                        set: { nextId in
                            if let p = peer {
                                app.selectedMonitorByHost[p.deviceId] = nextId
                                Task { await app.startRemoteControlSession(peer: p, monitorId: nextId) }
                            }
                        }
                    )) {
                        ForEach(Array(ordered.enumerated()), id: \.element.id) { idx, m in
                            Text(app.t("screenTab", ["n": String(idx + 1)])).tag(m.id)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.segmented)
                    .fixedSize()
                    .controlSize(.small)
                }

                Divider()
                    .frame(height: 14)
                    .overlay(Color.white.opacity(0.18))

                Button(action: { showTuningPopover.toggle() }) {
                    HStack(spacing: 6) {
                        Circle().fill(Color.green).frame(width: 7, height: 7)
                        let rtt = peer?.latencyMs != nil ? "\(peer!.latencyMs!)ms" : "--"
                        Text(app.t("netReadySummary", [
                            "rtt": rtt,
                            "fps": String(app.remoteLiveFps),
                            "mbps": String(app.remoteLiveMbps)
                        ]))
                        .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                        .foregroundStyle(.white.opacity(0.92))
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .background(Color.white.opacity(0.10), in: Capsule())
                }
                .buttonStyle(.plain)
                .popover(isPresented: $showTuningPopover, arrowEdge: .bottom) {
                    RemoteQualityPopover(app: app)
                }

                Button(action: {
                    app.remoteAudioMuted.toggle()
                    app.audioPlayer.muted = app.remoteAudioMuted
                    if let p = peer {
                        app.controlServer.sendToPeer(p.deviceId, message: [
                            "type": "remote_audio",
                            "enabled": !app.remoteAudioMuted
                        ])
                    }
                }) {
                    Image(systemName: app.remoteAudioMuted ? "speaker.slash" : "speaker.wave.2")
                        .foregroundStyle(app.remoteAudioMuted ? Color.white.opacity(0.55) : Color.white)
                        .frame(width: 28, height: 28)
                }
                .buttonStyle(.plain)
                .help(app.remoteAudioMuted ? app.t("audioOffTip") : app.t("audioOnTip"))

                Button(action: {
                    app.setAdaptiveAspectFill(!app.remoteFitActual, showFeedback: true)
                }) {
                    Image(systemName: app.remoteFitActual ? "arrow.up.left.and.arrow.down.right.rectangle.fill" : "aspectratio")
                        .foregroundStyle(app.remoteFitActual ? Color(red: 0.35, green: 0.68, blue: 1.0) : Color.white.opacity(0.85))
                        .frame(width: 28, height: 28)
                }
                .buttonStyle(.plain)
                .help(app.remoteFitActual ? app.t("fillModeOnTip") : app.t("fillModeOffTip"))

                Button(action: {
                    if !app.licenseState.isProActive {
                        app.showBuyoutSheet = true
                        return
                    }
                    showFilePopover.toggle()
                    if showFilePopover { reloadRemoteFiles() }
                }) {
                    Image(systemName: "folder.badge.plus")
                        .foregroundStyle(.white.opacity(0.9))
                        .frame(width: 28, height: 28)
                }
                .buttonStyle(.plain)
                .help(app.t("fileTransferTip"))
                .popover(isPresented: $showFilePopover, arrowEdge: .bottom) {
                    RemoteFilePopoverView(app: app, reloadAction: reloadRemoteFiles)
                }

                Menu {
                    Button(app.remoteSwapCmdCtrl ? app.t("cmdSwapOn") : app.t("cmdSwapOff")) {
                        app.remoteSwapCmdCtrl.toggle()
                    }
                    Divider()
                    Button(app.t("sendWinKey")) { app.sendRemoteInputEvent(["kind": "combo", "combo": "win"]) }
                    Button(app.t("sendAltTab")) { app.sendRemoteInputEvent(["kind": "combo", "combo": "alt_tab"]) }
                    Button(app.t("sendWinD")) { app.sendRemoteInputEvent(["kind": "combo", "combo": "win_d"]) }
                    Button(app.t("sendTaskMgr")) { app.sendRemoteInputEvent(["kind": "combo", "combo": "task_mgr"]) }
                } label: {
                    Image(systemName: "keyboard")
                        .foregroundStyle(.white.opacity(0.9))
                        .frame(width: 28, height: 28)
                }
                .menuStyle(.borderlessButton)
                .fixedSize()

                Button(action: {
                    app.remoteAutoEnteredFullscreen = false
                    NSApp.keyWindow?.toggleFullScreen(nil)
                }) {
                    Image(systemName: "arrow.up.left.and.arrow.down.right")
                        .foregroundStyle(.white.opacity(0.9))
                        .frame(width: 28, height: 28)
                }
                .buttonStyle(.plain)

                Divider()
                    .frame(height: 14)
                    .overlay(Color.white.opacity(0.18))

                Button(action: {
                    app.stopRemoteControlSession()
                }) {
                    Text(app.t("endSession"))
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 11)
                        .padding(.vertical, 4)
                        .background(Color.white.opacity(0.14), in: Capsule())
                }
                .buttonStyle(.plain)
            }
            .environment(\.colorScheme, .dark)
            .padding(.horizontal, 14)
            .frame(height: 42)
            .background(Color(red: 0.10, green: 0.10, blue: 0.12).opacity(0.88), in: RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Color.white.opacity(0.16), lineWidth: 0.8))
            .shadow(color: .black.opacity(0.45), radius: 16, y: 6)
            .padding(.top, 30)
            .offset(y: isBarShown ? 0 : -86)
            .opacity(isBarShown ? 1.0 : 0.0)
            .allowsHitTesting(isBarShown)
            .onHover { inside in
                withAnimation(.easeOut(duration: 0.18)) {
                    hoveringBar = inside
                    if !inside {
                        nearTopEdge = false
                    }
                }
            }
        }
        .ignoresSafeArea()
        .onDrop(of: [.fileURL], isTargeted: $isDropTargeted) { providers in
            handleDroppedProviders(providers)
        }
    }

    private func reloadRemoteFiles() {
        guard let p = peer else { return }
        app.remoteFileLoading = true
        Task {
            let res = await app.fileTransfer.fetchRemoteDirectory(peer: p, rootKey: app.remoteFileRoot, subPath: app.remoteFileSubPath)
            app.remoteFileLoading = false
            if case .success(let list) = res {
                app.remoteFileEntries = list
            } else {
                app.remoteFileEntries = []
            }
        }
    }

    private func handleDroppedProviders(_ providers: [NSItemProvider]) -> Bool {
        guard let p = peer else { return false }
        if !app.licenseState.isProActive {
            app.showBuyoutSheet = true
            return false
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
                await app.fileTransfer.sendFiles(to: p, fileURLs: urls)
            }
        }
        return true
    }
}

struct RemoteQualityPopover: View {
    @ObservedObject var app: AppController

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Circle().fill(Color.green).frame(width: 7, height: 7)
                Text(app.t("netExcellent")).font(.system(size: 12.5, weight: .semibold))
                Spacer()
                Text("\(app.remoteLiveFps) FPS · \(String(format: "%.1f", app.remoteLiveMbps))M")
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(.secondary)
            }

            Divider()

            Text(app.t("targetFpsLabel")).font(.system(size: 11)).foregroundStyle(.secondary)
            Picker("", selection: Binding(
                get: { app.configStore.data.remoteOptions.fps },
                set: { fps in
                    if !app.licenseState.isProActive && fps > 60 {
                        app.showBuyoutSheet = true
                        return
                    }
                    app.reconfigureRemoteQuality(fps: fps, bitrateMbps: app.configStore.data.remoteOptions.bitrateMbps)
                }
            )) {
                Text("30Hz").tag(30)
                Text("60Hz").tag(60)
                Text("90Hz").tag(90)
                Text("120Hz").tag(120)
            }
            .labelsHidden()
            .pickerStyle(.segmented)

            Text(app.t("targetBitrateLabel")).font(.system(size: 11)).foregroundStyle(.secondary)
            Picker("", selection: Binding(
                get: { app.configStore.data.remoteOptions.bitrateMbps },
                set: { br in
                    if !app.licenseState.isProActive && br > 60 {
                        app.showBuyoutSheet = true
                        return
                    }
                    app.reconfigureRemoteQuality(fps: app.configStore.data.remoteOptions.fps, bitrateMbps: br)
                }
            )) {
                Text("15M").tag(15)
                Text("35M").tag(35)
                Text("60M").tag(60)
                Text("100M").tag(100)
            }
            .labelsHidden()
            .pickerStyle(.segmented)

            Divider()

            Button(action: {
                app.showWifiGuideSheet = true
            }) {
                Text(app.t("wifiBoostQuickLink"))
                    .font(.system(size: 11.5))
                    .foregroundStyle(Color.accentColor)
            }
            .buttonStyle(.plain)
        }
        .padding(12)
        .frame(width: 264)
    }
}

struct RemoteFilePopoverView: View {
    @ObservedObject var app: AppController
    let reloadAction: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button(action: pickAndSendLocalFiles) {
                Label(app.t("sendLocalFiles"), systemImage: "arrow.up.doc")
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.regular)

            Text(app.t("dropFileHint"))
                .font(.system(size: 11))
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .center)

            Divider()

            HStack {
                Text(app.t("pullFromRemote"))
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
                Spacer()
                if !app.remoteFileSubPath.isEmpty {
                    Button(app.t("navUp")) {
                        var parts = app.remoteFileSubPath.split(separator: "/").map(String.init)
                        _ = parts.popLast()
                        app.remoteFileSubPath = parts.joined(separator: "/")
                        reloadAction()
                    }
                    .buttonStyle(.link)
                    .font(.system(size: 11))
                }
            }

            Picker("", selection: Binding(
                get: { app.remoteFileRoot },
                set: { nextRoot in
                    app.remoteFileRoot = nextRoot
                    app.remoteFileSubPath = ""
                    reloadAction()
                }
            )) {
                Text(app.t("dirDownloads")).tag("downloads")
                Text(app.t("dirDesktop")).tag("desktop")
                Text(app.t("dirDocuments")).tag("documents")
            }
            .labelsHidden()
            .pickerStyle(.segmented)

            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    if app.remoteFileLoading {
                        Text(app.t("loadingDir"))
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, alignment: .center)
                            .padding(.vertical, 20)
                    } else if app.remoteFileEntries.isEmpty {
                        Text(app.t("emptyDir"))
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, alignment: .center)
                            .padding(.vertical, 20)
                    } else {
                        ForEach(app.remoteFileEntries) { entry in
                            HStack {
                                Image(systemName: entry.isDir ? "folder.fill" : "doc")
                                    .foregroundStyle(entry.isDir ? Color.accentColor : Color.secondary)
                                    .frame(width: 16)
                                Text(entry.name)
                                    .font(.system(size: 12))
                                    .lineLimit(1)
                                Spacer()
                                if entry.isDir {
                                    Button(app.t("openFolder")) {
                                        app.remoteFileSubPath = entry.relPath
                                        reloadAction()
                                    }
                                    .buttonStyle(.link)
                                    .font(.system(size: 11))
                                } else {
                                    Button(app.t("pullBtn")) {
                                        if let p = app.remoteTarget {
                                            Task { await app.fileTransfer.pullRemoteFile(from: p, rootKey: app.remoteFileRoot, relPath: entry.relPath) }
                                        }
                                    }
                                    .buttonStyle(.link)
                                    .font(.system(size: 11.5))
                                }
                            }
                            .padding(.vertical, 4)
                            .padding(.horizontal, 4)
                        }
                    }
                }
            }
            .frame(height: 190)
        }
        .padding(12)
        .frame(width: 296)
    }

    private func pickAndSendLocalFiles() {
        guard let p = app.remoteTarget else { return }
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = true
        panel.title = app.t("dialogPickFilesTitle")
        if panel.runModal() == .OK, !panel.urls.isEmpty {
            Task { await app.fileTransfer.sendFiles(to: p, fileURLs: panel.urls) }
        }
    }
}

struct FileTransferHudView: View {
    @ObservedObject var app: AppController
    let info: TransferProgressInfo

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(hudTitle)
                    .font(.system(size: 12, weight: .semibold))
                    .lineLimit(1)
                Spacer()
                Text("\(info.percent)%")
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(.secondary)
            }
            if info.status == "transferring" {
                ProgressView(value: Double(info.percent), total: 100.0)
                    .progressViewStyle(.linear)
            } else if let saved = info.savedPath {
                HStack {
                    Button(app.t("revealInFinder")) {
                        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: saved)])
                    }
                    .buttonStyle(.link)
                    .font(.system(size: 12))
                    Spacer()
                    Button("✕") {
                        app.transferHud = nil
                    }
                    .buttonStyle(.plain)
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
                }
            }
        }
        .padding(12)
        .frame(width: 272)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Color.primary.opacity(0.14), lineWidth: 1))
        .shadow(radius: 12)
    }

    private var hudTitle: String {
        if info.status == "done" {
            let k = info.direction == "send" ? "sentDone" : (info.direction == "pull" ? "pulledDone" : "receivedDone")
            return app.t(k, ["name": info.fileName])
        }
        if info.status == "error" {
            return app.t("transferFailed", ["name": info.fileName])
        }
        let k = info.direction == "send" ? "sendingFile" : (info.direction == "pull" ? "pullingFile" : "receivingFile")
        return app.t(k, ["name": info.fileName])
    }
}

@MainActor
final class OneGlassAppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate {
    let appController = AppController()
    let stageManager = StageWindowManager()
    var mainWindow: NSWindow?
    var statusItem: NSStatusItem?

    func applicationDidFinishLaunching(_ notification: Notification) {
        appController.onOpenStageWindow = { [weak self] mon in
            guard let self = self else { return }
            self.stageManager.showStage(for: mon, app: self.appController)
        }
        appController.onCloseStageWindow = { [weak self] in
            self?.stageManager.closeStage()
        }
        appController.onShowStagePeekChanged = { [weak self] hidden in
            self?.stageManager.setTemporarilyHidden(hidden)
        }
        appController.startServices()
        setupStatusBarItem()

        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 760, height: 520),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        win.title = "OneGlass"
        win.titleVisibility = .hidden
        win.titlebarAppearsTransparent = true
        win.minSize = NSSize(width: 620, height: 460)
        win.center()
        win.contentView = NSHostingView(rootView: RootContainerView(app: appController))
        self.mainWindow = win

        let startInBackground = CommandLine.arguments.contains("--background")
        if !startInBackground {
            win.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        }
        if CommandLine.arguments.contains("--prompt-ax") {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { [weak self] in
                guard let self = self else { return }
                self.appController.refreshPermissions()
                if !self.appController.axGranted {
                    self.appController.requestPermissionsSheet(requireAx: true)
                    self.appController.openAccessibilitySystemSettings()
                }
            }
        }
    }

    private func setupStatusBarItem() {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        if let btn = item.button {
            if let img = NSImage(systemSymbolName: "display.2", accessibilityDescription: "OneGlass") {
                img.isTemplate = true
                btn.image = img
            } else {
                btn.title = "OG"
            }
        }
        let menu = NSMenu()
        menu.delegate = self
        item.menu = menu
        self.statusItem = item
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()

        let openItem = NSMenuItem(title: appController.t("menuOpenMain"), action: #selector(onMenuOpenMain), keyEquivalent: "")
        openItem.target = self
        menu.addItem(openItem)

        if appController.extendStatus == "active" {
            menu.addItem(.separator())
            let peekTitle = appController.extendHostPeeked ? appController.t("resumeExtendBtn") : appController.t("peekHostDesktopBtn")
            let peekItem = NSMenuItem(title: peekTitle, action: #selector(onMenuToggleOutboundPeek), keyEquivalent: "")
            peekItem.target = self
            menu.addItem(peekItem)

            let leaveItem = NSMenuItem(title: appController.t("leaveExtend"), action: #selector(onMenuDisconnectExtend), keyEquivalent: "")
            leaveItem.target = self
            menu.addItem(leaveItem)
        } else if appController.activeStageSessionHash != 0 {
            menu.addItem(.separator())
            let peekTitle = appController.stageHostPeeked ? appController.t("resumeExtendBtn") : appController.t("stagePeekDesktop")
            let peekItem = NSMenuItem(title: peekTitle, action: #selector(onMenuToggleLocalStagePeek), keyEquivalent: "")
            peekItem.target = self
            menu.addItem(peekItem)

            let popItem = NSMenuItem(title: appController.t("stageDisconnect"), action: #selector(onMenuPopStage), keyEquivalent: "")
            popItem.target = self
            menu.addItem(popItem)
        }

        menu.addItem(.separator())
        let shareItem = NSMenuItem(title: appController.t("shareConnectedDisplay"), action: #selector(onMenuToggleShareDisplay), keyEquivalent: "")
        shareItem.target = self
        shareItem.state = appController.configStore.data.isDisplayHost ? .on : .off
        menu.addItem(shareItem)

        let pin = appController.configStore.data.pinCode
        let pinItem = NSMenuItem(title: "\(appController.t("connectionCode")): \(pin)", action: #selector(onMenuCopyPin), keyEquivalent: "")
        pinItem.target = self
        menu.addItem(pinItem)

        menu.addItem(.separator())
        let quitItem = NSMenuItem(title: appController.t("menuQuitApp"), action: #selector(onMenuQuit), keyEquivalent: "q")
        quitItem.target = self
        menu.addItem(quitItem)
    }

    @objc private func onMenuOpenMain() {
        mainWindow?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    @objc private func onMenuToggleOutboundPeek() {
        appController.toggleOutboundExtendPeek()
    }

    @objc private func onMenuDisconnectExtend() {
        Task { await appController.stopExtendSession(notifyHost: true) }
    }

    @objc private func onMenuToggleLocalStagePeek() {
        appController.setLocalStagePeeked(!appController.stageHostPeeked)
    }

    @objc private func onMenuPopStage() {
        appController.popHostTopExternal()
    }

    @objc private func onMenuToggleShareDisplay() {
        appController.configStore.data.isDisplayHost.toggle()
        appController.configStore.save()
        appController.discovery.broadcastNow()
        appController.objectWillChange.send()
    }

    @objc private func onMenuCopyPin() {
        let pin = appController.configStore.data.pinCode
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(pin, forType: .string)
        appController.showToast(appController.t("copiedPinToast", ["pin": pin]))
    }

    @objc private func onMenuQuit() {
        NSApp.terminate(nil)
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag {
            mainWindow?.makeKeyAndOrderFront(nil)
        }
        return true
    }

    func applicationWillTerminate(_ notification: Notification) {
        appController.shutdownAll()
    }
}

@main
@MainActor
enum OneGlassMainEntry {
    static func main() {
        let args = CommandLine.arguments
        if let idx = args.firstIndex(of: "--headless-server"), idx + 3 < args.count {
            let cfgDir = URL(fileURLWithPath: args[idx + 1], isDirectory: true)
            let cPort = UInt16(args[idx + 2]) ?? 45890
            let mPort = UInt16(args[idx + 3]) ?? 45891
            let headlessController = AppController(customConfigDir: cfgDir)
            headlessController.configStore.data.isDisplayHost = true
            headlessController.configStore.data.requirePinPairing = true
            headlessController.configStore.save()
            headlessController.startServices(ctrlPort: cPort, mediaPort: mPort, enableDiscovery: false)
            let info: [String: Any] = [
                "ready": true,
                "deviceId": headlessController.configStore.data.deviceId,
                "pin": headlessController.configStore.data.pinCode,
                "ctrlPort": Int(headlessController.controlServer.boundPort),
                "mediaPort": Int(headlessController.mediaUDP.boundPort)
            ]
            if let d = try? JSONSerialization.data(withJSONObject: info),
               let s = String(data: d, encoding: .utf8) {
                print("HEADLESS_READY:\(s)")
                fflush(stdout)
            }
            RunLoop.main.run()
            return
        }

        let app = NSApplication.shared
        app.setActivationPolicy(.regular)
        let delegate = OneGlassAppDelegate()
        app.delegate = delegate
        app.run()
    }
}
