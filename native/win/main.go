//go:build windows

package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"math"
	"os"
	"os/signal"
	"sync"
	"syscall"
	"time"
	"unsafe"
)

const (
	INPUT_MOUSE    = 0
	INPUT_KEYBOARD = 1

	MOUSEEVENTF_MOVE        = 0x0001
	MOUSEEVENTF_LEFTDOWN    = 0x0002
	MOUSEEVENTF_LEFTUP      = 0x0004
	MOUSEEVENTF_RIGHTDOWN   = 0x0008
	MOUSEEVENTF_RIGHTUP     = 0x0010
	MOUSEEVENTF_MIDDLEDOWN  = 0x0020
	MOUSEEVENTF_MIDDLEUP    = 0x0040
	MOUSEEVENTF_WHEEL       = 0x0800
	MOUSEEVENTF_HWHEEL      = 0x01000
	MOUSEEVENTF_VIRTUALDESK = 0x4000
	MOUSEEVENTF_ABSOLUTE    = 0x8000

	KEYEVENTF_EXTENDEDKEY = 0x0001
	KEYEVENTF_KEYUP       = 0x0002

	SM_CXSCREEN        = 0
	SM_CYSCREEN        = 1
	SM_XVIRTUALSCREEN  = 76
	SM_YVIRTUALSCREEN  = 77
	SM_CXVIRTUALSCREEN = 78
	SM_CYVIRTUALSCREEN = 79

	SPI_SETCURSORS = 0x0057
)

type point struct {
	X int32
	Y int32
}

type cursorInfo struct {
	CbSize      uint32
	Flags       uint32
	HCursor     uintptr
	PtScreenPos point
}

// Compile-time assertion guaranteeing sizeof(CURSORINFO) == 24 on amd64
var _ [24 - unsafe.Sizeof(cursorInfo{})]byte
var _ [unsafe.Sizeof(cursorInfo{}) - 24]byte

// Exact 40-byte Win32 INPUT structures on x86_64 Windows
type mouseInput struct {
	Type        uint32
	_           uint32
	Dx          int32
	Dy          int32
	MouseData   uint32
	DwFlags     uint32
	Time        uint32
	_           uint32
	DwExtraInfo uintptr
}

type keybdInput struct {
	Type        uint32
	_           uint32
	WVk         uint16
	WScan       uint16
	DwFlags     uint32
	Time        uint32
	_           uint32
	DwExtraInfo uintptr
	_           [8]byte
}

// Compile-time assertions guaranteeing sizeof(INPUT) == 40 on amd64
var _ [40 - unsafe.Sizeof(mouseInput{})]byte
var _ [unsafe.Sizeof(mouseInput{}) - 40]byte
var _ [40 - unsafe.Sizeof(keybdInput{})]byte
var _ [unsafe.Sizeof(keybdInput{}) - 40]byte

var (
	user32                         = syscall.NewLazyDLL("user32.dll")
	procSendInput                  = user32.NewProc("SendInput")
	procGetSystemMetrics           = user32.NewProc("GetSystemMetrics")
	procMapVirtualKeyW             = user32.NewProc("MapVirtualKeyW")
	procSetProcessDpiAwarenessCtx  = user32.NewProc("SetProcessDpiAwarenessContext")
	procLoadCursorW                = user32.NewProc("LoadCursorW")
	procCreateCursor               = user32.NewProc("CreateCursor")
	procDestroyCursor              = user32.NewProc("DestroyCursor")
	procSetSystemCursor            = user32.NewProc("SetSystemCursor")
	procSystemParametersInfoW      = user32.NewProc("SystemParametersInfoW")
	procGetCursorInfo              = user32.NewProc("GetCursorInfo")
	procGetCursorPos               = user32.NewProc("GetCursorPos")
)

type Command struct {
	ID          any     `json:"id,omitempty"`
	Action      string  `json:"action"`
	Hidden      *bool   `json:"hidden,omitempty"`
	Kind        string  `json:"kind,omitempty"`
	NX          float64 `json:"nx,omitempty"`
	NY          float64 `json:"ny,omitempty"`
	MonitorX    float64 `json:"monitorX,omitempty"`
	MonitorY    float64 `json:"monitorY,omitempty"`
	MonitorW    float64 `json:"monitorW,omitempty"`
	MonitorH    float64 `json:"monitorH,omitempty"`
	HasBounds   bool    `json:"hasBounds,omitempty"`
	Button      int     `json:"button,omitempty"`
	DX          int32   `json:"dx,omitempty"`
	DY          int32   `json:"dy,omitempty"`
	Code        string  `json:"code,omitempty"`
	SwapCmdCtrl *bool   `json:"swapCmdCtrl,omitempty"`
	Combo       string  `json:"combo,omitempty"`
}

func getMetric(index int) int32 {
	ret, _, _ := procGetSystemMetrics.Call(uintptr(index))
	return int32(ret)
}

func sendMouse(in mouseInput) {
	procSendInput.Call(1, uintptr(unsafe.Pointer(&in)), unsafe.Sizeof(in))
}

func sendKey(vk uint16, extended bool, isUp bool) {
	scan, _, _ := procMapVirtualKeyW.Call(uintptr(vk), 0)
	var flags uint32
	if extended {
		flags |= KEYEVENTF_EXTENDEDKEY
	}
	if isUp {
		flags |= KEYEVENTF_KEYUP
	}
	in := keybdInput{
		Type:    INPUT_KEYBOARD,
		WVk:     vk,
		WScan:   uint16(scan),
		DwFlags: flags,
	}
	procSendInput.Call(1, uintptr(unsafe.Pointer(&in)), unsafe.Sizeof(in))
}

func computeAbsoluteCoords(cmd *Command) (int32, int32) {
	vx := float64(getMetric(SM_XVIRTUALSCREEN))
	vy := float64(getMetric(SM_YVIRTUALSCREEN))
	vw := float64(getMetric(SM_CXVIRTUALSCREEN))
	vh := float64(getMetric(SM_CYVIRTUALSCREEN))
	if vw <= 1 {
		vw = float64(getMetric(SM_CXSCREEN))
		vh = float64(getMetric(SM_CYSCREEN))
	}

	mx, my, mw, mh := vx, vy, vw, vh
	if cmd.HasBounds && cmd.MonitorW > 0 && cmd.MonitorH > 0 {
		mx = cmd.MonitorX
		my = cmd.MonitorY
		mw = cmd.MonitorW
		mh = cmd.MonitorH
	}

	nx := math.Max(0, math.Min(1, cmd.NX))
	ny := math.Max(0, math.Min(1, cmd.NY))

	px := mx + nx*mw
	py := my + ny*mh

	absX := int32(math.Round(((px - vx) * 65535.0) / math.Max(1, vw-1)))
	absY := int32(math.Round(((py - vy) * 65535.0) / math.Max(1, vh-1)))
	return absX, absY
}

type vkEntry struct {
	vk       uint16
	extended bool
}

var domCodeToVK = map[string]vkEntry{
	"KeyA": {0x41, false}, "KeyB": {0x42, false}, "KeyC": {0x43, false}, "KeyD": {0x44, false},
	"KeyE": {0x45, false}, "KeyF": {0x46, false}, "KeyG": {0x47, false}, "KeyH": {0x48, false},
	"KeyI": {0x49, false}, "KeyJ": {0x4A, false}, "KeyK": {0x4B, false}, "KeyL": {0x4C, false},
	"KeyM": {0x4D, false}, "KeyN": {0x4E, false}, "KeyO": {0x4F, false}, "KeyP": {0x50, false},
	"KeyQ": {0x51, false}, "KeyR": {0x52, false}, "KeyS": {0x53, false}, "KeyT": {0x54, false},
	"KeyU": {0x55, false}, "KeyV": {0x56, false}, "KeyW": {0x57, false}, "KeyX": {0x58, false},
	"KeyY": {0x59, false}, "KeyZ": {0x5A, false},
	"Digit0": {0x30, false}, "Digit1": {0x31, false}, "Digit2": {0x32, false}, "Digit3": {0x33, false},
	"Digit4": {0x34, false}, "Digit5": {0x35, false}, "Digit6": {0x36, false}, "Digit7": {0x37, false},
	"Digit8": {0x38, false}, "Digit9": {0x39, false},
	"Enter": {0x0D, false}, "NumpadEnter": {0x0D, true}, "Escape": {0x1B, false},
	"Backspace": {0x08, false}, "Tab": {0x09, false}, "Space": {0x20, false},
	"Minus": {0xBD, false}, "Equal": {0xBB, false}, "BracketLeft": {0xDB, false}, "BracketRight": {0xDD, false},
	"Backslash": {0xDC, false}, "Semicolon": {0xBA, false}, "Quote": {0xDE, false}, "Backquote": {0xC0, false},
	"Comma": {0xBC, false}, "Period": {0xBE, false}, "Slash": {0xBF, false}, "CapsLock": {0x14, false},
	"ShiftLeft": {0xA0, false}, "ShiftRight": {0xA1, true},
	"ControlLeft": {0xA2, false}, "ControlRight": {0xA3, true},
	"AltLeft": {0xA4, false}, "AltRight": {0xA5, true},
	"MetaLeft": {0x5B, true}, "MetaRight": {0x5C, true},
	"ArrowUp": {0x26, true}, "ArrowDown": {0x28, true}, "ArrowLeft": {0x25, true}, "ArrowRight": {0x27, true},
	"Insert": {0x2D, true}, "Delete": {0x2E, true}, "Home": {0x24, true}, "End": {0x23, true},
	"PageUp": {0x21, true}, "PageDown": {0x22, true},
	"F1": {0x70, false}, "F2": {0x71, false}, "F3": {0x72, false}, "F4": {0x73, false},
	"F5": {0x74, false}, "F6": {0x75, false}, "F7": {0x76, false}, "F8": {0x77, false},
	"F9": {0x78, false}, "F10": {0x79, false}, "F11": {0x7A, false}, "F12": {0x7B, false},
}

var heldKeys = map[uint16]bool{}

func resolveVK(code string, swapCmdCtrl bool) (vkEntry, bool) {
	if swapCmdCtrl {
		switch code {
		case "MetaLeft":
			return vkEntry{0xA2, false}, true // Left Ctrl
		case "MetaRight":
			return vkEntry{0xA3, true}, true // Right Ctrl
		case "ControlLeft":
			return vkEntry{0x5B, true}, true // Left Win
		}
	}
	e, ok := domCodeToVK[code]
	return e, ok
}

func releaseAllKeys() {
	for vk := range heldKeys {
		sendKey(vk, false, true)
		sendKey(vk, true, true)
	}
	heldKeys = map[uint16]bool{}
}

func recordInjectedMouseState() {
	var pt point
	ok, _, _ := procGetCursorPos.Call(uintptr(unsafe.Pointer(&pt)))
	now := time.Now()

	cursorMu.Lock()
	if ok != 0 {
		lastInjectedPos = pt
		hasInjectedPos = true
	}
	lastInjectedTs = now
	lastKeepaliveTs = now
	needSuppress := autoSuppressAllow && !cursorSuppressed
	cursorMu.Unlock()

	if needSuppress {
		suppressSystemCursors()
	}
}

func handleInjectInput(cmd *Command) {
	switch cmd.Kind {
	case "mousemove":
		ax, ay := computeAbsoluteCoords(cmd)
		sendMouse(mouseInput{
			Type:    INPUT_MOUSE,
			Dx:      ax,
			Dy:      ay,
			DwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
		})
		recordInjectedMouseState()
	case "mousedown", "mouseup":
		isDown := cmd.Kind == "mousedown"
		ax, ay := computeAbsoluteCoords(cmd)
		var btnFlag uint32
		switch cmd.Button {
		case 2:
			if isDown {
				btnFlag = MOUSEEVENTF_RIGHTDOWN
			} else {
				btnFlag = MOUSEEVENTF_RIGHTUP
			}
		case 1:
			if isDown {
				btnFlag = MOUSEEVENTF_MIDDLEDOWN
			} else {
				btnFlag = MOUSEEVENTF_MIDDLEUP
			}
		default:
			if isDown {
				btnFlag = MOUSEEVENTF_LEFTDOWN
			} else {
				btnFlag = MOUSEEVENTF_LEFTUP
			}
		}
		sendMouse(mouseInput{
			Type:    INPUT_MOUSE,
			Dx:      ax,
			Dy:      ay,
			DwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | btnFlag,
		})
		recordInjectedMouseState()
	case "wheel":
		if cmd.DY != 0 {
			// Browser deltaY > 0 means scroll down -> Win32 negative wheel delta
			delta := int32(-cmd.DY)
			sendMouse(mouseInput{
				Type:      INPUT_MOUSE,
				MouseData: uint32(delta),
				DwFlags:   MOUSEEVENTF_WHEEL,
			})
		}
		if cmd.DX != 0 {
			sendMouse(mouseInput{
				Type:      INPUT_MOUSE,
				MouseData: uint32(cmd.DX),
				DwFlags:   MOUSEEVENTF_HWHEEL,
			})
		}
	case "keydown", "keyup":
		swap := true
		if cmd.SwapCmdCtrl != nil {
			swap = *cmd.SwapCmdCtrl
		}
		entry, ok := resolveVK(cmd.Code, swap)
		if !ok {
			return
		}
		isUp := cmd.Kind == "keyup"
		if isUp {
			delete(heldKeys, entry.vk)
		} else {
			heldKeys[entry.vk] = true
		}
		sendKey(entry.vk, entry.extended, isUp)
	case "combo":
		switch cmd.Combo {
		case "win":
			sendKey(0x5B, true, false)
			sendKey(0x5B, true, true)
		case "win_d":
			sendKey(0x5B, true, false)
			sendKey(0x44, false, false)
			sendKey(0x44, false, true)
			sendKey(0x5B, true, true)
		case "alt_tab":
			sendKey(0xA4, false, false)
			sendKey(0x09, false, false)
			sendKey(0x09, false, true)
			sendKey(0xA4, false, true)
		case "task_mgr":
			sendKey(0xA2, false, false) // Ctrl
			sendKey(0xA0, false, false) // Shift
			sendKey(0x1B, false, false) // Esc
			sendKey(0x1B, false, true)
			sendKey(0xA0, false, true)
			sendKey(0xA2, false, true)
		}
	case "reset_modifiers":
		releaseAllKeys()
	}
}

// Standard Win32 system cursor IDs (OCR_* / IDC_*) mapped to CSS cursor names
var systemCursorDefs = []struct {
	id  uintptr
	css string
}{
	{32512, "default"},     // OCR_NORMAL / IDC_ARROW
	{32513, "text"},        // OCR_IBEAM
	{32649, "pointer"},     // OCR_HAND
	{32644, "ew-resize"},   // OCR_SIZEWE
	{32645, "ns-resize"},   // OCR_SIZENS
	{32642, "nwse-resize"}, // OCR_SIZENWSE
	{32643, "nesw-resize"}, // OCR_SIZENESW
	{32646, "move"},        // OCR_SIZEALL
	{32514, "wait"},        // OCR_WAIT
	{32650, "progress"},    // OCR_APPSTARTING
	{32648, "not-allowed"}, // OCR_NO
	{32515, "crosshair"},   // OCR_CROSS
	{32516, "default"},     // OCR_UP
}

var (
	stdoutMu          sync.Mutex
	cursorMu          sync.Mutex
	cursorSuppressed  bool
	autoSuppressAllow bool
	lastKeepaliveTs   time.Time
	lastInjectedTs    time.Time
	lastInjectedPos   point
	hasInjectedPos    bool
	handleToCss       = map[uintptr]string{}
	lastEmittedCss    = "default"
)

func writeJSON(v any) {
	b, err := json.Marshal(v)
	if err != nil {
		return
	}
	stdoutMu.Lock()
	fmt.Println(string(b))
	stdoutMu.Unlock()
}

func refreshStockCursorHandlesLocked() {
	handleToCss = map[uintptr]string{}
	for _, def := range systemCursorDefs {
		h, _, _ := procLoadCursorW.Call(0, def.id)
		if h != 0 {
			handleToCss[h] = def.css
		}
	}
}

func suppressSystemCursors() {
	cursorMu.Lock()
	defer cursorMu.Unlock()
	lastKeepaliveTs = time.Now()
	if cursorSuppressed {
		return
	}

	refreshStockCursorHandlesLocked()

	// 32x32 1bpp monochrome cursor: AND=0xFF, XOR=0x00 -> 100% transparent pixel!
	var andMask [128]byte
	var xorMask [128]byte
	for i := range andMask {
		andMask[i] = 0xFF
	}

	anyApplied := false
	for _, def := range systemCursorDefs {
		hBlank, _, _ := procCreateCursor.Call(
			0, 0, 0, 32, 32,
			uintptr(unsafe.Pointer(&andMask[0])),
			uintptr(unsafe.Pointer(&xorMask[0])),
		)
		if hBlank == 0 {
			continue
		}
		ok, _, _ := procSetSystemCursor.Call(hBlank, def.id)
		if ok == 0 {
			procDestroyCursor.Call(hBlank)
		} else {
			anyApplied = true
		}
	}

	if anyApplied {
		cursorSuppressed = true
		var pt point
		if ok, _, _ := procGetCursorPos.Call(uintptr(unsafe.Pointer(&pt))); ok != 0 {
			lastInjectedPos = pt
			hasInjectedPos = true
		}
		refreshStockCursorHandlesLocked()
	}
}

func restoreSystemCursors() {
	cursorMu.Lock()
	wasSuppressed := cursorSuppressed
	cursorSuppressed = false
	hasInjectedPos = false
	lastEmittedCss = "default"
	cursorMu.Unlock()

	if wasSuppressed {
		procSystemParametersInfoW.Call(SPI_SETCURSORS, 0, 0, 0)
	}
}

func startCursorMonitorLoop() {
	go func() {
		shapeTicker := time.NewTicker(25 * time.Millisecond)
		defer shapeTicker.Stop()
		for range shapeTicker.C {
			cursorMu.Lock()
			active := cursorSuppressed
			expired := active && time.Since(lastKeepaliveTs) > 2200*time.Millisecond
			cursorMu.Unlock()

			if !active {
				continue
			}
			if expired {
				restoreSystemCursors()
				writeJSON(map[string]any{"event": "cursor_shape", "shape": "default"})
				continue
			}

			var ci cursorInfo
			ci.CbSize = uint32(unsafe.Sizeof(ci))
			ok, _, _ := procGetCursorInfo.Call(uintptr(unsafe.Pointer(&ci)))
			if ok == 0 {
				continue
			}

			// Detect local physical mouse movement on the controlled PC:
			// If OS cursor moved >= 4px without a recent SendInput injection, immediately restore visible system cursor!
			cursorMu.Lock()
			physMoved := false
			if hasInjectedPos && time.Since(lastInjectedTs) > 35*time.Millisecond {
				dx := ci.PtScreenPos.X - lastInjectedPos.X
				if dx < 0 {
					dx = -dx
				}
				dy := ci.PtScreenPos.Y - lastInjectedPos.Y
				if dy < 0 {
					dy = -dy
				}
				if dx >= 4 || dy >= 4 {
					physMoved = true
				}
			}
			if physMoved {
				cursorMu.Unlock()
				restoreSystemCursors()
				continue
			}

			css, found := handleToCss[ci.HCursor]
			if !found {
				css = "default"
			}
			changed := css != lastEmittedCss
			if changed {
				lastEmittedCss = css
			}
			cursorMu.Unlock()

			if changed {
				writeJSON(map[string]any{"event": "cursor_shape", "shape": css})
			}
		}
	}()
}

func main() {
	// DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = (DPI_AWARENESS_CONTEXT)-4
	if procSetProcessDpiAwarenessCtx.Find() == nil {
		minusFour := -4
		procSetProcessDpiAwarenessCtx.Call(uintptr(minusFour))
	}

	// Self-heal system cursors on startup and guarantee restoration on any exit or OS signal
	procSystemParametersInfoW.Call(SPI_SETCURSORS, 0, 0, 0)
	defer restoreSystemCursors()

	sigCh := make(chan os.Signal, 1)
	signal.Notify(sigCh, os.Interrupt, syscall.SIGTERM)
	go func() {
		<-sigCh
		restoreSystemCursors()
		releaseAllKeys()
		os.Exit(0)
	}()

	startCursorMonitorLoop()

	writeJSON(map[string]any{
		"event":        "ready",
		"pid":          os.Getpid(),
		"screenWidth":  getMetric(SM_CXSCREEN),
		"screenHeight": getMetric(SM_CYSCREEN),
	})

	scanner := bufio.NewScanner(os.Stdin)
	buf := make([]byte, 0, 64*1024)
	scanner.Buffer(buf, 1024*1024)

	for scanner.Scan() {
		line := scanner.Bytes()
		if len(line) == 0 {
			continue
		}
		var cmd Command
		if err := json.Unmarshal(line, &cmd); err != nil {
			continue
		}
		switch cmd.Action {
		case "inject_input":
			handleInjectInput(&cmd)
		case "set_cursor_hidden":
			wantHide := cmd.Hidden != nil && *cmd.Hidden
			cursorMu.Lock()
			autoSuppressAllow = wantHide
			if wantHide {
				lastKeepaliveTs = time.Now()
			}
			cursorMu.Unlock()
			if !wantHide {
				restoreSystemCursors()
			}
			if cmd.ID != nil {
				writeJSON(map[string]any{"id": cmd.ID, "ok": true, "hidden": wantHide})
			}
		case "cursor_keepalive":
			cursorMu.Lock()
			if cursorSuppressed || autoSuppressAllow {
				lastKeepaliveTs = time.Now()
			}
			cursorMu.Unlock()
		case "ping":
			writeJSON(map[string]any{
				"id":           cmd.ID,
				"ok":           true,
				"screenWidth":  getMetric(SM_CXSCREEN),
				"screenHeight": getMetric(SM_CYSCREEN),
				"virtualX":     getMetric(SM_XVIRTUALSCREEN),
				"virtualY":     getMetric(SM_YVIRTUALSCREEN),
				"virtualW":     getMetric(SM_CXVIRTUALSCREEN),
				"virtualH":     getMetric(SM_CYVIRTUALSCREEN),
			})
		default:
			writeJSON(map[string]any{
				"id":    cmd.ID,
				"ok":    false,
				"error": "unknown action: " + cmd.Action,
			})
		}
	}

	releaseAllKeys()
}
