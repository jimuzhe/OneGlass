import Foundation
import AppKit
import CoreGraphics
import ScreenCaptureKit
import CryptoKit
import Darwin

// =============================================================================
// Target-Side (Computer B) Remote AI Agent Bridge HTTP Endpoints (/agent/*)
// Requires BOTH:
//   1. Strict paired trustedPeer HMAC-SHA256 authentication
//   2. Explicit user opt-in toggle (allowRemoteAiControl == true)
// =============================================================================

enum AgentBridgeServer {
    private static let maxBodyBytes = 4 * 1024 * 1024
    private static let maxOutputBytes = 512 * 1024

    static func handleAgentHttp(
        fd: Int32,
        method: String,
        fullPath: String,
        headers: [String: String],
        bodyPrefix: Data,
        configStore: ConfigStore
    ) {
        let peerId = headers["x-oneglass-peer"] ?? ""
        let ts = Int64(headers["x-oneglass-ts"] ?? "0") ?? 0
        let sig = headers["x-oneglass-sig"] ?? ""

        guard configStore.verifyTrustedPeerHmacStrict(peerId: peerId, timestampMs: ts, sigHex: sig) else {
            sendJson(fd: fd, status: "401 Unauthorized", obj: ["ok": false, "errorCode": "ERR_AUTH_REQUIRED"])
            return
        }
        guard configStore.data.allowRemoteAiControl else {
            sendJson(fd: fd, status: "403 Forbidden", obj: ["ok": false, "errorCode": "ERR_AI_CONTROL_DISABLED"])
            return
        }

        guard let comps = URLComponents(string: "http://127.0.0.1" + fullPath) else {
            sendJson(fd: fd, status: "400 Bad Request", obj: ["ok": false])
            return
        }
        let q = Dictionary(uniqueKeysWithValues: (comps.queryItems ?? []).map { ($0.name, $0.value ?? "") })
        let contentLen = min(maxBodyBytes, max(0, Int(headers["content-length"] ?? "0") ?? 0))

        if method == "POST" && comps.path == "/agent/exec" {
            let body = readExactBody(fd: fd, prefix: bodyPrefix, length: contentLen)
            guard let json = (try? JSONSerialization.jsonObject(with: body)) as? [String: Any],
                  let command = json["command"] as? String, !command.isEmpty else {
                sendJson(fd: fd, status: "400 Bad Request", obj: ["ok": false, "error": "Missing command"])
                return
            }
            let cwd = json["cwd"] as? String
            let shell = (json["shell"] as? String) ?? "auto"
            let timeoutSec = min(120.0, max(1.0, (json["timeoutSec"] as? Double) ?? Double((json["timeoutSec"] as? Int) ?? 30)))
            let res = runShellCommand(command: command, cwd: cwd, shell: shell, timeoutSec: timeoutSec)
            sendJson(fd: fd, status: "200 OK", obj: res)
            return
        }

        if method == "GET" && comps.path == "/agent/screenshot" {
            let monId = q["monitorId"] ?? ""
            let maxW = min(3840, max(320, Int(q["maxWidth"] ?? "1280") ?? 1280))
            let quality = min(95, max(30, Int(q["quality"] ?? "78") ?? 78))
            if let (jpeg, w, h) = captureScreenshotJpeg(monitorId: monId, maxWidth: maxW, quality: quality) {
                let hdr = "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: \(jpeg.count)\r\nX-OneGlass-Width: \(w)\r\nX-OneGlass-Height: \(h)\r\nConnection: close\r\n\r\n"
                _ = hdr.withCString { writeAll(fd: fd, ptr: $0, len: hdr.utf8.count) }
                _ = jpeg.withUnsafeBytes { writeAll(fd: fd, ptr: $0.baseAddress, len: jpeg.count) }
            } else {
                sendJson(fd: fd, status: "500 Internal Server Error", obj: ["ok": false, "errorCode": "ERR_NO_CAPTURE_SOURCE"])
            }
            return
        }

        if method == "POST" && comps.path == "/agent/input" {
            let body = readExactBody(fd: fd, prefix: bodyPrefix, length: contentLen)
            guard let json = (try? JSONSerialization.jsonObject(with: body)) as? [String: Any] else {
                sendJson(fd: fd, status: "400 Bad Request", obj: ["ok": false, "error": "Invalid JSON"])
                return
            }
            let ok = performInputAction(json)
            sendJson(fd: fd, status: ok ? "200 OK" : "400 Bad Request", obj: ["ok": ok])
            return
        }

        if method == "POST" && comps.path == "/agent/read_file" {
            let body = readExactBody(fd: fd, prefix: bodyPrefix, length: contentLen)
            guard let json = (try? JSONSerialization.jsonObject(with: body)) as? [String: Any],
                  let rawPath = json["path"] as? String, !rawPath.isEmpty else {
                sendJson(fd: fd, status: "400 Bad Request", obj: ["ok": false, "error": "Missing path"])
                return
            }
            let expanded = (rawPath as NSString).expandingTildeInPath
            let url = URL(fileURLWithPath: expanded)
            guard let data = try? Data(contentsOf: url) else {
                sendJson(fd: fd, status: "404 Not Found", obj: ["ok": false, "errorCode": "ERR_FILE_NOT_FOUND"])
                return
            }
            let truncated = data.count > 2 * 1024 * 1024
            let slice = truncated ? data.prefix(2 * 1024 * 1024) : data
            let content = String(data: slice, encoding: .utf8) ?? slice.base64EncodedString()
            let encoding = String(data: slice, encoding: .utf8) != nil ? "utf8" : "base64"
            sendJson(fd: fd, status: "200 OK", obj: [
                "ok": true,
                "path": expanded,
                "size": data.count,
                "truncated": truncated,
                "encoding": encoding,
                "content": content
            ])
            return
        }

        if method == "POST" && comps.path == "/agent/write_file" {
            let body = readExactBody(fd: fd, prefix: bodyPrefix, length: contentLen)
            guard let json = (try? JSONSerialization.jsonObject(with: body)) as? [String: Any],
                  let rawPath = json["path"] as? String, !rawPath.isEmpty,
                  let content = json["content"] as? String else {
                sendJson(fd: fd, status: "400 Bad Request", obj: ["ok": false, "error": "Missing path or content"])
                return
            }
            let expanded = (rawPath as NSString).expandingTildeInPath
            let url = URL(fileURLWithPath: expanded)
            try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            let isBase64 = (json["encoding"] as? String) == "base64"
            guard let outData = isBase64 ? Data(base64Encoded: content) : content.data(using: .utf8) else {
                sendJson(fd: fd, status: "400 Bad Request", obj: ["ok": false, "error": "Invalid content encoding"])
                return
            }
            do {
                try outData.write(to: url, options: .atomic)
                sendJson(fd: fd, status: "200 OK", obj: ["ok": true, "path": expanded, "bytes": outData.count])
            } catch {
                sendJson(fd: fd, status: "500 Internal Server Error", obj: ["ok": false, "error": error.localizedDescription])
            }
            return
        }

        sendJson(fd: fd, status: "404 Not Found", obj: ["ok": false])
    }

    private static func runShellCommand(command: String, cwd: String?, shell: String, timeoutSec: Double) -> [String: Any] {
        let start = Date()
        let proc = Process()
        if shell == "sh" {
            proc.executableURL = URL(fileURLWithPath: "/bin/sh")
            proc.arguments = ["-c", command]
        } else {
            proc.executableURL = URL(fileURLWithPath: "/bin/zsh")
            proc.arguments = ["-lc", command]
        }
        if let cwd = cwd, !cwd.isEmpty {
            let expanded = (cwd as NSString).expandingTildeInPath
            if FileManager.default.fileExists(atPath: expanded) {
                proc.currentDirectoryURL = URL(fileURLWithPath: expanded, isDirectory: true)
            }
        }
        var env = ProcessInfo.processInfo.environment
        if env["PATH"] == nil {
            env["PATH"] = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        }
        proc.environment = env

        let outPipe = Pipe()
        let errPipe = Pipe()
        proc.standardOutput = outPipe
        proc.standardError = errPipe

        var stdoutData = Data()
        var stderrData = Data()
        let ioGroup = DispatchGroup()

        do {
            try proc.run()
        } catch {
            return ["ok": false, "exitCode": -1, "stdout": "", "stderr": error.localizedDescription, "timedOut": false, "durationMs": 0, "platform": "darwin"]
        }

        ioGroup.enter()
        DispatchQueue.global(qos: .utility).async {
            stdoutData = readCapped(handle: outPipe.fileHandleForReading, limit: maxOutputBytes)
            ioGroup.leave()
        }
        ioGroup.enter()
        DispatchQueue.global(qos: .utility).async {
            stderrData = readCapped(handle: errPipe.fileHandleForReading, limit: maxOutputBytes)
            ioGroup.leave()
        }

        let waitSem = DispatchSemaphore(value: 0)
        proc.terminationHandler = { _ in waitSem.signal() }
        var timedOut = false
        if waitSem.wait(timeout: .now() + timeoutSec) == .timedOut {
            timedOut = true
            proc.terminate()
            _ = waitSem.wait(timeout: .now() + 1.0)
            if proc.isRunning {
                kill(proc.processIdentifier, SIGKILL)
            }
        }
        _ = ioGroup.wait(timeout: .now() + 2.0)

        let durationMs = Int(Date().timeIntervalSince(start) * 1000)
        let stdoutStr = String(data: stdoutData, encoding: .utf8) ?? String(decoding: stdoutData, as: UTF8.self)
        let stderrStr = String(data: stderrData, encoding: .utf8) ?? String(decoding: stderrData, as: UTF8.self)
        return [
            "ok": !timedOut,
            "exitCode": timedOut ? -1 : Int(proc.terminationStatus),
            "stdout": stdoutStr,
            "stderr": stderrStr,
            "timedOut": timedOut,
            "durationMs": durationMs,
            "platform": "darwin"
        ]
    }

    private static func readCapped(handle: FileHandle, limit: Int) -> Data {
        var out = Data()
        while true {
            let chunk = handle.availableData
            if chunk.isEmpty { break }
            if out.count < limit {
                let take = min(chunk.count, limit - out.count)
                out.append(chunk.prefix(take))
            }
        }
        return out
    }

    private static func captureScreenshotJpeg(monitorId: String, maxWidth: Int, quality: Int) -> (Data, Int, Int)? {
        let sem = DispatchSemaphore(value: 0)
        var result: (Data, Int, Int)? = nil
        Task.detached(priority: .userInitiated) {
            defer { sem.signal() }
            do {
                let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
                let wantedID = UInt32(monitorId) ?? CGMainDisplayID()
                guard let display = content.displays.first(where: { $0.displayID == wantedID }) ?? content.displays.first else {
                    return
                }
                let filter = SCContentFilter(display: display, excludingWindows: [])
                let cfg = SCStreamConfiguration()
                let srcW = max(1, display.width)
                let srcH = max(1, display.height)
                let scale = srcW > maxWidth ? (Double(maxWidth) / Double(srcW)) : 1.0
                let dstW = max(2, Int((Double(srcW) * scale).rounded()) & ~1)
                let dstH = max(2, Int((Double(srcH) * scale).rounded()) & ~1)
                cfg.width = dstW
                cfg.height = dstH
                cfg.showsCursor = true
                let cgImage = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: cfg)
                let rep = NSBitmapImageRep(cgImage: cgImage)
                if let jpeg = rep.representation(using: .jpeg, properties: [.compressionFactor: Double(quality) / 100.0]) {
                    result = (jpeg, cgImage.width, cgImage.height)
                }
            } catch {
                result = nil
            }
        }
        _ = sem.wait(timeout: .now() + 8.0)
        return result
    }

    private static func performInputAction(_ json: [String: Any]) -> Bool {
        let action = ((json["action"] as? String) ?? (json["kind"] as? String) ?? "").lowercased()
        let monStr = (json["monitorId"] as? String) ?? ""
        let targetID = UInt32(monStr) ?? CGMainDisplayID()
        let bounds = CGDisplayBounds(targetID)

        func resolveNorm() -> (Double, Double) {
            if let nx = json["nx"] as? Double, let ny = json["ny"] as? Double {
                return (nx, ny)
            }
            let px = (json["x"] as? Double) ?? Double((json["x"] as? Int) ?? 0)
            let py = (json["y"] as? Double) ?? Double((json["y"] as? Int) ?? 0)
            let nx = bounds.width > 0 ? (px / bounds.width) : 0.5
            let ny = bounds.height > 0 ? (py / bounds.height) : 0.5
            return (nx, ny)
        }

        switch action {
        case "move":
            let (nx, ny) = resolveNorm()
            OGInjectMouseMove(targetID, false, nx, ny)
            return true
        case "click", "double_click", "right_click":
            let (nx, ny) = resolveNorm()
            let btnStr = ((json["button"] as? String) ?? "").lowercased()
            let btn: Int32 = (action == "right_click" || btnStr == "right") ? 2 : (btnStr == "middle" ? 1 : 0)
            let clicks: Int32 = (action == "double_click") ? 2 : Int32(max(1, (json["clicks"] as? Int) ?? 1))
            OGInjectMouseMove(targetID, false, nx, ny)
            for c in 1...clicks {
                OGInjectMouseButton(targetID, false, nx, ny, btn, true, c)
                OGInjectMouseButton(targetID, false, nx, ny, btn, false, c)
            }
            return true
        case "mousedown", "mouseup":
            let (nx, ny) = resolveNorm()
            let btn = Int32((json["button"] as? Int) ?? 0)
            OGInjectMouseButton(targetID, false, nx, ny, btn, action == "mousedown", 1)
            return true
        case "scroll":
            let dx = Int32((json["dx"] as? Int) ?? 0)
            let dy = Int32((json["dy"] as? Int) ?? -240)
            OGInjectScrollWheel(dx, dy)
            return true
        case "type":
            guard let text = json["text"] as? String else { return false }
            OGInjectUnicodeText(text)
            return true
        case "key":
            let rawCode = (json["code"] as? String) ?? (json["key"] as? String) ?? ""
            guard !rawCode.isEmpty else { return false }
            let mods = (json["modifiers"] as? [String]) ?? []
            let modCodes = mods.compactMap { mapModifierToDomCode($0) }
            let domCode = mapKeyNameToDomCode(rawCode)
            for m in modCodes { OGInjectKeyCode(m, true, false) }
            OGInjectKeyCode(domCode, true, false)
            OGInjectKeyCode(domCode, false, false)
            for m in modCodes.reversed() { OGInjectKeyCode(m, false, false) }
            return true
        default:
            return false
        }
    }

    private static func mapModifierToDomCode(_ mod: String) -> String? {
        switch mod.lowercased() {
        case "cmd", "command", "meta", "win", "super": return "MetaLeft"
        case "ctrl", "control": return "ControlLeft"
        case "alt", "option": return "AltLeft"
        case "shift": return "ShiftLeft"
        default: return nil
        }
    }

    private static func mapKeyNameToDomCode(_ raw: String) -> String {
        if raw.hasPrefix("Key") || raw.hasPrefix("Digit") || raw.hasPrefix("Arrow") || raw.hasPrefix("F") && raw.count <= 3 {
            return raw
        }
        let low = raw.lowercased()
        switch low {
        case "enter", "return": return "Enter"
        case "esc", "escape": return "Escape"
        case "tab": return "Tab"
        case "space", " ": return "Space"
        case "backspace": return "Backspace"
        case "delete", "del": return "Delete"
        case "up": return "ArrowUp"
        case "down": return "ArrowDown"
        case "left": return "ArrowLeft"
        case "right": return "ArrowRight"
        case "home": return "Home"
        case "end": return "End"
        case "pageup": return "PageUp"
        case "pagedown": return "PageDown"
        default:
            if low.count == 1, let ch = low.first {
                if ch >= "a" && ch <= "z" { return "Key\(low.uppercased())" }
                if ch >= "0" && ch <= "9" { return "Digit\(low)" }
            }
            return raw
        }
    }

    private static func readExactBody(fd: Int32, prefix: Data, length: Int) -> Data {
        if length <= 0 { return prefix }
        var body = Data()
        if !prefix.isEmpty {
            body.append(prefix.prefix(length))
        }
        var buf = [UInt8](repeating: 0, count: 16_384)
        while body.count < length {
            let want = min(buf.count, length - body.count)
            let n = recv(fd, &buf, want, 0)
            if n <= 0 { break }
            body.append(buf, count: n)
        }
        return body
    }

    private static func sendJson(fd: Int32, status: String, obj: [String: Any]) {
        let data = (try? JSONSerialization.data(withJSONObject: obj)) ?? Data("{}".utf8)
        let hdr = "HTTP/1.1 \(status)\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: \(data.count)\r\nConnection: close\r\n\r\n"
        _ = hdr.withCString { writeAll(fd: fd, ptr: $0, len: hdr.utf8.count) }
        _ = data.withUnsafeBytes { writeAll(fd: fd, ptr: $0.baseAddress, len: data.count) }
    }

    private static func writeAll(fd: Int32, ptr: UnsafeRawPointer?, len: Int) -> Bool {
        guard let base = ptr else { return false }
        var sent = 0
        while sent < len {
            let n = Darwin.send(fd, base.advanced(by: sent), len - sent, 0)
            if n <= 0 { return false }
            sent += n
        }
        return true
    }
}

// =============================================================================
// Controller-Side (Computer A) Client + Built-in CLI + Standard MCP Server
// Zero GUI initialization (<15ms startup)
// =============================================================================

struct AgentPeerRecord {
    var deviceId: String
    var deviceName: String
    var platform: String
    var ip: String
    var ctrlPort: Int
    var trusted: Bool
    var aiControlEnabled: Bool
    var monitors: [[String: Any]]
}

final class AgentBridgeClient {
    let configStore: ConfigStore

    init(configDir: URL? = nil) {
        self.configStore = ConfigStore(customDir: configDir)
    }

    func discoverPeers(probeTimeoutSec: Double = 0.6) -> [AgentPeerRecord] {
        var byId: [String: AgentPeerRecord] = [:]
        var candidateTargets: [(String, Int)] = []

        // 1. Read live-peers.json cache written by running GUI OneGlass (<1ms)
        if let raw = try? Data(contentsOf: configStore.livePeersURL),
           let root = (try? JSONSerialization.jsonObject(with: raw)) as? [String: Any],
           let list = root["peers"] as? [[String: Any]] {
            for item in list {
                if let ip = item["ip"] as? String, !ip.isEmpty {
                    let port = (item["ctrlPort"] as? Int) ?? 42890
                    candidateTargets.append((ip, port))
                }
            }
        }
        for mh in configStore.data.manualHosts {
            candidateTargets.append((mh.ip, mh.port))
        }

        // 2. Quick UDP beacon listen (in case GUI is not open)
        let udpFound = listenUdpBeacons(durationSec: candidateTargets.isEmpty ? probeTimeoutSec : 0.25)
        for (ip, port) in udpFound {
            candidateTargets.append((ip, port))
        }

        // Deduplicate & probe /info live to get real-time aiControlEnabled & monitors
        var seen = Set<String>()
        for (ip, port) in candidateTargets {
            let key = "\(ip):\(port)"
            if seen.contains(key) { continue }
            seen.insert(key)
            if let info = httpGetJson(ip: ip, port: port, path: "/info", timeoutSec: 1.5),
               let devId = info["deviceId"] as? String,
               devId != configStore.data.deviceId {
                let rec = AgentPeerRecord(
                    deviceId: devId,
                    deviceName: (info["deviceName"] as? String) ?? ip,
                    platform: (info["platform"] as? String) ?? "unknown",
                    ip: ip,
                    ctrlPort: (info["ctrlPort"] as? Int) ?? port,
                    trusted: configStore.data.trustedPeers[devId] != nil,
                    aiControlEnabled: (info["aiControlEnabled"] as? Bool) ?? false,
                    monitors: (info["monitors"] as? [[String: Any]]) ?? []
                )
                byId[devId] = rec
            }
        }
        return byId.values.sorted { $0.deviceName.localizedCaseInsensitiveCompare($1.deviceName) == .orderedAscending }
    }

    func resolvePeer(_ query: String) -> AgentPeerRecord? {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        // Direct host:port or IPv4 probe
        if q.contains(".") {
            let parts = q.split(separator: ":")
            let ip = String(parts[0])
            let port = parts.count == 2 ? (Int(parts[1]) ?? 42890) : 42890
            if let info = httpGetJson(ip: ip, port: port, path: "/info", timeoutSec: 2.0),
               let devId = info["deviceId"] as? String {
                return AgentPeerRecord(
                    deviceId: devId,
                    deviceName: (info["deviceName"] as? String) ?? ip,
                    platform: (info["platform"] as? String) ?? "unknown",
                    ip: ip,
                    ctrlPort: (info["ctrlPort"] as? Int) ?? port,
                    trusted: configStore.data.trustedPeers[devId] != nil,
                    aiControlEnabled: (info["aiControlEnabled"] as? Bool) ?? false,
                    monitors: (info["monitors"] as? [[String: Any]]) ?? []
                )
            }
        }
        let all = discoverPeers()
        if let exact = all.first(where: { $0.deviceId == q || $0.deviceName.caseInsensitiveCompare(q) == .orderedSame || $0.ip == q }) {
            return exact
        }
        return all.first(where: { $0.deviceName.localizedCaseInsensitiveContains(q) })
    }

    func authHeaders(for peerId: String) -> [String: String] {
        let ts = Int64(Date().timeIntervalSince1970 * 1000)
        let sig = configStore.computeHmac(peerId: peerId, timestampMs: ts) ?? ""
        return [
            "x-oneglass-peer": configStore.data.deviceId,
            "x-oneglass-ts": String(ts),
            "x-oneglass-sig": sig
        ]
    }

    func httpRequest(
        method: String,
        ip: String,
        port: Int,
        path: String,
        headers: [String: String] = [:],
        body: Data? = nil,
        timeoutSec: Double = 35.0
    ) -> (status: Int, headers: [String: String], body: Data)? {
        guard let url = URL(string: "http://\(ip):\(port)\(path)") else { return nil }
        var req = URLRequest(url: url, timeoutInterval: timeoutSec)
        req.httpMethod = method
        for (k, v) in headers { req.setValue(v, forHTTPHeaderField: k) }
        if let body = body {
            req.httpBody = body
            if req.value(forHTTPHeaderField: "Content-Type") == nil {
                req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            }
        }
        let cfg = URLSessionConfiguration.ephemeral
        cfg.connectionProxyDictionary = [:]
        cfg.timeoutIntervalForRequest = timeoutSec
        cfg.timeoutIntervalForResource = timeoutSec
        let session = URLSession(configuration: cfg)
        defer { session.finishTasksAndInvalidate() }

        let sem = DispatchSemaphore(value: 0)
        var out: (Int, [String: String], Data)? = nil
        session.dataTask(with: req) { data, resp, _ in
            defer { sem.signal() }
            if let http = resp as? HTTPURLResponse {
                var hdrs: [String: String] = [:]
                for (k, v) in http.allHeaderFields {
                    hdrs[String(describing: k).lowercased()] = String(describing: v)
                }
                out = (http.statusCode, hdrs, data ?? Data())
            }
        }.resume()
        _ = sem.wait(timeout: .now() + timeoutSec + 1.0)
        return out
    }

    func httpGetJson(ip: String, port: Int, path: String, headers: [String: String] = [:], timeoutSec: Double = 5.0) -> [String: Any]? {
        guard let res = httpRequest(method: "GET", ip: ip, port: port, path: path, headers: headers, timeoutSec: timeoutSec),
              let obj = (try? JSONSerialization.jsonObject(with: res.body)) as? [String: Any] else {
            return nil
        }
        return obj
    }

    func postAgentJson(peer: AgentPeerRecord, path: String, payload: [String: Any], timeoutSec: Double = 60.0) -> [String: Any] {
        var hdrs = authHeaders(for: peer.deviceId)
        hdrs["Content-Type"] = "application/json"
        let body = (try? JSONSerialization.data(withJSONObject: payload)) ?? Data("{}".utf8)
        guard let res = httpRequest(method: "POST", ip: peer.ip, port: peer.ctrlPort, path: path, headers: hdrs, body: body, timeoutSec: timeoutSec) else {
            return ["ok": false, "error": "Failed to connect to \(peer.deviceName) (\(peer.ip):\(peer.ctrlPort))"]
        }
        if let obj = (try? JSONSerialization.jsonObject(with: res.body)) as? [String: Any] {
            return obj
        }
        return ["ok": false, "status": res.status, "error": String(data: res.body, encoding: .utf8) ?? ""]
    }

    func fetchScreenshot(peer: AgentPeerRecord, monitorId: String?, maxWidth: Int) -> (data: Data, width: Int, height: Int, error: String?) {
        var q = "/agent/screenshot?maxWidth=\(maxWidth)"
        if let m = monitorId, !m.isEmpty { q += "&monitorId=\(m)" }
        guard let res = httpRequest(method: "GET", ip: peer.ip, port: peer.ctrlPort, path: q, headers: authHeaders(for: peer.deviceId), timeoutSec: 12.0) else {
            return (Data(), 0, 0, "Failed to connect to \(peer.deviceName)")
        }
        if res.status == 200 {
            let w = Int(res.headers["x-oneglass-width"] ?? "0") ?? 0
            let h = Int(res.headers["x-oneglass-height"] ?? "0") ?? 0
            return (res.body, w, h, nil)
        }
        let errTxt = String(data: res.body, encoding: .utf8) ?? "HTTP \(res.status)"
        return (Data(), 0, 0, errTxt)
    }

    func sendFile(peer: AgentPeerRecord, localPath: String, remoteName: String?) -> [String: Any] {
        let url = URL(fileURLWithPath: (localPath as NSString).expandingTildeInPath)
        guard let data = try? Data(contentsOf: url) else {
            return ["ok": false, "error": "Local file not found: \(localPath)"]
        }
        let name = (remoteName?.isEmpty == false ? remoteName! : url.lastPathComponent)
        let encName = name.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? "file.bin"
        var hdrs = authHeaders(for: peer.deviceId)
        hdrs["Content-Type"] = "application/octet-stream"
        guard let res = httpRequest(
            method: "POST",
            ip: peer.ip,
            port: peer.ctrlPort,
            path: "/file/upload?name=\(encName)&size=\(data.count)&tid=\(UUID().uuidString.prefix(8))",
            headers: hdrs,
            body: data,
            timeoutSec: 60.0
        ) else {
            return ["ok": false, "error": "Upload connection failed"]
        }
        return ((try? JSONSerialization.jsonObject(with: res.body)) as? [String: Any]) ?? ["ok": res.status == 200]
    }

    func pullFile(peer: AgentPeerRecord, root: String, relPath: String, localDest: String) -> [String: Any] {
        let encRoot = root.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? "downloads"
        let encRel = relPath.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? ""
        guard let res = httpRequest(
            method: "GET",
            ip: peer.ip,
            port: peer.ctrlPort,
            path: "/file/download?root=\(encRoot)&rel=\(encRel)",
            headers: authHeaders(for: peer.deviceId),
            timeoutSec: 60.0
        ) else {
            return ["ok": false, "error": "Download connection failed"]
        }
        guard res.status == 200 else {
            return ["ok": false, "status": res.status, "error": String(data: res.body, encoding: .utf8) ?? ""]
        }
        let dstURL = URL(fileURLWithPath: (localDest as NSString).expandingTildeInPath)
        try? FileManager.default.createDirectory(at: dstURL.deletingLastPathComponent(), withIntermediateDirectories: true)
        do {
            try res.body.write(to: dstURL, options: .atomic)
            return ["ok": true, "savedPath": dstURL.path, "bytes": res.body.count]
        } catch {
            return ["ok": false, "error": error.localizedDescription]
        }
    }

    private func listenUdpBeacons(durationSec: Double) -> [(String, Int)] {
        let fd = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP)
        guard fd >= 0 else { return [] }
        defer { close(fd) }

        var yes: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))
        setsockopt(fd, SOL_SOCKET, SO_REUSEPORT, &yes, socklen_t(MemoryLayout<Int32>.size))
        var tv = timeval(tv_sec: 0, tv_usec: 120_000)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))

        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = DiscoveryService.discoveryPort.bigEndian
        addr.sin_addr.s_addr = INADDR_ANY.bigEndian
        let ok = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard ok == 0 else { return [] }

        var mreq = ip_mreq()
        inet_pton(AF_INET, DiscoveryService.multicastGroup, &mreq.imr_multiaddr)
        mreq.imr_interface.s_addr = INADDR_ANY.bigEndian
        setsockopt(fd, IPPROTO_IP, IP_ADD_MEMBERSHIP, &mreq, socklen_t(MemoryLayout<ip_mreq>.size))

        var found: [(String, Int)] = []
        var buf = [UInt8](repeating: 0, count: 8192)
        let deadline = Date().addingTimeInterval(durationSec)
        while Date() < deadline {
            var src = sockaddr_in()
            var srcLen = socklen_t(MemoryLayout<sockaddr_in>.size)
            let n = withUnsafeMutablePointer(to: &src) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    recvfrom(fd, &buf, buf.count, 0, $0, &srcLen)
                }
            }
            if n <= 0 { continue }
            var ipBuf = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
            var sinAddr = src.sin_addr
            inet_ntop(AF_INET, &sinAddr, &ipBuf, socklen_t(INET_ADDRSTRLEN))
            let ip = String(cString: ipBuf)
            let data = Data(bytes: buf, count: n)
            if let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
               (obj["magic"] as? String) == "ONEGLASS_V2" {
                let port = (obj["ctrlPort"] as? Int) ?? 42890
                found.append((ip, port))
            }
        }
        return found
    }
}

// =============================================================================
// Standard MCP Server over stdio (JSON-RPC 2.0, protocolVersion 2024-11-05)
// Launch via: OneGlass --mcp [--config-dir <dir>]
// =============================================================================

enum OneGlassMcpServer {
    static func run(configDir: URL? = nil) {
        let client = AgentBridgeClient(configDir: configDir)
        while let line = readLine(strippingNewline: true) {
            let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.isEmpty { continue }
            guard let data = trimmed.data(using: .utf8),
                  let req = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
                  let method = req["method"] as? String else {
                continue
            }
            let reqId = req["id"]
            if method == "notifications/initialized" || method == "notifications/cancelled" {
                continue
            }
            let params = (req["params"] as? [String: Any]) ?? [:]
            var resp: [String: Any] = ["jsonrpc": "2.0"]
            if let id = reqId { resp["id"] = id }

            switch method {
            case "initialize":
                let ver = (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "2.4.0"
                resp["result"] = [
                    "protocolVersion": "2024-11-05",
                    "capabilities": ["tools": [:]],
                    "serverInfo": ["name": "oneglass", "version": ver]
                ]
            case "ping":
                resp["result"] = [:]
            case "tools/list":
                resp["result"] = ["tools": toolSchemas()]
            case "tools/call":
                let name = (params["name"] as? String) ?? ""
                let args = (params["arguments"] as? [String: Any]) ?? [:]
                resp["result"] = callTool(name: name, args: args, client: client)
            default:
                resp["error"] = ["code": -32601, "message": "Method not found: \(method)"]
            }

            if reqId != nil,
               let outData = try? JSONSerialization.data(withJSONObject: resp),
               let outStr = String(data: outData, encoding: .utf8) {
                print(outStr)
                fflush(stdout)
            }
        }
    }

    private static func callTool(name: String, args: [String: Any], client: AgentBridgeClient) -> [String: Any] {
        func textResult(_ text: String, isError: Bool = false) -> [String: Any] {
            ["content": [["type": "text", "text": text]], "isError": isError]
        }
        func jsonText(_ obj: Any) -> String {
            if let d = try? JSONSerialization.data(withJSONObject: obj, options: [.prettyPrinted, .sortedKeys]),
               let s = String(data: d, encoding: .utf8) {
                return s
            }
            return "{}"
        }

        if name == "list_peers" {
            let peers = client.discoverPeers().map { p -> [String: Any] in
                [
                    "deviceId": p.deviceId,
                    "deviceName": p.deviceName,
                    "platform": p.platform,
                    "ip": p.ip,
                    "ctrlPort": p.ctrlPort,
                    "trusted": p.trusted,
                    "aiControlEnabled": p.aiControlEnabled,
                    "monitors": p.monitors
                ]
            }
            return textResult(jsonText(["peers": peers]))
        }

        guard let peerQuery = args["peer"] as? String, !peerQuery.isEmpty,
              let peer = client.resolvePeer(peerQuery) else {
            return textResult("Peer not found or offline. Call list_peers first or pass IP:port.", isError: true)
        }

        switch name {
        case "run_command":
            let cmd = (args["command"] as? String) ?? ""
            var body: [String: Any] = ["command": cmd]
            if let cwd = args["cwd"] as? String { body["cwd"] = cwd }
            if let sh = args["shell"] as? String { body["shell"] = sh }
            if let t = args["timeoutSec"] as? Int { body["timeoutSec"] = t }
            let res = client.postAgentJson(peer: peer, path: "/agent/exec", payload: body, timeoutSec: 125.0)
            let isErr = (res["ok"] as? Bool) != true
            return textResult(jsonText(res), isError: isErr)

        case "take_screenshot":
            let mon = args["monitorId"] as? String
            let maxW = (args["maxWidth"] as? Int) ?? 1280
            let shot = client.fetchScreenshot(peer: peer, monitorId: mon, maxWidth: maxW)
            if let err = shot.error {
                return textResult("Screenshot failed: \(err)", isError: true)
            }
            return [
                "content": [
                    ["type": "text", "text": "Captured \(peer.deviceName) screen (\(shot.width)x\(shot.height))."],
                    ["type": "image", "data": shot.data.base64EncodedString(), "mimeType": "image/jpeg"]
                ],
                "isError": false
            ]

        case "mouse_action":
            let res = client.postAgentJson(peer: peer, path: "/agent/input", payload: args, timeoutSec: 10.0)
            return textResult(jsonText(res), isError: (res["ok"] as? Bool) != true)

        case "keyboard_action":
            var payload = args
            if payload["action"] == nil {
                payload["action"] = (args["text"] != nil) ? "type" : "key"
            }
            let res = client.postAgentJson(peer: peer, path: "/agent/input", payload: payload, timeoutSec: 10.0)
            return textResult(jsonText(res), isError: (res["ok"] as? Bool) != true)

        case "read_remote_file":
            let res = client.postAgentJson(peer: peer, path: "/agent/read_file", payload: ["path": (args["path"] as? String) ?? ""], timeoutSec: 15.0)
            return textResult(jsonText(res), isError: (res["ok"] as? Bool) != true)

        case "write_remote_file":
            let res = client.postAgentJson(peer: peer, path: "/agent/write_file", payload: [
                "path": (args["path"] as? String) ?? "",
                "content": (args["content"] as? String) ?? ""
            ], timeoutSec: 15.0)
            return textResult(jsonText(res), isError: (res["ok"] as? Bool) != true)

        case "list_remote_files":
            let root = (args["root"] as? String) ?? "downloads"
            let sub = (args["subPath"] as? String) ?? ""
            let encSub = sub.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? ""
            let res = client.httpGetJson(ip: peer.ip, port: peer.ctrlPort, path: "/file/list?root=\(root)&sub=\(encSub)", headers: client.authHeaders(for: peer.deviceId), timeoutSec: 10.0) ?? ["ok": false]
            return textResult(jsonText(res), isError: (res["ok"] as? Bool) != true)

        case "send_file":
            let res = client.sendFile(peer: peer, localPath: (args["localPath"] as? String) ?? "", remoteName: args["remoteName"] as? String)
            return textResult(jsonText(res), isError: (res["ok"] as? Bool) != true)

        case "pull_file":
            let res = client.pullFile(
                peer: peer,
                root: (args["root"] as? String) ?? "downloads",
                relPath: (args["remotePath"] as? String) ?? "",
                localDest: (args["localPath"] as? String) ?? ""
            )
            return textResult(jsonText(res), isError: (res["ok"] as? Bool) != true)

        default:
            return textResult("Unknown tool: \(name)", isError: true)
        }
    }

    private static func toolSchemas() -> [[String: Any]] {
        return [
            [
                "name": "list_peers",
                "description": "List online paired computers discovered by OneGlass on the local network, including whether AI/terminal control is enabled.",
                "inputSchema": ["type": "object", "properties": [:]]
            ],
            [
                "name": "run_command",
                "description": "Execute a shell/terminal command on a paired remote computer (zsh on macOS, PowerShell/cmd on Windows) and return stdout, stderr, and exitCode.",
                "inputSchema": [
                    "type": "object",
                    "properties": [
                        "peer": ["type": "string", "description": "Target device name, deviceId, or IP[:port]"],
                        "command": ["type": "string", "description": "Shell command to run"],
                        "cwd": ["type": "string", "description": "Optional working directory on the remote computer"],
                        "shell": ["type": "string", "description": "auto | zsh | sh | powershell | cmd"],
                        "timeoutSec": ["type": "integer", "description": "Command timeout in seconds (1-120, default 30)"]
                    ],
                    "required": ["peer", "command"]
                ]
            ],
            [
                "name": "take_screenshot",
                "description": "Capture a live JPEG screenshot of the remote computer's display.",
                "inputSchema": [
                    "type": "object",
                    "properties": [
                        "peer": ["type": "string", "description": "Target device name, deviceId, or IP[:port]"],
                        "monitorId": ["type": "string", "description": "Optional monitor ID"],
                        "maxWidth": ["type": "integer", "description": "Maximum image width in pixels (default 1280)"]
                    ],
                    "required": ["peer"]
                ]
            ],
            [
                "name": "mouse_action",
                "description": "Perform mouse move, click, double_click, right_click, or scroll on the remote computer.",
                "inputSchema": [
                    "type": "object",
                    "properties": [
                        "peer": ["type": "string"],
                        "action": ["type": "string", "description": "move | click | double_click | right_click | scroll"],
                        "nx": ["type": "number", "description": "Normalized X coordinate 0.0..1.0"],
                        "ny": ["type": "number", "description": "Normalized Y coordinate 0.0..1.0"],
                        "x": ["type": "number", "description": "Pixel X coordinate (alternative to nx)"],
                        "y": ["type": "number", "description": "Pixel Y coordinate (alternative to ny)"],
                        "dx": ["type": "integer", "description": "Horizontal scroll delta"],
                        "dy": ["type": "integer", "description": "Vertical scroll delta"],
                        "monitorId": ["type": "string"]
                    ],
                    "required": ["peer", "action"]
                ]
            ],
            [
                "name": "keyboard_action",
                "description": "Type Unicode text or press a key / hotkey combination on the remote computer.",
                "inputSchema": [
                    "type": "object",
                    "properties": [
                        "peer": ["type": "string"],
                        "text": ["type": "string", "description": "Unicode text to type directly"],
                        "key": ["type": "string", "description": "Key name or DOM code (e.g. Enter, Escape, Tab, c, v)"],
                        "modifiers": ["type": "array", "items": ["type": "string"], "description": "Optional modifiers: cmd, ctrl, alt, shift"]
                    ],
                    "required": ["peer"]
                ]
            ],
            [
                "name": "read_remote_file",
                "description": "Read a file directly from the remote computer by path.",
                "inputSchema": [
                    "type": "object",
                    "properties": [
                        "peer": ["type": "string"],
                        "path": ["type": "string"]
                    ],
                    "required": ["peer", "path"]
                ]
            ],
            [
                "name": "write_remote_file",
                "description": "Write UTF-8 text content to a file on the remote computer.",
                "inputSchema": [
                    "type": "object",
                    "properties": [
                        "peer": ["type": "string"],
                        "path": ["type": "string"],
                        "content": ["type": "string"]
                    ],
                    "required": ["peer", "path", "content"]
                ]
            ],
            [
                "name": "list_remote_files",
                "description": "List files in the remote computer's downloads, desktop, or documents folder.",
                "inputSchema": [
                    "type": "object",
                    "properties": [
                        "peer": ["type": "string"],
                        "root": ["type": "string", "description": "downloads | desktop | documents"],
                        "subPath": ["type": "string"]
                    ],
                    "required": ["peer"]
                ]
            ],
            [
                "name": "send_file",
                "description": "Upload a local file to the remote computer's Downloads folder.",
                "inputSchema": [
                    "type": "object",
                    "properties": [
                        "peer": ["type": "string"],
                        "localPath": ["type": "string"],
                        "remoteName": ["type": "string"]
                    ],
                    "required": ["peer", "localPath"]
                ]
            ],
            [
                "name": "pull_file",
                "description": "Download a file from the remote computer to a local path.",
                "inputSchema": [
                    "type": "object",
                    "properties": [
                        "peer": ["type": "string"],
                        "root": ["type": "string", "description": "downloads | desktop | documents"],
                        "remotePath": ["type": "string"],
                        "localPath": ["type": "string"]
                    ],
                    "required": ["peer", "remotePath", "localPath"]
                ]
            ]
        ]
    }
}

// =============================================================================
// Direct Terminal CLI Runner
// Launch via: OneGlass cli <peers|exec|screenshot|click|type|key|push|pull|mcp-config> ...
// =============================================================================

enum OneGlassCliRunner {
    static func run(args: [String]) -> Int32 {
        var configDir: URL? = nil
        var cleanArgs: [String] = []
        var i = 0
        while i < args.count {
            if args[i] == "--config-dir", i + 1 < args.count {
                configDir = URL(fileURLWithPath: args[i + 1], isDirectory: true)
                i += 2
            } else {
                cleanArgs.append(args[i])
                i += 1
            }
        }

        guard let sub = cleanArgs.first else {
            printUsage()
            return 1
        }

        if sub == "mcp-config" {
            let execPath = Bundle.main.executablePath ?? CommandLine.arguments.first ?? "/Applications/OneGlass.app/Contents/MacOS/OneGlass"
            print("""
            {
              "mcpServers": {
                "oneglass": {
                  "command": "\(execPath)",
                  "args": ["--mcp"]
                }
              }
            }
            """)
            return 0
        }

        let client = AgentBridgeClient(configDir: configDir)

        if sub == "peers" {
            let peers = client.discoverPeers().map { p -> [String: Any] in
                [
                    "deviceId": p.deviceId,
                    "deviceName": p.deviceName,
                    "platform": p.platform,
                    "ip": p.ip,
                    "ctrlPort": p.ctrlPort,
                    "trusted": p.trusted,
                    "aiControlEnabled": p.aiControlEnabled
                ]
            }
            printJson(["ok": true, "peers": peers])
            return 0
        }

        guard cleanArgs.count >= 2 else {
            printUsage()
            return 1
        }
        let peerArg = cleanArgs[1]
        guard let peer = client.resolvePeer(peerArg) else {
            fputs("Error: peer '\(peerArg)' not found or offline.\n", stderr)
            return 2
        }

        switch sub {
        case "exec":
            guard cleanArgs.count >= 3 else {
                fputs("Usage: OneGlass cli exec <peer> <command> [--cwd <dir>] [--shell <auto|zsh|sh|powershell|cmd>] [--timeout <sec>] [--json]\n", stderr)
                return 1
            }
            let cmd = cleanArgs[2]
            var cwd: String? = nil
            var shell = "auto"
            var timeoutSec = 30
            var asJson = false
            var j = 3
            while j < cleanArgs.count {
                if cleanArgs[j] == "--cwd", j + 1 < cleanArgs.count { cwd = cleanArgs[j + 1]; j += 2 }
                else if cleanArgs[j] == "--shell", j + 1 < cleanArgs.count { shell = cleanArgs[j + 1]; j += 2 }
                else if cleanArgs[j] == "--timeout", j + 1 < cleanArgs.count { timeoutSec = Int(cleanArgs[j + 1]) ?? 30; j += 2 }
                else if cleanArgs[j] == "--json" { asJson = true; j += 1 }
                else { j += 1 }
            }
            var payload: [String: Any] = ["command": cmd, "shell": shell, "timeoutSec": timeoutSec]
            if let cwd = cwd { payload["cwd"] = cwd }
            let res = client.postAgentJson(peer: peer, path: "/agent/exec", payload: payload, timeoutSec: Double(timeoutSec) + 5.0)
            if asJson {
                printJson(res)
            } else {
                if let out = res["stdout"] as? String, !out.isEmpty { fputs(out, stdout) }
                if let err = res["stderr"] as? String, !err.isEmpty { fputs(err, stderr) }
                if (res["ok"] as? Bool) != true, let e = res["errorCode"] as? String {
                    fputs("Error: \(e)\n", stderr)
                }
            }
            let code = (res["exitCode"] as? Int) ?? (((res["ok"] as? Bool) == true) ? 0 : 1)
            return Int32(code)

        case "screenshot":
            var outPath = "/tmp/oneglass_screen.jpg"
            var mon: String? = nil
            var maxW = 1280
            var j = 2
            while j < cleanArgs.count {
                if (cleanArgs[j] == "--out" || cleanArgs[j] == "-o"), j + 1 < cleanArgs.count { outPath = cleanArgs[j + 1]; j += 2 }
                else if cleanArgs[j] == "--monitor", j + 1 < cleanArgs.count { mon = cleanArgs[j + 1]; j += 2 }
                else if cleanArgs[j] == "--max-width", j + 1 < cleanArgs.count { maxW = Int(cleanArgs[j + 1]) ?? 1280; j += 2 }
                else { j += 1 }
            }
            let shot = client.fetchScreenshot(peer: peer, monitorId: mon, maxWidth: maxW)
            if let err = shot.error {
                fputs("Error: \(err)\n", stderr)
                return 1
            }
            let url = URL(fileURLWithPath: (outPath as NSString).expandingTildeInPath)
            try? shot.data.write(to: url, options: .atomic)
            printJson(["ok": true, "path": url.path, "width": shot.width, "height": shot.height, "bytes": shot.data.count])
            return 0

        case "click":
            guard cleanArgs.count >= 4, let nx = Double(cleanArgs[2]), let ny = Double(cleanArgs[3]) else {
                fputs("Usage: OneGlass cli click <peer> <nx> <ny> [--right] [--double]\n", stderr)
                return 1
            }
            let isRight = cleanArgs.contains("--right")
            let isDouble = cleanArgs.contains("--double")
            let action = isRight ? "right_click" : (isDouble ? "double_click" : "click")
            let res = client.postAgentJson(peer: peer, path: "/agent/input", payload: ["action": action, "nx": nx, "ny": ny])
            printJson(res)
            return (res["ok"] as? Bool) == true ? 0 : 1

        case "type":
            guard cleanArgs.count >= 3 else { return 1 }
            let res = client.postAgentJson(peer: peer, path: "/agent/input", payload: ["action": "type", "text": cleanArgs[2]])
            printJson(res)
            return (res["ok"] as? Bool) == true ? 0 : 1

        case "key":
            guard cleanArgs.count >= 3 else { return 1 }
            let parts = cleanArgs[2].split(separator: "+").map(String.init)
            let key = parts.last ?? cleanArgs[2]
            let mods = parts.count > 1 ? Array(parts.dropLast()) : []
            let res = client.postAgentJson(peer: peer, path: "/agent/input", payload: ["action": "key", "key": key, "modifiers": mods])
            printJson(res)
            return (res["ok"] as? Bool) == true ? 0 : 1

        case "push":
            guard cleanArgs.count >= 3 else { return 1 }
            let res = client.sendFile(peer: peer, localPath: cleanArgs[2], remoteName: nil)
            printJson(res)
            return (res["ok"] as? Bool) == true ? 0 : 1

        case "pull":
            guard cleanArgs.count >= 4 else { return 1 }
            var root = "downloads"
            if let rIdx = cleanArgs.firstIndex(of: "--root"), rIdx + 1 < cleanArgs.count {
                root = cleanArgs[rIdx + 1]
            }
            let res = client.pullFile(peer: peer, root: root, relPath: cleanArgs[2], localDest: cleanArgs[3])
            printJson(res)
            return (res["ok"] as? Bool) == true ? 0 : 1

        default:
            printUsage()
            return 1
        }
    }

    private static func printJson(_ obj: Any) {
        if let d = try? JSONSerialization.data(withJSONObject: obj, options: [.prettyPrinted, .sortedKeys]),
           let s = String(data: d, encoding: .utf8) {
            print(s)
        }
    }

    private static func printUsage() {
        fputs("""
        OneGlass CLI & AI Agent Bridge
          OneGlass --mcp [--config-dir <dir>]
          OneGlass cli peers
          OneGlass cli exec <peer> <command> [--cwd <dir>] [--shell <auto|zsh|sh|powershell|cmd>] [--timeout <sec>] [--json]
          OneGlass cli screenshot <peer> --out <file.jpg> [--monitor <id>] [--max-width <px>]
          OneGlass cli click <peer> <nx> <ny> [--right] [--double]
          OneGlass cli type <peer> <text>
          OneGlass cli key <peer> <key_or_combo>
          OneGlass cli push <peer> <local_file>
          OneGlass cli pull <peer> <remote_rel> <local_dest> [--root <downloads|desktop|documents>]
          OneGlass cli mcp-config
        \n
        """, stderr)
    }
}
