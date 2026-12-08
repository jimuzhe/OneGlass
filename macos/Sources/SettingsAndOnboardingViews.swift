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

            Text((app.requireAxInSheet && app.screenGranted && !app.axGranted) ? app.t("permAxSheetTitle") : app.t("permSheetTitle"))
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
                            Text(app.requireAxInSheet ? app.t("permRequiredTag") : app.t("permOptionalTag"))
                                .font(.system(size: 10.5, weight: app.requireAxInSheet ? .medium : .regular))
                                .foregroundStyle(app.requireAxInSheet ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.tertiary))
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
                if !app.screenGranted {
                    app.openScreenCaptureSystemSettings()
                } else if app.requireAxInSheet && !app.axGranted {
                    app.openAccessibilitySystemSettings()
                } else {
                    app.completePendingPermissionIfReady()
                }
            }) {
                Text(!app.screenGranted
                     ? app.t("permPrimaryOpenScreen")
                     : ((app.requireAxInSheet && !app.axGranted) ? app.t("permPrimaryOpenAx") : app.t("permPrimaryContinue")))
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)

            HStack(spacing: 16) {
                if !app.screenGranted || (app.requireAxInSheet && !app.axGranted) {
                    Button(app.t("permRecheckBtn")) {
                        Task { @MainActor in
                            app.refreshPermissions()
                            if await app.verifyScreenCaptureLive(), (!app.requireAxInSheet || app.axGranted) {
                                app.completePendingPermissionIfReady()
                            } else if !app.screenGranted {
                                app.showToast(app.t("screenPermRequiredToast"))
                            } else {
                                app.showToast(app.t("axPermRequiredToast"))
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

struct InsetSettingsSection<Content: View>: View {
    let title: String?
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let title = title, !title.isEmpty {
                Text(title)
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 4)
            }

            VStack(spacing: 0) {
                content
            }
            .background(Color.primary.opacity(0.035), in: RoundedRectangle(cornerRadius: 11))
            .overlay(RoundedRectangle(cornerRadius: 11).strokeBorder(Color.primary.opacity(0.08), lineWidth: 1))
        }
    }
}

struct InsetSettingsRow<Trailing: View>: View {
    let title: String
    var subtitle: String? = nil
    @ViewBuilder let trailing: Trailing

    var body: some View {
        HStack(alignment: .center, spacing: 16) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 13))
                    .foregroundStyle(.primary)
                if let subtitle = subtitle, !subtitle.isEmpty {
                    Text(subtitle)
                        .font(.system(size: 11.5))
                        .foregroundStyle(.tertiary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }

            Spacer(minLength: 16)

            trailing
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .frame(minHeight: 42)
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
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                switch app.settingsSubTab {
                case "display":
                    displayAndAudioTab
                case "security":
                    securityAndPermissionsTab
                case "about":
                    aboutAndSupportTab
                default:
                    generalTab
                }
            }
            .frame(maxWidth: 520)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 28)
            .padding(.top, 14)
            .padding(.bottom, 28)
        }
        .onAppear {
            nameDraft = app.configStore.data.deviceName
            app.refreshPermissions()
        }
        .onDisappear {
            commitDeviceName()
        }
    }

    // MARK: - Sub-Tab 1: General

    @ViewBuilder
    private var generalTab: some View {
        InsetSettingsSection(title: app.t("secDeviceShare")) {
            InsetSettingsRow(title: app.t("deviceName")) {
                TextField("", text: $nameDraft)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 12.5))
                    .padding(.horizontal, 9)
                    .padding(.vertical, 4)
                    .frame(width: 164)
                    .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 6))
                    .onSubmit { commitDeviceName() }
            }

            Divider()

            InsetSettingsRow(title: app.t("language")) {
                Menu {
                    Button(app.t("langSystem")) { app.updateLanguage("system") }
                    Button(Self.zhHansLabel) { app.updateLanguage("zh-Hans") }
                    Button(Self.zhHantLabel) { app.updateLanguage("zh-Hant") }
                    Button("English") { app.updateLanguage("en") }
                    Button(Self.jaLabel) { app.updateLanguage("ja") }
                } label: {
                    trailingMenuLabel(currentLanguageLabel)
                }
                .buttonStyle(.plain)
            }

            Divider()

            InsetSettingsRow(title: app.t("shareConnectedDisplay"), subtitle: app.t("shareConnectedSub")) {
                Toggle("", isOn: Binding(
                    get: { app.configStore.data.isDisplayHost },
                    set: { val in
                        app.configStore.data.isDisplayHost = val
                        app.configStore.save()
                        app.discovery.broadcastNow()
                        app.objectWillChange.send()
                    }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
            }
            Divider()

            InsetSettingsRow(title: app.t("launchAtLoginTitle"), subtitle: app.t("launchAtLoginSub")) {
                Toggle("", isOn: Binding(
                    get: { app.configStore.data.launchAtLogin },
                    set: { val in
                        app.setLaunchAtLogin(val)
                    }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
            }
        }

        InsetSettingsSection(title: nil) {
            InsetSettingsRow(title: app.t("swapCtrlCmd"), subtitle: app.t("swapCtrlCmdSub")) {
                Toggle("", isOn: Binding(
                    get: { app.configStore.data.extendOptions.swapCtrlCmd },
                    set: { v in
                        app.configStore.data.extendOptions.swapCtrlCmd = v
                        app.configStore.data.remoteOptions.swapCmdCtrl = v
                        app.remoteSwapCmdCtrl = v
                        app.configStore.save()
                        app.objectWillChange.send()
                    }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
            }

            Divider()

            InsetSettingsRow(title: app.t("syncClipboardTitle"), subtitle: app.t("syncClipboardSub")) {
                Toggle("", isOn: Binding(
                    get: { app.configStore.data.syncClipboard },
                    set: { v in
                        app.configStore.data.syncClipboard = v
                        app.configStore.save()
                        app.objectWillChange.send()
                    }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
            }

            Divider()

            InsetSettingsRow(title: app.t("clamshellNoSleepTitle"), subtitle: app.t("clamshellNoSleepSub")) {
                Toggle("", isOn: Binding(
                    get: { app.configStore.data.preventClamshellSleep },
                    set: { v in
                        app.setPreventClamshellSleep(v)
                    }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .disabled(app.isArmingClamshellGuard)
            }
        }
    }

    // MARK: - Sub-Tab 2: Display & Audio

    @ViewBuilder
    private var displayAndAudioTab: some View {
        VStack(alignment: .leading, spacing: 7) {
            InsetSettingsSection(title: app.t("secDisplayInput")) {
                InsetSettingsRow(title: app.t("adaptiveFillTitle"), subtitle: app.t("adaptiveFillSub")) {
                    Toggle("", isOn: Binding(
                        get: { app.configStore.data.extendOptions.adaptiveAspectFill },
                        set: { v in
                            app.setAdaptiveAspectFill(v, showFeedback: true)
                        }
                    ))
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                }

                if app.configStore.data.extendOptions.displayMode != "mirror" {
                    Divider()

                    InsetSettingsRow(title: app.t("displayResolution")) {
                        Menu {
                            Button(app.t("resAutoMatch")) { applyResTag("auto") }
                            Divider()
                            Button(app.t("res4kHidpi")) { applyResTag("3840x2160_hidpi") }
                            Button(app.t("res2kHidpi")) { applyResTag("2560x1440_hidpi") }
                            Button(app.t("res2kComfort")) { applyResTag("2048x1152_hidpi") }
                            Button(app.t("res1080Hidpi")) { applyResTag("1920x1080_hidpi") }
                            Button(app.t("res2k1x")) { applyResTag("2560x1440_1x") }
                        } label: {
                            trailingMenuLabel(currentResLabel)
                        }
                        .buttonStyle(.plain)
                    }
                }

                Divider()

                InsetSettingsRow(title: app.t("refreshRate")) {
                    let proSuffix = app.licenseState.isProActive ? "" : " · Pro"
                    Menu {
                        Button(app.t("fps120") + proSuffix) { setFps(120) }
                        Button(app.t("fps90") + proSuffix) { setFps(90) }
                        Button(app.t("fps60")) { setFps(60) }
                        Button(app.t("fps30")) { setFps(30) }
                    } label: {
                        trailingMenuLabel(currentFpsLabel)
                    }
                    .buttonStyle(.plain)
                }

                Divider()

                InsetSettingsRow(title: app.t("streamBitrate")) {
                    let proSuffix = app.licenseState.isProActive ? "" : " · Pro"
                    Menu {
                        Button(app.t("br100") + proSuffix) { setBitrate(100) }
                        Button(app.t("br60")) { setBitrate(60) }
                        Button(app.t("br35")) { setBitrate(35) }
                        Button(app.t("br15")) { setBitrate(15) }
                    } label: {
                        trailingMenuLabel(currentBitrateLabel)
                    }
                    .buttonStyle(.plain)
                }
            }

            // Quiet inline footnote link beneath Display card (no bulky row inside the card)
            HStack(spacing: 6) {
                Text(app.t("wifiInlineFootnote"))
                    .font(.system(size: 11.5))
                    .foregroundStyle(.secondary)
                Spacer()
                Button(app.t("wifiBoostOpenBtn")) {
                    app.showWifiGuideSheet = true
                }
                .buttonStyle(.link)
                .font(.system(size: 11.5, weight: .medium))
            }
            .padding(.horizontal, 4)
        }

        InsetSettingsSection(title: app.t("secAudio")) {
            InsetSettingsRow(title: app.t("audioOnDisplay")) {
                Toggle("", isOn: Binding(
                    get: { app.configStore.data.extendOptions.playAudioOnDisplay },
                    set: { v in
                        app.configStore.data.extendOptions.playAudioOnDisplay = v
                        if v {
                            app.ensureDisplayAudioUnmutedWhenActivated()
                        }
                        app.configStore.save()
                        app.syncSystemAudioTap()
                        app.objectWillChange.send()
                    }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
            }

            Divider()

            InsetSettingsRow(title: app.t("displayVolumeTitle"), subtitle: app.t("displayVolumeSub")) {
                HStack(spacing: 8) {
                    Button(action: { app.toggleDisplayAudioMute() }) {
                        Image(systemName: (app.displayAudioMuted || app.displayAudioVolume <= 0.005)
                            ? "speaker.slash.fill"
                            : (app.displayAudioVolume < 0.35 ? "speaker.wave.1.fill" : (app.displayAudioVolume < 0.7 ? "speaker.wave.2.fill" : "speaker.wave.3.fill")))
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle((app.displayAudioMuted || app.displayAudioVolume <= 0.005) ? .secondary : .primary)
                            .frame(width: 16)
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
                    .frame(width: 108)

                    Text(
                        (app.displayAudioMuted || app.displayAudioVolume <= 0.005)
                            ? "0%"
                            : "\(Int((app.displayAudioVolume * 100.0).rounded()))%"
                    )
                    .font(.system(size: 12, weight: .medium, design: .monospaced))
                    .foregroundStyle(.secondary)
                    .frame(width: 36, alignment: .trailing)
                }
            }

            Divider()

            InsetSettingsRow(title: app.t("muteRemoteSpeaker")) {
                Toggle("", isOn: Binding(
                    get: { app.configStore.data.remoteOptions.muteTargetSpeakers },
                    set: { v in
                        app.configStore.data.remoteOptions.muteTargetSpeakers = v
                        app.configStore.save()
                        app.syncSystemAudioTap()
                        app.objectWillChange.send()
                    }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
            }
        }
    }

    // MARK: - Sub-Tab 3: Security & Permissions

    @ViewBuilder
    private var securityAndPermissionsTab: some View {
        InsetSettingsSection(title: app.t("secSecurity")) {
            InsetSettingsRow(title: app.t("selfPinTitle"), subtitle: app.t("selfPinSub")) {
                HStack(spacing: 10) {
                    Text(app.configStore.data.pinCode)
                        .font(.system(size: 14.5, weight: .semibold, design: .monospaced))
                    Button(app.t("changePin")) {
                        _ = app.configStore.regeneratePin()
                        app.objectWillChange.send()
                    }
                    .buttonStyle(.link)
                    .font(.system(size: 12.5, weight: .medium))
                }
            }

            Divider()

            InsetSettingsRow(title: app.t("requirePinNew")) {
                Toggle("", isOn: Binding(
                    get: { app.configStore.data.requirePinPairing },
                    set: { v in
                        app.configStore.data.requirePinPairing = v
                        app.configStore.save()
                        app.discovery.broadcastNow()
                        app.objectWillChange.send()
                    }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
            }

            Divider()

            InsetSettingsRow(title: app.t("manualIpTitle")) {
                HStack(spacing: 8) {
                    TextField("192.168.x.x", text: $manualIpDraft)
                        .textFieldStyle(.plain)
                        .font(.system(size: 12.5, design: .monospaced))
                        .multilineTextAlignment(.trailing)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 4)
                        .frame(width: 132)
                        .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 6))
                        .onSubmit { submitManualIP() }
                    Button(app.t("connectBtn")) { submitManualIP() }
                        .buttonStyle(.link)
                        .font(.system(size: 12.5, weight: .medium))
                }
            }

            Divider()

            InsetSettingsRow(title: app.t("lanAddress")) {
                Text(app.lanIPs.isEmpty ? app.t("noLan") : app.lanIPs.joined(separator: ", "))
                    .font(.system(size: 12.5, design: .monospaced))
                    .foregroundStyle(.secondary)
            }
        }

        InsetSettingsSection(title: app.t("secPermissions")) {
            InsetSettingsRow(title: app.t("permScreenTitle"), subtitle: app.t("permScreenSub")) {
                if app.screenGranted {
                    Label(app.t("permGrantedBadge"), systemImage: "checkmark.circle.fill")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(.green)
                } else {
                    Button(app.t("permOpenAction")) {
                        app.openScreenCaptureSystemSettings()
                    }
                    .buttonStyle(.link)
                    .font(.system(size: 12.5, weight: .medium))
                }
            }

            Divider()

            InsetSettingsRow(title: app.t("permAxTitle"), subtitle: app.t("permAxSub")) {
                if app.axGranted {
                    Label(app.t("permGrantedBadge"), systemImage: "checkmark.circle.fill")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(.green)
                } else {
                    Button(app.t("permOpenAction")) {
                        app.openAccessibilitySystemSettings()
                    }
                    .buttonStyle(.link)
                    .font(.system(size: 12.5, weight: .medium))
                }
            }
        }
    }

    // MARK: - Sub-Tab 4: About & Support

    @ViewBuilder
    private var aboutAndSupportTab: some View {
        HStack(spacing: 12) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable()
                .frame(width: 44, height: 44)
                .clipShape(RoundedRectangle(cornerRadius: 10))
            VStack(alignment: .leading, spacing: 2) {
                Text("OneGlass")
                    .font(.system(size: 15, weight: .semibold))
                let appVer = (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "2.3.1"
                Text("\(app.t("versionLabel")) \(appVer)")
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(.secondary)
            }
            Spacer()
        }
        .padding(.horizontal, 4)
        .padding(.top, 2)

        InsetSettingsSection(title: app.t("secAbout")) {
            InsetSettingsRow(title: app.t("checkUpdatesTitle")) {
                if app.updateCheckState == "checking" {
                    Text(app.t("checkingUpdates"))
                        .font(.system(size: 12.5))
                        .foregroundStyle(.secondary)
                } else if app.updateCheckState == "downloading" {
                    HStack(spacing: 7) {
                        ProgressView()
                            .controlSize(.small)
                        Text(app.t("updateDownloadingStatus", ["pct": String(app.updateDownloadPercent)]))
                            .font(.system(size: 12.5, design: .monospaced))
                            .foregroundStyle(.secondary)
                    }
                } else if app.updateCheckState == "installing" {
                    HStack(spacing: 7) {
                        ProgressView()
                            .controlSize(.small)
                        Text(app.t("updateInstallingStatus"))
                            .font(.system(size: 12.5))
                            .foregroundStyle(.secondary)
                    }
                } else if app.updateCheckState == "available", let ver = app.latestAvailableVersion {
                    Button(app.t("updateInstallNowBtn", ["ver": ver])) {
                        app.performInAppUpdate()
                    }
                    .buttonStyle(.link)
                    .font(.system(size: 12.5, weight: .semibold))
                } else {
                    HStack(spacing: 8) {
                        if app.updateCheckState == "upToDate" {
                            Text(app.t("upToDateStatus"))
                                .font(.system(size: 12.5))
                                .foregroundStyle(.secondary)
                        }
                        Button(app.t("checkUpdatesBtn")) {
                            app.checkForUpdates(manual: true)
                        }
                        .buttonStyle(.link)
                        .font(.system(size: 12.5, weight: .medium))
                    }
                }
            }

            Divider()

            InsetSettingsRow(title: app.t("licenseStatusLabel")) {
                let lic = app.licenseState
                HStack(spacing: 10) {
                    Text(licenseLabel(lic))
                        .font(.system(size: 12.5))
                        .foregroundStyle(.secondary)
                    if lic.status != "pro" {
                        Button(app.t("unlockProLink")) {
                            app.showBuyoutSheet = true
                        }
                        .buttonStyle(.link)
                        .font(.system(size: 12.5, weight: .medium))
                    }
                }
            }

            Divider()

            InsetSettingsRow(title: app.t("rateApp")) {
                Button(app.t("rateAction")) {
                    openExternal(AppLinks.appStoreReview)
                }
                .buttonStyle(.link)
                .font(.system(size: 12.5, weight: .medium))
            }

            Divider()

            InsetSettingsRow(title: app.t("feedbackTitle")) {
                Button(app.t("feedbackAction")) {
                    openExternal(AppLinks.support)
                }
                .buttonStyle(.link)
                .font(.system(size: 12.5, weight: .medium))
            }

            Divider()

            InsetSettingsRow(title: app.t("privacyTitle")) {
                Button(app.t("privacyAction")) {
                    openExternal(AppLinks.privacy)
                }
                .buttonStyle(.link)
                .font(.system(size: 12.5, weight: .medium))
            }
        }

        #if DEBUG
        InsetSettingsSection(title: app.t("debugSectionTitle")) {
            InsetSettingsRow(title: "DEBUG") {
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
                .controlSize(.small)
            }
        }
        #endif
    }

    // MARK: - Helpers

    @ViewBuilder
    private func trailingMenuLabel(_ text: String) -> some View {
        HStack(spacing: 5) {
            Text(text)
                .font(.system(size: 12.5))
                .foregroundStyle(.secondary)
            Image(systemName: "chevron.up.chevron.down")
                .font(.system(size: 9.5, weight: .semibold))
                .foregroundStyle(.tertiary)
        }
        .contentShape(Rectangle())
    }

    private var currentLanguageLabel: String {
        switch app.configStore.data.language {
        case "zh-Hans": return Self.zhHansLabel
        case "zh-Hant": return Self.zhHantLabel
        case "en": return "English"
        case "ja": return Self.jaLabel
        default: return app.t("langSystem")
        }
    }

    private var currentResLabel: String {
        switch resTag(app.configStore.data.extendOptions) {
        case "auto": return app.t("resAutoMatch")
        case "3840x2160_hidpi": return app.t("res4kHidpi")
        case "2048x1152_hidpi": return app.t("res2kComfort")
        case "1920x1080_hidpi": return app.t("res1080Hidpi")
        case "2560x1440_1x": return app.t("res2k1x")
        default: return app.t("res2kHidpi")
        }
    }

    private var currentFpsLabel: String {
        let f = (!app.licenseState.isProActive && app.configStore.data.extendOptions.fps > 60) ? 60 : app.configStore.data.extendOptions.fps
        switch f {
        case 120: return app.t("fps120")
        case 90: return app.t("fps90")
        case 30: return app.t("fps30")
        default: return app.t("fps60")
        }
    }

    private var currentBitrateLabel: String {
        let b = (!app.licenseState.isProActive && app.configStore.data.extendOptions.bitrateMbps > 60) ? 60 : app.configStore.data.extendOptions.bitrateMbps
        switch b {
        case 100: return app.t("br100")
        case 60: return app.t("br60")
        case 15: return app.t("br15")
        default: return app.t("br35")
        }
    }

    private func setFps(_ fps: Int) {
        if !app.licenseState.isProActive && fps > 60 {
            app.showBuyoutSheet = true
            return
        }
        app.configStore.data.extendOptions.fps = fps
        app.configStore.data.remoteOptions.fps = fps
        app.configStore.save()
        app.objectWillChange.send()
    }

    private func setBitrate(_ br: Int) {
        if !app.licenseState.isProActive && br > 60 {
            app.showBuyoutSheet = true
            return
        }
        app.configStore.data.extendOptions.bitrateMbps = br
        app.configStore.data.remoteOptions.bitrateMbps = br
        app.configStore.save()
        app.objectWillChange.send()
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
        if ext.resolutionPreset == "auto" {
            return "auto"
        }
        return "\(ext.width)x\(ext.height)_\(ext.hiDPI ? "hidpi" : "1x")"
    }

    private func applyResTag(_ tag: String) {
        if tag == "auto" {
            app.configStore.data.extendOptions.resolutionPreset = "auto"
            app.configStore.save()
            app.objectWillChange.send()
            if app.extendStatus == "active" {
                Task { await app.launchOutboundExtendCapture() }
            }
            return
        }
        let parts = tag.split(separator: "_")
        guard parts.count == 2 else { return }
        let dims = parts[0].split(separator: "x")
        guard dims.count == 2, let w = Int(dims[0]), let h = Int(dims[1]) else { return }
        app.configStore.data.extendOptions.resolutionPreset = tag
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
