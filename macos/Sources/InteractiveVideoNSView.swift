import SwiftUI
import AppKit
import AVFoundation
import Carbon.HIToolbox

final class InteractiveVideoHostView: NSView {
    let renderer: AnnexBSampleLayerRenderer
    var isActiveInput: Bool = true
    var onPointerMove: ((Double, Double) -> Void)?
    var onPointerButton: ((Double, Double, Int, Bool, Int) -> Void)?
    var onScroll: ((Int, Int) -> Void)?
    var onKeyEvent: ((String, Bool) -> Void)?
    var onTopEdgeHover: ((Bool) -> Void)?
    var cursorShape: String = "default"

    private var trackingAreaRef: NSTrackingArea?
    private var lastPt: NSPoint = .zero

    init(renderer: AnnexBSampleLayerRenderer) {
        self.renderer = renderer
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.cgColor
        if let hostLayer = layer {
            renderer.attach(to: hostLayer, bounds: bounds)
        }
    }

    required init?(coder: NSCoder) { fatalError() }

    override var acceptsFirstResponder: Bool { true }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if let hostLayer = layer {
            renderer.attach(to: hostLayer, bounds: bounds)
        }
        renderer.updateFrame(bounds)
        CATransaction.commit()
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let old = trackingAreaRef { removeTrackingArea(old) }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingAreaRef = area
    }

    private func normalizedVideoPoint(for event: NSEvent) -> (inside: Bool, nx: Double, ny: Double) {
        let loc = convert(event.locationInWindow, from: nil)
        let bw = bounds.width
        let bh = bounds.height
        guard bw > 1, bh > 1 else { return (false, 0.5, 0.5) }

        // NSView default Y origin is bottom-left; flip Y to top-down [0..1]
        let topDownY = Double(bh - loc.y)

        if renderer.fillScreen {
            let rx = Double(loc.x) / Double(bw)
            let ry = topDownY / Double(bh)
            let inside = rx >= 0.0 && rx <= 1.0 && ry >= 0.0 && ry <= 1.0
            return (inside, min(1.0, max(0.0, rx)), min(1.0, max(0.0, ry)))
        }

        let vw = Double(max(1, renderer.decodedWidth > 0 ? renderer.decodedWidth : 2560))
        let vh = Double(max(1, renderer.decodedHeight > 0 ? renderer.decodedHeight : 1440))

        let boxAspect = Double(bw / bh)
        let vidAspect = vw / vh
        var drawW = Double(bw)
        var drawH = Double(bh)
        var offX = 0.0
        var offY = 0.0

        if vidAspect > boxAspect {
            drawH = Double(bw) / vidAspect
            offY = (Double(bh) - drawH) * 0.5
        } else {
            drawW = Double(bh) * vidAspect
            offX = (Double(bw) - drawW) * 0.5
        }

        let rx = (Double(loc.x) - offX) / max(1.0, drawW)
        let ry = (topDownY - offY) / max(1.0, drawH)
        let inside = rx >= 0.0 && rx <= 1.0 && ry >= 0.0 && ry <= 1.0
        return (inside, min(1.0, max(0.0, rx)), min(1.0, max(0.0, ry)))
    }

    override func mouseMoved(with event: NSEvent) {
        let localPt = convert(event.locationInWindow, from: nil)
        let distFromTop = bounds.height - localPt.y
        if distFromTop <= 22.0 {
            onTopEdgeHover?(true)
        } else if distFromTop > 96.0 {
            onTopEdgeHover?(false)
        }
        guard isActiveInput else { return }
        let loc = event.locationInWindow
        if hypot(loc.x - lastPt.x, loc.y - lastPt.y) < 0.5 { return }
        lastPt = loc
        let c = normalizedVideoPoint(for: event)
        if c.inside {
            onPointerMove?(c.nx, c.ny)
        }
    }

    override func mouseDragged(with event: NSEvent) {
        mouseMoved(with: event)
    }

    override func rightMouseDragged(with event: NSEvent) {
        mouseMoved(with: event)
    }

    override func otherMouseDragged(with event: NSEvent) {
        mouseMoved(with: event)
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        guard isActiveInput else { return }
        let c = normalizedVideoPoint(for: event)
        if c.inside {
            onPointerButton?(c.nx, c.ny, 0, true, event.clickCount)
        }
    }

    override func mouseUp(with event: NSEvent) {
        guard isActiveInput else { return }
        let c = normalizedVideoPoint(for: event)
        onPointerButton?(c.nx, c.ny, 0, false, max(1, event.clickCount))
    }

    override func rightMouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        guard isActiveInput else { return }
        let c = normalizedVideoPoint(for: event)
        if c.inside {
            onPointerButton?(c.nx, c.ny, 2, true, event.clickCount)
        }
    }

    override func rightMouseUp(with event: NSEvent) {
        guard isActiveInput else { return }
        let c = normalizedVideoPoint(for: event)
        onPointerButton?(c.nx, c.ny, 2, false, max(1, event.clickCount))
    }

    override func otherMouseDown(with event: NSEvent) {
        guard isActiveInput else { return }
        let c = normalizedVideoPoint(for: event)
        if c.inside {
            onPointerButton?(c.nx, c.ny, 1, true, event.clickCount)
        }
    }

    override func otherMouseUp(with event: NSEvent) {
        guard isActiveInput else { return }
        let c = normalizedVideoPoint(for: event)
        onPointerButton?(c.nx, c.ny, 1, false, max(1, event.clickCount))
    }

    override func scrollWheel(with event: NSEvent) {
        guard isActiveInput else { return }
        let scale = event.hasPreciseScrollingDeltas ? 1.0 : 40.0
        let dx = Int((-event.scrollingDeltaX * scale).rounded())
        let dy = Int((-event.scrollingDeltaY * scale).rounded())
        if dx != 0 || dy != 0 {
            onScroll?(dx, dy)
        }
    }

    override func keyDown(with event: NSEvent) {
        guard isActiveInput else { super.keyDown(with: event); return }
        if let dom = Self.macKeyCodeToDOM(event.keyCode) {
            onKeyEvent?(dom, true)
        }
    }

    override func keyUp(with event: NSEvent) {
        guard isActiveInput else { super.keyUp(with: event); return }
        if let dom = Self.macKeyCodeToDOM(event.keyCode) {
            onKeyEvent?(dom, false)
        }
    }

    override func flagsChanged(with event: NSEvent) {
        guard isActiveInput else { return }
        let code = event.keyCode
        guard let dom = Self.macKeyCodeToDOM(code) else { return }
        let flags = event.modifierFlags
        let isDown: Bool
        switch Int(code) {
        case kVK_Command, kVK_RightCommand: isDown = flags.contains(.command)
        case kVK_Shift, kVK_RightShift: isDown = flags.contains(.shift)
        case kVK_Option, kVK_RightOption: isDown = flags.contains(.option)
        case kVK_Control, kVK_RightControl: isDown = flags.contains(.control)
        case kVK_CapsLock: isDown = flags.contains(.capsLock)
        default: return
        }
        onKeyEvent?(dom, isDown)
    }

    override func mouseExited(with event: NSEvent) {
        NSCursor.arrow.set()
    }

    static func macKeyCodeToDOM(_ keyCode: UInt16) -> String? {
        switch Int(keyCode) {
        case kVK_ANSI_A: return "KeyA"
        case kVK_ANSI_S: return "KeyS"
        case kVK_ANSI_D: return "KeyD"
        case kVK_ANSI_F: return "KeyF"
        case kVK_ANSI_H: return "KeyH"
        case kVK_ANSI_G: return "KeyG"
        case kVK_ANSI_Z: return "KeyZ"
        case kVK_ANSI_X: return "KeyX"
        case kVK_ANSI_C: return "KeyC"
        case kVK_ANSI_V: return "KeyV"
        case kVK_ANSI_B: return "KeyB"
        case kVK_ANSI_Q: return "KeyQ"
        case kVK_ANSI_W: return "KeyW"
        case kVK_ANSI_E: return "KeyE"
        case kVK_ANSI_R: return "KeyR"
        case kVK_ANSI_Y: return "KeyY"
        case kVK_ANSI_T: return "KeyT"
        case kVK_ANSI_1: return "Digit1"
        case kVK_ANSI_2: return "Digit2"
        case kVK_ANSI_3: return "Digit3"
        case kVK_ANSI_4: return "Digit4"
        case kVK_ANSI_6: return "Digit6"
        case kVK_ANSI_5: return "Digit5"
        case kVK_ANSI_Equal: return "Equal"
        case kVK_ANSI_9: return "Digit9"
        case kVK_ANSI_7: return "Digit7"
        case kVK_ANSI_Minus: return "Minus"
        case kVK_ANSI_8: return "Digit8"
        case kVK_ANSI_0: return "Digit0"
        case kVK_ANSI_RightBracket: return "BracketRight"
        case kVK_ANSI_O: return "KeyO"
        case kVK_ANSI_U: return "KeyU"
        case kVK_ANSI_LeftBracket: return "BracketLeft"
        case kVK_ANSI_I: return "KeyI"
        case kVK_ANSI_P: return "KeyP"
        case kVK_Return: return "Enter"
        case kVK_ANSI_L: return "KeyL"
        case kVK_ANSI_J: return "KeyJ"
        case kVK_ANSI_Quote: return "Quote"
        case kVK_ANSI_K: return "KeyK"
        case kVK_ANSI_Semicolon: return "Semicolon"
        case kVK_ANSI_Backslash: return "Backslash"
        case kVK_ANSI_Comma: return "Comma"
        case kVK_ANSI_Slash: return "Slash"
        case kVK_ANSI_N: return "KeyN"
        case kVK_ANSI_M: return "KeyM"
        case kVK_ANSI_Period: return "Period"
        case kVK_Tab: return "Tab"
        case kVK_Space: return "Space"
        case kVK_ANSI_Grave: return "Backquote"
        case kVK_Delete: return "Backspace"
        case kVK_Escape: return "Escape"
        case kVK_RightCommand: return "MetaRight"
        case kVK_Command: return "MetaLeft"
        case kVK_Shift: return "ShiftLeft"
        case kVK_CapsLock: return "CapsLock"
        case kVK_Option: return "AltLeft"
        case kVK_Control: return "ControlLeft"
        case kVK_RightShift: return "ShiftRight"
        case kVK_RightOption: return "AltRight"
        case kVK_RightControl: return "ControlRight"
        case kVK_ForwardDelete: return "Delete"
        case kVK_Home: return "Home"
        case kVK_End: return "End"
        case kVK_PageUp: return "PageUp"
        case kVK_PageDown: return "PageDown"
        case kVK_F1: return "F1"
        case kVK_F2: return "F2"
        case kVK_F3: return "F3"
        case kVK_F4: return "F4"
        case kVK_F5: return "F5"
        case kVK_F6: return "F6"
        case kVK_F7: return "F7"
        case kVK_F8: return "F8"
        case kVK_F9: return "F9"
        case kVK_F10: return "F10"
        case kVK_F11: return "F11"
        case kVK_F12: return "F12"
        case kVK_LeftArrow: return "ArrowLeft"
        case kVK_RightArrow: return "ArrowRight"
        case kVK_DownArrow: return "ArrowDown"
        case kVK_UpArrow: return "ArrowUp"
        default: return nil
        }
    }
}

struct InteractiveVideoSurface: NSViewRepresentable {
    let renderer: AnnexBSampleLayerRenderer
    var isActiveInput: Bool = true
    var onPointerMove: ((Double, Double) -> Void)?
    var onPointerButton: ((Double, Double, Int, Bool, Int) -> Void)?
    var onScroll: ((Int, Int) -> Void)?
    var onKeyEvent: ((String, Bool) -> Void)?
    var onTopEdgeHover: ((Bool) -> Void)? = nil

    func makeNSView(context: Context) -> InteractiveVideoHostView {
        let v = InteractiveVideoHostView(renderer: renderer)
        v.isActiveInput = isActiveInput
        v.onPointerMove = onPointerMove
        v.onPointerButton = onPointerButton
        v.onScroll = onScroll
        v.onKeyEvent = onKeyEvent
        v.onTopEdgeHover = onTopEdgeHover
        DispatchQueue.main.async {
            v.window?.makeFirstResponder(v)
        }
        return v
    }

    func updateNSView(_ nsView: InteractiveVideoHostView, context: Context) {
        nsView.isActiveInput = isActiveInput
        nsView.onPointerMove = onPointerMove
        nsView.onPointerButton = onPointerButton
        nsView.onScroll = onScroll
        nsView.onKeyEvent = onKeyEvent
        nsView.onTopEdgeHover = onTopEdgeHover
    }
}

@MainActor
final class StageWindowManager {
    private var stageWindow: NSWindow?

    func showStage(for monitor: MonitorInfo, app: AppController) {
        let targetScreen = NSScreen.screens.first(where: {
            if let num = $0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber {
                return num.stringValue == monitor.id
            }
            return false
        }) ?? NSScreen.main ?? NSScreen.screens.first

        guard let screen = targetScreen else { return }

        if stageWindow == nil {
            let win = NSWindow(
                contentRect: screen.frame,
                styleMask: [.borderless],
                backing: .buffered,
                defer: false
            )
            win.isReleasedWhenClosed = false
            win.level = .screenSaver
            win.backgroundColor = .black
            win.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
            win.contentView = NSHostingView(rootView: StageOverlayRootView(app: app))
            stageWindow = win
        } else {
            stageWindow?.setFrame(screen.frame, display: true)
        }
        stageWindow?.makeKeyAndOrderFront(nil)
    }

    func closeStage() {
        stageWindow?.orderOut(nil)
        stageWindow = nil
    }

    func setTemporarilyHidden(_ hidden: Bool) {
        if hidden {
            stageWindow?.orderOut(nil)
        } else {
            stageWindow?.makeKeyAndOrderFront(nil)
        }
    }
}

struct StageOverlayRootView: View {
    @ObservedObject var app: AppController
    @State private var showExitButton = false

    var body: some View {
        ZStack(alignment: .topTrailing) {
            InteractiveVideoSurface(
                renderer: app.stageRenderer,
                isActiveInput: true,
                onPointerMove: { nx, ny in
                    if let ownerId = app.activeStageOwnerPeerId,
                       let peer = app.peers.first(where: { $0.deviceId == ownerId }),
                       app.activeStageSessionHash != 0 {
                        app.mediaUDP.sendPointerMove(
                            sessionHash: app.activeStageSessionHash,
                            isVirtual: true,
                            nx: nx,
                            ny: ny,
                            toIP: peer.ip,
                            toPort: peer.mediaPort
                        )
                        app.controlServer.connection(for: ownerId)?.sendPointerMove(
                            sessionHash: app.activeStageSessionHash,
                            isVirtual: true,
                            nx: nx,
                            ny: ny
                        )
                    }
                },
                onPointerButton: { nx, ny, btn, isDown, clicks in
                    if let ownerId = app.activeStageOwnerPeerId {
                        app.controlServer.sendToPeer(ownerId, message: [
                            "type": "input_event",
                            "target": "virtual",
                            "kind": isDown ? "mousedown" : "mouseup",
                            "nx": nx,
                            "ny": ny,
                            "button": btn,
                            "clickCount": clicks
                        ])
                    }
                },
                onScroll: { dx, dy in
                    if let ownerId = app.activeStageOwnerPeerId {
                        app.controlServer.sendToPeer(ownerId, message: [
                            "type": "input_event",
                            "target": "virtual",
                            "kind": "wheel",
                            "dx": dx,
                            "dy": dy
                        ])
                    }
                },
                onKeyEvent: { code, isDown in
                    if let ownerId = app.activeStageOwnerPeerId {
                        app.controlServer.sendToPeer(ownerId, message: [
                            "type": "input_event",
                            "target": "virtual",
                            "kind": isDown ? "keydown" : "keyup",
                            "code": code
                        ])
                    }
                }
            )
            .ignoresSafeArea()

            VStack(alignment: .trailing, spacing: 0) {
                Color.clear
                    .frame(width: 100, height: 10)
                    .contentShape(Rectangle())
                    .onHover { inside in
                        if inside {
                            withAnimation(.easeOut(duration: 0.16)) { showExitButton = true }
                        }
                    }

                if showExitButton {
                    HStack(spacing: 8) {
                        Button(action: {
                            showExitButton = false
                            app.setLocalStagePeeked(true)
                        }) {
                            Text(app.t("stagePeekDesktop"))
                                .font(.system(size: 12, weight: .medium))
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(Color(white: 0.22))

                        Button(action: { app.popHostTopExternal() }) {
                            Text(app.t("stageDisconnect"))
                                .font(.system(size: 12, weight: .medium))
                                .padding(.horizontal, 12)
                                .padding(.vertical, 6)
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(Color.red.opacity(0.85))
                    }
                    .padding(.trailing, 12)
                    .onHover { inside in
                        if !inside {
                            withAnimation(.easeOut(duration: 0.2)) { showExitButton = false }
                        }
                    }
                }
            }
        }
    }
}
