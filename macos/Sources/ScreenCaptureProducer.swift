import Foundation
import ScreenCaptureKit
import CoreMedia
import CoreVideo

final class ScreenCaptureProducer: NSObject, SCStreamOutput, SCStreamDelegate {
    private var stream: SCStream?
    private var captureCursor: Bool = false
    private let sampleQueue = DispatchQueue(label: "com.oneglass.sck.output", qos: .userInteractive)
    private var keepaliveTimer: DispatchSourceTimer?
    private var lastBuffer: CVImageBuffer?
    private var lastPTS: CMTime = .zero
    private var lastFrameNs: UInt64 = 0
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

        let timer = DispatchSource.makeTimerSource(queue: sampleQueue)
        timer.schedule(deadline: .now() + .milliseconds(180), repeating: .milliseconds(180))
        timer.setEventHandler { [weak self] in
            guard let self = self, let buf = self.lastBuffer else { return }
            let nowNs = DispatchTime.now().uptimeNanoseconds
            if nowNs &- self.lastFrameNs >= 160_000_000 {
                let step = CMTime(value: 180, timescale: 1000)
                self.lastPTS = CMTimeAdd(self.lastPTS, step)
                self.lastFrameNs = nowNs
                self.onFrame?(buf, self.lastPTS)
            }
        }
        timer.resume()
        self.keepaliveTimer = timer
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
        keepaliveTimer?.cancel()
        keepaliveTimer = nil
        sampleQueue.sync {
            lastBuffer = nil
        }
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
        lastBuffer = pixelBuf
        lastPTS = pts
        lastFrameNs = DispatchTime.now().uptimeNanoseconds
        onFrame?(pixelBuf, pts)
    }
}
