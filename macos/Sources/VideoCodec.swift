import Foundation
import CoreMedia
import CoreVideo
import VideoToolbox
import AVFoundation

final class HardwareH264Encoder {
    private var session: VTCompressionSession?
    private let queue = DispatchQueue(label: "com.oneglass.h264.enc", qos: .userInteractive)
    private var forceNextIDR = true
    private var width: Int32 = 0
    private var height: Int32 = 0
    private var fps: Int32 = 60
    private var bitrateBps: Int32 = 35_000_000
    var onEncodedAnnexB: ((Data, Bool) -> Void)?

    func configure(width: Int, height: Int, fps: Int, bitrateMbps: Int) {
        queue.sync {
            let w = Int32(max(640, width & ~1))
            let h = Int32(max(360, height & ~1))
            let f = Int32(max(15, min(120, fps)))
            let br = Int32(max(5, min(150, bitrateMbps)) * 1_000_000)

            if let existing = session, w == self.width, h == self.height {
                self.fps = f
                self.bitrateBps = br
                VTSessionSetProperty(existing, key: kVTCompressionPropertyKey_AverageBitRate, value: br as CFNumber)
                VTSessionSetProperty(existing, key: kVTCompressionPropertyKey_ExpectedFrameRate, value: f as CFNumber)
                return
            }

            teardownLocked()
            self.width = w
            self.height = h
            self.fps = f
            self.bitrateBps = br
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
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_AverageBitRate, value: br as CFNumber)
            let dataLimit = [Int(br) / 6, 1] as [NSNumber]
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_DataRateLimits, value: dataLimit as CFArray)
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_ExpectedFrameRate, value: f as CFNumber)
            VTSessionSetProperty(s, key: kVTCompressionPropertyKey_MaxKeyFrameInterval, value: f as CFNumber)
            VTCompressionSessionPrepareToEncodeFrames(s)
            self.session = s
        }
    }

    func requestKeyframe() {
        queue.async { self.forceNextIDR = true }
    }

    func encode(pixelBuffer: CVImageBuffer, pts: CMTime) {
        queue.async { [weak self] in
            guard let self = self, let s = self.session else { return }
            var props: [CFString: Any]? = nil
            if self.forceNextIDR {
                props = [kVTEncodeFrameOptionKey_ForceKeyFrame: true]
                self.forceNextIDR = false
            }
            var flagsOut = VTEncodeInfoFlags()
            VTCompressionSessionEncodeFrame(
                s,
                imageBuffer: pixelBuffer,
                presentationTimeStamp: pts,
                duration: .invalid,
                frameProperties: props as CFDictionary?,
                infoFlagsOut: &flagsOut
            ) { [weak self] status, _, sampleBuffer in
                guard status == noErr, let sb = sampleBuffer, let self = self else { return }
                if let (annexB, isKey) = Self.sampleBufferToAnnexB(sb) {
                    self.onEncodedAnnexB?(annexB, isKey)
                }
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
