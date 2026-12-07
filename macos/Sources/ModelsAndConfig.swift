import Foundation
import CryptoKit

struct MonitorInfo: Codable, Equatable, Identifiable {
    var id: String
    var name: String
    var width: Int
    var height: Int
    var physX: Int
    var physY: Int
    var physW: Int
    var physH: Int
    var scale: Double
    var internalScreen: Bool
    var primary: Bool

    enum CodingKeys: String, CodingKey {
        case id, name, width, height, physX, physY, physW, physH, scale
        case x, y, scaleFactor
        case internalScreen = "internal"
        case primary
    }

    init(
        id: String,
        name: String,
        width: Int,
        height: Int,
        physX: Int,
        physY: Int,
        physW: Int,
        physH: Int,
        scale: Double,
        internalScreen: Bool,
        primary: Bool
    ) {
        self.id = id
        self.name = name
        self.width = width
        self.height = height
        self.physX = physX
        self.physY = physY
        self.physW = physW
        self.physH = physH
        self.scale = scale
        self.internalScreen = internalScreen
        self.primary = primary
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = (try? c.decode(String.self, forKey: .id)) ?? "1"
        self.name = (try? c.decode(String.self, forKey: .name)) ?? "Display"
        let w = (try? c.decode(Int.self, forKey: .width)) ?? 1920
        let h = (try? c.decode(Int.self, forKey: .height)) ?? 1080
        self.width = w
        self.height = h
        self.physX = (try? c.decode(Int.self, forKey: .physX)) ?? (try? c.decode(Int.self, forKey: .x)) ?? 0
        self.physY = (try? c.decode(Int.self, forKey: .physY)) ?? (try? c.decode(Int.self, forKey: .y)) ?? 0
        let sc = (try? c.decode(Double.self, forKey: .scale)) ?? (try? c.decode(Double.self, forKey: .scaleFactor)) ?? 1.0
        self.scale = sc
        self.physW = (try? c.decode(Int.self, forKey: .physW)) ?? w
        self.physH = (try? c.decode(Int.self, forKey: .physH)) ?? h
        if let b = try? c.decode(Bool.self, forKey: .internalScreen) {
            self.internalScreen = b
        } else if let n = try? c.decode(Int.self, forKey: .internalScreen) {
            self.internalScreen = n != 0
        } else {
            self.internalScreen = false
        }
        if let b = try? c.decode(Bool.self, forKey: .primary) {
            self.primary = b
        } else if let n = try? c.decode(Int.self, forKey: .primary) {
            self.primary = n != 0
        } else {
            self.primary = false
        }
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(name, forKey: .name)
        try c.encode(width, forKey: .width)
        try c.encode(height, forKey: .height)
        try c.encode(physX, forKey: .physX)
        try c.encode(physY, forKey: .physY)
        try c.encode(physW, forKey: .physW)
        try c.encode(physH, forKey: .physH)
        try c.encode(scale, forKey: .scale)
        try c.encode(internalScreen, forKey: .internalScreen)
        try c.encode(primary, forKey: .primary)
    }
}

struct StackMember: Codable, Equatable, Identifiable {
    var id: String { deviceId }
    var deviceId: String
    var deviceName: String
    var platform: String
    var role: String // "host" | "extend"
}

struct PeerSnapshot: Identifiable, Equatable {
    var id: String { deviceId }
    var deviceId: String
    var deviceName: String
    var platform: String
    var ip: String
    var ctrlPort: UInt16
    var mediaPort: UInt16
    var isDisplayHost: Bool
    var requirePin: Bool
    var trusted: Bool
    var latencyMs: Int?
    var monitors: [MonitorInfo]
    var monitorStacks: [String: [StackMember]]
    var lastSeen: Date
}

struct TrustedPeerRecord: Codable {
    var deviceId: String
    var deviceName: String
    var platform: String
    var sharedSecret: String
    var pairedAt: Int64
}

struct ManualHostEntry: Codable, Equatable {
    var ip: String
    var port: Int
}

struct ExtendOptionsConfig: Codable {
    var displayMode: String = "extend" // "extend" | "main" | "second_only" | "mirror"
    var placement: String = "right"    // "right" | "left" | "top" | "bottom"
    var resolutionPreset: String = "auto" // "auto" | "3840x2160_hidpi" | "2560x1440_hidpi" | "2048x1152_hidpi" | "1920x1080_hidpi" | "2560x1440_1x"
    var width: Int = 2560
    var height: Int = 1440
    var hiDPI: Bool = true
    var adaptiveAspectFill: Bool = true
    var fps: Int = 120
    var bitrateMbps: Int = 35
    var swapCtrlCmd: Bool = true
    var playAudioOnDisplay: Bool = false
}

struct RemoteOptionsConfig: Codable {
    var fps: Int = 60
    var bitrateMbps: Int = 35
    var adaptiveAspectFill: Bool = true
    var swapCmdCtrl: Bool = true
    var streamTargetAudio: Bool = false
    var muteTargetSpeakers: Bool = true
}

struct LicenseConfig: Codable {
    var tier: String = "pro" // Free full edition by default
    var trialStartedAt: Int64 = Int64(Date().timeIntervalSince1970 * 1000)
    var trialDays: Int = 14
    var debugOverride: String? = nil
}

struct AppConfigData: Codable {
    var schemaVersion: Int = 6
    var deviceId: String = UUID().uuidString.lowercased()
    var deviceName: String = "MacBook \(Int.random(in: 10...99))"
    var language: String = "system"
    var onboardingCompleted: Bool = false
    var isDisplayHost: Bool = false
    var hostMonitorId: String? = nil
    var launchAtLogin: Bool = false
    var syncClipboard: Bool = true
    var preventClamshellSleep: Bool = false
    var pinCode: String = String(Int.random(in: 1000...9999))
    var requirePinPairing: Bool = true
    var trustedPeers: [String: TrustedPeerRecord] = [:]
    var manualHosts: [ManualHostEntry] = []
    var extendOptions: ExtendOptionsConfig = ExtendOptionsConfig()
    var remoteOptions: RemoteOptionsConfig = RemoteOptionsConfig()
    var license: LicenseConfig = LicenseConfig()
}

struct EffectiveLicense: Equatable {
    var status: String // "pro" | "trial" | "expired"
    var daysLeft: Int
    var isProActive: Bool
}

struct RemoteFileEntry: Codable, Identifiable, Equatable {
    var id: String { relPath }
    var name: String
    var isDir: Bool
    var size: Int64
    var mtimeMs: Double
    var relPath: String
}

struct TransferProgressInfo: Equatable {
    var transferId: String
    var direction: String // "send" | "pull" | "receive"
    var fileName: String
    var savedPath: String?
    var percent: Int
    var speedMBps: Double
    var totalBytes: Int64
    var status: String // "transferring" | "done" | "error"
    var errorText: String?
}

final class ConfigStore {
    let fileURL: URL
    var data: AppConfigData

    var clamshellGuardDirPath: String {
        fileURL.deletingLastPathComponent().appendingPathComponent("clamshell", isDirectory: true).path
    }

    init(customDir: URL? = nil) {
        let baseDir: URL
        if let customDir = customDir {
            baseDir = customDir
        } else {
            let appSup = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            baseDir = appSup.appendingPathComponent("OneGlass", isDirectory: true)
        }
        try? FileManager.default.createDirectory(at: baseDir, withIntermediateDirectories: true)
        self.fileURL = baseDir.appendingPathComponent("lanscreen-config.json")

        if let raw = try? Data(contentsOf: fileURL),
           let json = try? JSONSerialization.jsonObject(with: raw) as? [String: Any] {
            var cfg = AppConfigData()
            if let v = json["deviceId"] as? String, !v.isEmpty { cfg.deviceId = v }
            if let v = json["deviceName"] as? String, !v.isEmpty { cfg.deviceName = v }
            if let v = json["language"] as? String { cfg.language = v }
            if let v = json["onboardingCompleted"] as? Bool { cfg.onboardingCompleted = v }
            if let v = json["isDisplayHost"] as? Bool { cfg.isDisplayHost = v }
            if let v = json["hostMonitorId"] as? String { cfg.hostMonitorId = v }
            if let v = json["launchAtLogin"] as? Bool { cfg.launchAtLogin = v }
            if let v = json["syncClipboard"] as? Bool { cfg.syncClipboard = v }
            if let v = json["preventClamshellSleep"] as? Bool { cfg.preventClamshellSleep = v }
            if let v = json["pinCode"] as? String, v.count == 4 { cfg.pinCode = v }
            if let v = json["requirePinPairing"] as? Bool { cfg.requirePinPairing = v }

            if let tp = json["trustedPeers"] as? [String: [String: Any]] {
                for (pid, rec) in tp {
                    if let sec = rec["sharedSecret"] as? String, !sec.isEmpty {
                        cfg.trustedPeers[pid] = TrustedPeerRecord(
                            deviceId: pid,
                            deviceName: (rec["deviceName"] as? String) ?? "Peer",
                            platform: (rec["platform"] as? String) ?? "unknown",
                            sharedSecret: sec,
                            pairedAt: (rec["pairedAt"] as? Int64) ?? 0
                        )
                    }
                }
            }
            if let ext = json["extendOptions"] as? [String: Any] {
                if let m = ext["displayMode"] as? String { cfg.extendOptions.displayMode = m }
                if let p = ext["placement"] as? String { cfg.extendOptions.placement = p }
                if let rp = ext["resolutionPreset"] as? String, !rp.isEmpty { cfg.extendOptions.resolutionPreset = rp }
                if let w = ext["width"] as? Int { cfg.extendOptions.width = w }
                if let h = ext["height"] as? Int { cfg.extendOptions.height = h }
                if let hd = ext["hiDPI"] as? Bool { cfg.extendOptions.hiDPI = hd }
                if let af = ext["adaptiveAspectFill"] as? Bool { cfg.extendOptions.adaptiveAspectFill = af }
                if let f = ext["fps"] as? Int { cfg.extendOptions.fps = f }
                if let b = ext["bitrateMbps"] as? Int { cfg.extendOptions.bitrateMbps = b }
                if let s = ext["swapCtrlCmd"] as? Bool { cfg.extendOptions.swapCtrlCmd = s }
                if let a = ext["playAudioOnDisplay"] as? Bool { cfg.extendOptions.playAudioOnDisplay = a }
            }
            if let rem = json["remoteOptions"] as? [String: Any] {
                if let f = rem["fps"] as? Int { cfg.remoteOptions.fps = f }
                if let b = rem["bitrateMbps"] as? Int { cfg.remoteOptions.bitrateMbps = b }
                if let af = rem["adaptiveAspectFill"] as? Bool { cfg.remoteOptions.adaptiveAspectFill = af }
                if let s = rem["swapCmdCtrl"] as? Bool { cfg.remoteOptions.swapCmdCtrl = s }
                if let a = rem["streamTargetAudio"] as? Bool { cfg.remoteOptions.streamTargetAudio = a }
                if let m = rem["muteTargetSpeakers"] as? Bool { cfg.remoteOptions.muteTargetSpeakers = m }
            }
            let oldSchema = (json["schemaVersion"] as? Int) ?? 1
            if let lic = json["license"] as? [String: Any] {
                if let t = lic["tier"] as? String { cfg.license.tier = t }
                if let s = lic["trialStartedAt"] as? Int64 { cfg.license.trialStartedAt = s }
                if let d = lic["trialDays"] as? Int { cfg.license.trialDays = d }
                if let ov = lic["debugOverride"] as? String { cfg.license.debugOverride = ov }
            } else if oldSchema < 6 {
                cfg.license.tier = "pro"
            }
            self.data = cfg
            save()
        } else {
            self.data = AppConfigData()
            save()
        }
    }

    func save() {
        let enc = JSONEncoder()
        enc.outputFormatting = [.prettyPrinted, .sortedKeys]
        if let encoded = try? enc.encode(data) {
            try? encoded.write(to: fileURL, options: .atomic)
        }
    }

    func regeneratePin() -> String {
        let pin = String(Int.random(in: 1000...9999))
        data.pinCode = pin
        save()
        return pin
    }

    func effectiveLicense(isDebug: Bool) -> EffectiveLicense {
        if isDebug, let ov = data.license.debugOverride {
            switch ov {
            case "pro": return EffectiveLicense(status: "pro", daysLeft: 0, isProActive: true)
            case "trial": return EffectiveLicense(status: "trial", daysLeft: 14, isProActive: true)
            case "expired": return EffectiveLicense(status: "expired", daysLeft: 0, isProActive: false)
            default: break
            }
        }
        return EffectiveLicense(status: "pro", daysLeft: 0, isProActive: true)
    }

    func computeHmac(peerId: String, timestampMs: Int64) -> String? {
        guard let rec = data.trustedPeers[peerId], !rec.sharedSecret.isEmpty else { return nil }
        let msg = Data("\(data.deviceId):\(timestampMs)".utf8)
        let key = SymmetricKey(data: Data(rec.sharedSecret.utf8))
        let mac = HMAC<SHA256>.authenticationCode(for: msg, using: key)
        return mac.map { String(format: "%02x", $0) }.joined()
    }

    func verifyPeerHmac(peerId: String, timestampMs: Int64, sigHex: String) -> Bool {
        if !data.requirePinPairing { return true }
        let nowMs = Int64(Date().timeIntervalSince1970 * 1000)
        if abs(nowMs - timestampMs) > 600_000 { return false }
        guard let rec = data.trustedPeers[peerId], !rec.sharedSecret.isEmpty else { return false }
        let msg = Data("\(peerId):\(timestampMs)".utf8)
        let key = SymmetricKey(data: Data(rec.sharedSecret.utf8))
        let mac = HMAC<SHA256>.authenticationCode(for: msg, using: key)
        let expected = mac.map { String(format: "%02x", $0) }.joined()
        return expected == sigHex.lowercased()
    }
}

func fnv1aHash32(_ text: String) -> UInt32 {
    var hash: UInt32 = 2_166_136_261
    for b in text.utf8 {
        hash ^= UInt32(b)
        hash = hash &* 16_777_619
    }
    return hash
}
