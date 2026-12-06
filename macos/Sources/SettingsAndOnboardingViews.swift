import SwiftUI
import AppKit

struct MacPermissionsSheetView: View {
    @ObservedObject var app: AppController

    var body: some View {
        VStack(spacing: 14) {
            // Miniature Native macOS System Settings Illustration (Single clean surface)
            VStack(spacing: 0) {
                HStack(spacing: 6) {
                    Circle().fill(Color(red: 1.0, green: 0.37, blue: 0.34)).frame(width: 8, height: 8)
                    Circle().fill(Color(red: 1.0, green: 0.74, blue: 0.18)).frame(width: 8, height: 8)
                    Circle().fill(Color(red: 0.16, green: 0.78, blue: 0.25)).frame(width: 8, height: 8)
                    Text(app.t("obMockPrivacy"))
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(.secondary)
                        .padding(.leading, 4)
                    Spacer()
                }
                .padding(.horizontal, 12)
                .frame(height: 26)
                .overlay(Divider(), alignment: .bottom)

                HStack {
                    Image(nsImage: NSApp.applicationIconImage)
                        .resizable()
                        .frame(width: 22, height: 22)
                        .clipShape(RoundedRectangle(cornerRadius: 5))
                    Text("OneGlass")
                        .font(.system(size: 12.5, weight: .medium))
                    Spacer()
                    Capsule()
                        .fill(Color.green)
                        .frame(width: 34, height: 20)
                        .overlay(
                            Circle()
                                .fill(Color.white)
                                .frame(width: 16, height: 16)
                                .padding(.trailing, 2),
                            alignment: .trailing
                        )
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
            }
            .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Color.primary.opacity(0.1), lineWidth: 1))

            Text(app.t("permSheetTitle"))
                .font(.system(size: 16, weight: .semibold))

            Text(app.t("permSheetSub"))
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)

            Divider()

            // Live 2-item Permission Status Rows (No opaque Step 1 -> Step 2 lockup)
            VStack(spacing: 10) {
                HStack(alignment: .center, spacing: 10) {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(app.t("permScreenTitle"))
                                .font(.system(size: 12.5, weight: .medium))
                            Text(app.t("permRequiredTag"))
                                .font(.system(size: 10.5, weight: .medium))
                                .foregroundStyle(Color.accentColor)
                        }
                        Text(app.t("permScreenSub"))
                            .font(.system(size: 11))
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    if app.screenGranted {
                        Label(app.t("permGrantedBadge"), systemImage: "checkmark.circle.fill")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(.green)
                    } else {
                        Button(app.t("permOpenAction")) {
                            app.openScreenCaptureSystemSettings()
                        }
                        .buttonStyle(.link)
                        .font(.system(size: 12, weight: .medium))
                    }
                }

                HStack(alignment: .center, spacing: 10) {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(app.t("permAxTitle"))
                                .font(.system(size: 12.5, weight: .medium))
                            Text(app.t("permOptionalTag"))
                                .font(.system(size: 10.5))
                                .foregroundStyle(.tertiary)
                        }
                        Text(app.t("permAxSub"))
                            .font(.system(size: 11))
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    if app.axGranted {
                        Label(app.t("permGrantedBadge"), systemImage: "checkmark.circle.fill")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(.green)
                    } else {
                        Button(app.t("permOpenAction")) {
                            app.openAccessibilitySystemSettings()
                        }
                        .buttonStyle(.link)
                        .font(.system(size: 12, weight: .medium))
                    }
                }
            }

            Text(app.t("permToggleReloadHint"))
                .font(.system(size: 11))
                .foregroundStyle(.tertiary)
                .frame(maxWidth: .infinity, alignment: .leading)

            // Single Primary CTA
            Button(action: {
                if app.screenGranted {
                    app.completePendingPermissionIfReady()
                } else {
                    app.openScreenCaptureSystemSettings()
                }
            }) {
                Text(app.screenGranted ? app.t("permPrimaryContinue") : app.t("permPrimaryOpenScreen"))
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)

            HStack(spacing: 16) {
                if !app.screenGranted {
                    Button(app.t("permRecheckBtn")) {
                        Task { @MainActor in
                            if await app.verifyScreenCaptureLive() {
                                app.completePendingPermissionIfReady()
                            } else {
                                app.showToast(app.t("screenPermRequiredToast"))
                            }
                        }
                    }
                    .buttonStyle(.plain)
                    .font(.system(size: 12))
                    .foregroundStyle(Color.accentColor)
                }

                Button(app.t("cancelBtn")) {
                    app.dismissPermissionsSheet()
                }
                .buttonStyle(.plain)
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
            }
        }
        .padding(24)
        .frame(width: 420)
    }
}

struct SettingsAndAboutView: View {
    @ObservedObject var app: AppController
    @State private var nameDraft: String = ""
    @State private var manualIpDraft: String = ""

    private static let zhHansLabel = "\u{7B80}\u{4F53}\u{4E2D}\u{6587}"
    private static let zhHantLabel = "\u{7E41}\u{9AD4}\u{4E2D}\u{6587}"
    private static let jaLabel = "\u{65E5}\u{672C}\u{8A9E}"

    var body: some View {
        Form {
            Section(app.t("secDeviceShare")) {
                LabeledContent(app.t("deviceName")) {
                    TextField("", text: $nameDraft)
                        .multilineTextAlignment(.trailing)
                        .textFieldStyle(.roundedBorder)
                        .frame(width: 168)
                        .onSubmit { commitDeviceName() }
                }

                LabeledContent(app.t("language")) {
                    Picker("", selection: Binding(
                        get: { app.configStore.data.language },
                        set: { app.updateLanguage($0) }
                    )) {
                        Text(app.t("langSystem")).tag("system")
                        Text(Self.zhHansLabel).tag("zh-Hans")
                        Text(Self.zhHantLabel).tag("zh-Hant")
                        Text("English").tag("en")
                        Text(Self.jaLabel).tag("ja")
                    }
                    .labelsHidden()
                    .pickerStyle(.menu)
                    .fixedSize()
                }

                Toggle(isOn: Binding(
                    get: { app.configStore.data.isDisplayHost },
                    set: { val in
                        app.configStore.data.isDisplayHost = val
                        app.configStore.save()
                        app.discovery.broadcastNow()
                        app.objectWillChange.send()
                    }
                )) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.t("shareConnectedDisplay"))
                        Text(app.t("shareConnectedSub"))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }

                LabeledContent(app.t("lanAddress")) {
                    Text(app.lanIPs.isEmpty ? app.t("noLan") : app.lanIPs.joined(separator: ", "))
                        .font(.system(.callout, design: .monospaced))
                        .foregroundStyle(.secondary)
                }
            }

            Section(app.t("secDisplayInput")) {
                LabeledContent(app.t("defaultDisplayMode")) {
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
                        let proSuffix = app.licenseState.isProActive ? "" : " · Pro"
                        Text(app.t("modeExtend")).tag("extend")
                        Text(app.t("modeMain") + proSuffix).tag("main")
                        Text(app.t("modeSecondOnly") + proSuffix).tag("second_only")
                        Text(app.t("modeMirror")).tag("mirror")
                    }
                    .labelsHidden()
                    .pickerStyle(.menu)
                    .fixedSize()
                }

                if app.configStore.data.extendOptions.displayMode == "extend" || app.configStore.data.extendOptions.displayMode == "main" {
                    LabeledContent(app.t("displayPlacement")) {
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
                    }
                }

                Toggle(isOn: Binding(
                    get: { app.configStore.data.extendOptions.adaptiveAspectFill },
                    set: { v in
                        app.setAdaptiveAspectFill(v, showFeedback: true)
                    }
                )) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.t("adaptiveFillTitle"))
                        Text(app.t("adaptiveFillSub")).font(.caption).foregroundStyle(.secondary)
                    }
                }

                if app.configStore.data.extendOptions.displayMode != "mirror" {
                    LabeledContent(app.t("displayResolution")) {
                        Picker("", selection: Binding(
                            get: { resTag(app.configStore.data.extendOptions) },
                            set: { applyResTag($0) }
                        )) {
                            Text(app.t("res2kHidpi")).tag("2560x1440_hidpi")
                            Text(app.t("res2kComfort")).tag("2048x1152_hidpi")
                            Text(app.t("res1080Hidpi")).tag("1920x1080_hidpi")
                            Text(app.t("res2k1x")).tag("2560x1440_1x")
                        }
                        .labelsHidden()
                        .pickerStyle(.menu)
                        .fixedSize()
                    }
                }

                LabeledContent(app.t("refreshRate")) {
                    Picker("", selection: Binding(
                        get: { (!app.licenseState.isProActive && app.configStore.data.extendOptions.fps > 60) ? 60 : app.configStore.data.extendOptions.fps },
                        set: { fps in
                            if !app.licenseState.isProActive && fps > 60 {
                                app.showBuyoutSheet = true
                                return
                            }
                            app.configStore.data.extendOptions.fps = fps
                            app.configStore.data.remoteOptions.fps = fps
                            app.configStore.save()
                            app.objectWillChange.send()
                        }
                    )) {
                        let proSuffix = app.licenseState.isProActive ? "" : " · Pro"
                        Text(app.t("fps120") + proSuffix).tag(120)
                        Text(app.t("fps90") + proSuffix).tag(90)
                        Text(app.t("fps60")).tag(60)
                        Text(app.t("fps30")).tag(30)
                    }
                    .labelsHidden()
                    .pickerStyle(.menu)
                    .fixedSize()
                }

                LabeledContent(app.t("streamBitrate")) {
                    Picker("", selection: Binding(
                        get: { (!app.licenseState.isProActive && app.configStore.data.extendOptions.bitrateMbps > 60) ? 60 : app.configStore.data.extendOptions.bitrateMbps },
                        set: { br in
                            if !app.licenseState.isProActive && br > 60 {
                                app.showBuyoutSheet = true
                                return
                            }
                            app.configStore.data.extendOptions.bitrateMbps = br
                            app.configStore.data.remoteOptions.bitrateMbps = br
                            app.configStore.save()
                            app.objectWillChange.send()
                        }
                    )) {
                        let proSuffix = app.licenseState.isProActive ? "" : " · Pro"
                        Text(app.t("br35")).tag(35)
                        Text(app.t("br60")).tag(60)
                        Text(app.t("br100") + proSuffix).tag(100)
                        Text(app.t("br15")).tag(15)
                    }
                    .labelsHidden()
                    .pickerStyle(.menu)
                    .fixedSize()
                }

                LabeledContent {
                    Button(app.t("wifiBoostOpenBtn")) {
                        app.showWifiGuideSheet = true
                    }
                    .buttonStyle(.link)
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.t("wifiBoostRowTitle"))
                        Text(app.t("wifiBoostRowSub"))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }

                Toggle(isOn: Binding(
                    get: { app.configStore.data.extendOptions.swapCtrlCmd },
                    set: { v in
                        app.configStore.data.extendOptions.swapCtrlCmd = v
                        app.configStore.data.remoteOptions.swapCmdCtrl = v
                        app.remoteSwapCmdCtrl = v
                        app.configStore.save()
                        app.objectWillChange.send()
                    }
                )) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.t("swapCtrlCmd"))
                        Text(app.t("swapCtrlCmdSub")).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }

            Section(app.t("secAudio")) {
                Toggle(isOn: Binding(
                    get: { app.configStore.data.extendOptions.playAudioOnDisplay },
                    set: { v in
                        app.configStore.data.extendOptions.playAudioOnDisplay = v
                        app.configStore.save()
                        app.syncSystemAudioTap()
                        app.objectWillChange.send()
                    }
                )) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.t("audioOnDisplay"))
                        Text(app.t("audioOnDisplaySub")).font(.caption).foregroundStyle(.secondary)
                    }
                }

                Toggle(isOn: Binding(
                    get: { app.configStore.data.remoteOptions.streamTargetAudio },
                    set: { v in
                        app.configStore.data.remoteOptions.streamTargetAudio = v
                        app.configStore.save()
                        app.objectWillChange.send()
                    }
                )) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.t("streamRemoteAudio"))
                        Text(app.t("streamRemoteAudioSub")).font(.caption).foregroundStyle(.secondary)
                    }
                }

                Toggle(isOn: Binding(
                    get: { app.configStore.data.remoteOptions.muteTargetSpeakers },
                    set: { v in
                        app.configStore.data.remoteOptions.muteTargetSpeakers = v
                        app.configStore.save()
                        app.syncSystemAudioTap()
                        app.objectWillChange.send()
                    }
                )) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.t("muteRemoteSpeaker"))
                        Text(app.t("muteRemoteSpeakerSub")).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }

            Section(app.t("secSecurity")) {
                LabeledContent {
                    HStack(spacing: 10) {
                        Text(app.configStore.data.pinCode)
                            .font(.system(.body, design: .monospaced).weight(.semibold))
                        Button(app.t("changePin")) {
                            _ = app.configStore.regeneratePin()
                            app.objectWillChange.send()
                        }
                        .buttonStyle(.link)
                    }
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.t("selfPinTitle"))
                        Text(app.t("selfPinSub")).font(.caption).foregroundStyle(.secondary)
                    }
                }

                Toggle(app.t("requirePinNew"), isOn: Binding(
                    get: { app.configStore.data.requirePinPairing },
                    set: { v in
                        app.configStore.data.requirePinPairing = v
                        app.configStore.save()
                        app.discovery.broadcastNow()
                        app.objectWillChange.send()
                    }
                ))

                LabeledContent {
                    HStack(spacing: 8) {
                        TextField("192.168.x.x", text: $manualIpDraft)
                            .font(.system(.callout, design: .monospaced))
                            .multilineTextAlignment(.trailing)
                            .textFieldStyle(.roundedBorder)
                            .frame(width: 142)
                            .onSubmit { submitManualIP() }
                        Button(app.t("connectBtn")) { submitManualIP() }
                            .buttonStyle(.link)
                    }
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.t("manualIpTitle"))
                        Text(app.t("manualIpSub")).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }

            Section(app.t("secPermissions")) {
                LabeledContent {
                    if app.screenGranted {
                        Label(app.t("permGrantedBadge"), systemImage: "checkmark.circle.fill")
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(.green)
                    } else {
                        Button(app.t("permOpenAction")) {
                            app.openScreenCaptureSystemSettings()
                        }
                        .buttonStyle(.link)
                    }
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.t("permScreenTitle"))
                        Text(app.t("permScreenSub"))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }

                LabeledContent {
                    if app.axGranted {
                        Label(app.t("permGrantedBadge"), systemImage: "checkmark.circle.fill")
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(.green)
                    } else {
                        Button(app.t("permOpenAction")) {
                            app.openAccessibilitySystemSettings()
                        }
                        .buttonStyle(.link)
                    }
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.t("permAxTitle"))
                        Text(app.t("permAxSub"))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
            }

            Section(app.t("secAbout")) {
                LabeledContent(app.t("versionLabel")) {
                    Text("2.0.0")
                        .font(.system(.callout, design: .monospaced))
                        .foregroundStyle(.secondary)
                }

                LabeledContent(app.t("licenseStatusLabel")) {
                    let lic = app.licenseState
                    HStack(spacing: 10) {
                        Text(licenseLabel(lic))
                            .foregroundStyle(.secondary)
                        if lic.status != "pro" {
                            Button(app.t("unlockProLink")) {
                                app.showBuyoutSheet = true
                            }
                            .buttonStyle(.link)
                        }
                    }
                }

                LabeledContent(app.t("rateApp")) {
                    Button(app.t("rateAction")) {
                        openExternal(AppLinks.appStoreReview)
                    }
                    .buttonStyle(.link)
                }

                LabeledContent(app.t("feedbackTitle")) {
                    Button(app.t("feedbackAction")) {
                        openExternal(AppLinks.support)
                    }
                    .buttonStyle(.link)
                }

                LabeledContent(app.t("privacyTitle")) {
                    Button(app.t("privacyAction")) {
                        openExternal(AppLinks.privacy)
                    }
                    .buttonStyle(.link)
                }
            }

            #if DEBUG
            Section(app.t("debugSectionTitle")) {
                LabeledContent("DEBUG") {
                    Picker("", selection: Binding(
                        get: { app.licenseState.status },
                        set: { tier in
                            app.configStore.data.license.debugOverride = tier
                            app.configStore.save()
                            app.objectWillChange.send()
                        }
                    )) {
                        Text(app.t("debugStatePro")).tag("pro")
                        Text(app.t("debugStateTrial")).tag("trial")
                        Text(app.t("debugStateExpired")).tag("expired")
                    }
                    .labelsHidden()
                    .pickerStyle(.segmented)
                    .fixedSize()
                }
            }
            #endif
        }
        .formStyle(.grouped)
        .onAppear {
            nameDraft = app.configStore.data.deviceName
            app.refreshPermissions()
        }
        .onDisappear {
            commitDeviceName()
        }
    }

    private func commitDeviceName() {
        let trimmed = nameDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, trimmed != app.configStore.data.deviceName else { return }
        app.configStore.data.deviceName = String(trimmed.prefix(40))
        app.configStore.save()
        app.discovery.broadcastNow()
        app.objectWillChange.send()
    }

    private func submitManualIP() {
        let ip = manualIpDraft
        manualIpDraft = ""
        Task { await app.addManualIP(ip) }
    }

    private func resTag(_ ext: ExtendOptionsConfig) -> String {
        "\(ext.width)x\(ext.height)_\(ext.hiDPI ? "hidpi" : "1x")"
    }

    private func applyResTag(_ tag: String) {
        let parts = tag.split(separator: "_")
        guard parts.count == 2 else { return }
        let dims = parts[0].split(separator: "x")
        guard dims.count == 2, let w = Int(dims[0]), let h = Int(dims[1]) else { return }
        app.configStore.data.extendOptions.width = w
        app.configStore.data.extendOptions.height = h
        app.configStore.data.extendOptions.hiDPI = (parts[1] == "hidpi")
        app.configStore.save()
        app.objectWillChange.send()
        if app.extendStatus == "active" {
            Task { await app.launchOutboundExtendCapture() }
        }
    }

    private func licenseLabel(_ lic: EffectiveLicense) -> String {
        switch lic.status {
        case "pro": return app.t("statusPro")
        case "trial": return app.t("statusTrial", ["days": String(lic.daysLeft)])
        default: return app.t("statusExpired")
        }
    }

    private func openExternal(_ urlStr: String) {
        if let u = URL(string: urlStr) {
            NSWorkspace.shared.open(u)
        }
    }
}

struct PinPairingSheetView: View {
    @ObservedObject var app: AppController
    @State private var pinInput: String = ""
    @FocusState private var focused: Bool

    var body: some View {
        VStack(spacing: 14) {
            Text(app.t("pinModalTitle", ["name": app.pinTargetPeer?.deviceName ?? ""]))
                .font(.system(size: 16, weight: .semibold))

            Text(app.t("pinModalDesc"))
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)

            TextField("0000", text: $pinInput)
                .font(.system(size: 24, weight: .bold, design: .monospaced))
                .multilineTextAlignment(.center)
                .textFieldStyle(.roundedBorder)
                .frame(width: 150)
                .focused($focused)
                .onChange(of: pinInput) { _, newVal in
                    let digits = String(newVal.filter(\.isNumber).prefix(4))
                    if digits != newVal { pinInput = digits }
                    if digits.count == 4 {
                        Task { await app.verifyPinCode(digits) }
                    }
                }

            if !app.pinErrorText.isEmpty {
                Text(app.pinErrorText)
                    .font(.system(size: 12))
                    .foregroundStyle(.red)
            }

            Button(app.t("cancelBtn")) {
                app.showPinSheet = false
            }
            .buttonStyle(.plain)
            .font(.system(size: 12.5))
            .foregroundStyle(.secondary)
        }
        .padding(24)
        .frame(width: 320)
        .onAppear {
            pinInput = ""
            focused = true
        }
    }
}

struct BuyoutProSheetView: View {
    @ObservedObject var app: AppController

    var body: some View {
        VStack(spacing: 14) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable()
                .frame(width: 52, height: 52)

            Text(app.t("proSheetTitle"))
                .font(.system(size: 16, weight: .semibold))

            Text(app.t("proSheetSub"))
                .font(.system(size: 12.5))
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)

            VStack(alignment: .leading, spacing: 7) {
                Label(app.t("proFeat1"), systemImage: "checkmark")
                Label(app.t("proFeat2"), systemImage: "checkmark")
                Label(app.t("proFeat3"), systemImage: "checkmark")
            }
            .font(.system(size: 12.5))
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, 4)

            Button(action: {
                app.configStore.data.license.tier = "pro"
                app.configStore.data.license.debugOverride = nil
                app.configStore.save()
                app.showBuyoutSheet = false
                app.showToast(app.t("proUnlockedToast"))
                app.objectWillChange.send()
            }) {
                Text(app.t("proBuyBtn"))
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)

            HStack(spacing: 12) {
                Button(app.t("proRestoreBtn")) {
                    app.configStore.data.license.debugOverride = nil
                    app.configStore.save()
                    app.showBuyoutSheet = false
                    app.showToast(app.t("proRestoredToast"))
                }
                .buttonStyle(.plain)
                .font(.system(size: 12))
                .foregroundStyle(.secondary)

                Text("·").foregroundStyle(.tertiary)

                Button(app.t("privacyTitle")) {
                    if let u = URL(string: AppLinks.privacy) { NSWorkspace.shared.open(u) }
                }
                .buttonStyle(.plain)
                .font(.system(size: 12))
                .foregroundStyle(.secondary)

                Text("·").foregroundStyle(.tertiary)

                Button(app.t("feedbackTitle")) {
                    if let u = URL(string: AppLinks.support) { NSWorkspace.shared.open(u) }
                }
                .buttonStyle(.plain)
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
            }

            Button(app.t("proLaterBtn")) {
                app.showBuyoutSheet = false
            }
            .buttonStyle(.plain)
            .font(.system(size: 12))
            .foregroundStyle(.tertiary)
        }
        .padding(26)
        .frame(width: 372)
    }
}

struct WifiBandwidthGuideSheetView: View {
    @ObservedObject var app: AppController

    var body: some View {
        VStack(spacing: 14) {
            // Single Miniature Router 5GHz UI Diagram (Zero box-in-box nesting)
            VStack(spacing: 0) {
                HStack {
                    Image(systemName: "wifi.router")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(Color.accentColor)
                    Text(app.t("wifiMockHeader"))
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(.secondary)
                    Spacer()
                    Text("5GHz · Ch 149")
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(.tertiary)
                }
                .padding(.horizontal, 12)
                .frame(height: 28)
                .overlay(Divider(), alignment: .bottom)

                VStack(spacing: 8) {
                    HStack {
                        Text(app.t("wifiMockBandSteer"))
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                        Spacer()
                        Text(app.t("wifiMockOff"))
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(.secondary)
                    }
                    HStack {
                        Text(app.t("wifiMockWidthLabel"))
                            .font(.system(size: 12.5, weight: .medium))
                        Spacer()
                        Text("80MHz ▾")
                            .font(.system(size: 12, weight: .semibold, design: .monospaced))
                            .foregroundStyle(Color.accentColor)
                            .padding(.horizontal, 9)
                            .padding(.vertical, 3)
                            .background(Color.accentColor.opacity(0.12), in: RoundedRectangle(cornerRadius: 6))
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
            }
            .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Color.primary.opacity(0.1), lineWidth: 1))

            Text(app.t("wifiSheetTitle"))
                .font(.system(size: 16, weight: .semibold))

            Text(app.t("wifiSheetSub"))
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)

            VStack(alignment: .leading, spacing: 8) {
                Label(app.t("wifiNote1"), systemImage: "bolt.horizontal.circle")
                Label(app.t("wifiNote2"), systemImage: "key")
                Label(app.t("wifiNote3"), systemImage: "info.circle")
            }
            .font(.system(size: 12))
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, 2)

            Button(action: {
                let gw = app.likelyGatewayIP
                if let u = URL(string: "http://\(gw)/") {
                    NSWorkspace.shared.open(u)
                }
            }) {
                Text(app.t("wifiOpenGatewayBtn", ["ip": app.likelyGatewayIP]))
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)

            Button(app.t("wifiDoneBtn")) {
                app.showWifiGuideSheet = false
            }
            .buttonStyle(.plain)
            .font(.system(size: 12.5))
            .foregroundStyle(.secondary)
        }
        .padding(24)
        .frame(width: 420)
    }
}
