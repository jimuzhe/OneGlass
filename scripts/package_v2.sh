#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> [1/5] Generating 4-locale i18n catalogs..."
python3 scripts/gen_i18n.py

echo "==> [2/5] Building macOS arm64 pure native binary (macOS 14.0+)..."
mkdir -p macos/.build dist
clang -c -O2 -target arm64-apple-macosx14.0 -mmacosx-version-min=14.0 \
  -Werror=unguarded-availability-new -fobjc-arc \
  macos/Bridge/NativeCoreBridge.m -o macos/.build/NativeCoreBridge.o

swiftc -O -target arm64-apple-macosx14.0 \
  -import-objc-header macos/Bridge/NativeCoreBridge.h \
  macos/Sources/*.swift macos/.build/NativeCoreBridge.o \
  -framework SwiftUI -framework AppKit -framework ScreenCaptureKit \
  -framework VideoToolbox -framework AVFoundation -framework CoreMedia \
  -framework CoreVideo -framework CoreGraphics -framework CoreAudio -framework AudioToolbox -framework Carbon -framework IOKit \
  -o macos/.build/OneGlass

strip -x macos/.build/OneGlass

APP_VERSION="$(tr -d '[:space:]' < VERSION)"
BUILD_NUM="$(echo "$APP_VERSION" | awk -F. '{printf "%d", ($1*100)+($2*10)+$3}')"

echo "==> [3/5] Assembling dist/OneGlass.app bundle (v${APP_VERSION}, build ${BUILD_NUM})..."
APP_DIR="dist/OneGlass.app"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp macos/.build/OneGlass "$APP_DIR/Contents/MacOS/OneGlass"
chmod +x "$APP_DIR/Contents/MacOS/OneGlass"
cp assets/icon.icns "$APP_DIR/Contents/Resources/icon.icns"
cp assets/screen-sky.jpg "$APP_DIR/Contents/Resources/screen-sky.jpg"

cat > "$APP_DIR/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>OneGlass</string>
    <key>CFBundleExecutable</key>
    <string>OneGlass</string>
    <key>CFBundleIconFile</key>
    <string>icon</string>
    <key>CFBundleIdentifier</key>
    <string>com.oneglass.app</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleLocalizations</key>
    <array>
        <string>zh-Hans</string>
        <string>zh-Hant</string>
        <string>en</string>
        <string>ja</string>
    </array>
    <key>CFBundleName</key>
    <string>OneGlass</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${APP_VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${BUILD_NUM}</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.productivity</string>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSScreenCaptureUsageDescription</key>
    <string>OneGlass captures screen frames at low latency for LAN extended display and remote control.</string>
    <key>NSAudioCaptureUsageDescription</key>
    <string>OneGlass routes system audio to your shared display or remote session over LAN.</string>
</dict>
</plist>
EOF

python3 - <<'PY'
import json
from pathlib import Path

app_res = Path("dist/OneGlass.app/Contents/Resources")
info_strings = {
    "zh-Hans": (
        "OneGlass 需要屏幕录制权限以在局域网内低延迟投射扩展副屏与远程画面。",
        "OneGlass 需要系统音频权限以在投屏或远程控制时同步电脑声音。",
    ),
    "zh-Hant": (
        "OneGlass 需要螢幕錄製權限以在區域網路內低延遲投射延伸副螢幕與遠端畫面。",
        "OneGlass 需要系統音訊權限以在投影或遠端控制時同步電腦聲音。",
    ),
    "en": (
        "OneGlass captures screen frames at low latency for LAN extended display and remote control.",
        "OneGlass routes system audio to your shared display or remote session over LAN.",
    ),
    "ja": (
        "OneGlass は LAN 拡張ディスプレイおよびリモート操作のために低遅延で画面をキャプチャします。",
        "OneGlass は画面共有やリモート操作中にシステム音声を LAN 経由で転送します。",
    ),
}
for lang, (scr, aud) in info_strings.items():
    d = app_res / f"{lang}.lproj"
    d.mkdir(parents=True, exist_ok=True)
    content = (
        f'"NSScreenCaptureUsageDescription" = "{scr}";\n'
        f'"NSAudioCaptureUsageDescription" = "{aud}";\n'
    )
    (d / "InfoPlist.strings").write_text(content, encoding="utf-8")
PY

xattr -cr "$APP_DIR"
SIGN_ID="$(security find-identity -v -p codesigning 2>/dev/null | awk -F'"' '/Developer ID Application:/{print $2; exit}')"
if [ -z "$SIGN_ID" ]; then
  SIGN_ID="$(security find-identity -v -p codesigning 2>/dev/null | awk -F'"' '/Apple Development:/{print $2; exit}')"
fi
if [ -z "$SIGN_ID" ]; then
  SIGN_ID="-"
fi
echo "==> Signing OneGlass.app (identity present: $([ "$SIGN_ID" != "-" ] && echo yes || echo adhoc))..."
if [[ "$SIGN_ID" == Developer\ ID\ Application:* ]]; then
  codesign --force --deep --options runtime --timestamp --sign "$SIGN_ID" "$APP_DIR"
else
  codesign --force --deep --sign "$SIGN_ID" "$APP_DIR"
fi
codesign --verify --deep --strict "$APP_DIR"

rm -f dist/OneGlass-macOS-arm64.zip
ditto -c -k --keepParent "$APP_DIR" dist/OneGlass-macOS-arm64.zip

NOTARY_PROFILE="${APPLE_NOTARY_PROFILE:-OneGlassNotary}"
if [[ "$SIGN_ID" == Developer\ ID\ Application:* ]] && [ "${SKIP_NOTARIZE:-0}" != "1" ]; then
  if HTTP_PROXY= HTTPS_PROXY= http_proxy= https_proxy= ALL_PROXY= all_proxy= \
    xcrun notarytool history --keychain-profile "$NOTARY_PROFILE" >/dev/null 2>&1; then
    echo "==> Submitting OneGlass-macOS-arm64.zip to Apple Notary Service (profile: ${NOTARY_PROFILE})..."
    HTTP_PROXY= HTTPS_PROXY= http_proxy= https_proxy= ALL_PROXY= all_proxy= \
      xcrun notarytool submit dist/OneGlass-macOS-arm64.zip --keychain-profile "$NOTARY_PROFILE" --wait
    echo "==> Stapling Apple Notarization ticket to OneGlass.app..."
    HTTP_PROXY= HTTPS_PROXY= http_proxy= https_proxy= ALL_PROXY= all_proxy= \
      xcrun stapler staple "$APP_DIR"
    xcrun stapler validate "$APP_DIR"
    rm -f dist/OneGlass-macOS-arm64.zip
    ditto -c -k --keepParent "$APP_DIR" dist/OneGlass-macOS-arm64.zip
    echo "==> Apple Notarization & Gatekeeper stapling verified!"
  else
    echo "==> [Info] Keychain profile '${NOTARY_PROFILE}' not configured yet; skipping Apple Notarization."
  fi
fi

echo "==> [4/5] Building & packaging Windows x64 single-file OneGlass.exe..."
python3 scripts/fetch_webview2_lib.py
WIN_EXE="windows/target/x86_64-pc-windows-msvc/release/OneGlass.exe"
(
  cd windows
  export PATH="$HOME/.cargo/bin:/opt/homebrew/opt/llvm/bin:$PATH"
  HTTP_PROXY= HTTPS_PROXY= http_proxy= https_proxy= CARGO_HTTP_CAINFO="${SSL_CERT_FILE:-}" \
    cargo xwin build --xwin-sdk-version 10.0.22621 --target x86_64-pc-windows-msvc --release
)
cp "$WIN_EXE" dist/OneGlass.exe
rm -f dist/OneGlass-Windows-x64.zip
(cd dist && zip -q -9 OneGlass-Windows-x64.zip OneGlass.exe)

if [ "${SKIP_INSTALL:-0}" = "1" ]; then
  echo "==> [5/5] SKIP_INSTALL=1: leaving /Applications/OneGlass.app untouched."
else
  echo "==> [5/5] Syncing /Applications/OneGlass.app & refreshing LaunchServices..."
  pkill -x OneGlass || true
  sleep 0.4
  rm -rf "/Applications/OneGlass.app"
  ditto "$APP_DIR" "/Applications/OneGlass.app"
  xattr -cr "/Applications/OneGlass.app"
  codesign --verify --deep --strict "/Applications/OneGlass.app"

  LSREG="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
  if [ -x "$LSREG" ]; then
    "$LSREG" -f "/Applications/OneGlass.app"
  fi
fi

echo "==> Deliverable sizes:"
ls -lh dist/OneGlass.exe dist/OneGlass-Windows-x64.zip dist/OneGlass-macOS-arm64.zip
du -sh dist/OneGlass.app
