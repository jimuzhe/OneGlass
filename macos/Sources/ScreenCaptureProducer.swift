import Foundation
import ScreenCaptureKit
import CoreMedia
import CoreVideo

final class ScreenCaptureProducer: NSObject, SCStreamOutput, SCStreamDelegate {
    private var stream: SCStream?
    private var captureCursor: Bool = false
    private var isRunning: Bool = false
    private var activeParams: (displayID: CGDirectDisplayID, width: Int, height: Int, fps: Int, showsCursor: Bool)?
    private let sampleQueue = DispatchQueue(label: "com.oneglass.sck.output", qos: .userInteractive)
    private var keepaliveTimer: DispatchSourceTimer?
    private var lastBuffer: CVImageBuffer?
    private var lastPTS: CMTime = .zero
    private var lastFrameNs: UInt64 = 0
    var onFrame: ((CVImageBuffer, CMTime) -> Void)?

    func start(displayID: CGDirectDisplayID, width: Int, height: Int, fps: Int, showsCursor: Bool = false) async throws {
        await stop()
        self.captureCursor = showsCursor
        self.activeParams = (displayID: displayID, width: width, height: height, fps: fps, showsCursor: showsCursor)
        self.isRunning = true

        try await openAndStartStream(displayID: displayID, width: width, height: height, fps: fps, showsCursor: showsCursor)

        let timer = DispatchSource.makeTimerSource(queue: sampleQueue)
        timer.schedule(deadline: .now() + .milliseconds(100), repeating: .milliseconds(100))
        timer.setEventHandler { [weak self] in
            guard let self = self, self.isRunning, let buf = self.lastBuffer else { return }
            let nowNs = DispatchTime.now().uptimeNanoseconds
            if nowNs &- self.lastFrameNs >= 90_000_000 {
                let step = CMTime(value: 100, timescale: 1000)
                self.lastPTS = CMTimeAdd(self.lastPTS, step)
                self.lastFrameNs = nowNs
                self.onFrame?(buf, self.lastPTS)
            }
        }
        timer.resume()
        self.keepaliveTimer = timer
    }

    private func openAndStartStream(displayID: CGDirectDisplayID, width: Int, height: Int, fps: Int, showsCursor: Bool) async throws {
        var resolvedDisplay: SCDisplay? = nil
        var lastErr: Error? = nil

        // Poll up to ~1.2s so a newly hot-plugged CGVirtualDisplay registers in SCShareableContent
        for attempt in 0..<12 {
            do {
                let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
                if let exact = content.displays.first(where: { $0.displayID == displayID }) {
                    resolvedDisplay = exact
                    break
                }
                if attempt == 11 {
                    resolvedDisplay = content.displays.first
                }
            } catch {
                lastErr = error
                if (error as NSError).code == -3801 {
                    throw error
                }
            }
            try? await Task.sleep(nanoseconds: 100_000_000)
        }

        guard let scDisplay = resolvedDisplay else {
            throw lastErr ?? NSError(domain: "OneGlass", code: -1, userInfo: nil)
        }

        let cfg = SCStreamConfiguration()
        cfg.width = max(640, width & ~1)
        cfg.height = max(360, height & ~1)
        cfg.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(max(15, min(120, fps))))
        cfg.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        cfg.showsCursor = showsCursor
        cfg.queueDepth = 3

        let filter = SCContentFilter(display: scDisplay, excludingWindows: [])

        // Retry startCapture across transient WindowServer mode/topology transitions
        var startedStream: SCStream? = nil
        for attempt in 0..<4 {
            do {
                let s = SCStream(filter: filter, configuration: cfg, delegate: self)
                try s.addStreamOutput(self, type: .screen, sampleHandlerQueue: sampleQueue)
                try await s.startCapture()
                startedStream = s
                break
            } catch {
                lastErr = error
                if (error as NSError).code == -3801 || attempt == 3 {
                    throw error
                }
                try? await Task.sleep(nanoseconds: 200_000_000)
            }
        }

        guard let activeStream = startedStream else {
            throw lastErr ?? NSError(domain: "OneGlass", code: -2, userInfo: nil)
        }
        self.stream = activeStream

        // Seed an immediate frame for static virtual displays before any cursor/window enters them
        if #available(macOS 14.0, *) {
            Task { [weak self] in
                try? await Task.sleep(nanoseconds: 80_000_000)
                guard let self = self, self.isRunning else { return }
                let hasFrame = self.sampleQueue.sync { self.lastBuffer != nil }
                if !hasFrame, let sb = try? await SCScreenshotManager.captureSampleBuffer(contentFilter: filter, configuration: cfg),
                   let pix = CMSampleBufferGetImageBuffer(sb) {
                    let pts = CMSampleBufferGetPresentationTimeStamp(sb)
                    let validPTS = pts.isValid ? pts : CMTime(value: 0, timescale: 60)
                    self.sampleQueue.async { [weak self] in
                        guard let self = self, self.isRunning else { return }
                        if self.lastBuffer == nil {
                            self.lastBuffer = pix
                            self.lastPTS = validPTS
                            self.lastFrameNs = DispatchTime.now().uptimeNanoseconds
                            self.onFrame?(pix, validPTS)
                        }
                    }
                }
            }
        }
    }

    func reemitLatestFrameNow() {
        sampleQueue.async { [weak self] in
            guard let self = self, self.isRunning, let buf = self.lastBuffer else { return }
            let step = CMTime(value: 16, timescale: 1000)
            self.lastPTS = CMTimeAdd(self.lastPTS, step)
            self.lastFrameNs = DispatchTime.now().uptimeNanoseconds
            self.onFrame?(buf, self.lastPTS)
        }
    }

    func update(width: Int, height: Int, fps: Int) async {
        if let p = activeParams {
            activeParams = (displayID: p.displayID, width: width, height: height, fps: fps, showsCursor: p.showsCursor)
        }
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
        isRunning = false
        activeParams = nil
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

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        // Recover automatically if WindowServer finishes a display mode/origin change after SCStream started
        guard isRunning, self.stream === stream, let params = activeParams else { return }
        self.stream = nil
        Task { [weak self] in
            try? await Task.sleep(nanoseconds: 250_000_000)
            guard let self = self, self.isRunning else { return }
            try? await self.openAndStartStream(
                displayID: params.displayID,
                width: params.width,
                height: params.height,
                fps: params.fps,
                showsCursor: params.showsCursor
            )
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
