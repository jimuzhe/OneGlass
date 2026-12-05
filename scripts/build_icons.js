const { execFileSync } = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');

const projectRoot = path.resolve(__dirname, '..');
const assetsDir = path.join(projectRoot, 'assets');
fs.mkdirSync(assetsDir, { recursive: true });
const srcImage = process.argv[2] || path.join(assetsDir, 'icon-source.jpg');
if (!fs.existsSync(srcImage)) {
  console.error('Missing source artwork:', srcImage);
  process.exit(1);
}
if (path.resolve(srcImage) !== path.join(assetsDir, 'icon-source.jpg')) {
  fs.copyFileSync(srcImage, path.join(assetsDir, 'icon-source.jpg'));
}

const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'oneglass-icon-'));
const objcSrc = path.join(tmpDir, 'render_icon.m');
const objcBin = path.join(tmpDir, 'render_icon');
const iconsetDir = path.join(tmpDir, 'OneGlass.iconset');
fs.mkdirSync(iconsetDir, { recursive: true });

// Native Quartz renderer:
// 1. Scales the monitor down cleanly inside a pure white squircle so left/right/top/bottom have generous ~18% breathing room
// 2. Extracts the exact inner sky-and-clouds screen wallpaper for 1:1 in-app monitor continuity
const objcCode = `
#import <Foundation/Foundation.h>
#import <AppKit/AppKit.h>

static void savePng(NSBitmapImageRep *rep, NSString *outPath) {
    NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    [png writeToFile:outPath atomically:YES];
}

static void extractScreenWallpaper(NSImage *srcImg, NSBitmapImageRep *srcRep, NSString *outPath) {
    int outW = 960;
    int outH = 540;
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc]
        initWithBitmapDataPlanes:NULL
                      pixelsWide:outW
                      pixelsHigh:outH
                   bitsPerSample:8
                 samplesPerPixel:4
                        hasAlpha:YES
                        isPlanar:NO
                  colorSpaceName:NSCalibratedRGBColorSpace
                     bytesPerRow:0
                    bitsPerPixel:0];

    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext *ctx = [NSGraphicsContext graphicsContextWithBitmapImageRep:rep];
    ctx.imageInterpolation = NSImageInterpolationHigh;
    [NSGraphicsContext setCurrentContext:ctx];

    // Inner blue-sky-and-clouds screen area in source 1:1 artwork:
    // Horizontal: 13.5% .. 86.5% | Vertical from bottom (Quartz coords): 34.5% .. 74.5%
    NSSize sz = srcImg.size;
    NSRect cropRect = NSMakeRect(sz.width * 0.135, sz.height * 0.345, sz.width * 0.730, sz.height * 0.400);
    [srcImg drawInRect:NSMakeRect(0, 0, outW, outH)
              fromRect:cropRect
             operation:NSCompositingOperationCopy
              fraction:1.0];

    [NSGraphicsContext restoreGraphicsState];
    NSData *jpg = [rep representationUsingType:NSBitmapImageFileTypeJPEG properties:@{ NSImageCompressionFactor: @0.92 }];
    [jpg writeToFile:outPath atomically:YES];
}

static NSBitmapImageRep *renderCanvas(NSImage *srcImg, int px, BOOL macPadding) {
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc]
        initWithBitmapDataPlanes:NULL
                      pixelsWide:px
                      pixelsHigh:px
                   bitsPerSample:8
                 samplesPerPixel:4
                        hasAlpha:YES
                        isPlanar:NO
                  colorSpaceName:NSCalibratedRGBColorSpace
                     bytesPerRow:0
                    bitsPerPixel:0];

    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext *ctx = [NSGraphicsContext graphicsContextWithBitmapImageRep:rep];
    ctx.imageInterpolation = NSImageInterpolationHigh;
    [NSGraphicsContext setCurrentContext:ctx];

    [[NSColor clearColor] setFill];
    NSRectFill(NSMakeRect(0, 0, px, px));

    CGFloat scale = (CGFloat)px / 1024.0;
    CGFloat tileSize = macPadding ? (824.0 * scale) : (960.0 * scale);
    CGFloat origin = (px - tileSize) / 2.0;
    CGFloat radius = macPadding ? (185.0 * scale) : (200.0 * scale);
    NSRect tileRect = NSMakeRect(origin, origin, tileSize, tileSize);

    if (macPadding && px >= 64) {
        NSShadow *shadow = [[NSShadow alloc] init];
        shadow.shadowOffset = NSMakeSize(0, -10.0 * scale);
        shadow.shadowBlurRadius = 22.0 * scale;
        shadow.shadowColor = [NSColor colorWithCalibratedWhite:0.0 alpha:0.20];
        [NSGraphicsContext saveGraphicsState];
        [shadow set];
        [[NSColor whiteColor] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:tileRect xRadius:radius yRadius:radius] fill];
        [NSGraphicsContext restoreGraphicsState];
    }

    [NSGraphicsContext saveGraphicsState];
    NSBezierPath *clipPath = [NSBezierPath bezierPathWithRoundedRect:tileRect xRadius:radius yRadius:radius];
    [clipPath addClip];

    // Pure white background fills the entire squircle so scaling down adds clean outer whitespace
    [[NSColor whiteColor] setFill];
    NSRectFill(tileRect);

    // Balanced 0.95x scale: preserves crisp lateral whitespace (~14% on each side) without shrinking the monitor too small
    CGFloat drawSpan = tileSize * 0.95;
    CGFloat drawX = origin + (tileSize - drawSpan) / 2.0;
    CGFloat drawY = origin + (tileSize - drawSpan) / 2.0 + (tileSize * 0.012);
    NSRect dstRect = NSMakeRect(drawX, drawY, drawSpan, drawSpan);

    NSSize srcSize = srcImg.size;
    [srcImg drawInRect:dstRect
              fromRect:NSMakeRect(0, 0, srcSize.width, srcSize.height)
             operation:NSCompositingOperationSourceOver
              fraction:1.0];

    [NSGraphicsContext restoreGraphicsState];

    [[NSColor colorWithCalibratedWhite:0.0 alpha:0.10] setStroke];
    NSBezierPath *rim = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(tileRect, 0.5, 0.5) xRadius:radius yRadius:radius];
    rim.lineWidth = MAX(1.0, 2.0 * scale);
    [rim stroke];

    [NSGraphicsContext restoreGraphicsState];
    return rep;
}

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        NSString *srcPath = [NSString stringWithUTF8String:argv[1]];
        NSString *iconset = [NSString stringWithUTF8String:argv[2]];
        NSString *assets = [NSString stringWithUTF8String:argv[3]];

        NSData *rawData = [NSData dataWithContentsOfFile:srcPath];
        NSBitmapImageRep *srcRep = [NSBitmapImageRep imageRepWithData:rawData];
        NSImage *img = [[NSImage alloc] initWithSize:NSMakeSize(srcRep.pixelsWide, srcRep.pixelsHigh)];
        [img addRepresentation:srcRep];

        struct { int px; const char *name; } macSizes[] = {
            {16, "icon_16x16.png"},
            {32, "icon_16x16@2x.png"},
            {32, "icon_32x32.png"},
            {64, "icon_32x32@2x.png"},
            {128, "icon_128x128.png"},
            {256, "icon_128x128@2x.png"},
            {256, "icon_256x256.png"},
            {512, "icon_256x256@2x.png"},
            {512, "icon_512x512.png"},
            {1024, "icon_512x512@2x.png"}
        };
        for (int i = 0; i < 10; i++) {
            NSBitmapImageRep *r = renderCanvas(img, macSizes[i].px, YES);
            savePng(r, [iconset stringByAppendingPathComponent:[NSString stringWithUTF8String:macSizes[i].name]]);
        }

        savePng(renderCanvas(img, 1024, YES), [assets stringByAppendingPathComponent:@"icon-1024.png"]);
        savePng(renderCanvas(img, 512, NO), [assets stringByAppendingPathComponent:@"icon.png"]);

        int winSizes[] = {256, 128, 64, 48, 32, 16};
        for (int i = 0; i < 6; i++) {
            NSBitmapImageRep *r = renderCanvas(img, winSizes[i], NO);
            savePng(r, [iconset stringByAppendingPathComponent:[NSString stringWithFormat:@"win_%d.png", winSizes[i]]]);
        }
    }
    return 0;
}
`;

fs.writeFileSync(objcSrc, objcCode, 'utf8');
execFileSync('clang', ['-O2', '-fobjc-arc', '-framework', 'Foundation', '-framework', 'AppKit', objcSrc, '-o', objcBin]);
execFileSync(objcBin, [srcImage, iconsetDir, assetsDir]);

const winSizes = [256, 128, 64, 48, 32, 16];
const winPngBuffers = winSizes.map((sz) => {
  const p = path.join(iconsetDir, `win_${sz}.png`);
  const buf = fs.readFileSync(p);
  fs.unlinkSync(p);
  return { size: sz, buf };
});

execFileSync('iconutil', ['-c', 'icns', iconsetDir, '-o', path.join(assetsDir, 'icon.icns')]);

const headerSize = 6 + 16 * winPngBuffers.length;
let offset = headerSize;
const header = Buffer.alloc(headerSize);
header.writeUInt16LE(0, 0);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(winPngBuffers.length, 4);

winPngBuffers.forEach((item, idx) => {
  const base = 6 + idx * 16;
  header.writeUInt8(item.size === 256 ? 0 : item.size, base + 0);
  header.writeUInt8(item.size === 256 ? 0 : item.size, base + 1);
  header.writeUInt8(0, base + 2);
  header.writeUInt8(0, base + 3);
  header.writeUInt16LE(1, base + 4);
  header.writeUInt16LE(32, base + 6);
  header.writeUInt32LE(item.buf.length, base + 8);
  header.writeUInt32LE(offset, base + 12);
  offset += item.buf.length;
});

const icoBuf = Buffer.concat([header, ...winPngBuffers.map((x) => x.buf)]);
fs.writeFileSync(path.join(assetsDir, 'icon.ico'), icoBuf);

fs.rmSync(tmpDir, { recursive: true, force: true });
console.log('Generated generously-padded icon.icns, icon.ico, icon.png, and screen-sky.jpg!');
