import Foundation
import Darwin

final class PeerControlConnection {
    let fd: Int32
    let remoteIP: String
    var peerId: String?
    var authenticated: Bool = false
    private let writeLock = NSLock()
    private var closed = false

    init(fd: Int32, remoteIP: String) {
        self.fd = fd
        self.remoteIP = remoteIP
        var yes: Int32 = 1
        setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &yes, socklen_t(MemoryLayout<Int32>.size))
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &yes, socklen_t(MemoryLayout<Int32>.size))
    }

    func sendJSON(_ dict: [String: Any]) {
        guard !closed, let data = try? JSONSerialization.data(withJSONObject: dict) else { return }
        var line = data
        line.append(0x0A)
        writeLock.lock()
        defer { writeLock.unlock() }
        if closed { return }
        _ = line.withUnsafeBytes { raw in
            writeAll(fd: fd, ptr: raw.baseAddress, len: line.count)
        }
    }

    func closeSocket() {
        writeLock.lock()
        if !closed {
            closed = true
            Darwin.shutdown(fd, SHUT_RDWR)
            Darwin.close(fd)
        }
        writeLock.unlock()
    }
}

@discardableResult
func writeAll(fd: Int32, ptr: UnsafeRawPointer?, len: Int) -> Bool {
    guard let base = ptr, len > 0 else { return true }
    var sent = 0
    while sent < len {
        let n = Darwin.send(fd, base.advanced(by: sent), len - sent, 0)
        if n <= 0 { return false }
        sent += n
    }
    return true
}

final class ControlServer {
    private var listenFD: Int32 = -1
    private var running = false
    private(set) var boundPort: UInt16 = 42890

    private let connLock = NSLock()
    private var connectionsByPeer: [String: PeerControlConnection] = [:]

    let configStore: ConfigStore
    let fileManager: FileTransferManager

    var buildInfoDictionary: (() -> [String: Any])?
    var onControlMessage: ((PeerControlConnection, [String: Any]) -> Void)?
    var onPeerDisconnected: ((String) -> Void)?

    init(configStore: ConfigStore, fileManager: FileTransferManager) {
        self.configStore = configStore
        self.fileManager = fileManager
    }

    func start(preferredPort: UInt16 = 42890) {
        if running { return }
        let fd = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP)
        guard fd >= 0 else { return }
        var yes: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &yes, socklen_t(MemoryLayout<Int32>.size))

        var bound = false
        for p in [preferredPort, 0] {
            var addr = sockaddr_in()
            addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
            addr.sin_family = sa_family_t(AF_INET)
            addr.sin_port = p.bigEndian
            addr.sin_addr.s_addr = INADDR_ANY.bigEndian
            let rc = withUnsafePointer(to: &addr) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
                }
            }
            if rc == 0 {
                bound = true
                break
            }
        }
        if !bound || listen(fd, 32) != 0 {
            close(fd)
            return
        }

        var actual = sockaddr_in()
        var aLen = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &actual) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                getsockname(fd, $0, &aLen)
            }
        }
        self.boundPort = UInt16(bigEndian: actual.sin_port)
        self.listenFD = fd
        self.running = true

        DispatchQueue(label: "com.oneglass.ctrl.accept", qos: .userInitiated).async { [weak self] in
            self?.acceptLoop(fd: fd)
        }
    }

    func stop() {
        running = false
        if listenFD >= 0 {
            close(listenFD)
            listenFD = -1
        }
        connLock.lock()
        let all = Array(connectionsByPeer.values)
        connectionsByPeer.removeAll()
        connLock.unlock()
        for c in all { c.closeSocket() }
    }

    func registerConnection(_ conn: PeerControlConnection, for peerId: String) {
        conn.peerId = peerId
        connLock.lock()
        connectionsByPeer[peerId] = conn
        connLock.unlock()
    }

    func connection(for peerId: String) -> PeerControlConnection? {
        connLock.lock()
        defer { connLock.unlock() }
        return connectionsByPeer[peerId]
    }

    func sendToPeer(_ peerId: String, message: [String: Any]) {
        connection(for: peerId)?.sendJSON(message)
    }

    func broadcastControl(_ message: [String: Any]) {
        connLock.lock()
        let list = Array(connectionsByPeer.values)
        connLock.unlock()
        for c in list { c.sendJSON(message) }
    }

    func connectOrReuse(peerId: String, ip: String, port: UInt16) -> PeerControlConnection? {
        if let existing = connection(for: peerId) {
            return existing
        }
        let fd = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP)
        guard fd >= 0 else { return nil }
        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = port.bigEndian
        inet_pton(AF_INET, ip, &addr.sin_addr)

        let rc = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.connect(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        if rc != 0 {
            close(fd)
            return nil
        }

        let req = "GET /control HTTP/1.1\r\nHost: \(ip)\r\nUpgrade: oneglass\r\nConnection: Upgrade\r\n\r\n"
        guard req.withCString({ writeAll(fd: fd, ptr: $0, len: req.utf8.count) }) else {
            close(fd)
            return nil
        }

        // Read HTTP 101 response header up to \r\n\r\n
        var hdr = Data()
        var byte: UInt8 = 0
        while hdr.count < 4096 {
            let r = recv(fd, &byte, 1, 0)
            if r <= 0 { close(fd); return nil }
            hdr.append(byte)
            if hdr.count >= 4, hdr.suffix(4) == Data([13, 10, 13, 10]) {
                break
            }
        }

        let conn = PeerControlConnection(fd: fd, remoteIP: ip)
        registerConnection(conn, for: peerId)
        sendHello(on: conn, targetPeerId: peerId)

        DispatchQueue(label: "com.oneglass.ctrl.client.\(peerId.prefix(6))", qos: .userInteractive).async { [weak self] in
            self?.readControlLines(conn: conn, initialBuffer: Data())
        }
        return conn
    }

    func sendHello(on conn: PeerControlConnection, targetPeerId: String) {
        let ts = Int64(Date().timeIntervalSince1970 * 1000)
        let sig = configStore.computeHmac(peerId: targetPeerId, timestampMs: ts) ?? ""
        var hello: [String: Any] = [
            "type": "hello",
            "deviceId": configStore.data.deviceId,
            "deviceName": configStore.data.deviceName,
            "platform": "darwin",
            "ts": ts,
            "sig": sig
        ]
        if let info = buildInfoDictionary?(), let mons = info["monitors"] {
            hello["monitors"] = mons
        }
        conn.sendJSON(hello)
    }

    private func acceptLoop(fd: Int32) {
        while running {
            var cli = sockaddr_in()
            var cliLen = socklen_t(MemoryLayout<sockaddr_in>.size)
            let cfd = withUnsafeMutablePointer(to: &cli) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    accept(fd, $0, &cliLen)
                }
            }
            if cfd < 0 {
                if !running { break }
                continue
            }
            var ipBuf = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
            var sinAddr = cli.sin_addr
            inet_ntop(AF_INET, &sinAddr, &ipBuf, socklen_t(ipBuf.count))
            let remoteIP = String(cString: ipBuf)

            DispatchQueue(label: "com.oneglass.ctrl.conn", qos: .userInteractive).async { [weak self] in
                self?.handleIncomingSocket(fd: cfd, remoteIP: remoteIP)
            }
        }
    }

    private func handleIncomingSocket(fd: Int32, remoteIP: String) {
        var headerData = Data()
        var temp = [UInt8](repeating: 0, count: 4096)
        var bodyPrefix = Data()

        while headerData.count < 16_384 {
            let n = recv(fd, &temp, temp.count, 0)
            if n <= 0 { close(fd); return }
            headerData.append(temp, count: n)
            if let range = headerData.range(of: Data([13, 10, 13, 10])) {
                bodyPrefix = headerData.subdata(in: range.upperBound..<headerData.count)
                headerData = headerData.subdata(in: 0..<range.lowerBound)
                break
            }
        }

        guard let headerStr = String(data: headerData, encoding: .utf8) else {
            close(fd)
            return
        }
        let lines = headerStr.components(separatedBy: "\r\n")
        guard let reqLine = lines.first else { close(fd); return }
        let parts = reqLine.split(separator: " ")
        guard parts.count >= 2 else { close(fd); return }
        let method = String(parts[0])
        let fullPath = String(parts[1])

        var headers: [String: String] = [:]
        for line in lines.dropFirst() {
            if let idx = line.firstIndex(of: ":") {
                let k = line[..<idx].trimmingCharacters(in: .whitespaces).lowercased()
                let v = line[line.index(after: idx)...].trimmingCharacters(in: .whitespaces)
                headers[k] = v
            }
        }

        if method == "GET" && fullPath == "/control" {
            let upgradeResp = "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: oneglass\r\n\r\n"
            _ = upgradeResp.withCString { writeAll(fd: fd, ptr: $0, len: upgradeResp.utf8.count) }
            let conn = PeerControlConnection(fd: fd, remoteIP: remoteIP)
            readControlLines(conn: conn, initialBuffer: bodyPrefix)
            return
        }

        if method == "GET" && fullPath.hasPrefix("/ping") {
            let nowMs = Int64(Date().timeIntervalSince1970 * 1000)
            sendHttpJson(fd: fd, status: "200 OK", dict: ["ok": true, "ts": nowMs])
            close(fd)
            return
        }

        if method == "GET" && fullPath.hasPrefix("/info") {
            let info = buildInfoDictionary?() ?? ["ok": true]
            sendHttpJson(fd: fd, status: "200 OK", dict: info)
            close(fd)
            return
        }

        if fullPath.hasPrefix("/file/") {
            handleFileHttp(fd: fd, method: method, fullPath: fullPath, headers: headers, bodyPrefix: bodyPrefix)
            close(fd)
            return
        }

        sendHttpJson(fd: fd, status: "404 Not Found", dict: ["ok": false])
        close(fd)
    }

    private func handleFileHttp(fd: Int32, method: String, fullPath: String, headers: [String: String], bodyPrefix: Data) {
        let peerId = headers["x-oneglass-peer"] ?? ""
        let ts = Int64(headers["x-oneglass-ts"] ?? "0") ?? 0
        let sig = headers["x-oneglass-sig"] ?? ""
        guard configStore.verifyPeerHmac(peerId: peerId, timestampMs: ts, sigHex: sig) else {
            sendHttpJson(fd: fd, status: "401 Unauthorized", dict: ["ok": false, "errorCode": "ERR_AUTH_REQUIRED"])
            return
        }

        guard let comps = URLComponents(string: "http://127.0.0.1" + fullPath) else {
            sendHttpJson(fd: fd, status: "400 Bad Request", dict: ["ok": false])
            return
        }
        let q = Dictionary(uniqueKeysWithValues: (comps.queryItems ?? []).map { ($0.name, $0.value ?? "") })

        if method == "GET" && comps.path == "/file/list" {
            let rootKey = q["root"] ?? "downloads"
            let sub = q["sub"] ?? ""
            if let entries = fileManager.listLocalEntries(rootKey: rootKey, subPath: sub) {
                sendHttpJson(fd: fd, status: "200 OK", dict: ["ok": true, "root": rootKey, "subPath": sub, "entries": entries])
            } else {
                sendHttpJson(fd: fd, status: "404 Not Found", dict: ["ok": false, "errorCode": "ERR_DIR_NOT_FOUND"])
            }
            return
        }

        if method == "GET" && comps.path == "/file/download" {
            let rootKey = q["root"] ?? "downloads"
            let rel = q["rel"] ?? ""
            guard let (fileURL, _) = fileManager.resolveSafePath(rootKey: rootKey, relativeSub: rel),
                  let vals = try? fileURL.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
                  vals.isRegularFile == true,
                  let stream = InputStream(url: fileURL) else {
                sendHttpJson(fd: fd, status: "404 Not Found", dict: ["ok": false, "errorCode": "ERR_FILE_NOT_FOUND"])
                return
            }
            let size = vals.fileSize ?? 0
            let encName = fileURL.lastPathComponent.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? "file.bin"
            let hdr = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: \(size)\r\nX-OneGlass-Filename: \(encName)\r\nConnection: close\r\n\r\n"
            guard hdr.withCString({ writeAll(fd: fd, ptr: $0, len: hdr.utf8.count) }) else { return }

            stream.open()
            defer { stream.close() }
            var buf = [UInt8](repeating: 0, count: 256 * 1024)
            while stream.hasBytesAvailable {
                let n = stream.read(&buf, maxLength: buf.count)
                if n <= 0 { break }
                if !buf.withUnsafeBytes({ writeAll(fd: fd, ptr: $0.baseAddress, len: n) }) { break }
            }
            return
        }

        if method == "POST" && comps.path == "/file/upload" {
            let rawName = q["name"] ?? "transfer.bin"
            let expected = Int64(headers["content-length"] ?? q["size"] ?? "0") ?? 0
            let tid = q["tid"] ?? UUID().uuidString.lowercased()
            let downloadsDir = fileManager.rootDirectoryURL(for: "downloads")
            let finalURL = FileTransferManager.uniqueDestinationURL(in: downloadsDir, fileName: rawName)
            let partURL = URL(fileURLWithPath: finalURL.path + ".part")

            FileManager.default.createFile(atPath: partURL.path, contents: nil)
            guard let handle = try? FileHandle(forWritingTo: partURL) else {
                sendHttpJson(fd: fd, status: "500 Internal Server Error", dict: ["ok": false])
                return
            }

            var received: Int64 = 0
            let startTs = Date().timeIntervalSince1970
            var lastReport = 0.0

            if !bodyPrefix.isEmpty {
                let slice = expected > 0 ? bodyPrefix.prefix(Int(min(Int64(bodyPrefix.count), expected))) : bodyPrefix
                try? handle.write(contentsOf: slice)
                received += Int64(slice.count)
            }

            var buf = [UInt8](repeating: 0, count: 256 * 1024)
            while expected == 0 || received < expected {
                let want = expected > 0 ? min(buf.count, Int(expected - received)) : buf.count
                let n = recv(fd, &buf, want, 0)
                if n <= 0 { break }
                try? handle.write(contentsOf: Data(bytes: &buf, count: n))
                received += Int64(n)

                let now = Date().timeIntervalSince1970
                if now - lastReport >= 0.12 {
                    lastReport = now
                    let spd = Double(received) / 1_048_576.0 / max(0.05, now - startTs)
                    let pct = expected > 0 ? min(99, Int((Double(received) / Double(expected)) * 100.0)) : 50
                    fileManager.onProgress?(TransferProgressInfo(
                        transferId: tid,
                        direction: "receive",
                        fileName: finalURL.lastPathComponent,
                        savedPath: nil,
                        percent: pct,
                        speedMBps: (spd * 10).rounded() / 10,
                        totalBytes: expected,
                        status: "transferring",
                        errorText: nil
                    ))
                }
            }
            try? handle.close()

            if expected > 0 && received < expected {
                try? FileManager.default.removeItem(at: partURL)
                return
            }
            try? FileManager.default.moveItem(at: partURL, to: finalURL)
            fileManager.onProgress?(TransferProgressInfo(
                transferId: tid,
                direction: "receive",
                fileName: finalURL.lastPathComponent,
                savedPath: finalURL.path,
                percent: 100,
                speedMBps: 0,
                totalBytes: received,
                status: "done",
                errorText: nil
            ))
            sendHttpJson(fd: fd, status: "200 OK", dict: ["ok": true, "savedName": finalURL.lastPathComponent, "size": received])
            return
        }
    }

    private func sendHttpJson(fd: Int32, status: String, dict: [String: Any]) {
        let body = (try? JSONSerialization.data(withJSONObject: dict)) ?? Data("{}".utf8)
        let hdr = "HTTP/1.1 \(status)\r\nContent-Type: application/json\r\nContent-Length: \(body.count)\r\nConnection: close\r\n\r\n"
        _ = hdr.withCString { writeAll(fd: fd, ptr: $0, len: hdr.utf8.count) }
        _ = body.withUnsafeBytes { writeAll(fd: fd, ptr: $0.baseAddress, len: body.count) }
    }

    private func readControlLines(conn: PeerControlConnection, initialBuffer: Data) {
        var buffer = initialBuffer
        var chunk = [UInt8](repeating: 0, count: 8192)

        while running {
            while let nlIndex = buffer.firstIndex(of: 0x0A) {
                let lineData = buffer.subdata(in: 0..<nlIndex)
                buffer.removeSubrange(0...nlIndex)
                if !lineData.isEmpty,
                   let obj = try? JSONSerialization.jsonObject(with: lineData) as? [String: Any] {
                    onControlMessage?(conn, obj)
                }
            }
            let n = recv(conn.fd, &chunk, chunk.count, 0)
            if n <= 0 { break }
            buffer.append(chunk, count: n)
        }

        conn.closeSocket()
        if let pid = conn.peerId {
            connLock.lock()
            if connectionsByPeer[pid] === conn {
                connectionsByPeer.removeValue(forKey: pid)
            }
            connLock.unlock()
            onPeerDisconnected?(pid)
        }
    }
}
