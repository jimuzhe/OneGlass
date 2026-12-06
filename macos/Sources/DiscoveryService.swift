import Foundation
import Darwin

final class DiscoveryService {
    static let discoveryPort: UInt16 = 42899
    static let multicastGroup = "239.255.42.99"

    private var sockFD: Int32 = -1
    private var running = false
    private var timer: DispatchSourceTimer?
    private let stateLock = NSLock()
    private var streamingActive = false
    private var tickCount: UInt64 = 0

    var buildBeaconPayload: (() -> Data?)?
    var knownUnicastIPs: (() -> [String])?
    var onBeaconReceived: (([String: Any], String) -> Void)?

    func setStreamingActive(_ active: Bool) {
        stateLock.lock()
        streamingActive = active
        stateLock.unlock()
    }

    static func localIPv4Addresses() -> [(address: String, broadcast: String)] {
        var result: [(String, String)] = []
        var ifaddrPtr: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&ifaddrPtr) == 0, let first = ifaddrPtr else { return result }
        defer { freeifaddrs(first) }

        var cur: UnsafeMutablePointer<ifaddrs>? = first
        while let iface = cur {
            let flags = Int32(iface.pointee.ifa_flags)
            if (flags & IFF_UP) != 0, (flags & IFF_LOOPBACK) == 0,
               let sa = iface.pointee.ifa_addr, sa.pointee.sa_family == UInt8(AF_INET) {
                var hostBuf = [CChar](repeating: 0, count: Int(NI_MAXHOST))
                if getnameinfo(sa, socklen_t(sa.pointee.sa_len), &hostBuf, socklen_t(hostBuf.count), nil, 0, NI_NUMERICHOST) == 0 {
                    let ip = String(cString: hostBuf)
                    var bcast = "255.255.255.255"
                    if let dst = iface.pointee.ifa_dstaddr, dst.pointee.sa_family == UInt8(AF_INET), (flags & IFF_BROADCAST) != 0 {
                        var bBuf = [CChar](repeating: 0, count: Int(NI_MAXHOST))
                        if getnameinfo(dst, socklen_t(dst.pointee.sa_len), &bBuf, socklen_t(bBuf.count), nil, 0, NI_NUMERICHOST) == 0 {
                            bcast = String(cString: bBuf)
                        }
                    }
                    if !ip.hasPrefix("169.254.") && !ip.hasPrefix("198.18.") {
                        result.append((ip, bcast))
                    }
                }
            }
            cur = iface.pointee.ifa_next
        }
        return result
    }

    func start() {
        if running { return }
        let fd = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP)
        guard fd >= 0 else { return }

        var yes: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))
        setsockopt(fd, SOL_SOCKET, SO_REUSEPORT, &yes, socklen_t(MemoryLayout<Int32>.size))
        setsockopt(fd, SOL_SOCKET, SO_BROADCAST, &yes, socklen_t(MemoryLayout<Int32>.size))

        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = Self.discoveryPort.bigEndian
        addr.sin_addr.s_addr = INADDR_ANY.bigEndian

        let bindOk = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        if bindOk != 0 {
            close(fd)
            return
        }

        var mreq = ip_mreq()
        inet_pton(AF_INET, Self.multicastGroup, &mreq.imr_multiaddr)
        mreq.imr_interface.s_addr = INADDR_ANY.bigEndian
        setsockopt(fd, IPPROTO_IP, IP_ADD_MEMBERSHIP, &mreq, socklen_t(MemoryLayout<ip_mreq>.size))
        var loopOff: UInt8 = 0
        setsockopt(fd, IPPROTO_IP, IP_MULTICAST_LOOP, &loopOff, socklen_t(MemoryLayout<UInt8>.size))

        self.sockFD = fd
        self.running = true

        DispatchQueue(label: "com.oneglass.discovery.rx", qos: .utility).async { [weak self] in
            self?.receiveLoop(fd: fd)
        }

        let t = DispatchSource.makeTimerSource(queue: DispatchQueue(label: "com.oneglass.discovery.tx", qos: .utility))
        t.schedule(deadline: .now() + 0.15, repeating: 2.5)
        t.setEventHandler { [weak self] in
            self?.tickBroadcast()
        }
        t.resume()
        self.timer = t
    }

    func stop() {
        running = false
        timer?.cancel()
        timer = nil
        if sockFD >= 0 {
            close(sockFD)
            sockFD = -1
        }
    }

    private func tickBroadcast() {
        stateLock.lock()
        let isStreaming = streamingActive
        tickCount &+= 1
        let curTick = tickCount
        stateLock.unlock()

        if isStreaming {
            // While streaming at 60fps over Wi-Fi, prefer high-rate unicast keepalives to known peers
            // and step down legacy basic-rate 802.11 multicast/broadcast frames to once every 10s.
            sendBeacon(includeBroadcast: (curTick % 4) == 0)
        } else {
            sendBeacon(includeBroadcast: true)
        }
    }

    func broadcastNow() {
        sendBeacon(includeBroadcast: true)
    }

    private func sendBeacon(includeBroadcast: Bool) {
        guard sockFD >= 0, let payload = buildBeaconPayload?() else { return }
        var targets = Set<String>()
        if let unicasts = knownUnicastIPs?() {
            for uip in unicasts where !uip.isEmpty {
                targets.insert(uip)
            }
        }
        if includeBroadcast {
            targets.insert(Self.multicastGroup)
            let localIfaces = Self.localIPv4Addresses()
            var addedSubnetBcast = false
            for (_, bcast) in localIfaces where bcast != "255.255.255.255" {
                targets.insert(bcast)
                addedSubnetBcast = true
            }
            if !addedSubnetBcast {
                targets.insert("255.255.255.255")
            }
        }
        guard !targets.isEmpty else { return }
        payload.withUnsafeBytes { raw in
            guard let ptr = raw.baseAddress else { return }
            for ip in targets {
                var dst = sockaddr_in()
                dst.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
                dst.sin_family = sa_family_t(AF_INET)
                dst.sin_port = Self.discoveryPort.bigEndian
                inet_pton(AF_INET, ip, &dst.sin_addr)
                _ = withUnsafePointer(to: &dst) {
                    $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { sa in
                        sendto(sockFD, ptr, payload.count, 0, sa, socklen_t(MemoryLayout<sockaddr_in>.size))
                    }
                }
            }
        }
    }

    private func receiveLoop(fd: Int32) {
        var buf = [UInt8](repeating: 0, count: 8192)
        while running {
            var src = sockaddr_in()
            var srcLen = socklen_t(MemoryLayout<sockaddr_in>.size)
            let n = withUnsafeMutablePointer(to: &src) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { sa in
                    recvfrom(fd, &buf, buf.count, 0, sa, &srcLen)
                }
            }
            if n <= 0 { break }
            var ipBuf = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
            var sinAddr = src.sin_addr
            inet_ntop(AF_INET, &sinAddr, &ipBuf, socklen_t(ipBuf.count))
            let senderIP = String(cString: ipBuf)

            let data = Data(bytes: &buf, count: n)
            if let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
               let magic = obj["magic"] as? String, magic == "ONEGLASS_V2" {
                onBeaconReceived?(obj, senderIP)
            }
        }
    }
}
