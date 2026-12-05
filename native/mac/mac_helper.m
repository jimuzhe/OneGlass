#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ApplicationServices/ApplicationServices.h>
#import <AppKit/AppKit.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreAudio/AudioHardwareTapping.h>
#import <CoreAudio/CATapDescription.h>
#include <libproc.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <arpa/inet.h>
#include <fcntl.h>
#include <unistd.h>

// Private / runtime-exported CoreGraphics Virtual Display interfaces verified on macOS SDK
@interface CGVirtualDisplayMode : NSObject
@property (readonly, nonatomic) unsigned int width;
@property (readonly, nonatomic) unsigned int height;
@property (readonly, nonatomic) double refreshRate;
- (instancetype)initWithWidth:(unsigned int)width height:(unsigned int)height refreshRate:(double)refreshRate;
@end

@interface CGVirtualDisplaySettings : NSObject
@property (nonatomic) unsigned int hiDPI;
@property (nonatomic) unsigned int rotation;
@property (retain, nonatomic) NSArray<CGVirtualDisplayMode *> *modes;
@end

@interface CGVirtualDisplayDescriptor : NSObject
@property (retain, nonatomic) NSString *name;
@property (nonatomic) unsigned int maxPixelsWide;
@property (nonatomic) unsigned int maxPixelsHigh;
@property (nonatomic) CGSize sizeInMillimeters;
@property (nonatomic) unsigned int serialNum;
@property (nonatomic) unsigned int productID;
@property (nonatomic) unsigned int vendorID;
@property (nonatomic) CGPoint redPrimary;
@property (nonatomic) CGPoint greenPrimary;
@property (nonatomic) CGPoint bluePrimary;
@property (nonatomic) CGPoint whitePoint;
@property (retain, nonatomic) dispatch_queue_t queue;
@property (copy, nonatomic) void (^terminationHandler)(id, id);
- (void)setDispatchQueue:(dispatch_queue_t)queue;
@end

@interface CGVirtualDisplay : NSObject
@property (readonly, nonatomic) unsigned int displayID;
- (instancetype)initWithDescriptor:(CGVirtualDisplayDescriptor *)descriptor;
- (BOOL)applySettings:(CGVirtualDisplaySettings *)settings;
@end

static CGVirtualDisplay *gVirtualDisplay = nil;
static CGDirectDisplayID gVirtualDisplayID = kCGNullDirectDisplay;
static BOOL gBuiltinDimmed = NO;
static BOOL gLeftMouseDown = NO;
static BOOL gRightMouseDown = NO;
static BOOL gMiddleMouseDown = NO;
static CGEventFlags gActiveModifiers = 0;

// CoreAudio System Tap State (macOS 14.2+ zero-driver loopback + optional speaker mute)
static AudioObjectID gTapObjectID = kAudioObjectUnknown;
static AudioObjectID gAggDeviceID = kAudioObjectUnknown;
static AudioDeviceIOProcID gTapIOProcID = NULL;
static dispatch_queue_t gAudioTapQueue = NULL;
static int gAudioUdpSock = -1;
static struct sockaddr_in gAudioDestAddr;
static int gSilentFramesRun = 0;

static void sendJSON(NSDictionary *dict) {
    NSError *err = nil;
    NSData *data = [NSJSONSerialization dataWithJSONObject:dict options:0 error:&err];
    if (!data) return;
    NSMutableData *line = [data mutableCopy];
    const char nl = '\n';
    [line appendBytes:&nl length:1];
    fwrite(line.bytes, 1, line.length, stdout);
    fflush(stdout);
}

static NSDictionary *boundsDictForDisplay(CGDirectDisplayID dID) {
    if (dID == kCGNullDirectDisplay) dID = CGMainDisplayID();
    CGRect r = CGDisplayBounds(dID);
    return @{
        @"x": @(r.origin.x),
        @"y": @(r.origin.y),
        @"w": @(r.size.width),
        @"h": @(r.size.height)
    };
}

static void selectPreferredDisplayMode(CGDirectDisplayID dID, uint32_t targetW, uint32_t targetH, BOOL wantHiDPI) {
    NSDictionary *opts = @{ (__bridge NSString *)kCGDisplayShowDuplicateLowResolutionModes: @YES };
    CFArrayRef modes = CGDisplayCopyAllDisplayModes(dID, (__bridge CFDictionaryRef)opts);
    if (!modes) return;

    CGDisplayModeRef bestMode = NULL;
    CGDisplayModeRef fallbackMode = NULL;
    CFIndex count = CFArrayGetCount(modes);
    for (CFIndex i = 0; i < count; i++) {
        CGDisplayModeRef m = (CGDisplayModeRef)CFArrayGetValueAtIndex(modes, i);
        size_t lw = CGDisplayModeGetWidth(m);
        size_t lh = CGDisplayModeGetHeight(m);
        size_t pw = CGDisplayModeGetPixelWidth(m);
        if (lw == targetW && lh == targetH) {
            if (wantHiDPI && pw == targetW * 2) {
                bestMode = m;
                break;
            }
            if (!wantHiDPI && pw == targetW) {
                bestMode = m;
                break;
            }
            if (!fallbackMode) fallbackMode = m;
        }
    }
    CGDisplayModeRef chosen = bestMode ? bestMode : fallbackMode;
    if (chosen) {
        CGDisplayConfigRef config = NULL;
        if (CGBeginDisplayConfiguration(&config) == kCGErrorSuccess && config) {
            CGConfigureDisplayWithDisplayMode(config, dID, chosen, NULL);
            CGCompleteDisplayConfiguration(config, kCGConfigureForSession);
        }
    }
    CFRelease(modes);
}

static void restoreDisplayGammaIfNeeded(void) {
    if (gBuiltinDimmed) {
        CGDisplayRestoreColorSyncSettings();
        gBuiltinDimmed = NO;
    }
}

static CGDirectDisplayID findPhysicalBaseDisplay(CGDirectDisplayID excludeVirtualID) {
    CGDirectDisplayID displays[16];
    uint32_t count = 0;
    if (CGGetActiveDisplayList(16, displays, &count) != kCGErrorSuccess || count == 0) {
        return CGMainDisplayID();
    }
    for (uint32_t i = 0; i < count; i++) {
        if (displays[i] != excludeVirtualID && CGDisplayIsBuiltin(displays[i])) {
            return displays[i];
        }
    }
    for (uint32_t i = 0; i < count; i++) {
        if (displays[i] != excludeVirtualID) {
            return displays[i];
        }
    }
    return CGMainDisplayID();
}

static void configureVirtualDisplayTopology(CGDirectDisplayID virtID, NSString *displayMode, NSString *placement) {
    if (virtID == kCGNullDirectDisplay) return;

    NSString *mode = displayMode ?: @"extend";
    NSString *pos = placement ?: @"right";

    if (![mode isEqualToString:@"second_only"]) {
        restoreDisplayGammaIfNeeded();
    }

    CGDirectDisplayID physID = findPhysicalBaseDisplay(virtID);
    if (physID == kCGNullDirectDisplay || physID == virtID) return;

    CGRect physBounds = CGDisplayBounds(physID);
    CGRect virtBounds = CGDisplayBounds(virtID);
    int32_t physW = MAX(1, (int32_t)physBounds.size.width);
    int32_t physH = MAX(1, (int32_t)physBounds.size.height);
    int32_t virtW = MAX(1, (int32_t)virtBounds.size.width);
    int32_t virtH = MAX(1, (int32_t)virtBounds.size.height);

    CGDisplayConfigRef config = NULL;
    if (CGBeginDisplayConfiguration(&config) != kCGErrorSuccess || !config) {
        return;
    }

    CGConfigureDisplayMirrorOfDisplay(config, virtID, kCGNullDirectDisplay);
    CGConfigureDisplayMirrorOfDisplay(config, physID, kCGNullDirectDisplay);

    if ([mode isEqualToString:@"main"]) {
        // External 2K display becomes Main Display (0,0) with Dock & Menu Bar;
        // Laptop screen sits opposite so physical desk direction stays identical.
        int32_t physX = -physW;
        int32_t physY = (virtH - physH) / 2;
        if ([pos isEqualToString:@"left"]) {
            physX = virtW;
            physY = (virtH - physH) / 2;
        } else if ([pos isEqualToString:@"top"]) {
            physX = (virtW - physW) / 2;
            physY = virtH;
        } else if ([pos isEqualToString:@"bottom"]) {
            physX = (virtW - physW) / 2;
            physY = -physH;
        }
        CGConfigureDisplayOrigin(config, virtID, 0, 0);
        CGConfigureDisplayOrigin(config, physID, physX, physY);
    } else if ([mode isEqualToString:@"second_only"]) {
        // External 2K display is Main Display (0,0); diagonal corner keeps cursor inside 2K screen
        CGConfigureDisplayOrigin(config, virtID, 0, 0);
        CGConfigureDisplayOrigin(config, physID, -physW + 1, virtH);
    } else {
        // Standard Extended Secondary Display: Laptop stays Main Display (0,0)
        int32_t virtX = physW;
        int32_t virtY = (physH - virtH) / 2;
        if ([pos isEqualToString:@"left"]) {
            virtX = -virtW;
            virtY = (physH - virtH) / 2;
        } else if ([pos isEqualToString:@"top"]) {
            virtX = (physW - virtW) / 2;
            virtY = -virtH;
        } else if ([pos isEqualToString:@"bottom"]) {
            virtX = (physW - virtW) / 2;
            virtY = physH;
        }
        CGConfigureDisplayOrigin(config, physID, 0, 0);
        CGConfigureDisplayOrigin(config, virtID, virtX, virtY);
    }

    CGCompleteDisplayConfiguration(config, kCGConfigureForSession);

    if ([mode isEqualToString:@"second_only"]) {
        CGSetDisplayTransferByFormula(physID, 0.0f, 0.0f, 1.0f, 0.0f, 0.0f, 1.0f, 0.0f, 0.0f, 1.0f);
        gBuiltinDimmed = YES;
    }
}

static NSDictionary *handleCreateVirtualDisplay(NSDictionary *cmd) {
    uint32_t width = cmd[@"width"] ? [cmd[@"width"] unsignedIntValue] : 2560;
    uint32_t height = cmd[@"height"] ? [cmd[@"height"] unsignedIntValue] : 1440;
    double refreshRate = cmd[@"refreshRate"] ? [cmd[@"refreshRate"] doubleValue] : 60.0;
    BOOL hiDPI = cmd[@"hiDPI"] != nil ? [cmd[@"hiDPI"] boolValue] : YES;
    NSString *name = cmd[@"name"] ?: @"OneGlass Display";
    NSString *displayMode = cmd[@"displayMode"] ?: @"extend";
    NSString *placement = cmd[@"placement"] ?: @"right";

    // Reuse existing virtual display if resolution matches, applying updated mode/placement live!
    if (gVirtualDisplay != nil && gVirtualDisplayID != kCGNullDirectDisplay) {
        CGRect cur = CGDisplayBounds(gVirtualDisplayID);
        if ((uint32_t)cur.size.width == width && (uint32_t)cur.size.height == height) {
            configureVirtualDisplayTopology(gVirtualDisplayID, displayMode, placement);
            return @{
                @"ok": @YES,
                @"reused": @YES,
                @"displayId": @(gVirtualDisplayID),
                @"bounds": boundsDictForDisplay(gVirtualDisplayID),
                @"displayMode": displayMode,
                @"placement": placement
            };
        }
        restoreDisplayGammaIfNeeded();
        gVirtualDisplay = nil;
        gVirtualDisplayID = kCGNullDirectDisplay;
        [NSThread sleepForTimeInterval:0.15];
    }

    uint32_t maxW = hiDPI ? MAX(width * 2, 5120) : MAX(width, 2560);
    uint32_t maxH = hiDPI ? MAX(height * 2, 2880) : MAX(height, 1440);

    CGVirtualDisplayDescriptor *desc = [[CGVirtualDisplayDescriptor alloc] init];
    desc.name = name;
    desc.maxPixelsWide = maxW;
    desc.maxPixelsHigh = maxH;
    desc.sizeInMillimeters = CGSizeMake(597.0, 336.0); // 27-inch 16:9 QHD geometry
    desc.vendorID = 0x4C53;   // 'LS'
    desc.productID = 0x2560;  // 2K Hub
    desc.serialNum = 0x0001;  // Stable serial so macOS remembers display arrangement
    desc.redPrimary = CGPointMake(0.6797, 0.3203);
    desc.greenPrimary = CGPointMake(0.2646, 0.6904);
    desc.bluePrimary = CGPointMake(0.1504, 0.0601);
    desc.whitePoint = CGPointMake(0.3127, 0.3290);
    if ([desc respondsToSelector:@selector(setDispatchQueue:)]) {
        [desc setDispatchQueue:dispatch_get_main_queue()];
    }

    CGVirtualDisplay *vd = [[CGVirtualDisplay alloc] initWithDescriptor:desc];
    if (!vd) {
        return @{ @"ok": @NO, @"error": @"CGVirtualDisplay initWithDescriptor returned nil" };
    }

    NSMutableArray<CGVirtualDisplayMode *> *modeList = [NSMutableArray array];
    [modeList addObject:[[CGVirtualDisplayMode alloc] initWithWidth:width height:height refreshRate:refreshRate]];
    if (hiDPI) {
        [modeList addObject:[[CGVirtualDisplayMode alloc] initWithWidth:width * 2 height:height * 2 refreshRate:refreshRate]];
    }
    // Additional useful presets in macOS Display Settings
    if (width != 2048) {
        [modeList addObject:[[CGVirtualDisplayMode alloc] initWithWidth:2048 height:1152 refreshRate:refreshRate]];
        [modeList addObject:[[CGVirtualDisplayMode alloc] initWithWidth:4096 height:2304 refreshRate:refreshRate]];
    }
    if (width != 1920) {
        [modeList addObject:[[CGVirtualDisplayMode alloc] initWithWidth:1920 height:1080 refreshRate:refreshRate]];
        [modeList addObject:[[CGVirtualDisplayMode alloc] initWithWidth:3840 height:2160 refreshRate:refreshRate]];
    }

    CGVirtualDisplaySettings *settings = [[CGVirtualDisplaySettings alloc] init];
    settings.hiDPI = hiDPI ? 1 : 0;
    settings.modes = modeList;

    BOOL applied = [vd applySettings:settings];
    if (!applied || vd.displayID == 0) {
        return @{ @"ok": @NO, @"error": @"Failed to apply CGVirtualDisplaySettings" };
    }

    gVirtualDisplay = vd;
    gVirtualDisplayID = vd.displayID;

    // Wait briefly for WindowServer registration, lock HiDPI mode, and apply topology
    [NSThread sleepForTimeInterval:0.25];
    selectPreferredDisplayMode(gVirtualDisplayID, width, height, hiDPI);
    [NSThread sleepForTimeInterval:0.08];
    configureVirtualDisplayTopology(gVirtualDisplayID, displayMode, placement);
    [NSThread sleepForTimeInterval:0.06];

    return @{
        @"ok": @YES,
        @"displayId": @(gVirtualDisplayID),
        @"bounds": boundsDictForDisplay(gVirtualDisplayID),
        @"width": @(width),
        @"height": @(height),
        @"hiDPI": @(hiDPI),
        @"displayMode": displayMode,
        @"placement": placement
    };
}

static NSDictionary *handleConfigureVirtualTopology(NSDictionary *cmd) {
    if (gVirtualDisplay == nil || gVirtualDisplayID == kCGNullDirectDisplay) {
        return @{ @"ok": @NO, @"error": @"No active virtual display" };
    }
    NSString *displayMode = cmd[@"displayMode"] ?: @"extend";
    NSString *placement = cmd[@"placement"] ?: @"right";
    configureVirtualDisplayTopology(gVirtualDisplayID, displayMode, placement);
    return @{
        @"ok": @YES,
        @"displayId": @(gVirtualDisplayID),
        @"bounds": boundsDictForDisplay(gVirtualDisplayID),
        @"displayMode": displayMode,
        @"placement": placement
    };
}

static NSDictionary *handleDestroyVirtualDisplay(void) {
    restoreDisplayGammaIfNeeded();
    CGDirectDisplayID oldID = gVirtualDisplayID;
    gVirtualDisplay = nil;
    gVirtualDisplayID = kCGNullDirectDisplay;
    return @{ @"ok": @YES, @"destroyedDisplayId": @(oldID) };
}

static int keyCodeForDOMCode(NSString *code, BOOL swapCtrlCmd) {
    static NSDictionary<NSString *, NSNumber *> *map = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        map = @{
            @"KeyA": @0x00, @"KeyS": @0x01, @"KeyD": @0x02, @"KeyF": @0x03,
            @"KeyH": @0x04, @"KeyG": @0x05, @"KeyZ": @0x06, @"KeyX": @0x07,
            @"KeyC": @0x08, @"KeyV": @0x09, @"KeyB": @0x0B, @"KeyQ": @0x0C,
            @"KeyW": @0x0D, @"KeyE": @0x0E, @"KeyR": @0x0F, @"KeyY": @0x10,
            @"KeyT": @0x11, @"Digit1": @0x12, @"Digit2": @0x13, @"Digit3": @0x14,
            @"Digit4": @0x15, @"Digit6": @0x16, @"Digit5": @0x17, @"Equal": @0x18,
            @"Digit9": @0x19, @"Digit7": @0x1A, @"Minus": @0x1B, @"Digit8": @0x1C,
            @"Digit0": @0x1D, @"BracketRight": @0x1E, @"KeyO": @0x1F, @"KeyU": @0x20,
            @"BracketLeft": @0x21, @"KeyI": @0x22, @"KeyP": @0x23, @"Enter": @0x24,
            @"KeyL": @0x25, @"KeyJ": @0x26, @"Quote": @0x27, @"KeyK": @0x28,
            @"Semicolon": @0x29, @"Backslash": @0x2A, @"Comma": @0x2B, @"Slash": @0x2C,
            @"KeyN": @0x2D, @"KeyM": @0x2E, @"Period": @0x2F, @"Tab": @0x30,
            @"Space": @0x31, @"Backquote": @0x32, @"Backspace": @0x33, @"Escape": @0x35,
            @"MetaRight": @0x36, @"MetaLeft": @0x37, @"ShiftLeft": @0x38, @"CapsLock": @0x39,
            @"AltLeft": @0x3A, @"ControlLeft": @0x3B, @"ShiftRight": @0x3C, @"AltRight": @0x3D,
            @"ControlRight": @0x3E, @"F17": @0x40, @"NumpadDecimal": @0x41, @"NumpadMultiply": @0x43,
            @"NumpadAdd": @0x45, @"NumLock": @0x47, @"NumpadDivide": @0x4B, @"NumpadEnter": @0x4C,
            @"NumpadSubtract": @0x4E, @"NumpadEqual": @0x51, @"Numpad0": @0x52, @"Numpad1": @0x53,
            @"Numpad2": @0x54, @"Numpad3": @0x55, @"Numpad4": @0x56, @"Numpad5": @0x57,
            @"Numpad6": @0x58, @"Numpad7": @0x59, @"Numpad8": @0x5B, @"Numpad9": @0x5C,
            @"F5": @0x60, @"F6": @0x61, @"F7": @0x62, @"F3": @0x63, @"F8": @0x64,
            @"F9": @0x65, @"F11": @0x67, @"F13": @0x69, @"F14": @0x6B, @"F10": @0x6D,
            @"F12": @0x6F, @"Home": @0x73, @"PageUp": @0x74, @"Delete": @0x75,
            @"F4": @0x76, @"End": @0x77, @"F2": @0x78, @"PageDown": @0x79, @"F1": @0x7A,
            @"ArrowLeft": @0x7B, @"ArrowRight": @0x7C, @"ArrowDown": @0x7D, @"ArrowUp": @0x7E
        };
    });
    if (swapCtrlCmd) {
        if ([code isEqualToString:@"ControlLeft"]) return 0x37; // MetaLeft (Command)
        if ([code isEqualToString:@"ControlRight"]) return 0x36;
        if ([code isEqualToString:@"MetaLeft"]) return 0x3B;    // ControlLeft
        if ([code isEqualToString:@"MetaRight"]) return 0x3E;
    }
    NSNumber *val = map[code];
    return val ? [val intValue] : -1;
}

static void handleInjectInput(NSDictionary *cmd) {
    NSString *kind = cmd[@"kind"];
    if (!kind) return;

    CGDirectDisplayID targetDisplay = CGMainDisplayID();
    NSString *target = cmd[@"target"];
    if ([target isEqualToString:@"virtual"] && gVirtualDisplayID != kCGNullDirectDisplay) {
        targetDisplay = gVirtualDisplayID;
    } else if (cmd[@"displayId"] != nil) {
        uint32_t d = [cmd[@"displayId"] unsignedIntValue];
        if (d != 0) targetDisplay = d;
    }

    CGRect bounds = CGDisplayBounds(targetDisplay);
    double nx = cmd[@"nx"] ? [cmd[@"nx"] doubleValue] : 0.5;
    double ny = cmd[@"ny"] ? [cmd[@"ny"] doubleValue] : 0.5;
    nx = MAX(0.0, MIN(1.0, nx));
    ny = MAX(0.0, MIN(1.0, ny));
    CGPoint pt = CGPointMake(bounds.origin.x + nx * bounds.size.width,
                             bounds.origin.y + ny * bounds.size.height);

    if ([kind isEqualToString:@"mousemove"]) {
        CGEventType evType = kCGEventMouseMoved;
        CGMouseButton btn = kCGMouseButtonLeft;
        if (gLeftMouseDown) {
            evType = kCGEventLeftMouseDragged;
            btn = kCGMouseButtonLeft;
        } else if (gRightMouseDown) {
            evType = kCGEventRightMouseDragged;
            btn = kCGMouseButtonRight;
        } else if (gMiddleMouseDown) {
            evType = kCGEventOtherMouseDragged;
            btn = kCGMouseButtonCenter;
        }
        CGEventRef ev = CGEventCreateMouseEvent(NULL, evType, pt, btn);
        if (ev) {
            CGEventSetFlags(ev, gActiveModifiers);
            CGEventPost(kCGHIDEventTap, ev);
            CFRelease(ev);
        }
    } else if ([kind isEqualToString:@"mousedown"] || [kind isEqualToString:@"mouseup"]) {
        BOOL isDown = [kind isEqualToString:@"mousedown"];
        int button = cmd[@"button"] ? [cmd[@"button"] intValue] : 0;
        int clickCount = cmd[@"clickCount"] ? MAX(1, [cmd[@"clickCount"] intValue]) : 1;
        CGEventType evType = kCGEventLeftMouseDown;
        CGMouseButton cgBtn = kCGMouseButtonLeft;

        if (button == 2) {
            gRightMouseDown = isDown;
            evType = isDown ? kCGEventRightMouseDown : kCGEventRightMouseUp;
            cgBtn = kCGMouseButtonRight;
        } else if (button == 1) {
            gMiddleMouseDown = isDown;
            evType = isDown ? kCGEventOtherMouseDown : kCGEventOtherMouseUp;
            cgBtn = kCGMouseButtonCenter;
        } else {
            gLeftMouseDown = isDown;
            evType = isDown ? kCGEventLeftMouseDown : kCGEventLeftMouseUp;
            cgBtn = kCGMouseButtonLeft;
        }

        CGEventRef ev = CGEventCreateMouseEvent(NULL, evType, pt, cgBtn);
        if (ev) {
            CGEventSetIntegerValueField(ev, kCGMouseEventClickState, clickCount);
            CGEventSetFlags(ev, gActiveModifiers);
            CGEventPost(kCGHIDEventTap, ev);
            CFRelease(ev);
        }
    } else if ([kind isEqualToString:@"wheel"]) {
        int32_t dx = cmd[@"dx"] ? -[cmd[@"dx"] intValue] : 0;
        int32_t dy = cmd[@"dy"] ? -[cmd[@"dy"] intValue] : 0;
        CGEventRef ev = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitPixel, 2, dy, dx);
        if (ev) {
            CGEventSetFlags(ev, gActiveModifiers);
            CGEventPost(kCGHIDEventTap, ev);
            CFRelease(ev);
        }
    } else if ([kind isEqualToString:@"keydown"] || [kind isEqualToString:@"keyup"]) {
        BOOL isDown = [kind isEqualToString:@"keydown"];
        NSString *code = cmd[@"code"] ?: @"";
        BOOL swapCtrlCmd = cmd[@"swapCtrlCmd"] ? [cmd[@"swapCtrlCmd"] boolValue] : YES;
        int keyCode = keyCodeForDOMCode(code, swapCtrlCmd);
        if (keyCode < 0) return;

        // Maintain modifier bitmask accurately
        CGEventFlags modBit = 0;
        if (keyCode == 0x37 || keyCode == 0x36) modBit = kCGEventFlagMaskCommand;
        else if (keyCode == 0x38 || keyCode == 0x3C) modBit = kCGEventFlagMaskShift;
        else if (keyCode == 0x3A || keyCode == 0x3D) modBit = kCGEventFlagMaskAlternate;
        else if (keyCode == 0x3B || keyCode == 0x3E) modBit = kCGEventFlagMaskControl;

        if (modBit != 0) {
            if (isDown) gActiveModifiers |= modBit;
            else gActiveModifiers &= ~modBit;
        }

        CGEventRef ev = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)keyCode, isDown);
        if (ev) {
            CGEventSetFlags(ev, gActiveModifiers);
            CGEventPost(kCGHIDEventTap, ev);
            CFRelease(ev);
        }
    } else if ([kind isEqualToString:@"reset_modifiers"]) {
        gLeftMouseDown = NO;
        gRightMouseDown = NO;
        gMiddleMouseDown = NO;
        gActiveModifiers = 0;
    }
}

static NSArray *listDisplaysInfo(void) {
    uint32_t maxDisplays = 16;
    CGDirectDisplayID active[16];
    uint32_t count = 0;
    CGGetActiveDisplayList(maxDisplays, active, &count);
    NSMutableArray *arr = [NSMutableArray array];
    for (uint32_t i = 0; i < count; i++) {
        CGDirectDisplayID d = active[i];
        CGRect b = CGDisplayBounds(d);
        [arr addObject:@{
            @"displayId": @(d),
            @"isMain": @(CGDisplayIsMain(d) ? YES : NO),
            @"isBuiltin": @(CGDisplayIsBuiltin(d) ? YES : NO),
            @"isVirtual": @(d == gVirtualDisplayID),
            @"width": @((int)b.size.width),
            @"height": @((int)b.size.height),
            @"pixelWidth": @(CGDisplayPixelsWide(d)),
            @"pixelHeight": @(CGDisplayPixelsHigh(d)),
            @"x": @((int)b.origin.x),
            @"y": @((int)b.origin.y)
        }];
    }
    return arr;
}

static void stopAudioTapInternal(void) {
    if (gAggDeviceID != kAudioObjectUnknown && gTapIOProcID != NULL) {
        AudioDeviceStop(gAggDeviceID, gTapIOProcID);
        AudioDeviceDestroyIOProcID(gAggDeviceID, gTapIOProcID);
        gTapIOProcID = NULL;
    }
    if (gAggDeviceID != kAudioObjectUnknown) {
        AudioHardwareDestroyAggregateDevice(gAggDeviceID);
        gAggDeviceID = kAudioObjectUnknown;
    }
    if (gTapObjectID != kAudioObjectUnknown) {
        if (@available(macOS 14.2, *)) {
            AudioHardwareDestroyProcessTap(gTapObjectID);
        }
        gTapObjectID = kAudioObjectUnknown;
    }
    if (gAudioUdpSock >= 0) {
        close(gAudioUdpSock);
        gAudioUdpSock = -1;
    }
    gSilentFramesRun = 0;
}

static NSArray<NSNumber *> *collectOwnAudioProcessObjectIDs(void) API_AVAILABLE(macos(14.2)) {
    NSMutableArray<NSNumber *> *excluded = [NSMutableArray array];
    AudioObjectPropertyAddress addr = {
        kAudioHardwarePropertyProcessObjectList,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 dataSize = 0;
    if (AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &addr, 0, NULL, &dataSize) != noErr || dataSize == 0) {
        return excluded;
    }
    UInt32 count = dataSize / sizeof(AudioObjectID);
    AudioObjectID *procIDs = (AudioObjectID *)malloc(dataSize);
    if (!procIDs) return excluded;

    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &addr, 0, NULL, &dataSize, procIDs) == noErr) {
        pid_t myPid = getpid();
        pid_t parentPid = getppid();
        AudioObjectPropertyAddress pidAddr = {
            kAudioProcessPropertyPID,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain
        };
        for (UInt32 i = 0; i < count; i++) {
            pid_t pid = -1;
            UInt32 pidSize = sizeof(pid);
            if (AudioObjectGetPropertyData(procIDs[i], &pidAddr, 0, NULL, &pidSize, &pid) == noErr && pid > 0) {
                if (pid == myPid || pid == parentPid) {
                    [excluded addObject:@(procIDs[i])];
                    continue;
                }
                char pathBuf[PROC_PIDPATHINFO_MAXSIZE] = {0};
                if (proc_pidpath(pid, pathBuf, sizeof(pathBuf)) > 0) {
                    NSString *pStr = [NSString stringWithUTF8String:pathBuf];
                    if ([pStr containsString:@"OneGlass"] || [pStr containsString:@"LanScreen"]) {
                        [excluded addObject:@(procIDs[i])];
                    }
                }
            }
        }
    }
    free(procIDs);
    return excluded;
}

static NSDictionary *handleStartAudioTap(NSDictionary *cmd) {
    if (@available(macOS 14.2, *)) {
        int udpPort = cmd[@"udpPort"] ? [cmd[@"udpPort"] intValue] : 0;
        BOOL muteLocal = cmd[@"muteLocal"] != nil ? [cmd[@"muteLocal"] boolValue] : YES;
        if (udpPort <= 0) {
            return @{ @"ok": @NO, @"error": @"Invalid udpPort for audio tap" };
        }

        stopAudioTapInternal();

        int sock = socket(AF_INET, SOCK_DGRAM, 0);
        if (sock < 0) {
            return @{ @"ok": @NO, @"error": @"Failed to open UDP socket" };
        }
        int flags = fcntl(sock, F_GETFL, 0);
        fcntl(sock, F_SETFL, flags | O_NONBLOCK);
        int noSigPipe = 1;
        setsockopt(sock, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, sizeof(noSigPipe));

        memset(&gAudioDestAddr, 0, sizeof(gAudioDestAddr));
        gAudioDestAddr.sin_family = AF_INET;
        gAudioDestAddr.sin_port = htons((uint16_t)udpPort);
        inet_pton(AF_INET, "127.0.0.1", &gAudioDestAddr.sin_addr);
        gAudioUdpSock = sock;

        Class tapCls = NSClassFromString(@"CATapDescription");
        if (!tapCls) {
            stopAudioTapInternal();
            return @{ @"ok": @NO, @"unsupportedOS": @YES, @"error": @"CATapDescription unavailable" };
        }
        NSArray<NSNumber *> *excludedProcs = collectOwnAudioProcessObjectIDs();
        CATapDescription *tap = [(CATapDescription *)[tapCls alloc] initStereoGlobalTapButExcludeProcesses:excludedProcs];
        tap.name = @"OneGlass System Audio Tap";
        tap.UUID = [NSUUID UUID];
        tap.privateTap = YES;
        tap.muteBehavior = muteLocal ? CATapMuted : CATapUnmuted;

        AudioObjectID tapID = kAudioObjectUnknown;
        OSStatus st = AudioHardwareCreateProcessTap(tap, &tapID);
        if (st != noErr || tapID == kAudioObjectUnknown) {
            stopAudioTapInternal();
            return @{ @"ok": @NO, @"error": [NSString stringWithFormat:@"AudioHardwareCreateProcessTap failed (%d)", (int)st] };
        }
        gTapObjectID = tapID;

        AudioStreamBasicDescription asbd = {0};
        UInt32 fmtSize = sizeof(asbd);
        AudioObjectPropertyAddress fmtAddr = {
            kAudioTapPropertyFormat,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain
        };
        AudioObjectGetPropertyData(tapID, &fmtAddr, 0, NULL, &fmtSize, &asbd);
        uint32_t sampleRate = asbd.mSampleRate > 0 ? (uint32_t)asbd.mSampleRate : 48000;

        NSString *aggUID = [NSString stringWithFormat:@"com.oneglass.audiotap.%@", [[NSUUID UUID] UUIDString]];
        NSDictionary *aggDesc = @{
            @(kAudioAggregateDeviceNameKey): @"OneGlass Audio Tap Device",
            @(kAudioAggregateDeviceUIDKey): aggUID,
            @(kAudioAggregateDeviceIsPrivateKey): @YES,
            @(kAudioAggregateDeviceTapAutoStartKey): @YES,
            @(kAudioAggregateDeviceTapListKey): @[
                @{
                    @(kAudioSubTapUIDKey): tap.UUID.UUIDString,
                    @(kAudioSubTapDriftCompensationKey): @NO
                }
            ]
        };

        AudioObjectID aggID = kAudioObjectUnknown;
        st = AudioHardwareCreateAggregateDevice((__bridge CFDictionaryRef)aggDesc, &aggID);
        if (st != noErr || aggID == kAudioObjectUnknown) {
            stopAudioTapInternal();
            return @{ @"ok": @NO, @"error": [NSString stringWithFormat:@"CreateAggregateDevice failed (%d)", (int)st] };
        }
        gAggDeviceID = aggID;

        if (!gAudioTapQueue) {
            gAudioTapQueue = dispatch_queue_create("com.oneglass.audiotap", DISPATCH_QUEUE_SERIAL);
        }

        AudioDeviceIOProcID procID = NULL;
        st = AudioDeviceCreateIOProcIDWithBlock(&procID, aggID, gAudioTapQueue, ^(const AudioTimeStamp *inNow, const AudioBufferList *inInputData, const AudioTimeStamp *inInputTime, AudioBufferList *outOutputData, const AudioTimeStamp *inOutputTime) {
            if (gAudioUdpSock < 0 || !inInputData || inInputData->mNumberBuffers == 0) return;

            const AudioBuffer *buf0 = &inInputData->mBuffers[0];
            if (!buf0->mData || buf0->mDataByteSize == 0) return;

            uint32_t channels = buf0->mNumberChannels >= 2 ? 2 : 1;
            uint32_t totalFloats = buf0->mDataByteSize / sizeof(float);
            uint32_t frames = channels == 2 ? (totalFloats / 2) : totalFloats;
            if (frames == 0) return;
            if (frames > 2048) frames = 2048;

            const float *src0 = (const float *)buf0->mData;
            const float *src1 = (inInputData->mNumberBuffers >= 2 && inInputData->mBuffers[1].mData)
                ? (const float *)inInputData->mBuffers[1].mData
                : NULL;

            float peak = 0.0f;
            for (uint32_t i = 0; i < totalFloats && i < 4096; i += 4) {
                float v = src0[i] < 0 ? -src0[i] : src0[i];
                if (v > peak) peak = v;
            }
            if (peak < 0.00004f) {
                gSilentFramesRun++;
                if (gSilentFramesRun > 18) return;
            } else {
                gSilentFramesRun = 0;
            }

            uint8_t packet[12 + 2048 * 4];
            packet[0] = 'L'; packet[1] = 'S'; packet[2] = 'A'; packet[3] = 'U';
            memcpy(packet + 4, &sampleRate, 4);
            uint16_t outCh = 2;
            uint16_t outFrames = (uint16_t)frames;
            memcpy(packet + 8, &outCh, 2);
            memcpy(packet + 10, &outFrames, 2);

            int16_t *dst = (int16_t *)(packet + 12);
            if (channels == 2) {
                for (uint32_t f = 0; f < frames; f++) {
                    float l = src0[f * 2];
                    float r = src0[f * 2 + 1];
                    if (l > 1.0f) l = 1.0f; else if (l < -1.0f) l = -1.0f;
                    if (r > 1.0f) r = 1.0f; else if (r < -1.0f) r = -1.0f;
                    dst[f * 2] = (int16_t)(l * 32767.0f);
                    dst[f * 2 + 1] = (int16_t)(r * 32767.0f);
                }
            } else {
                for (uint32_t f = 0; f < frames; f++) {
                    float l = src0[f];
                    float r = src1 ? src1[f] : l;
                    if (l > 1.0f) l = 1.0f; else if (l < -1.0f) l = -1.0f;
                    if (r > 1.0f) r = 1.0f; else if (r < -1.0f) r = -1.0f;
                    dst[f * 2] = (int16_t)(l * 32767.0f);
                    dst[f * 2 + 1] = (int16_t)(r * 32767.0f);
                }
            }

            size_t packetBytes = 12 + (size_t)frames * 4;
            sendto(gAudioUdpSock, packet, packetBytes, 0, (const struct sockaddr *)&gAudioDestAddr, sizeof(gAudioDestAddr));
        });

        if (st != noErr || !procID) {
            stopAudioTapInternal();
            return @{ @"ok": @NO, @"error": [NSString stringWithFormat:@"CreateIOProcID failed (%d)", (int)st] };
        }
        gTapIOProcID = procID;

        st = AudioDeviceStart(aggID, procID);
        if (st != noErr) {
            stopAudioTapInternal();
            return @{ @"ok": @NO, @"error": [NSString stringWithFormat:@"AudioDeviceStart failed (%d)", (int)st] };
        }

        return @{
            @"ok": @YES,
            @"sampleRate": @(sampleRate),
            @"muteLocal": @(muteLocal)
        };
    }
    return @{ @"ok": @NO, @"unsupportedOS": @YES, @"error": @"System audio tap requires macOS 14.2+" };
}

static void processCommandDict(NSDictionary *cmd) {
    id reqId = cmd[@"id"] ?: [NSNull null];
    NSString *action = cmd[@"action"] ?: @"";

    if ([action isEqualToString:@"inject_input"]) {
        handleInjectInput(cmd);
        return; // Fire-and-forget for sub-millisecond input throughput
    }

    NSMutableDictionary *resp = [NSMutableDictionary dictionary];
    resp[@"id"] = reqId;

    if ([action isEqualToString:@"ping"]) {
        resp[@"ok"] = @YES;
        resp[@"virtualDisplayId"] = @(gVirtualDisplayID);
        resp[@"accessibilityTrusted"] = @(AXIsProcessTrusted() ? YES : NO);
        resp[@"screenCaptureTrusted"] = @(CGPreflightScreenCaptureAccess() ? YES : NO);
    } else if ([action isEqualToString:@"check_permissions"]) {
        resp[@"ok"] = @YES;
        resp[@"accessibility"] = @(AXIsProcessTrusted() ? YES : NO);
        resp[@"screenCapture"] = @(CGPreflightScreenCaptureAccess() ? YES : NO);
    } else if ([action isEqualToString:@"request_permissions"]) {
        NSString *perm = cmd[@"type"] ?: @"all";
        if ([perm isEqualToString:@"accessibility"] || [perm isEqualToString:@"all"]) {
            NSDictionary *opts = @{ (__bridge NSString *)kAXTrustedCheckOptionPrompt: @YES };
            AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)opts);
        }
        if ([perm isEqualToString:@"screenCapture"] || [perm isEqualToString:@"all"]) {
            CGRequestScreenCaptureAccess();
        }
        resp[@"ok"] = @YES;
        resp[@"accessibility"] = @(AXIsProcessTrusted() ? YES : NO);
        resp[@"screenCapture"] = @(CGPreflightScreenCaptureAccess() ? YES : NO);
    } else if ([action isEqualToString:@"list_displays"]) {
        resp[@"ok"] = @YES;
        resp[@"displays"] = listDisplaysInfo();
    } else if ([action isEqualToString:@"create_virtual_display"]) {
        [resp addEntriesFromDictionary:handleCreateVirtualDisplay(cmd)];
    } else if ([action isEqualToString:@"configure_virtual_topology"]) {
        [resp addEntriesFromDictionary:handleConfigureVirtualTopology(cmd)];
    } else if ([action isEqualToString:@"destroy_virtual_display"]) {
        [resp addEntriesFromDictionary:handleDestroyVirtualDisplay()];
    } else if ([action isEqualToString:@"start_audio_tap"]) {
        [resp addEntriesFromDictionary:handleStartAudioTap(cmd)];
    } else if ([action isEqualToString:@"stop_audio_tap"]) {
        stopAudioTapInternal();
        resp[@"ok"] = @YES;
    } else {
        resp[@"ok"] = @NO;
        resp[@"error"] = [NSString stringWithFormat:@"Unknown action: %@", action];
    }

    sendJSON(resp);
}

static void handleTermSignal(int sig) {
    restoreDisplayGammaIfNeeded();
    _exit(0);
}

int main(int argc, const char * argv[]) {
    @autoreleasepool {
        signal(SIGTERM, handleTermSignal);
        signal(SIGINT, handleTermSignal);
        atexit(restoreDisplayGammaIfNeeded);

        // Initialize NSApplication in accessory/prohibited mode so CoreGraphics/WindowServer accepts virtual display registration cleanly
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];

        sendJSON(@{
            @"event": @"ready",
            @"pid": @(getpid()),
            @"accessibility": @(AXIsProcessTrusted() ? YES : NO),
            @"screenCapture": @(CGPreflightScreenCaptureAccess() ? YES : NO)
        });

        // Read newline-delimited JSON from stdin on a background GCD queue; dispatch CGVirtualDisplay ops on main queue
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{
            char *line = NULL;
            size_t cap = 0;
            ssize_t len = 0;
            while ((len = getline(&line, &cap, stdin)) > 0) {
                @autoreleasepool {
                    NSData *data = [NSData dataWithBytes:line length:len];
                    NSError *err = nil;
                    NSDictionary *cmd = [NSJSONSerialization JSONObjectWithData:data options:0 error:&err];
                    if ([cmd isKindOfClass:[NSDictionary class]]) {
                        NSString *action = cmd[@"action"];
                        if ([action isEqualToString:@"inject_input"]) {
                            // CGEventPost is thread-safe and fastest right on USER_INTERACTIVE queue
                            handleInjectInput(cmd);
                        } else {
                            dispatch_sync(dispatch_get_main_queue(), ^{
                                processCommandDict(cmd);
                            });
                        }
                    }
                }
            }
            if (line) free(line);
            dispatch_async(dispatch_get_main_queue(), ^{
                restoreDisplayGammaIfNeeded();
                stopAudioTapInternal();
                gVirtualDisplay = nil;
                exit(0);
            });
        });

        [[NSRunLoop mainRunLoop] run];
    }
    return 0;
}
