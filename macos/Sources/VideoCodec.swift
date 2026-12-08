import Foundation
import CoreMedia
import CoreVideo
import VideoToolbox
import AVFoundation

final class HardwareH264Encoder {
    private var session: VTCompressionSession?
    private let queue = DispatchQueue(label: "com.oneglass.h264.enc", qos: .userInteractive)
    private let stateLock = NSLock()
    private var inFlightCount: Int = 0
    private var lastForcedIdrNs: UInt64 = 0
    private var forceNextIDR = true
    private var width: Int32 = 0
    private var height: Int32 = 0
    private var fps: Int32 = 60
    private var targetBitrateBps: Int32 = 35_000_000
    private var currentBitrateBps: Int32 = 35_000_000
    private var lastCongestionNs: UInt64 = 0
    var onEncodedAnnexB: ((Data, Bool) -> Void)?

    private static func applyBitrateProperties(_ s: VTCompressionSession, bps: Int32) {
        VTSessionSetProperty(s, key: kVTCompressionPropertyKey_AverageBitRate, value: bps as CFNumber)
        let bytesPerSec = max(600_000, Int(Double(bps) * 0.125 * 1.15))
        let dataLimit = [bytesPerSec, 1] as [NSNumber]
        VTSessionSetProperty(s, key: kVTCompressionPropertyKey_DataRateLimits, value: dataLimit as CFArray)
    }

    func configure(width: Int, height: Int, fps: Int, bitrateMbps: Int) {
        queue.sync {
            let w = Int32(max(640, width & ~1))
            let h = Int32(max(360, height & ~1))
            let f = Int32(max(15, min(120, fps)))
            // Cap effective H.264 stream target by resolution while giving 2K/4K high-bitrate modes plenty of headroom for crisp text
            let maxSensibleMbps: Int
            if w >= 3200 {
                maxSensibleMbps = min(bitrateMbps, 85)
            } else if w >= 2200 {
                maxSensibleMbps = min(bitrateMbps, 55)
            } else {
                maxSensibleMbps = min(bitrateMbps, 30)
            }
            let br = Int32(max(6, maxSensibleMbps) * 1_000_000)
            let qualityScalar: Double = bitrateMbps >= 60 ? 0.92 : (bitrateMbps >= 35 ? 0.85 : 0.78)
            let maxFrameQP: Int = bitrateMbps >= 100 ? 18 : (bitrateMbps >= 60 ? 22 : (bitrateMbps >= 35 ? 26 : 32))

            if let existing = session, w == self.width, h == self.height {
                self.fps = f
                self.targetBitrateBps = br
                self.currentBitrateBps = br
                Self.applyBitrateProperties(existing, bps: br)
                VTSessionSetProperty(existing, key: kVTCompressionPropertyKey_Quality, value: qualityScalar as CFNumber)
                VTSessionSetProperty(existing, key: kVTCompressionPropertyKey_MaxAllowedFrameQP, value: maxFrameQP as CFNumber)
                VTSessionSetProperty(existing, key: kVTCompressionPropertyKey_ExpectedFrameRate, value: f as CFNumber)
                return
            }

            teardownLocked()
            self.width = w
            self.height = h
            self.fps = f
            self.targetBitrateBps = br
            self.currentBitrateBps = br
            self.forceNextIDR = true

            let spec: [CFString: Any] = [
                kVTVideoEncoderSpecification_EnableLowLatencyRateControl: true
            ]
            var newSession: VTCompressionSession?
            let status = VTCompressionSessionCreate(
                allocator: kCFAllocatorDefault,
                width: w,
                height: h,
                codecType: kCMVideoCodecType_H264,
                encoderSpecification: spec as CFDictionary,
                imageBufferAttributes: nil,
                compressedDataAllocator: nil,
                outputCallback: nil,
                refcon: nil,
                compressionSessionOut: &newSession
            )
            guard status == noErr, let s = newSession else { return }

            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_RealTime, value: kCFBooleanTrue)
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_AllowFrameReordering, value: kCFBooleanFalse)
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_ProfileLevel, value: kVTProfileLevel_H264_High_AutoLevel)
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_ColorPrimaries, value: kCVImageBufferColorPrimaries_ITU_R_709_2)
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_TransferFunction, value: kCVImageBufferTransferFunction_ITU_R_709_2)
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_YCbCrMatrix, value: kCVImageBufferYCbCrMatrix_ITU_R_709_2)
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_Quality, value: qualityScalar as CFNumber)
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_MaxAllowedFrameQP, value: maxFrameQP as CFNumber)
            Self.applyBitrateProperties(s, bps: br)
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_ExpectedFrameRate, value: f as CFNumber)
            // Use a 10-second periodic GOP over reliable transport so 1Hz IDR spikes never stall Wi-Fi; on-demand IDR handles any drops immediately
            let gopFrames = f * 10
            let gopSeconds: Double = 10.0
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_MaxKeyFrameInterval, value: gopFrames as CFNumber)
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration, value: gopSeconds as CFNumber)
            VTCompressionSessionPrepareToEncodeFrames(s)
            self.session = s
        }
    }

    func requestKeyframe(congested: Bool = false) {
        let nowNs = DispatchTime.now().uptimeNanoseconds
        stateLock.lock()
        // Throttle forced IDR requests to at most once per 350ms to prevent IDR congestion storms
        let allowForce = (nowNs &- lastForcedIdrNs) >= 350_000_000
        if allowForce {
            lastForcedIdrNs = nowNs
        }
        stateLock.unlock()

        queue.async { [weak self] in
            guard let self = self else { return }
            if allowForce {
                self.forceNextIDR = true
            }
            if congested, let s = self.session {
                self.lastCongestionNs = nowNs
                let floorBps: Int32 = (self.width >= 3200) ? 18_000_000 : 10_000_000
                let steppedDown = max(floorBps, Int32(Double(self.currentBitrateBps) * 0.70))
                if steppedDown < self.currentBitrateBps {
                    self.currentBitrateBps = steppedDown
                    Self.applyBitrateProperties(s, bps: steppedDown)
                }
            }
        }
    }

    func encode(pixelBuffer: CVImageBuffer, pts: CMTime) {
        stateLock.lock()
        // Never queue >2 buffers in VideoToolbox so SCStream's IOSurface pool is never starved
        if inFlightCount >= 2 {
            stateLock.unlock()
            return
        }
        inFlightCount += 1
        stateLock.unlock()

        queue.async { [weak self] in
            guard let self = self, let s = self.session else {
                self?.stateLock.lock()
                if let c = self?.inFlightCount, c > 0 { self?.inFlightCount = c - 1 }
                self?.stateLock.unlock()
                return
            }

            // Smoothly recover bitrate after 2.5s of congestion-free streaming
            let nowNs = DispatchTime.now().uptimeNanoseconds
            if self.currentBitrateBps < self.targetBitrateBps && (nowNs &- self.lastCongestionNs) >= 2_500_000_000 {
                self.lastCongestionNs = nowNs
                let nextBps = min(self.targetBitrateBps, Int32(Double(self.currentBitrateBps) * 1.25))
                self.currentBitrateBps = nextBps
                Self.applyBitrateProperties(s, bps: nextBps)
            }

            var props: [CFString: Any]? = nil
            if self.forceNextIDR {
                props = [kVTEncodeFrameOptionKey_ForceKeyFrame: true]
                self.forceNextIDR = false
            }
            var flagsOut = VTEncodeInfoFlags()
            let encodeStatus = VTCompressionSessionEncodeFrame(
                s,
                imageBuffer: pixelBuffer,
                presentationTimeStamp: pts,
                duration: .invalid,
                frameProperties: props as CFDictionary?,
                infoFlagsOut: &flagsOut
            ) { [weak self] status, _, sampleBuffer in
                if let self = self {
                    self.stateLock.lock()
                    self.inFlightCount = max(0, self.inFlightCount - 1)
                    self.stateLock.unlock()
                    if status == noErr, let sb = sampleBuffer, let (annexB, isKey) = Self.sampleBufferToAnnexB(sb) {
                        self.onEncodedAnnexB?(annexB, isKey)
                    }
                }
            }
            if encodeStatus != noErr {
                self.stateLock.lock()
                self.inFlightCount = max(0, self.inFlightCount - 1)
                self.stateLock.unlock()
            }
        }
    }

    func stop() {
        queue.sync { teardownLocked() }
    }

    private func teardownLocked() {
        if let s = session {
            VTCompressionSessionInvalidate(s)
            session = nil
        }
    }

    private static func sampleBufferToAnnexB(_ sb: CMSampleBuffer) -> (Data, Bool)? {
        guard let dataBuf = CMSampleBufferGetDataBuffer(sb) else { return nil }
        var isKey = true
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[CFString: Any]],
           let first = attachments.first,
           let notSync = first[kCMSampleAttachmentKey_NotSync] as? Bool, notSync {
            isKey = false
        }

        let startCode: [UInt8] = [0x00, 0x00, 0x00, 0x01]
        var out = Data()

        if isKey, let fmt = CMSampleBufferGetFormatDescription(sb) {
            var spsPtr: UnsafePointer<UInt8>?
            var spsLen = 0
            var ppsPtr: UnsafePointer<UInt8>?
            var ppsLen = 0
            if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fmt, parameterSetIndex: 0, parameterSetPointerOut: &spsPtr, parameterSetSizeOut: &spsLen, parameterSetCountOut: nil, nalUnitHeaderLengthOut: nil) == noErr,
               let sp = spsPtr, spsLen > 0 {
                out.append(contentsOf: startCode)
                out.append(sp, count: spsLen)
            }
            if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fmt, parameterSetIndex: 1, parameterSetPointerOut: &ppsPtr, parameterSetSizeOut: &ppsLen, parameterSetCountOut: nil, nalUnitHeaderLengthOut: nil) == noErr,
               let pp = ppsPtr, ppsLen > 0 {
                out.append(contentsOf: startCode)
                out.append(pp, count: ppsLen)
            }
        }

        var totalLen = 0
        var rawPtr: UnsafeMutablePointer<Int8>?
        guard CMBlockBufferGetDataPointer(dataBuf, atOffset: 0, lengthAtOffsetOut: nil, totalLengthOut: &totalLen, dataPointerOut: &rawPtr) == kCMBlockBufferNoErr,
              let base = rawPtr, totalLen > 4 else { return nil }

        let bytes = UnsafeRawPointer(base).assumingMemoryBound(to: UInt8.self)
        var offset = 0
        while offset + 4 <= totalLen {
            let naluLen = Int(UInt32(bytes[offset]) << 24 | UInt32(bytes[offset + 1]) << 16 | UInt32(bytes[offset + 2]) << 8 | UInt32(bytes[offset + 3]))
            offset += 4
            if naluLen <= 0 || offset + naluLen > totalLen { break }
            out.append(contentsOf: startCode)
            out.append(bytes + offset, count: naluLen)
            offset += naluLen
        }
        return out.isEmpty ? nil : (out, isKey)
    }
}
