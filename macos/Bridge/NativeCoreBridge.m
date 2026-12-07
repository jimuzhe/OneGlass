#import "NativeCoreBridge.h"
#import <ApplicationServices/ApplicationServices.h>
#import <AppKit/AppKit.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreAudio/AudioHardwareTapping.h>
#import <CoreAudio/CATapDescription.h>
#import <IOKit/IOKitLib.h>
#import <IOKit/pwr_mgt/IOPMLib.h>
#include <errno.h>
#include <fcntl.h>
#include <libproc.h>
#include <limits.h>
#include <signal.h>
#include <sys/stat.h>
#include <unistd.h>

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
- (void)setDispatchQueue:(dispatch_queue_t)queue;
@end

@interface CGVirtualDisplay : NSObject
@property (readonly, nonatomic) unsigned int displayID;
- (instancetype)initWithDescriptor:(CGVirtualDisplayDescriptor *)descriptor;
- (BOOL)applySettings:(CGVirtualDisplaySettings *)settings;
@end

static CGVirtualDisplay *gVirtualDisplay = nil;
static CGDirectDisplayID gVirtualDisplayID = kCGNullDirectDisplay;
static dispatch_queue_t gVirtDispQueue = NULL;
static BOOL gBuiltinDimmed = NO;

static void pauseMicros(useconds_t usec) {
    if (usec > 0) {
        usleep(usec);
    }
}

static BOOL gLeftDown = NO;
static BOOL gRightDown = NO;
static BOOL gMiddleDown = NO;
static CGEventFlags gModifiers = 0;

static AudioObjectID gTapID = kAudioObjectUnknown;
static AudioObjectID gAggID = kAudioObjectUnknown;
static AudioDeviceIOProcID gIOProcID = NULL;
static dispatch_queue_t gAudioQueue = NULL;
static int gSilentRun = 0;

static IOPMAssertionID gDisplaySleepAssertID = kIOPMNullAssertionID;
static IOPMAssertionID gSystemSleepAssertID = kIOPMNullAssertionID;
static char gClamshellGuardFile[PATH_MAX] = {0};
static char gClamshellSessionFile[PATH_MAX] = {0};
static char gClamshellWatchdogPidFile[PATH_MAX] = {0};

static void releaseIdleSleepAssertions(void) {
    if (gDisplaySleepAssertID != kIOPMNullAssertionID) {
        IOPMAssertionRelease(gDisplaySleepAssertID);
        gDisplaySleepAssertID = kIOPMNullAssertionID;
    }
    if (gSystemSleepAssertID != kIOPMNullAssertionID) {
        IOPMAssertionRelease(gSystemSleepAssertID);
        gSystemSleepAssertID = kIOPMNullAssertionID;
    }
}

static void unlinkClamshellControlFiles(void) {
    if (gClamshellSessionFile[0] != '\0') {
        unlink(gClamshellSessionFile);
    }
    if (gClamshellGuardFile[0] != '\0') {
        unlink(gClamshellGuardFile);
    }
}

static void restoreGammaIfNeeded(void) {
    if (gBuiltinDimmed) {
        CGDisplayRestoreColorSyncSettings();
        gBuiltinDimmed = NO;
    }
}

static void onAtexitCleanup(void) {
    unlinkClamshellControlFiles();
    releaseIdleSleepAssertions();
    restoreGammaIfNeeded();
}

static void onSignalCleanup(int sig) {
    (void)sig;
    unlinkClamshellControlFiles();
    restoreGammaIfNeeded();
    _exit(0);
}

void OGInstallSignalCleanupHandlers(void) {
    signal(SIGTERM, onSignalCleanup);
    signal(SIGINT, onSignalCleanup);
    atexit(onAtexitCleanup);
}

void OGSetIdleSleepAssertion(BOOL active, NSString *reason) {
    if (active) {
        CFStringRef cfReason = (__bridge CFStringRef)(reason.length > 0 ? reason : @"OneGlass Active Session");
        if (gDisplaySleepAssertID == kIOPMNullAssertionID) {
            IOPMAssertionID aid = kIOPMNullAssertionID;
            if (IOPMAssertionCreateWithName(kIOPMAssertPreventUserIdleDisplaySleep, kIOPMAssertionLevelOn, cfReason, &aid) == kIOReturnSuccess) {
                gDisplaySleepAssertID = aid;
            }
        }
        if (gSystemSleepAssertID == kIOPMNullAssertionID) {
            IOPMAssertionID sid = kIOPMNullAssertionID;
            if (IOPMAssertionCreateWithName(kIOPMAssertPreventUserIdleSystemSleep, kIOPMAssertionLevelOn, cfReason, &sid) == kIOReturnSuccess) {
                gSystemSleepAssertID = sid;
            }
        }
    } else {
        releaseIdleSleepAssertions();
    }
}

BOOL OGIsKernelClamshellSleepDisabled(void) {
    io_service_t rootDomain = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("IOPMrootDomain"));
    if (rootDomain == IO_OBJECT_NULL) {
        return NO;
    }
    CFTypeRef prop = IORegistryEntryCreateCFProperty(rootDomain, CFSTR("SleepDisabled"), kCFAllocatorDefault, 0);
    IOObjectRelease(rootDomain);
    if (!prop) {
        return NO;
    }
    BOOL disabled = NO;
    if (CFGetTypeID(prop) == CFBooleanGetTypeID()) {
        disabled = CFBooleanGetValue((CFBooleanRef)prop) ? YES : NO;
    } else if (CFGetTypeID(prop) == CFNumberGetTypeID()) {
        int val = 0;
        if (CFNumberGetValue((CFNumberRef)prop, kCFNumberIntType, &val)) {
            disabled = (val != 0);
        }
    }
    CFRelease(prop);
    return disabled;
}

static void populateClamshellPaths(NSString *guardDirPath) {
    if (guardDirPath.length == 0) return;
    [[NSFileManager defaultManager] createDirectoryAtPath:guardDirPath
                              withIntermediateDirectories:YES
                                               attributes:@{NSFilePosixPermissions: @(0700)}
                                                    error:nil];
    pid_t pid = getpid();
    NSString *gPath = [guardDirPath stringByAppendingPathComponent:[NSString stringWithFormat:@"guard-%d", pid]];
    NSString *sPath = [guardDirPath stringByAppendingPathComponent:[NSString stringWithFormat:@"session-%d", pid]];
    NSString *wPath = [guardDirPath stringByAppendingPathComponent:[NSString stringWithFormat:@"wdpid-%d", pid]];
    strlcpy(gClamshellGuardFile, gPath.fileSystemRepresentation, sizeof(gClamshellGuardFile));
    strlcpy(gClamshellSessionFile, sPath.fileSystemRepresentation, sizeof(gClamshellSessionFile));
    strlcpy(gClamshellWatchdogPidFile, wPath.fileSystemRepresentation, sizeof(gClamshellWatchdogPidFile));
}

static NSString *shSingleQuote(NSString *str) {
    return [NSString stringWithFormat:@"'%@'", [str stringByReplacingOccurrencesOfString:@"'" withString:@"'\\''"]];
}

BOOL OGIsClamshellGuardArmed(NSString *guardDirPath) {
    populateClamshellPaths(guardDirPath);
    if (gClamshellGuardFile[0] == '\0' || access(gClamshellGuardFile, F_OK) != 0) {
        return NO;
    }
    if (gClamshellWatchdogPidFile[0] == '\0' || access(gClamshellWatchdogPidFile, R_OK) != 0) {
        return NO;
    }
    NSString *pidStr = [NSString stringWithContentsOfFile:[NSString stringWithUTF8String:gClamshellWatchdogPidFile]
                                                 encoding:NSUTF8StringEncoding
                                                    error:nil];
    int wpid = [[pidStr stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]] intValue];
    if (wpid <= 1) {
        return NO;
    }
    if (kill((pid_t)wpid, 0) == 0 || errno == EPERM) {
        return YES;
    }
    return NO;
}

BOOL OGEnsureClamshellGuardArmed(NSString *guardDirPath) {
    if (OGIsClamshellGuardArmed(guardDirPath)) {
        return YES;
    }
    populateClamshellPaths(guardDirPath);
    if (gClamshellGuardFile[0] == '\0') {
        return NO;
    }

    int fd = open(gClamshellGuardFile, O_CREAT | O_WRONLY | O_TRUNC, 0600);
    if (fd >= 0) {
        close(fd);
    } else {
        return NO;
    }
    unlink(gClamshellWatchdogPidFile);

    pid_t myPid = getpid();
    NSString *qGuard = shSingleQuote([NSString stringWithUTF8String:gClamshellGuardFile]);
    NSString *qSess = shSingleQuote([NSString stringWithUTF8String:gClamshellSessionFile]);
    NSString *qWdpid = shSingleQuote([NSString stringWithUTF8String:gClamshellWatchdogPidFile]);

    NSString *shCmd = [NSString stringWithFormat:
        @"( cur=0; "
        @"while kill -0 %d 2>/dev/null && [ -f %@ ]; do "
        @"if [ -f %@ ]; then "
        @"if [ \"$cur\" != \"1\" ]; then /usr/bin/pmset -a disablesleep 1 >/dev/null 2>&1; cur=1; fi; "
        @"else "
        @"if [ \"$cur\" != \"0\" ]; then /usr/bin/pmset -a disablesleep 0 >/dev/null 2>&1; cur=0; fi; "
        @"fi; "
        @"/bin/sleep 0.4; "
        @"done; "
        @"/usr/bin/pmset -a disablesleep 0 >/dev/null 2>&1; "
        @"/bin/rm -f %@ %@ %@ "
        @") </dev/null >/dev/null 2>&1 & "
        @"echo $! > %@ && /bin/chmod 644 %@",
        myPid, qGuard, qSess, qWdpid, qGuard, qSess, qWdpid, qWdpid
    ];

    NSString *escapedForAppleScript = [[shCmd stringByReplacingOccurrencesOfString:@"\\" withString:@"\\\\"]
        stringByReplacingOccurrencesOfString:@"\"" withString:@"\\\""];
    NSString *appleScript = [NSString stringWithFormat:@"do shell script \"%@\" with administrator privileges", escapedForAppleScript];

    NSTask *task = [[NSTask alloc] init];
    task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/osascript"];
    task.arguments = @[@"-e", appleScript];
    task.standardOutput = [NSPipe pipe];
    task.standardError = [NSPipe pipe];

    NSError *launchErr = nil;
    if (![task launchAndReturnError:&launchErr]) {
        unlink(gClamshellGuardFile);
        return NO;
    }
    [task waitUntilExit];
    if (task.terminationStatus != 0) {
        unlink(gClamshellGuardFile);
        return NO;
    }

    for (int i = 0; i < 15; i++) {
        if (OGIsClamshellGuardArmed(guardDirPath)) {
            return YES;
        }
        pauseMicros(20000);
    }
    return OGIsClamshellGuardArmed(guardDirPath);
}

void OGSetClamshellSessionActive(NSString *guardDirPath, BOOL active) {
    populateClamshellPaths(guardDirPath);
    if (gClamshellSessionFile[0] == '\0') return;
    if (active) {
        int fd = open(gClamshellSessionFile, O_CREAT | O_WRONLY | O_TRUNC, 0600);
        if (fd >= 0) {
            close(fd);
        }
    } else {
        unlink(gClamshellSessionFile);
    }
}

void OGDisarmClamshellGuard(NSString *guardDirPath) {
    populateClamshellPaths(guardDirPath);
    unlinkClamshellControlFiles();
}

BOOL OGCheckPermissions(BOOL *outAccessibility, BOOL *outScreenCapture) {
    if (outAccessibility) *outAccessibility = AXIsProcessTrusted() ? YES : NO;
    if (outScreenCapture) *outScreenCapture = CGPreflightScreenCaptureAccess() ? YES : NO;
    return YES;
}

void OGRequestPermission(NSString *kind) {
    if ([kind isEqualToString:@"accessibility"] || [kind isEqualToString:@"all"]) {
        NSDictionary *opts = @{ (__bridge NSString *)kAXTrustedCheckOptionPrompt: @YES };
        AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)opts);
        CGRequestPostEventAccess();
        NSURL *url = [NSURL URLWithString:@"x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"];
        if (url) [[NSWorkspace sharedWorkspace] openURL:url];
    }
    if ([kind isEqualToString:@"screenCapture"] || [kind isEqualToString:@"all"]) {
        NSURL *url = [NSURL URLWithString:@"x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"];
        if (url) [[NSWorkspace sharedWorkspace] openURL:url];
    }
}

static CGDirectDisplayID findPhysicalBaseDisplay(CGDirectDisplayID excludeID) {
    CGDirectDisplayID list[16];
    uint32_t count = 0;
    if (CGGetActiveDisplayList(16, list, &count) != kCGErrorSuccess || count == 0) {
        return CGMainDisplayID();
    }
    for (uint32_t i = 0; i < count; i++) {
        if (list[i] != excludeID && CGDisplayIsBuiltin(list[i])) {
            return list[i];
        }
    }
    for (uint32_t i = 0; i < count; i++) {
        if (list[i] != excludeID) {
            return list[i];
        }
    }
    return CGMainDisplayID();
}

static CGDisplayModeRef copyMatchingDisplayModeIfNeeded(CGDirectDisplayID dID, uint32_t w, uint32_t h, BOOL hiDPI) {
    CGRect curB = CGDisplayBounds(dID);
    size_t curPW = CGDisplayPixelsWide(dID);
    size_t wantPW = hiDPI ? ((size_t)w * 2) : (size_t)w;
    if ((uint32_t)curB.size.width == w && (uint32_t)curB.size.height == h && curPW == wantPW) {
        return NULL;
    }

    NSDictionary *opts = @{ (__bridge NSString *)kCGDisplayShowDuplicateLowResolutionModes: @YES };
    CFArrayRef modes = CGDisplayCopyAllDisplayModes(dID, (__bridge CFDictionaryRef)opts);
    if (!modes) return NULL;
    CGDisplayModeRef best = NULL;
    CGDisplayModeRef fallback = NULL;
    CFIndex n = CFArrayGetCount(modes);
    for (CFIndex i = 0; i < n; i++) {
        CGDisplayModeRef m = (CGDisplayModeRef)CFArrayGetValueAtIndex(modes, i);
        size_t lw = CGDisplayModeGetWidth(m);
        size_t lh = CGDisplayModeGetHeight(m);
        size_t pw = CGDisplayModeGetPixelWidth(m);
        if (lw == w && lh == h) {
            if (hiDPI && pw == w * 2) { best = m; break; }
            if (!hiDPI && pw == w) { best = m; break; }
            if (!fallback) fallback = m;
        }
    }
    CGDisplayModeRef chosen = best ? best : fallback;
    if (chosen) {
        CGDisplayModeRetain(chosen);
    }
    CFRelease(modes);
    return chosen;
}

static void applyModeAndTopology(
    CGDirectDisplayID virtID,
    uint32_t targetW,
    uint32_t targetH,
    BOOL hiDPI,
    BOOL checkMode,
    NSString *displayMode,
    NSString *placement
) {
    if (virtID == kCGNullDirectDisplay) return;
    if (![displayMode isEqualToString:@"second_only"]) {
        restoreGammaIfNeeded();
    }
    CGDisplayModeRef modeToSet = checkMode ? copyMatchingDisplayModeIfNeeded(virtID, targetW, targetH, hiDPI) : NULL;
    CGDirectDisplayID physID = findPhysicalBaseDisplay(virtID);
    if (physID == kCGNullDirectDisplay || physID == virtID) {
        restoreGammaIfNeeded();
        if (modeToSet) {
            CGDisplayConfigRef soloCfg = NULL;
            if (CGBeginDisplayConfiguration(&soloCfg) == kCGErrorSuccess && soloCfg) {
                CGConfigureDisplayWithDisplayMode(soloCfg, virtID, modeToSet, NULL);
                CGConfigureDisplayOrigin(soloCfg, virtID, 0, 0);
                CGCompleteDisplayConfiguration(soloCfg, kCGConfigureForSession);
            }
            CGDisplayModeRelease(modeToSet);
        }
        return;
    }

    CGRect physB = CGDisplayBounds(physID);
    CGRect virtB = CGDisplayBounds(virtID);
    int32_t physW = MAX(1, (int32_t)physB.size.width);
    int32_t physH = MAX(1, (int32_t)physB.size.height);
    int32_t virtW = targetW > 0 ? (int32_t)targetW : MAX(1, (int32_t)virtB.size.width);
    int32_t virtH = targetH > 0 ? (int32_t)targetH : MAX(1, (int32_t)virtB.size.height);

    CGDisplayConfigRef cfg = NULL;
    if (CGBeginDisplayConfiguration(&cfg) != kCGErrorSuccess || !cfg) {
        if (modeToSet) CGDisplayModeRelease(modeToSet);
        return;
    }

    if (modeToSet) {
        CGConfigureDisplayWithDisplayMode(cfg, virtID, modeToSet, NULL);
    }
    CGConfigureDisplayMirrorOfDisplay(cfg, virtID, kCGNullDirectDisplay);
    CGConfigureDisplayMirrorOfDisplay(cfg, physID, kCGNullDirectDisplay);

    if ([displayMode isEqualToString:@"main"]) {
        int32_t px = -physW;
        int32_t py = (virtH - physH) / 2;
        if ([placement isEqualToString:@"left"]) { px = virtW; py = (virtH - physH) / 2; }
        else if ([placement isEqualToString:@"top"]) { px = (virtW - physW) / 2; py = virtH; }
        else if ([placement isEqualToString:@"bottom"]) { px = (virtW - physW) / 2; py = -physH; }
        CGConfigureDisplayOrigin(cfg, virtID, 0, 0);
        CGConfigureDisplayOrigin(cfg, physID, px, py);
    } else if ([displayMode isEqualToString:@"second_only"]) {
        CGConfigureDisplayOrigin(cfg, virtID, 0, 0);
        CGConfigureDisplayOrigin(cfg, physID, -physW + 1, virtH);
    } else {
        int32_t vx = physW;
        int32_t vy = (physH - virtH) / 2;
        if ([placement isEqualToString:@"left"]) { vx = -virtW; vy = (physH - virtH) / 2; }
        else if ([placement isEqualToString:@"top"]) { vx = (physW - virtW) / 2; vy = -virtH; }
        else if ([placement isEqualToString:@"bottom"]) { vx = (physW - virtW) / 2; vy = physH; }
        CGConfigureDisplayOrigin(cfg, physID, 0, 0);
        CGConfigureDisplayOrigin(cfg, virtID, vx, vy);
    }

    CGCompleteDisplayConfiguration(cfg, kCGConfigureForSession);
    if (modeToSet) CGDisplayModeRelease(modeToSet);

    if ([displayMode isEqualToString:@"second_only"]) {
        CGSetDisplayTransferByFormula(physID, 0.0f, 0.0f, 1.0f, 0.0f, 0.0f, 1.0f, 0.0f, 0.0f, 1.0f);
        gBuiltinDimmed = YES;
    }
}

BOOL OGCreateOrUpdateVirtualDisplay(
    uint32_t width,
    uint32_t height,
    double refreshRate,
    BOOL hiDPI,
    NSString *displayMode,
    NSString *placement,
    uint32_t *outDisplayID,
    CGRect *outBounds
) {
    if (gVirtualDisplay != nil && gVirtualDisplayID != kCGNullDirectDisplay) {
        CGRect cur = CGDisplayBounds(gVirtualDisplayID);
        if ((uint32_t)cur.size.width == width && (uint32_t)cur.size.height == height) {
            applyModeAndTopology(gVirtualDisplayID, width, height, hiDPI, NO, displayMode, placement);
            if (outDisplayID) *outDisplayID = gVirtualDisplayID;
            if (outBounds) *outBounds = CGDisplayBounds(gVirtualDisplayID);
            return YES;
        }
        restoreGammaIfNeeded();
        gVirtualDisplay = nil;
        gVirtualDisplayID = kCGNullDirectDisplay;
        pauseMicros(50000);
    }

    uint32_t maxW = hiDPI ? MAX(width * 2, 7680) : MAX(width, 3840);
    uint32_t maxH = hiDPI ? MAX(height * 2, 4320) : MAX(height, 2160);

    if (!gVirtDispQueue) {
        gVirtDispQueue = dispatch_queue_create("com.oneglass.virtualdisplay", DISPATCH_QUEUE_SERIAL);
    }

    CGVirtualDisplayDescriptor *desc = [[CGVirtualDisplayDescriptor alloc] init];
    desc.name = @"OneGlass Display";
    desc.maxPixelsWide = maxW;
    desc.maxPixelsHigh = maxH;
    desc.sizeInMillimeters = CGSizeMake(597.0, 336.0);
    desc.vendorID = 0x4C53;
    desc.productID = 0x2560;
    desc.serialNum = 0x0001;
    desc.redPrimary = CGPointMake(0.6797, 0.3203);
    desc.greenPrimary = CGPointMake(0.2646, 0.6904);
    desc.bluePrimary = CGPointMake(0.1504, 0.0601);
    desc.whitePoint = CGPointMake(0.3127, 0.3290);
    if ([desc respondsToSelector:@selector(setDispatchQueue:)]) {
        [desc setDispatchQueue:gVirtDispQueue];
    }

    CGVirtualDisplay *vd = [[CGVirtualDisplay alloc] initWithDescriptor:desc];
    if (!vd) return NO;

    NSMutableArray<CGVirtualDisplayMode *> *modes = [NSMutableArray array];
    [modes addObject:[[CGVirtualDisplayMode alloc] initWithWidth:width height:height refreshRate:refreshRate]];
    if (hiDPI) {
        [modes addObject:[[CGVirtualDisplayMode alloc] initWithWidth:width * 2 height:height * 2 refreshRate:refreshRate]];
    }

    CGVirtualDisplaySettings *settings = [[CGVirtualDisplaySettings alloc] init];
    settings.hiDPI = hiDPI ? 1 : 0;
    settings.modes = modes;
    if (![vd applySettings:settings] || vd.displayID == 0) {
        return NO;
    }

    gVirtualDisplay = vd;
    gVirtualDisplayID = vd.displayID;

    for (int i = 0; i < 20; i++) {
        if (CGDisplayBounds(gVirtualDisplayID).size.width >= 320) break;
        pauseMicros(12000);
    }
    applyModeAndTopology(gVirtualDisplayID, width, height, hiDPI, YES, displayMode, placement);

    if (outDisplayID) *outDisplayID = gVirtualDisplayID;
    if (outBounds) *outBounds = CGDisplayBounds(gVirtualDisplayID);
    return YES;
}

BOOL OGConfigureVirtualTopology(NSString *displayMode, NSString *placement, CGRect *outBounds) {
    if (gVirtualDisplay == nil || gVirtualDisplayID == kCGNullDirectDisplay) return NO;
    applyModeAndTopology(gVirtualDisplayID, 0, 0, YES, NO, displayMode, placement);
    if (outBounds) *outBounds = CGDisplayBounds(gVirtualDisplayID);
    return YES;
}

void OGDestroyVirtualDisplay(void) {
    restoreGammaIfNeeded();
    gVirtualDisplay = nil;
    gVirtualDisplayID = kCGNullDirectDisplay;
}

uint32_t OGGetActiveVirtualDisplayID(void) {
    return gVirtualDisplayID;
}

BOOL OGHasOnlinePhysicalDisplay(void) {
    CGDirectDisplayID active[16];
    uint32_t count = 0;
    if (CGGetActiveDisplayList(16, active, &count) != kCGErrorSuccess) {
        return NO;
    }
    for (uint32_t i = 0; i < count; i++) {
        if (active[i] != gVirtualDisplayID) {
            return YES;
        }
    }
    return NO;
}

void OGStopSystemAudioTap(void) {
    if (gAggID != kAudioObjectUnknown && gIOProcID != NULL) {
        AudioDeviceStop(gAggID, gIOProcID);
        AudioDeviceDestroyIOProcID(gAggID, gIOProcID);
        gIOProcID = NULL;
    }
    if (gAggID != kAudioObjectUnknown) {
        AudioHardwareDestroyAggregateDevice(gAggID);
        gAggID = kAudioObjectUnknown;
    }
    if (gTapID != kAudioObjectUnknown) {
        if (@available(macOS 14.2, *)) {
            AudioHardwareDestroyProcessTap(gTapID);
        }
        gTapID = kAudioObjectUnknown;
    }
    gSilentRun = 0;
}

static NSArray<NSNumber *> *collectSelfAudioProcs(void) API_AVAILABLE(macos(14.2)) {
    NSMutableArray<NSNumber *> *excluded = [NSMutableArray array];
    AudioObjectPropertyAddress addr = {
        kAudioHardwarePropertyProcessObjectList,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 sz = 0;
    if (AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &addr, 0, NULL, &sz) != noErr || sz == 0) {
        return excluded;
    }
    UInt32 count = sz / sizeof(AudioObjectID);
    AudioObjectID *ids = (AudioObjectID *)malloc(sz);
    if (!ids) return excluded;
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &addr, 0, NULL, &sz, ids) == noErr) {
        pid_t myPid = getpid();
        AudioObjectPropertyAddress pidAddr = {
            kAudioProcessPropertyPID,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain
        };
        for (UInt32 i = 0; i < count; i++) {
            pid_t pid = -1;
            UInt32 pSz = sizeof(pid);
            if (AudioObjectGetPropertyData(ids[i], &pidAddr, 0, NULL, &pSz, &pid) == noErr && pid == myPid) {
                [excluded addObject:@(ids[i])];
            }
        }
    }
    free(ids);
    return excluded;
}

BOOL OGStartSystemAudioTap(BOOL muteLocal, OGAudioPcmBlock callback) {
    if (@available(macOS 14.2, *)) {
        OGStopSystemAudioTap();
        Class tapCls = NSClassFromString(@"CATapDescription");
        if (!tapCls) return NO;

        NSArray<NSNumber *> *excluded = collectSelfAudioProcs();
        CATapDescription *tap = [(CATapDescription *)[tapCls alloc] initStereoGlobalTapButExcludeProcesses:excluded];
        tap.name = @"OneGlass Audio Tap";
        tap.UUID = [NSUUID UUID];
        tap.privateTap = YES;
        tap.muteBehavior = muteLocal ? CATapMuted : CATapUnmuted;

        AudioObjectID tapID = kAudioObjectUnknown;
        if (AudioHardwareCreateProcessTap(tap, &tapID) != noErr || tapID == kAudioObjectUnknown) {
            return NO;
        }
        gTapID = tapID;

        AudioStreamBasicDescription asbd = {0};
        UInt32 fmtSz = sizeof(asbd);
        AudioObjectPropertyAddress fmtAddr = {
            kAudioTapPropertyFormat,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain
        };
        AudioObjectGetPropertyData(tapID, &fmtAddr, 0, NULL, &fmtSz, &asbd);
        uint32_t sampleRate = asbd.mSampleRate > 0 ? (uint32_t)asbd.mSampleRate : 48000;
        BOOL isFloatTap = (asbd.mFormatFlags & kAudioFormatFlagIsFloat) != 0;
        BOOL isSignedInt16 = (!isFloatTap && asbd.mBitsPerChannel == 16);
        if (!isFloatTap && !isSignedInt16) {
            OGStopSystemAudioTap();
            return NO;
        }

        NSString *aggUID = [NSString stringWithFormat:@"com.oneglass.tap.%@", [[NSUUID UUID] UUIDString]];
        NSDictionary *aggDesc = @{
            @(kAudioAggregateDeviceNameKey): @"OneGlass Tap Aggregate",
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
        if (AudioHardwareCreateAggregateDevice((__bridge CFDictionaryRef)aggDesc, &aggID) != noErr || aggID == kAudioObjectUnknown) {
            OGStopSystemAudioTap();
            return NO;
        }
        gAggID = aggID;

        if (!gAudioQueue) {
            gAudioQueue = dispatch_queue_create("com.oneglass.audiotap", DISPATCH_QUEUE_SERIAL);
        }

        OGAudioPcmBlock cbCopy = [callback copy];
        AudioDeviceIOProcID procID = NULL;
        OSStatus st = AudioDeviceCreateIOProcIDWithBlock(&procID, aggID, gAudioQueue, ^(const AudioTimeStamp *inNow, const AudioBufferList *inInputData, const AudioTimeStamp *inInputTime, AudioBufferList *outOutputData, const AudioTimeStamp *inOutputTime) {
            if (!inInputData || inInputData->mNumberBuffers == 0) return;
            const AudioBuffer *b0 = &inInputData->mBuffers[0];
            if (!b0->mData || b0->mDataByteSize == 0) return;

            uint32_t ch = b0->mNumberChannels >= 2 ? 2 : 1;
            uint32_t bytesPerSample = isFloatTap ? sizeof(float) : sizeof(int16_t);
            uint32_t totalSamples = b0->mDataByteSize / bytesPerSample;
            uint32_t frames = ch == 2 ? (totalSamples / 2) : totalSamples;
            if (frames == 0) return;

            int16_t pcmChunk[320 * 2];
            uint32_t offset = 0;
            while (offset < frames) {
                uint32_t take = MIN(320U, frames - offset);
                float peak = 0.0f;
                if (isFloatTap) {
                    const float *src0 = (const float *)b0->mData;
                    const float *src1 = (inInputData->mNumberBuffers >= 2 && inInputData->mBuffers[1].mData)
                        ? (const float *)inInputData->mBuffers[1].mData
                        : NULL;
                    for (uint32_t f = 0; f < take; f++) {
                        uint32_t idx = offset + f;
                        float l = (ch == 2) ? src0[idx * 2] : src0[idx];
                        float r = (ch == 2) ? src0[idx * 2 + 1] : (src1 ? src1[idx] : l);
                        if (!isfinite(l)) l = 0.0f;
                        if (!isfinite(r)) r = 0.0f;
                        float al = l < 0 ? -l : l;
                        float ar = r < 0 ? -r : r;
                        if (al > peak) peak = al;
                        if (ar > peak) peak = ar;
                        l = MAX(-1.0f, MIN(1.0f, l));
                        r = MAX(-1.0f, MIN(1.0f, r));
                        pcmChunk[f * 2] = (int16_t)(l * 32767.0f);
                        pcmChunk[f * 2 + 1] = (int16_t)(r * 32767.0f);
                    }
                } else {
                    const int16_t *src0 = (const int16_t *)b0->mData;
                    const int16_t *src1 = (inInputData->mNumberBuffers >= 2 && inInputData->mBuffers[1].mData)
                        ? (const int16_t *)inInputData->mBuffers[1].mData
                        : NULL;
                    for (uint32_t f = 0; f < take; f++) {
                        uint32_t idx = offset + f;
                        int16_t l = (ch == 2) ? src0[idx * 2] : src0[idx];
                        int16_t r = (ch == 2) ? src0[idx * 2 + 1] : (src1 ? src1[idx] : l);
                        float al = (l < 0 ? -(float)l : (float)l) / 32768.0f;
                        float ar = (r < 0 ? -(float)r : (float)r) / 32768.0f;
                        if (al > peak) peak = al;
                        if (ar > peak) peak = ar;
                        pcmChunk[f * 2] = l;
                        pcmChunk[f * 2 + 1] = r;
                    }
                }
                if (peak >= 0.0003f) {
                    cbCopy(pcmChunk, take, sampleRate);
                }
                offset += take;
            }
        });

        if (st != noErr || !procID) {
            OGStopSystemAudioTap();
            return NO;
        }
        gIOProcID = procID;
        if (AudioDeviceStart(aggID, procID) != noErr) {
            OGStopSystemAudioTap();
            return NO;
        }
        return YES;
    }
    return NO;
}

static CGPoint resolveTargetPoint(uint32_t targetDisplayID, BOOL useVirtualDisplay, double nx, double ny) {
    CGDirectDisplayID dID = CGMainDisplayID();
    if (useVirtualDisplay && gVirtualDisplayID != kCGNullDirectDisplay) {
        dID = gVirtualDisplayID;
    } else if (targetDisplayID != 0) {
        dID = targetDisplayID;
    }
    CGRect b = CGDisplayBounds(dID);
    double cx = MAX(0.0, MIN(1.0, nx));
    double cy = MAX(0.0, MIN(1.0, ny));
    return CGPointMake(b.origin.x + cx * b.size.width, b.origin.y + cy * b.size.height);
}

void OGInjectMouseMove(uint32_t targetDisplayID, BOOL useVirtualDisplay, double nx, double ny) {
    CGPoint pt = resolveTargetPoint(targetDisplayID, useVirtualDisplay, nx, ny);
    CGEventType t = kCGEventMouseMoved;
    CGMouseButton b = kCGMouseButtonLeft;
    if (gLeftDown) { t = kCGEventLeftMouseDragged; b = kCGMouseButtonLeft; }
    else if (gRightDown) { t = kCGEventRightMouseDragged; b = kCGMouseButtonRight; }
    else if (gMiddleDown) { t = kCGEventOtherMouseDragged; b = kCGMouseButtonCenter; }
    CGEventRef ev = CGEventCreateMouseEvent(NULL, t, pt, b);
    if (ev) {
        CGEventSetFlags(ev, gModifiers);
        CGEventPost(kCGHIDEventTap, ev);
        CFRelease(ev);
    }
}

void OGInjectMouseButton(uint32_t targetDisplayID, BOOL useVirtualDisplay, double nx, double ny, int button, BOOL isDown, int clickCount) {
    CGPoint pt = resolveTargetPoint(targetDisplayID, useVirtualDisplay, nx, ny);
    CGEventType t = kCGEventLeftMouseDown;
    CGMouseButton b = kCGMouseButtonLeft;
    if (button == 2) {
        gRightDown = isDown;
        t = isDown ? kCGEventRightMouseDown : kCGEventRightMouseUp;
        b = kCGMouseButtonRight;
    } else if (button == 1) {
        gMiddleDown = isDown;
        t = isDown ? kCGEventOtherMouseDown : kCGEventOtherMouseUp;
        b = kCGMouseButtonCenter;
    } else {
        gLeftDown = isDown;
        t = isDown ? kCGEventLeftMouseDown : kCGEventLeftMouseUp;
        b = kCGMouseButtonLeft;
    }
    CGEventRef ev = CGEventCreateMouseEvent(NULL, t, pt, b);
    if (ev) {
        CGEventSetIntegerValueField(ev, kCGMouseEventClickState, MAX(1, clickCount));
        CGEventSetFlags(ev, gModifiers);
        CGEventPost(kCGHIDEventTap, ev);
        CFRelease(ev);
    }
}

void OGInjectScrollWheel(int32_t dx, int32_t dy) {
    CGEventRef ev = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitPixel, 2, -dy, -dx);
    if (ev) {
        CGEventSetFlags(ev, gModifiers);
        CGEventPost(kCGHIDEventTap, ev);
        CFRelease(ev);
    }
}

static int macKeyCode(NSString *code, BOOL swapCtrlCmd) {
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
            @"ControlRight": @0x3E, @"Delete": @0x75, @"Home": @0x73, @"End": @0x77,
            @"PageUp": @0x74, @"PageDown": @0x79, @"F1": @0x7A, @"F2": @0x78,
            @"F3": @0x63, @"F4": @0x76, @"F5": @0x60, @"F6": @0x61, @"F7": @0x62,
            @"F8": @0x64, @"F9": @0x65, @"F10": @0x6D, @"F11": @0x67, @"F12": @0x6F,
            @"ArrowLeft": @0x7B, @"ArrowRight": @0x7C, @"ArrowDown": @0x7D, @"ArrowUp": @0x7E
        };
    });
    if (swapCtrlCmd) {
        if ([code isEqualToString:@"ControlLeft"]) return 0x37;
        if ([code isEqualToString:@"ControlRight"]) return 0x36;
        if ([code isEqualToString:@"MetaLeft"]) return 0x3B;
        if ([code isEqualToString:@"MetaRight"]) return 0x3E;
    }
    NSNumber *v = map[code];
    return v ? [v intValue] : -1;
}

void OGInjectKeyCode(NSString *domCode, BOOL isDown, BOOL swapCtrlCmd) {
    int kc = macKeyCode(domCode, swapCtrlCmd);
    if (kc < 0) return;
    CGEventFlags mod = 0;
    if (kc == 0x37 || kc == 0x36) mod = kCGEventFlagMaskCommand;
    else if (kc == 0x38 || kc == 0x3C) mod = kCGEventFlagMaskShift;
    else if (kc == 0x3A || kc == 0x3D) mod = kCGEventFlagMaskAlternate;
    else if (kc == 0x3B || kc == 0x3E) mod = kCGEventFlagMaskControl;
    if (mod != 0) {
        if (isDown) gModifiers |= mod;
        else gModifiers &= ~mod;
    }
    CGEventRef ev = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)kc, isDown);
    if (ev) {
        CGEventSetFlags(ev, gModifiers);
        CGEventPost(kCGHIDEventTap, ev);
        CFRelease(ev);
    }
}

void OGResetInputModifiers(void) {
    gLeftDown = NO;
    gRightDown = NO;
    gMiddleDown = NO;
    gModifiers = 0;
}

NSArray<NSDictionary<NSString *, id> *> *OGListFormattedMonitors(NSString *builtInLabel, NSString *externalLabel) {
    CGDirectDisplayID active[16];
    uint32_t count = 0;
    CGGetActiveDisplayList(16, active, &count);
    CGDirectDisplayID mainID = CGMainDisplayID();
    NSMutableArray *out = [NSMutableArray array];
    for (uint32_t i = 0; i < count; i++) {
        CGDirectDisplayID d = active[i];
        if (d == gVirtualDisplayID) continue;
        CGRect b = CGDisplayBounds(d);
        BOOL builtin = CGDisplayIsBuiltin(d) ? YES : NO;
        size_t pw = CGDisplayPixelsWide(d);
        size_t ph = CGDisplayPixelsHigh(d);
        CGDisplayModeRef dm = CGDisplayCopyDisplayMode(d);
        if (dm) {
            size_t mw = CGDisplayModeGetPixelWidth(dm);
            size_t mh = CGDisplayModeGetPixelHeight(dm);
            if (mw > pw) pw = mw;
            if (mh > ph) ph = mh;
            CFRelease(dm);
        }
        double scale = b.size.width > 0 ? ((double)pw / b.size.width) : 1.0;
        NSString *name = builtin ? builtInLabel : externalLabel;
        [out addObject:@{
            @"id": [NSString stringWithFormat:@"%u", d],
            @"name": name,
            @"width": @((int)b.size.width),
            @"height": @((int)b.size.height),
            @"physX": @((int)b.origin.x),
            @"physY": @((int)b.origin.y),
            @"physW": @((int)pw),
            @"physH": @((int)ph),
            @"scale": @(scale),
            @"internal": @(builtin),
            @"primary": @(d == mainID)
        }];
    }
    return out;
}
