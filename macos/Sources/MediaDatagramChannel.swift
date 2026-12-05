import Foundation
import Darwin

final class MediaDatagramChannel {
    static let maxPayloadBytes = 1360
    private var sockFD: Int32 = -1
    private let sendLock = NSLock()
    private var running = false

    private var videoFrameSeq: UInt32 = 1
    private var audioPacketSeq: UInt32 = 1
    private var pointerMoveSeq: UInt32 = 1

    private struct PartialFrame {
        var frameSeq: UInt32
        var total: Int
        var isKey: Bool
        var receivedCount: Int
        var chunks: [Data?]
        var createdAt: UInt64
    }

    private var partials: [UInt32: PartialFrame] = [:]
    private var lastCompletedFrame: [UInt32: UInt32] = [:]
    private var lastPointerSeq: [UInt32: UInt32] = [:]

    var onVideoFrame: ((UInt32, Data, Bool, Int) -> Void)?
    var onNeedKeyframe: ((UInt32) -> Void)?
    var onAudioPacket: ((UInt32, Data, Int, Int) -> Void)?
    var onPointerMove: ((UInt32, Bool, Double, Double) -> Void)?

    private(set) var boundPort: UInt16 = 42891

    func start(preferredPort: UInt16 = 42891) {
        if running { return }
        let fd = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP)
        guard fd >= 0 else { return }

        var yes: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &yes, socklen_t(MemoryLayout<Int32>.size))
        var bufSize: Int32 = 4 * 1024 * 1024
        setsockopt(fd, SOL_SOCKET, SO_RCVBUF, &bufSize, socklen_t(MemoryLayout<Int32>.size))
        setsockopt(fd, SOL_SOCKET, SO_SNDBUF, &bufSize, socklen_t(MemoryLayout<Int32>.size))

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
        if !bound {
            close(fd)
            return
        }

        var actualAddr = sockaddr_in()
        var addrLen = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &actualAddr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                getsockname(fd, $0, &addrLen)
            }
        }
        self.boundPort = UInt16(bigEndian: actualAddr.sin_port)
        self.sockFD = fd
        self.running = true

        DispatchQueue(label: "com.oneglass.media.udp", qos: .userInteractive).async { [weak self] in
            self?.receiveLoop(fd: fd)
        }
    }

    func stop() {
        running = false
        if sockFD >= 0 {
            close(sockFD)
            sockFD = -1
        }
    }

    func sendVideoAnnexB(sessionHash: UInt32, annexB: Data, isKeyframe: Bool, toIP: String, toPort: UInt16) {
        guard sockFD >= 0, !annexB.isEmpty else { return }
        var dest = makeSockAddr(ip: toIP, port: toPort)
        sendLock.lock()
        let fSeq = videoFrameSeq
        videoFrameSeq &+= 1
        sendLock.unlock()

        let totalBytes = annexB.count
        let fragTotal = max(1, (totalBytes + Self.maxPayloadBytes - 1) / Self.maxPayloadBytes)
        if fragTotal > 2048 { return }

        annexB.withUnsafeBytes { raw in
            guard let base = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return }
            var pkt = [UInt8](repeating: 0, count: 16 + Self.maxPayloadBytes)
            pkt[0] = 0x4F // 'O'
            pkt[1] = 0x47 // 'G'
            pkt[2] = 0x01 // Video

            writeU32LE(&pkt, offset: 4, value: sessionHash)
            writeU32LE(&pkt, offset: 8, value: fSeq)
            writeU16LE(&pkt, offset: 14, value: UInt16(fragTotal))

            for idx in 0..<fragTotal {
                let start = idx * Self.maxPayloadBytes
                let take = min(Self.maxPayloadBytes, totalBytes - start)
                var flags: UInt8 = isKeyframe ? 0x01 : 0x00
                if idx == fragTotal - 1 { flags |= 0x02 }
                pkt[3] = flags
                writeU16LE(&pkt, offset: 12, value: UInt16(idx))
                memcpy(&pkt[16], base + start, take)

                _ = pkt.withUnsafeBytes { pktRaw in
                    withUnsafePointer(to: &dest) { dPtr in
                        dPtr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sa in
                            sendto(sockFD, pktRaw.baseAddress, 16 + take, 0, sa, socklen_t(MemoryLayout<sockaddr_in>.size))
                        }
                    }
                }
            }
        }
    }

    func sendAudioStereoInt16(sessionHash: UInt32, pcmPtr: UnsafePointer<Int16>, stereoFrames: Int, sampleRate: Int, toIP: String, toPort: UInt16) {
        guard sockFD >= 0, stereoFrames > 0, stereoFrames <= 340 else { return }
        var dest = makeSockAddr(ip: toIP, port: toPort)
        sendLock.lock()
        let seq = audioPacketSeq
        audioPacketSeq &+= 1
        sendLock.unlock()

        let byteLen = stereoFrames * 4
        var pkt = [UInt8](repeating: 0, count: 16 + byteLen)
        pkt[0] = 0x4F
        pkt[1] = 0x47
        pkt[2] = 0x02
        pkt[3] = 2
        writeU32LE(&pkt, offset: 4, value: sessionHash)
        writeU32LE(&pkt, offset: 8, value: seq)
        writeU16LE(&pkt, offset: 12, value: UInt16(max(80, sampleRate / 100)))
        writeU16LE(&pkt, offset: 14, value: UInt16(stereoFrames))
        memcpy(&pkt[16], pcmPtr, byteLen)

        _ = pkt.withUnsafeBytes { pktRaw in
            withUnsafePointer(to: &dest) { dPtr in
                dPtr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sa in
                    sendto(sockFD, pktRaw.baseAddress, 16 + byteLen, 0, sa, socklen_t(MemoryLayout<sockaddr_in>.size))
                }
            }
        }
    }

    func sendPointerMove(sessionHash: UInt32, isVirtual: Bool, nx: Double, ny: Double, toIP: String, toPort: UInt16) {
        guard sockFD >= 0 else { return }
        var dest = makeSockAddr(ip: toIP, port: toPort)
        sendLock.lock()
        let seq = pointerMoveSeq
        pointerMoveSeq &+= 1
        sendLock.unlock()

        let clampedX = UInt16(max(0.0, min(1.0, nx)) * 65535.0)
        let clampedY = UInt16(max(0.0, min(1.0, ny)) * 65535.0)

        var pkt = [UInt8](repeating: 0, count: 16)
        pkt[0] = 0x4F
        pkt[1] = 0x47
        pkt[2] = 0x03
        pkt[3] = isVirtual ? 1 : 0
        writeU32LE(&pkt, offset: 4, value: sessionHash)
        writeU32LE(&pkt, offset: 8, value: seq)
        writeU16LE(&pkt, offset: 12, value: clampedX)
        writeU16LE(&pkt, offset: 14, value: clampedY)

        _ = pkt.withUnsafeBytes { pktRaw in
            withUnsafePointer(to: &dest) { dPtr in
                dPtr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sa in
                    sendto(sockFD, pktRaw.baseAddress, 16, 0, sa, socklen_t(MemoryLayout<sockaddr_in>.size))
                }
            }
        }
    }

    func sendPunch(toIP: String, toPort: UInt16) {
        guard sockFD >= 0 else { return }
        var dest = makeSockAddr(ip: toIP, port: toPort)
        var pkt = [UInt8](repeating: 0, count: 16)
        pkt[0] = 0x4F
        pkt[1] = 0x47
        pkt[2] = 0x00
        for _ in 0..<2 {
            _ = pkt.withUnsafeBytes { pktRaw in
                withUnsafePointer(to: &dest) { dPtr in
                    dPtr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sa in
                        sendto(sockFD, pktRaw.baseAddress, 16, 0, sa, socklen_t(MemoryLayout<sockaddr_in>.size))
                    }
                }
            }
        }
    }

    private func receiveLoop(fd: Int32) {
        var buf = [UInt8](repeating: 0, count: 2048)
        while running {
            let n = recv(fd, &buf, buf.count, 0)
            if n < 16 {
                if n <= 0 { break }
                continue
            }
            guard buf[0] == 0x4F, buf[1] == 0x47 else { continue }
            let pktType = buf[2]
            let flags = buf[3]
            let sHash = readU32LE(buf, offset: 4)
            let seq = readU32LE(buf, offset: 8)
            let argA = readU16LE(buf, offset: 12)
            let argB = readU16LE(buf, offset: 14)

            if pktType == 0x03 {
                if let last = lastPointerSeq[sHash], seq <= last && (last - seq) < 100_000 {
                    continue
                }
                lastPointerSeq[sHash] = seq
                let nx = Double(argA) / 65535.0
                let ny = Double(argB) / 65535.0
                onPointerMove?(sHash, (flags & 0x01) != 0, nx, ny)
            } else if pktType == 0x02 && n > 16 {
                let payload = Data(bytes: &buf[16], count: n - 16)
                onAudioPacket?(sHash, payload, Int(argB), Int(argA) * 100)
            } else if pktType == 0x01 && n > 16 {
                let fragIdx = Int(argA)
                let fragTotal = Int(argB)
                guard fragTotal > 0, fragIdx < fragTotal else { continue }
                let isKey = (flags & 0x01) != 0
                let slice = Data(bytes: &buf[16], count: n - 16)

                if fragTotal == 1 {
                    checkFrameContinuity(sessionHash: sHash, frameSeq: seq, isKey: isKey)
                    lastCompletedFrame[sHash] = seq
                    onVideoFrame?(sHash, slice, isKey, slice.count)
                    continue
                }

                var pf = partials[sHash]
                if pf == nil || pf!.frameSeq != seq {
                    if let prev = pf, prev.receivedCount < prev.total {
                        onNeedKeyframe?(sHash)
                    }
                    pf = PartialFrame(
                        frameSeq: seq,
                        total: fragTotal,
                        isKey: isKey,
                        receivedCount: 0,
                        chunks: Array(repeating: nil, count: fragTotal),
                        createdAt: DispatchTime.now().uptimeNanoseconds
                    )
                }
                if pf!.chunks[fragIdx] == nil {
                    pf!.chunks[fragIdx] = slice
                    pf!.receivedCount += 1
                }
                if pf!.receivedCount == pf!.total {
                    var full = Data()
                    for ch in pf!.chunks {
                        if let c = ch { full.append(c) }
                    }
                    partials.removeValue(forKey: sHash)
                    checkFrameContinuity(sessionHash: sHash, frameSeq: seq, isKey: isKey)
                    lastCompletedFrame[sHash] = seq
                    onVideoFrame?(sHash, full, isKey, full.count)
                } else {
                    partials[sHash] = pf
                }
            }
        }
    }

    private func checkFrameContinuity(sessionHash: UInt32, frameSeq: UInt32, isKey: Bool) {
        if let prev = lastCompletedFrame[sessionHash], frameSeq != prev &+ 1, !isKey {
            onNeedKeyframe?(sessionHash)
        }
    }

    private func makeSockAddr(ip: String, port: UInt16) -> sockaddr_in {
        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = port.bigEndian
        inet_pton(AF_INET, ip, &addr.sin_addr)
        return addr
    }

    private func writeU16LE(_ b: inout [UInt8], offset: Int, value: UInt16) {
        b[offset] = UInt8(truncatingIfNeeded: value)
        b[offset + 1] = UInt8(truncatingIfNeeded: value >> 8)
    }

    private func writeU32LE(_ b: inout [UInt8], offset: Int, value: UInt32) {
        b[offset] = UInt8(truncatingIfNeeded: value)
        b[offset + 1] = UInt8(truncatingIfNeeded: value >> 8)
        b[offset + 2] = UInt8(truncatingIfNeeded: value >> 16)
        b[offset + 3] = UInt8(truncatingIfNeeded: value >> 24)
    }

    private func readU16LE(_ b: [UInt8], offset: Int) -> UInt16 {
        UInt16(b[offset]) | (UInt16(b[offset + 1]) << 8)
    }

    private func readU32LE(_ b: [UInt8], offset: Int) -> UInt32 {
        UInt32(b[offset]) | (UInt32(b[offset + 1]) << 8) | (UInt32(b[offset + 2]) << 16) | (UInt32(b[offset + 3]) << 24)
    }
}
