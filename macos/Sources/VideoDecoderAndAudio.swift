import Foundation
import CoreMedia
import AVFoundation
import QuartzCore

final class AnnexBSampleLayerRenderer {
    private var backingLayer: AVSampleBufferDisplayLayer?
    private weak var containerLayer: CALayer?
    private var containerBounds: CGRect = .zero
    private var formatDesc: CMVideoFormatDescription?
    private var lastSPS: Data?
    private var lastPPS: Data?
    private(set) var decodedWidth: Int = 0
    private(set) var decodedHeight: Int = 0
    private(set) var fillScreen: Bool = false

    init() {}

    @discardableResult
    private func ensureLayerOnMain() -> AVSampleBufferDisplayLayer {
        if let existing = backingLayer {
            if existing.superlayer !== containerLayer, let host = containerLayer {
                host.addSublayer(existing)
                existing.frame = containerBounds
            }
            return existing
        }
        let layer = AVSampleBufferDisplayLayer()
        layer.videoGravity = fillScreen ? .resize : .resizeAspect
        layer.backgroundColor = CGColor(gray: 0, alpha: 1)
        layer.frame = containerBounds
        if let host = containerLayer {
            host.addSublayer(layer)
        }
        backingLayer = layer
        return layer
    }

    func attach(to superlayer: CALayer, bounds: CGRect) {
        containerLayer = superlayer
        containerBounds = bounds
        _ = ensureLayerOnMain()
    }

    func updateFrame(_ bounds: CGRect) {
        containerBounds = bounds
        backingLayer?.frame = bounds
    }

    func setScaleFitActual(_ fill: Bool) {
        fillScreen = fill
        DispatchQueue.main.async { [weak self] in
            self?.backingLayer?.videoGravity = fill ? .resize : .resizeAspect
        }
    }

    func renderAnnexBFrame(_ annexB: Data) {
        let nalus = Self.splitAnnexBNALUs(annexB)
        if nalus.isEmpty { return }

        var avccPayload = Data()
        var updatedParams = false

        for nalu in nalus {
            guard let first = nalu.first else { continue }
            let nalType = first & 0x1F
            if nalType == 7 {
                if lastSPS != nalu {
                    lastSPS = nalu
                    updatedParams = true
                }
            } else if nalType == 8 {
                if lastPPS != nalu {
                    lastPPS = nalu
                    updatedParams = true
                }
            } else if nalType == 1 || nalType == 5 {
                var lenBE = UInt32(nalu.count).bigEndian
                withUnsafeBytes(of: &lenBE) { avccPayload.append(contentsOf: $0) }
                avccPayload.append(nalu)
            }
        }

        if updatedParams, let sps = lastSPS, let pps = lastPPS {
            sps.withUnsafeBytes { spsRaw in
                pps.withUnsafeBytes { ppsRaw in
                    guard let spsBase = spsRaw.baseAddress?.assumingMemoryBound(to: UInt8.self),
                          let ppsBase = ppsRaw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return }
                    let ptrs: [UnsafePointer<UInt8>] = [spsBase, ppsBase]
                    let sizes: [Int] = [sps.count, pps.count]
                    var desc: CMFormatDescription?
                    if CMVideoFormatDescriptionCreateFromH264ParameterSets(
                        allocator: kCFAllocatorDefault,
                        parameterSetCount: 2,
                        parameterSetPointers: ptrs,
                        parameterSetSizes: sizes,
                        nalUnitHeaderLength: 4,
                        formatDescriptionOut: &desc
                    ) == noErr, let validDesc = desc {
                        self.formatDesc = validDesc
                        let pres = CMVideoFormatDescriptionGetPresentationDimensions(
                            validDesc,
                            usePixelAspectRatio: true,
                            useCleanAperture: true
                        )
                        if pres.width > 1 && pres.height > 1 {
                            self.decodedWidth = Int(pres.width.rounded())
                            self.decodedHeight = Int(pres.height.rounded())
                        } else {
                            let dims = CMVideoFormatDescriptionGetDimensions(validDesc)
                            self.decodedWidth = Int(dims.width)
                            self.decodedHeight = Int(dims.height)
                        }
                    }
                }
            }
        }

        guard !avccPayload.isEmpty, let fmt = formatDesc else { return }

        var blockBuf: CMBlockBuffer?
        let payloadLen = avccPayload.count
        guard CMBlockBufferCreateWithMemoryBlock(
            allocator: kCFAllocatorDefault,
            memoryBlock: nil,
            blockLength: payloadLen,
            blockAllocator: kCFAllocatorDefault,
            customBlockSource: nil,
            offsetToData: 0,
            dataLength: payloadLen,
            flags: 0,
            blockBufferOut: &blockBuf
        ) == kCMBlockBufferNoErr, let bb = blockBuf else { return }

        avccPayload.withUnsafeBytes { raw in
            if let base = raw.baseAddress {
                _ = CMBlockBufferReplaceDataBytes(with: base, blockBuffer: bb, offsetIntoDestination: 0, dataLength: payloadLen)
            }
        }

        var sampleBuf: CMSampleBuffer?
        let sampleSize = [payloadLen]
        guard CMSampleBufferCreateReady(
            allocator: kCFAllocatorDefault,
            dataBuffer: bb,
            formatDescription: fmt,
            sampleCount: 1,
            sampleTimingEntryCount: 0,
            sampleTimingArray: nil,
            sampleSizeEntryCount: 1,
            sampleSizeArray: sampleSize,
            sampleBufferOut: &sampleBuf
        ) == noErr, let sb = sampleBuf else { return }

        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: true) {
            let dict = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFMutableDictionary.self)
            CFDictionarySetValue(
                dict,
                Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
                Unmanaged.passUnretained(kCFBooleanTrue).toOpaque()
            )
        }

        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            let layer = self.ensureLayerOnMain()
            if layer.status == .failed {
                layer.flush()
            }
            layer.enqueue(sb)
        }
    }

    func flush() {
        DispatchQueue.main.async { [weak self] in
            self?.backingLayer?.flushAndRemoveImage()
        }
    }

    func teardown() {
        formatDesc = nil
        lastSPS = nil
        lastPPS = nil
        DispatchQueue.main.async { [weak self] in
            guard let self = self, let layer = self.backingLayer else { return }
            layer.flushAndRemoveImage()
            layer.removeFromSuperlayer()
            self.backingLayer = nil
        }
    }

    static func splitAnnexBNALUs(_ data: Data) -> [Data] {
        var result: [Data] = []
        let count = data.count
        if count < 4 { return result }

        data.withUnsafeBytes { raw in
            guard let bytes = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return }
            var starts: [(Int, Int)] = []
            var i = 0
            while i + 3 < count {
                if bytes[i] == 0 && bytes[i + 1] == 0 {
                    if bytes[i + 2] == 1 {
                        starts.append((i, 3))
                        i += 3
                        continue
                    } else if i + 3 < count && bytes[i + 2] == 0 && bytes[i + 3] == 1 {
                        starts.append((i, 4))
                        i += 4
                        continue
                    }
                }
                i += 1
            }
            for idx in 0..<starts.count {
                let payloadStart = starts[idx].0 + starts[idx].1
                let payloadEnd = (idx + 1 < starts.count) ? starts[idx + 1].0 : count
                if payloadEnd > payloadStart {
                    result.append(Data(bytes: bytes + payloadStart, count: payloadEnd - payloadStart))
                }
            }
        }
        return result
    }
}

final class PcmStreamPlayer {
    private let engine = AVAudioEngine()
    private var sourceNode: AVAudioSourceNode?
    private let lock = NSLock()
    private var ringL: [Float] = Array(repeating: 0, count: 16384)
    private var ringR: [Float] = Array(repeating: 0, count: 16384)
    private var readPos: Int = 0
    private var writePos: Int = 0
    private var count: Int = 0
    private var cushioned: Bool = false

    var muted: Bool = true {
        didSet {
            if muted {
                lock.lock()
                readPos = 0
                writePos = 0
                count = 0
                cushioned = false
                lock.unlock()
            }
        }
    }

    init() {
        guard let fmt = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 2) else { return }
        let node = AVAudioSourceNode(format: fmt) { [weak self] _, _, frameCount, audioBufferList -> OSStatus in
            let abl = UnsafeMutableAudioBufferListPointer(audioBufferList)
            let n = Int(frameCount)
            guard let self = self, !self.muted, abl.count >= 2,
                  let outL = abl[0].mData?.assumingMemoryBound(to: Float.self),
                  let outR = abl[1].mData?.assumingMemoryBound(to: Float.self) else {
                for buf in abl {
                    if let p = buf.mData { memset(p, 0, Int(buf.mDataByteSize)) }
                }
                return noErr
            }

            self.lock.lock()
            if !self.cushioned {
                if self.count >= 1440 {
                    self.cushioned = true
                } else {
                    self.lock.unlock()
                    memset(outL, 0, n * MemoryLayout<Float>.size)
                    memset(outR, 0, n * MemoryLayout<Float>.size)
                    return noErr
                }
            }

            let avail = min(n, self.count)
            let cap = self.ringL.count
            for i in 0..<avail {
                let idx = (self.readPos + i) % cap
                outL[i] = self.ringL[idx]
                outR[i] = self.ringR[idx]
            }
            self.readPos = (self.readPos + avail) % cap
            self.count -= avail
            if self.count == 0 {
                self.cushioned = false
            }
            self.lock.unlock()

            if avail < n {
                for i in avail..<n {
                    outL[i] = 0
                    outR[i] = 0
                }
            }
            return noErr
        }
        self.sourceNode = node
        engine.attach(node)
        engine.connect(node, to: engine.mainMixerNode, format: fmt)
    }

    func enqueueStereoInt16(_ payload: Data, frames: Int, sampleRate: Int) {
        if muted || frames <= 0 || payload.count < frames * 4 { return }
        if !engine.isRunning {
            try? engine.start()
        }

        let effSrc = sampleRate >= 8000 ? sampleRate : 48_000
        payload.withUnsafeBytes { raw in
            guard let samples = raw.baseAddress?.assumingMemoryBound(to: Int16.self) else { return }
            lock.lock()
            let cap = ringL.count
            let outFrames = (effSrc == 48_000) ? frames : max(1, (frames * 48_000) / effSrc)
            if count + outFrames > 9600 {
                let dropN = max(0, (count + outFrames) - 3200)
                readPos = (readPos + dropN) % cap
                count = max(0, count - dropN)
            }
            if effSrc == 48_000 {
                for i in 0..<frames {
                    let l = max(-1.0, min(1.0, Float(Int16(littleEndian: samples[i * 2])) / 32768.0))
                    let r = max(-1.0, min(1.0, Float(Int16(littleEndian: samples[i * 2 + 1])) / 32768.0))
                    ringL[writePos] = l
                    ringR[writePos] = r
                    writePos = (writePos + 1) % cap
                    if count < cap { count += 1 }
                }
            } else {
                let step = Double(effSrc) / 48_000.0
                for o in 0..<outFrames {
                    let pos = Double(o) * step
                    let idx0 = min(frames - 1, Int(pos))
                    let idx1 = min(frames - 1, idx0 + 1)
                    let frac = Float(pos - Double(idx0))
                    let l0 = Float(Int16(littleEndian: samples[idx0 * 2])) / 32768.0
                    let r0 = Float(Int16(littleEndian: samples[idx0 * 2 + 1])) / 32768.0
                    let l1 = Float(Int16(littleEndian: samples[idx1 * 2])) / 32768.0
                    let r1 = Float(Int16(littleEndian: samples[idx1 * 2 + 1])) / 32768.0
                    ringL[writePos] = max(-1.0, min(1.0, l0 + (l1 - l0) * frac))
                    ringR[writePos] = max(-1.0, min(1.0, r0 + (r1 - r0) * frac))
                    writePos = (writePos + 1) % cap
                    if count < cap { count += 1 }
                }
            }
            lock.unlock()
        }
    }

    func stop() {
        if engine.isRunning {
            engine.stop()
        }
        lock.lock()
        readPos = 0
        writePos = 0
        count = 0
        cushioned = false
        lock.unlock()
    }
}
