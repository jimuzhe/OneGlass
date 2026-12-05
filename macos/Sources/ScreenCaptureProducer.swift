import Foundation
import ScreenCaptureKit
import CoreMedia
import CoreVideo

final class ScreenCaptureProducer: NSObject, SCStreamOutput, SCStreamDelegate {
    private var stream: SCStream?
    private var captureCursor: Bool = false
    private let sampleQueue = DispatchQueue(label: "com.oneglass.sck.output", qos: .userInteractive)
    var onFrame: ((CVImageBuffer, CMTime) -> Void)?

    func start(displayID: CGDirectDisplayID, width: Int, height: Int, fps: Int, showsCursor: Bool = false) async throws {
        await stop()
        self.captureCursor = showsCursor

        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
        let targetDisplay = content.displays.first(where: { $0.displayID == displayID }) ?? content.displays.first
        guard let scDisplay = targetDisplay else {
            throw NSError(domain: "OneGlass", code: -1, userInfo: nil)
        }

        let filter = SCContentFilter(display: scDisplay, excludingWindows: [])
        let cfg = SCStreamConfiguration()
        cfg.width = max(640, width & ~1)
        cfg.height = max(360, height & ~1)
        cfg.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(max(15, min(120, fps))))
        cfg.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        cfg.showsCursor = showsCursor
        cfg.queueDepth = 3

        let s = SCStream(filter: filter, configuration: cfg, delegate: self)
        try s.addStreamOutput(self, type: .screen, sampleHandlerQueue: sampleQueue)
        try await s.startCapture()
        self.stream = s
    }

    func update(width: Int, height: Int, fps: Int) async {
        guard let s = stream else { return }
        let cfg = SCStreamConfiguration()
        cfg.width = max(640, width & ~1)
        cfg.height = max(360, height & ~1)
        cfg.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(max(15, min(120, fps))))
        cfg.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        cfg.showsCursor = self.captureCursor
        cfg.queueDepth = 3
        try? await s.updateConfiguration(cfg)
    }

    func stop() async {
        if let s = stream {
            stream = nil
            try? await s.stopCapture()
        }
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of outputType: SCStreamOutputType) {
        guard outputType == .screen, CMSampleBufferIsValid(sampleBuffer) else { return }
        guard let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let statusRaw = attachments.first?[.status] as? Int,
              let status = SCFrameStatus(rawValue: statusRaw),
              status == .complete else { return }
        guard let pixelBuf = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        let pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
        onFrame?(pixelBuf, pts)
    }
}
