import Foundation
import CoreMedia
import AVFoundation
import QuartzCore

final class AnnexBSampleLayerRenderer {
    let displayLayer: AVSampleBufferDisplayLayer
    private var formatDesc: CMVideoFormatDescription?
    private var lastSPS: Data?
    private var lastPPS: Data?
    private(set) var decodedWidth: Int = 0
    private(set) var decodedHeight: Int = 0

    init() {
        let layer = AVSampleBufferDisplayLayer()
        layer.videoGravity = .resizeAspect
        layer.backgroundColor = CGColor(gray: 0, alpha: 1)
        self.displayLayer = layer
    }

    func setScaleFitActual(_ actual: Bool) {
        DispatchQueue.main.async { [weak self] in
            self?.displayLayer.videoGravity = actual ? .resize : .resizeAspect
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
                        let dims = CMVideoFormatDescriptionGetDimensions(validDesc)
                        self.decodedWidth = Int(dims.width)
                        self.decodedHeight = Int(dims.height)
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
            guard let layer = self?.displayLayer else { return }
            if layer.status == .failed {
                layer.flush()
            }
            layer.enqueue(sb)
        }
    }

    func flush() {
        DispatchQueue.main.async { [weak self] in
            self?.displayLayer.flushAndRemoveImage()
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
    private let playerNode = AVAudioPlayerNode()
    private var audioFormat: AVAudioFormat?
    private var queuedBuffers = 0
    private let lock = NSLock()
    var muted: Bool = false

    init() {
        if let fmt = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 2) {
            self.audioFormat = fmt
            engine.attach(playerNode)
            engine.connect(playerNode, to: engine.mainMixerNode, format: fmt)
        }
    }

    func enqueueStereoInt16(_ payload: Data, frames: Int, sampleRate: Int) {
        if muted || frames <= 0 || payload.count < frames * 4 { return }
        guard let fmt = audioFormat else { return }

        lock.lock()
        let backlog = queuedBuffers
        lock.unlock()
        if backlog > 8 { return }

        if !engine.isRunning {
            try? engine.start()
        }
        if !playerNode.isPlaying {
            playerNode.play()
        }

        guard let pcmBuf = AVAudioPCMBuffer(pcmFormat: fmt, frameCapacity: AVAudioFrameCount(frames)),
              let chData = pcmBuf.floatChannelData else { return }
        pcmBuf.frameLength = AVAudioFrameCount(frames)

        let left = chData[0]
        let right = chData[1]
        payload.withUnsafeBytes { raw in
            guard let samples = raw.baseAddress?.assumingMemoryBound(to: Int16.self) else { return }
            for i in 0..<frames {
                left[i] = Float(Int16(littleEndian: samples[i * 2])) / 32768.0
                right[i] = Float(Int16(littleEndian: samples[i * 2 + 1])) / 32768.0
            }
        }

        lock.lock()
        queuedBuffers += 1
        lock.unlock()

        playerNode.scheduleBuffer(pcmBuf) { [weak self] in
            guard let self = self else { return }
            self.lock.lock()
            self.queuedBuffers = max(0, self.queuedBuffers - 1)
            self.lock.unlock()
        }
    }

    func stop() {
        playerNode.stop()
        if engine.isRunning {
            engine.stop()
        }
        lock.lock()
        queuedBuffers = 0
        lock.unlock()
    }
}
