import Foundation

final class FileTransferManager {
    private let configStore: ConfigStore
    var onProgress: ((TransferProgressInfo) -> Void)?

    init(configStore: ConfigStore) {
        self.configStore = configStore
    }

    func rootDirectoryURL(for key: String) -> URL {
        let fm = FileManager.default
        switch key {
        case "desktop":
            return fm.urls(for: .desktopDirectory, in: .userDomainMask).first ?? fm.homeDirectoryForCurrentUser.appendingPathComponent("Desktop")
        case "documents":
            return fm.urls(for: .documentDirectory, in: .userDomainMask).first ?? fm.homeDirectoryForCurrentUser.appendingPathComponent("Documents")
        default:
            return fm.urls(for: .downloadsDirectory, in: .userDomainMask).first ?? fm.homeDirectoryForCurrentUser.appendingPathComponent("Downloads")
        }
    }

    func resolveSafePath(rootKey: String, relativeSub: String) -> (URL, String)? {
        let rootURL = rootDirectoryURL(for: rootKey).resolvingSymlinksInPath()
        let cleanedSub = relativeSub
            .replacingOccurrences(of: "\\", with: "/")
            .trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        if cleanedSub.contains("..") { return nil }

        let targetURL = cleanedSub.isEmpty
            ? rootURL
            : rootURL.appendingPathComponent(cleanedSub).resolvingSymlinksInPath()

        let rootPath = rootURL.path
        let targetPath = targetURL.path
        guard targetPath == rootPath || targetPath.hasPrefix(rootPath + "/") else { return nil }
        guard FileManager.default.fileExists(atPath: targetPath) else { return nil }
        return (targetURL, cleanedSub)
    }

    static func uniqueDestinationURL(in dirURL: URL, fileName: String) -> URL {
        let fm = FileManager.default
        try? fm.createDirectory(at: dirURL, withIntermediateDirectories: true)
        let safeBase = URL(fileURLWithPath: fileName).lastPathComponent
            .replacingOccurrences(of: ":", with: "_")
            .replacingOccurrences(of: "/", with: "_")
        let cleanName = safeBase.isEmpty ? "transfer.bin" : safeBase

        let ext = (cleanName as NSString).pathExtension
        let stem = (cleanName as NSString).deletingPathExtension

        var candidate = dirURL.appendingPathComponent(cleanName)
        var idx = 1
        while fm.fileExists(atPath: candidate.path) || fm.fileExists(atPath: candidate.path + ".part") {
            let nextName = ext.isEmpty ? "\(stem) (\(idx))" : "\(stem) (\(idx)).\(ext)"
            candidate = dirURL.appendingPathComponent(nextName)
            idx += 1
        }
        return candidate
    }

    func listLocalEntries(rootKey: String, subPath: String) -> [[String: Any]]? {
        guard let (targetURL, normSub) = resolveSafePath(rootKey: rootKey, relativeSub: subPath) else { return nil }
        let fm = FileManager.default
        guard let urls = try? fm.contentsOfDirectory(
            at: targetURL,
            includingPropertiesForKeys: [.isDirectoryKey, .fileSizeKey, .contentModificationDateKey],
            options: [.skipsHiddenFiles]
        ) else { return nil }

        var list: [[String: Any]] = []
        for u in urls {
            let name = u.lastPathComponent
            if name.hasSuffix(".part") { continue }
            guard let vals = try? u.resourceValues(forKeys: [.isDirectoryKey, .fileSizeKey, .contentModificationDateKey]) else { continue }
            let isDir = vals.isDirectory ?? false
            let size = Int64(vals.fileSize ?? 0)
            let mtime = (vals.contentModificationDate?.timeIntervalSince1970 ?? 0) * 1000.0
            let rel = normSub.isEmpty ? name : "\(normSub)/\(name)"
            list.append([
                "name": name,
                "isDir": isDir,
                "size": isDir ? 0 : size,
                "mtimeMs": mtime,
                "relPath": rel
            ])
        }

        list.sort { a, b in
            let aDir = (a["isDir"] as? Bool) ?? false
            let bDir = (b["isDir"] as? Bool) ?? false
            if aDir != bDir { return aDir }
            let aT = (a["mtimeMs"] as? Double) ?? 0
            let bT = (b["mtimeMs"] as? Double) ?? 0
            return aT > bT
        }
        if list.count > 500 {
            list = Array(list.prefix(500))
        }
        return list
    }

    private func authHeaders(for peerId: String) -> [String: String] {
        let ts = Int64(Date().timeIntervalSince1970 * 1000)
        let sig = configStore.computeHmac(peerId: peerId, timestampMs: ts) ?? ""
        return [
            "x-oneglass-peer": configStore.data.deviceId,
            "x-oneglass-ts": String(ts),
            "x-oneglass-sig": sig
        ]
    }

    func fetchRemoteDirectory(peer: PeerSnapshot, rootKey: String, subPath: String) async -> Result<[RemoteFileEntry], Error> {
        var comps = URLComponents()
        comps.scheme = "http"
        comps.host = peer.ip
        comps.port = Int(peer.ctrlPort)
        comps.path = "/file/list"
        comps.queryItems = [
            URLQueryItem(name: "root", value: rootKey),
            URLQueryItem(name: "sub", value: subPath)
        ]
        guard let url = comps.url else {
            return .failure(NSError(domain: "OneGlass", code: -1))
        }
        var req = URLRequest(url: url, timeoutInterval: 4.0)
        for (k, v) in authHeaders(for: peer.deviceId) { req.setValue(v, forHTTPHeaderField: k) }

        do {
            let (data, _) = try await URLSession.shared.data(for: req)
            if let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any],
               let ok = obj["ok"] as? Bool, ok,
               let rawEntries = obj["entries"] {
                let entriesData = try JSONSerialization.data(withJSONObject: rawEntries)
                let decoded = try JSONDecoder().decode([RemoteFileEntry].self, from: entriesData)
                return .success(decoded)
            }
            return .failure(NSError(domain: "OneGlass", code: -2))
        } catch {
            return .failure(error)
        }
    }

    func sendFiles(to peer: PeerSnapshot, fileURLs: [URL]) async {
        for url in fileURLs {
            guard let vals = try? url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
                  vals.isRegularFile == true else { continue }
            let totalSize = Int64(vals.fileSize ?? 0)
            let tid = UUID().uuidString.lowercased()
            let fileName = url.lastPathComponent

            var comps = URLComponents()
            comps.scheme = "http"
            comps.host = peer.ip
            comps.port = Int(peer.ctrlPort)
            comps.path = "/file/upload"
            comps.queryItems = [
                URLQueryItem(name: "name", value: fileName),
                URLQueryItem(name: "size", value: String(totalSize)),
                URLQueryItem(name: "tid", value: tid)
            ]
            guard let reqURL = comps.url else { continue }

            var req = URLRequest(url: reqURL, timeoutInterval: 600)
            req.httpMethod = "POST"
            req.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
            req.setValue(String(totalSize), forHTTPHeaderField: "Content-Length")
            for (k, v) in authHeaders(for: peer.deviceId) { req.setValue(v, forHTTPHeaderField: k) }

            let startTs = Date().timeIntervalSince1970
            onProgress?(TransferProgressInfo(
                transferId: tid,
                direction: "send",
                fileName: fileName,
                savedPath: nil,
                percent: 5,
                speedMBps: 0,
                totalBytes: totalSize,
                status: "transferring",
                errorText: nil
            ))

            do {
                let (_, resp) = try await URLSession.shared.upload(for: req, fromFile: url)
                let elapsed = max(0.05, Date().timeIntervalSince1970 - startTs)
                let mbps = Double(totalSize) / 1_048_576.0 / elapsed
                if let httpResp = resp as? HTTPURLResponse, httpResp.statusCode == 200 {
                    onProgress?(TransferProgressInfo(
                        transferId: tid,
                        direction: "send",
                        fileName: fileName,
                        savedPath: nil,
                        percent: 100,
                        speedMBps: (mbps * 10).rounded() / 10,
                        totalBytes: totalSize,
                        status: "done",
                        errorText: nil
                    ))
                } else {
                    onProgress?(TransferProgressInfo(
                        transferId: tid,
                        direction: "send",
                        fileName: fileName,
                        savedPath: nil,
                        percent: 0,
                        speedMBps: 0,
                        totalBytes: totalSize,
                        status: "error",
                        errorText: "HTTP Error"
                    ))
                }
            } catch {
                onProgress?(TransferProgressInfo(
                    transferId: tid,
                    direction: "send",
                    fileName: fileName,
                    savedPath: nil,
                    percent: 0,
                    speedMBps: 0,
                    totalBytes: totalSize,
                    status: "error",
                    errorText: error.localizedDescription
                ))
            }
        }
    }

    func pullRemoteFile(from peer: PeerSnapshot, rootKey: String, relPath: String) async {
        let tid = UUID().uuidString.lowercased()
        let fallbackName = (relPath as NSString).lastPathComponent
        var comps = URLComponents()
        comps.scheme = "http"
        comps.host = peer.ip
        comps.port = Int(peer.ctrlPort)
        comps.path = "/file/download"
        comps.queryItems = [
            URLQueryItem(name: "root", value: rootKey),
            URLQueryItem(name: "rel", value: relPath)
        ]
        guard let url = comps.url else { return }
        var req = URLRequest(url: url, timeoutInterval: 600)
        for (k, v) in authHeaders(for: peer.deviceId) { req.setValue(v, forHTTPHeaderField: k) }

        onProgress?(TransferProgressInfo(
            transferId: tid,
            direction: "pull",
            fileName: fallbackName,
            savedPath: nil,
            percent: 5,
            speedMBps: 0,
            totalBytes: 0,
            status: "transferring",
            errorText: nil
        ))

        do {
            let (tmpURL, resp) = try await URLSession.shared.download(for: req)
            guard let httpResp = resp as? HTTPURLResponse, httpResp.statusCode == 200 else {
                onProgress?(TransferProgressInfo(
                    transferId: tid,
                    direction: "pull",
                    fileName: fallbackName,
                    savedPath: nil,
                    percent: 0,
                    speedMBps: 0,
                    totalBytes: 0,
                    status: "error",
                    errorText: "HTTP Error"
                ))
                return
            }
            var finalName = fallbackName
            if let encoded = httpResp.value(forHTTPHeaderField: "X-OneGlass-Filename"),
               let decoded = encoded.removingPercentEncoding, !decoded.isEmpty {
                finalName = decoded
            }
            let downloadsDir = rootDirectoryURL(for: "downloads")
            let destURL = Self.uniqueDestinationURL(in: downloadsDir, fileName: finalName)
            try FileManager.default.moveItem(at: tmpURL, to: destURL)
            let sz = Int64((try? destURL.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0)
            onProgress?(TransferProgressInfo(
                transferId: tid,
                direction: "pull",
                fileName: destURL.lastPathComponent,
                savedPath: destURL.path,
                percent: 100,
                speedMBps: 0,
                totalBytes: sz,
                status: "done",
                errorText: nil
            ))
        } catch {
            onProgress?(TransferProgressInfo(
                transferId: tid,
                direction: "pull",
                fileName: fallbackName,
                savedPath: nil,
                percent: 0,
                speedMBps: 0,
                totalBytes: 0,
                status: "error",
                errorText: error.localizedDescription
            ))
        }
    }
}
