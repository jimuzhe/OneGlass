import Foundation
import AppKit
import ScreenCaptureKit
import CoreMedia
import CoreVideo

final class ScreenCaptureProducer: NSObject, SCStreamOutput, SCStreamDelegate {
    private var stream: SCStream?
    private var captureCursor: Bool = false
    private var isRunning: Bool = false
    private var generation: UInt64 = 0
    private let stateLock = NSLock()
    private var activeParams: (displayID: CGDirectDisplayID, width: Int, height: Int, fps: Int, showsCursor: Bool)?
    private let sampleQueue = DispatchQueue(label: "com.oneglass.sck.output", qos: .userInteractive)
    private var keepaliveTimer: DispatchSourceTimer?
    private var lastBuffer: CVImageBuffer?
    private var lastPTS: CMTime = .zero
    private var lastFrameNs: UInt64 = 0
    var onFrame: ((CVImageBuffer, CMTime) -> Void)?

    private func nextGeneration(running: Bool) -> UInt64 {
        stateLock.lock()
        defer { stateLock.unlock() }
        generation &+= 1
        isRunning = running
        return generation
    }

    private func isCurrentGeneration(_ gen: UInt64) -> Bool {
        stateLock.lock()
        defer { stateLock.unlock() }
        return isRunning && generation == gen
    }

    func start(displayID: CGDirectDisplayID, width: Int, height: Int, fps: Int, showsCursor: Bool = false) async throws {
        await stop()
        let myGen = nextGeneration(running: true)
        self.captureCursor = showsCursor
        self.activeParams = (displayID: displayID, width: width, height: height, fps: fps, showsCursor: showsCursor)

        try await openAndStartStream(displayID: displayID, width: width, height: height, fps: fps, showsCursor: showsCursor, gen: myGen)

        guard isCurrentGeneration(myGen) else { return }

        let timer = DispatchSource.makeTimerSource(queue: sampleQueue)
        timer.schedule(deadline: .now() + .milliseconds(100), repeating: .milliseconds(100))
        timer.setEventHandler { [weak self] in
            guard let self = self, self.isCurrentGeneration(myGen), let buf = self.lastBuffer else { return }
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

    private func openAndStartStream(displayID: CGDirectDisplayID, width: Int, height: Int, fps: Int, showsCursor: Bool, gen: UInt64) async throws {
        var resolvedDisplay: SCDisplay? = nil
        var lastErr: Error? = nil

        // Fast-path: exclude desktop & offscreen windows so replayd only returns active displays without stalling on background app windows
        for attempt in 0..<8 {
            guard isCurrentGeneration(gen) else {
                throw CancellationError()
            }
            do {
                let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
                if let exact = content.displays.first(where: { $0.displayID == displayID }) {
                    resolvedDisplay = exact
                    break
                }
                if attempt == 7 {
                    resolvedDisplay = content.displays.first
                }
            } catch {
                lastErr = error
                if (error as NSError).code == -3801 {
                    throw error
                }
            }
            try? await Task.sleep(nanoseconds: 45_000_000)
        }

        guard isCurrentGeneration(gen) else {
            throw CancellationError()
        }
        guard let scDisplay = resolvedDisplay else {
            throw lastErr ?? NSError(domain: "OneGlass", code: -1, userInfo: nil)
        }

        let cfg = SCStreamConfiguration()
        cfg.width = max(640, width & ~1)
        cfg.height = max(360, height & ~1)
        cfg.scalesToFit = true
        cfg.captureResolution = .best
        cfg.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(max(15, min(120, fps))))
        cfg.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
        cfg.colorSpaceName = CGColorSpace.sRGB
        cfg.colorMatrix = kCVImageBufferYCbCrMatrix_ITU_R_709_2
        cfg.showsCursor = showsCursor
        cfg.queueDepth = 6

        let filter = SCContentFilter(display: scDisplay, excludingWindows: [])

        var startedStream: SCStream? = nil
        for attempt in 0..<3 {
            guard isCurrentGeneration(gen) else {
                throw CancellationError()
            }
            do {
                let s = SCStream(filter: filter, configuration: cfg, delegate: self)
                try s.addStreamOutput(self, type: .screen, sampleHandlerQueue: sampleQueue)
                try await s.startCapture()
                if !isCurrentGeneration(gen) {
                    try? await s.stopCapture()
                    throw CancellationError()
                }
                startedStream = s
                break
            } catch {
                if error is CancellationError { throw error }
                lastErr = error
                if (error as NSError).code == -3801 || attempt == 2 {
                    throw error
                }
                try? await Task.sleep(nanoseconds: 120_000_000)
            }
        }

        guard let activeStream = startedStream else {
            throw lastErr ?? NSError(domain: "OneGlass", code: -2, userInfo: nil)
        }
        self.stream = activeStream

        // Trigger a 1x1 nearly-invisible compositor damage pulse on static virtual displays so SCStream emits frame #1 immediately without SCScreenshotManager contention
        let dispBounds = CGDisplayBounds(displayID)
        Task { @MainActor [weak self] in
            guard NSApp != nil, let self = self, self.isCurrentGeneration(gen) else { return }
            let nudge = NSWindow(
                contentRect: NSRect(x: dispBounds.origin.x + 2, y: dispBounds.origin.y + 2, width: 2, height: 2),
                styleMask: [.borderless],
                backing: .buffered,
                defer: false
            )
            nudge.isReleasedWhenClosed = false
            nudge.ignoresMouseEvents = true
            nudge.hasShadow = false
            nudge.backgroundColor = NSColor(white: 1.0, alpha: 0.01)
            nudge.level = .floating
            nudge.orderFrontRegardless()
            try? await Task.sleep(nanoseconds: 35_000_000)
            nudge.close()
        }
    }

    func reemitLatestFrameNow() {
        sampleQueue.async { [weak self] in
            guard let self = self, let buf = self.lastBuffer else { return }
            self.stateLock.lock()
            let active = self.isRunning
            self.stateLock.unlock()
            guard active else { return }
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
        cfg.scalesToFit = true
        cfg.captureResolution = .best
        cfg.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(max(15, min(120, fps))))
        cfg.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
        cfg.colorSpaceName = CGColorSpace.sRGB
        cfg.colorMatrix = kCVImageBufferYCbCrMatrix_ITU_R_709_2
        cfg.showsCursor = self.captureCursor
        cfg.queueDepth = 6
        try? await s.updateConfiguration(cfg)
    }

    func stop() async {
        _ = nextGeneration(running: false)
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
        stateLock.lock()
        let active = isRunning
        let curGen = generation
        stateLock.unlock()
        guard active, self.stream === stream, let params = activeParams else { return }
        self.stream = nil
        Task { [weak self] in
            try? await Task.sleep(nanoseconds: 180_000_000)
            guard let self = self, self.isCurrentGeneration(curGen) else { return }
            try? await self.openAndStartStream(
                displayID: params.displayID,
                width: params.width,
                height: params.height,
                fps: params.fps,
                showsCursor: params.showsCursor,
                gen: curGen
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
