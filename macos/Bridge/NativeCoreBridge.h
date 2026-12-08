#ifndef NativeCoreBridge_h
#define NativeCoreBridge_h

#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>

NS_ASSUME_NONNULL_BEGIN

typedef void (^OGAudioPcmBlock)(const int16_t *interleavedStereo, uint32_t stereoFrames, uint32_t sampleRate);
typedef void (^OGVolumeChangedBlock)(float volumeScalar, BOOL isMuted);

void OGInstallSignalCleanupHandlers(void);

BOOL OGCheckPermissions(BOOL *outAccessibility, BOOL *outScreenCapture);
void OGRequestPermission(NSString *kind);

BOOL OGCreateOrUpdateVirtualDisplay(
    uint32_t width,
    uint32_t height,
    double refreshRate,
    BOOL hiDPI,
    NSString *displayMode,
    NSString *placement,
    uint32_t *outDisplayID,
    CGRect *outBounds
);

BOOL OGConfigureVirtualTopology(NSString *displayMode, NSString *placement, CGRect *outBounds);
void OGDestroyVirtualDisplay(void);
uint32_t OGGetActiveVirtualDisplayID(void);
BOOL OGHasOnlinePhysicalDisplay(void);

void OGSetIdleSleepAssertion(BOOL active, NSString *reason);
BOOL OGIsKernelClamshellSleepDisabled(void);
BOOL OGIsClamshellGuardArmed(NSString *guardDirPath);
BOOL OGEnsureClamshellGuardArmed(NSString *guardDirPath);
void OGSetClamshellSessionActive(NSString *guardDirPath, BOOL active);
void OGDisarmClamshellGuard(NSString *guardDirPath);

BOOL OGStartSystemAudioTap(BOOL muteLocal, OGAudioPcmBlock callback);
void OGStopSystemAudioTap(void);
void OGSetAudioTapFollowsOutputVolume(BOOL follows);
void OGStartSystemVolumeMonitor(OGVolumeChangedBlock callback);
void OGStopSystemVolumeMonitor(void);
float OGGetEffectiveOutputVolume(BOOL * _Nullable outMuted);
void OGSetEffectiveOutputVolume(float volumeScalar, BOOL muted);

void OGInjectMouseMove(uint32_t targetDisplayID, BOOL useVirtualDisplay, double nx, double ny);
void OGInjectMouseButton(uint32_t targetDisplayID, BOOL useVirtualDisplay, double nx, double ny, int button, BOOL isDown, int clickCount);
void OGInjectScrollWheel(int32_t dx, int32_t dy);
void OGInjectKeyCode(NSString *domCode, BOOL isDown, BOOL swapCtrlCmd);
void OGInjectUnicodeText(NSString *text);
void OGResetInputModifiers(void);

NSArray<NSDictionary<NSString *, id> *> *OGListFormattedMonitors(NSString *builtInLabel, NSString *externalLabel);

NS_ASSUME_NONNULL_END

#endif
