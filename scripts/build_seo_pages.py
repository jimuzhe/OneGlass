#!/usr/bin/env python3
"""
Generate pre-rendered multilingual static SEO pages (/ , /zh-hant/ , /en/ , /ja/),
JSON-LD structured data (SoftwareApplication + FAQPage + WebSite),
social preview cover (1200x630 og-cover.jpg), apple-touch-icon.png (180x180),
sitemap.xml (with xhtml:link hreflang), robots.txt, manifest.webmanifest, and llms.txt.
"""

import argparse
import html
import json
import shutil
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WEB = ROOT / "website"

LOCALE_ROUTES = [
    ("zh-Hans", "", "zh_CN"),
    ("zh-Hant", "zh-hant/", "zh_TW"),
    ("en", "en/", "en_US"),
    ("ja", "ja/", "ja_JP"),
]


def load_web_i18n() -> dict:
    script = (
        "const fs=require('fs'),vm=require('vm');"
        "const ctx={window:{}};"
        f"vm.runInNewContext(fs.readFileSync({json.dumps(str(WEB / 'i18n.js'))},'utf8'),ctx);"
        "process.stdout.write(JSON.stringify(ctx.window.ONEGLASS_WEB_I18N));"
    )
    raw = subprocess.check_output(["node", "-e", script], text=True, encoding="utf-8")
    return json.loads(raw)


def generate_social_assets() -> None:
    assets_dir = WEB / "assets"
    icon_src = assets_dir / "icon.png"
    sky_src = assets_dir / "sky-backdrop.jpg"
    touch_out = assets_dir / "apple-touch-icon.png"
    og_out = assets_dir / "og-cover.jpg"

    if (shutil.which("sips") is None or shutil.which("swift") is None) and touch_out.exists() and og_out.exists():
        return

    # 180x180 Apple Touch Icon
    subprocess.check_call(
        ["sips", "-z", "180", "180", str(icon_src), "--out", str(touch_out)],
        stdout=subprocess.DEVNULL,
    )

    # 1200x630 crisp Open Graph social preview card rendered via macOS AppKit/CoreGraphics
    swift_render = f"""
import AppKit

let width: CGFloat = 1200
let height: CGFloat = 630
let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil,
    pixelsWide: Int(width),
    pixelsHigh: Int(height),
    bitsPerSample: 8,
    samplesPerPixel: 4,
    hasAlpha: true,
    isPlanar: false,
    colorSpaceName: .deviceRGB,
    bytesPerRow: 0,
    bitsPerPixel: 0
)!

NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)

if let sky = NSImage(contentsOfFile: {json.dumps(str(sky_src))}) {{
    sky.draw(in: NSRect(x: 0, y: 0, width: width, height: height),
             from: .zero, operation: .copy, fraction: 1.0)
}}

let grad = NSGradient(colors: [
    NSColor(calibratedRed: 0.03, green: 0.20, blue: 0.48, alpha: 0.34),
    NSColor(calibratedRed: 0.03, green: 0.20, blue: 0.48, alpha: 0.08)
])!
grad.draw(in: NSRect(x: 0, y: 0, width: width, height: height), angle: -90)

if let icon = NSImage(contentsOfFile: {json.dumps(str(icon_src))}) {{
    let iconRect = NSRect(x: (width - 104) / 2, y: 392, width: 104, height: 104)
    let clip = NSBezierPath(roundedRect: iconRect, xRadius: 24, yRadius: 24)
    NSGraphicsContext.current?.saveGraphicsState()
    clip.addClip()
    icon.draw(in: iconRect, from: .zero, operation: .sourceOver, fraction: 1.0)
    NSGraphicsContext.current?.restoreGraphicsState()
}}

let pCenter = NSMutableParagraphStyle()
pCenter.alignment = .center

let titleAttrs: [NSAttributedString.Key: Any] = [
    .font: NSFont.systemFont(ofSize: 58, weight: .bold),
    .foregroundColor: NSColor.white,
    .paragraphStyle: pCenter
]
NSString(string: "OneGlass").draw(in: NSRect(x: 80, y: 300, width: width - 160, height: 74), withAttributes: titleAttrs)

let subAttrs: [NSAttributedString.Key: Any] = [
    .font: NSFont.systemFont(ofSize: 28, weight: .medium),
    .foregroundColor: NSColor(calibratedWhite: 1.0, alpha: 0.95),
    .paragraphStyle: pCenter
]
NSString(string: "120Hz Wireless Display · LAN Remote · Native MCP AI Bridge").draw(
    in: NSRect(x: 80, y: 242, width: width - 160, height: 44),
    withAttributes: subAttrs
)

let pillRect = NSRect(x: (width - 596) / 2, y: 162, width: 596, height: 48)
let pillPath = NSBezierPath(roundedRect: pillRect, xRadius: 24, yRadius: 24)
NSColor(calibratedWhite: 1.0, alpha: 0.94).setFill()
pillPath.fill()

let pillAttrs: [NSAttributedString.Key: Any] = [
    .font: NSFont.systemFont(ofSize: 20, weight: .semibold),
    .foregroundColor: NSColor(calibratedRed: 0.07, green: 0.09, blue: 0.14, alpha: 1.0),
    .paragraphStyle: pCenter
]
NSString(string: "Free & Open Source · macOS & Windows · ~1 MB Native").draw(
    in: NSRect(x: pillRect.minX, y: pillRect.minY + 11, width: pillRect.width, height: 28),
    withAttributes: pillAttrs
)

NSGraphicsContext.restoreGraphicsState()

if let jpg = rep.representation(using: .jpeg, properties: [.compressionFactor: 0.88]) {{
    try! jpg.write(to: URL(fileURLWithPath: {json.dumps(str(og_out))}))
}}
"""
    subprocess.check_call(["swift", "-e", swift_render])


def render_html_page(locale: str, sub_path: str, og_locale: str, catalogs: dict, base_url: str) -> str:
    tr = catalogs[locale]
    rel = "./" if not sub_path else "../"
    canonical = f"{base_url}/{sub_path}"
    og_img = f"{base_url}/assets/og-cover.jpg"

    def e(key: str) -> str:
        return html.escape(tr[key], quote=True)

    hreflang_tags = []
    for loc_code, loc_sub, _ in LOCALE_ROUTES:
        hreflang_tags.append(
            f'  <link rel="alternate" hreflang="{loc_code}" href="{base_url}/{loc_sub}" />'
        )
    hreflang_tags.append(
        f'  <link rel="alternate" hreflang="x-default" href="{base_url}/en/" />'
    )

    alt_og_locales = [
        f'  <meta property="og:locale:alternate" content="{ogl}" />'
        for lc, _, ogl in LOCALE_ROUTES
        if lc != locale
    ]

    app_version = (ROOT / "VERSION").read_text(encoding="utf-8").strip()
    structured_data = {
        "@context": "https://schema.org",
        "@graph": [
            {
                "@type": "WebSite",
                "name": "OneGlass",
                "url": f"{base_url}/",
                "inLanguage": locale,
                "sameAs": ["https://github.com/jimuzhe/OneGlass"],
            },
            {
                "@type": "SoftwareApplication",
                "name": "OneGlass",
                "applicationCategory": "UtilitiesApplication",
                "operatingSystem": "macOS 14.0+, Windows 10, Windows 11",
                "softwareVersion": app_version,
                "url": canonical,
                "image": og_img,
                "description": tr["metaDesc"],
                "inLanguage": ["zh-Hans", "zh-Hant", "en", "ja"],
                "downloadUrl": [
                    f"{base_url}/downloads/OneGlass-macOS-arm64.zip",
                    f"{base_url}/downloads/OneGlass-Windows-x64.zip",
                ],
                "offers": {
                    "@type": "Offer",
                    "price": "0",
                    "priceCurrency": "USD",
                    "availability": "https://schema.org/InStock",
                },
                "featureList": [
                    tr["f1Title"],
                    tr["f2Title"],
                    tr["f3Title"],
                    tr["f4Title"],
                    tr["f5Title"],
                    tr["f6Title"],
                ],
            },
            {
                "@type": "FAQPage",
                "mainEntity": [
                    {
                        "@type": "Question",
                        "name": tr["faq1Q"],
                        "acceptedAnswer": {"@type": "Answer", "text": tr["faq1A"]},
                    },
                    {
                        "@type": "Question",
                        "name": tr["faq2Q"],
                        "acceptedAnswer": {"@type": "Answer", "text": tr["faq2A"]},
                    },
                    {
                        "@type": "Question",
                        "name": tr["faq3Q"],
                        "acceptedAnswer": {"@type": "Answer", "text": tr["faq3A"]},
                    },
                    {
                        "@type": "Question",
                        "name": tr["faq4Q"],
                        "acceptedAnswer": {"@type": "Answer", "text": tr["faq4A"]},
                    },
                ],
            },
        ],
    }
    json_ld_str = json.dumps(structured_data, ensure_ascii=False, indent=2)

    def sel_opt(val: str, label: str) -> str:
        sel = ' selected' if val == locale else ''
        return f'        <option value="{val}"{sel}>{label}</option>'

    lang_options = "\n".join([
        sel_opt("zh-Hans", "&#31616;&#20307;&#20013;&#25991;"),
        sel_opt("zh-Hant", "&#32321;&#39636;&#20013;&#25991;"),
        sel_opt("en", "English"),
        sel_opt("ja", "&#26085;&#26412;&#35486;"),
    ])

    return f"""<!DOCTYPE html>
<html lang="{locale}" data-page-locale="{locale}">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>{e("metaTitle")}</title>
  <meta name="description" content="{e("metaDesc")}" />
  <meta name="keywords" content="{e("metaKeywords")}" />
  <meta name="robots" content="index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1" />
  <meta name="msvalidate.01" content="9B279688B39A9E1B5B73468D8BC0FE2B" />
  <meta name="theme-color" content="#1c82ec" />

  <link rel="canonical" href="{canonical}" />
{chr(10).join(hreflang_tags)}

  <meta property="og:type" content="website" />
  <meta property="og:site_name" content="OneGlass" />
  <meta property="og:title" content="{e("metaTitle")}" />
  <meta property="og:description" content="{e("metaDesc")}" />
  <meta property="og:url" content="{canonical}" />
  <meta property="og:image" content="{og_img}" />
  <meta property="og:image:width" content="1200" />
  <meta property="og:image:height" content="630" />
  <meta property="og:locale" content="{og_locale}" />
{chr(10).join(alt_og_locales)}

  <meta name="twitter:card" content="summary_large_image" />
  <meta name="twitter:title" content="{e("metaTitle")}" />
  <meta name="twitter:description" content="{e("metaDesc")}" />
  <meta name="twitter:image" content="{og_img}" />

  <link rel="icon" type="image/png" href="{rel}assets/icon.png" />
  <link rel="apple-touch-icon" sizes="180x180" href="{rel}assets/apple-touch-icon.png" />
  <link rel="manifest" href="{rel}manifest.webmanifest" />
  <link rel="preload" as="image" href="{rel}assets/sky-backdrop.jpg" />
  <link rel="stylesheet" href="{rel}styles.css" />

  <script type="application/ld+json">
{json_ld_str}
  </script>
</head>
<body>
  <!-- Upper Sky & Clouds Stage -->
  <div class="sky-canvas">
    <header class="top-bar frame">
      <a href="{rel}" class="brand">
        <img src="{rel}assets/icon.png" alt="OneGlass" width="28" height="28" class="brand-logo" />
        <span>OneGlass</span>
      </a>

      <div class="top-nav-right">
        <a href="https://github.com/jimuzhe/OneGlass" target="_blank" rel="noopener noreferrer" class="top-gh-link" aria-label="GitHub">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
            <path d="M12 .5C5.65.5.5 5.65.5 12c0 5.09 3.29 9.4 7.86 10.92.58.11.79-.25.79-.56 0-.27-.01-1.17-.02-2.12-3.2.69-3.88-1.36-3.88-1.36-.52-1.33-1.28-1.69-1.28-1.69-1.05-.71.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.76 2.7 1.25 3.36.96.1-.75.4-1.25.73-1.54-2.55-.29-5.24-1.28-5.24-5.69 0-1.26.45-2.28 1.18-3.09-.12-.29-.51-1.46.11-3.05 0 0 .97-.31 3.17 1.18a11.01 11.01 0 0 1 5.77 0c2.2-1.49 3.16-1.18 3.16-1.18.63 1.59.23 2.76.12 3.05.74.81 1.18 1.83 1.18 3.09 0 4.42-2.69 5.39-5.26 5.68.41.36.78 1.06.78 2.14 0 1.55-.01 2.79-.01 3.17 0 .31.21.67.8.56A11.51 11.51 0 0 0 23.5 12C23.5 5.65 18.35.5 12 .5Z"/>
          </svg>
          <span>GitHub</span>
        </a>

        <select id="langSelect" class="lang-picker" aria-label="Language">
{lang_options}
        </select>
      </div>
    </header>

    <section class="hero frame">
      <h1 data-i18n="heroTitle">{e("heroTitle")}</h1>
      <p data-i18n="heroSub">{e("heroSub")}</p>

      <div class="hero-actions">
        <div class="hero-btn-pair">
          <a id="macDownloadBtn" href="{rel}downloads/OneGlass-macOS-arm64.zip" class="btn-download" download>
            <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
              <path d="M18.71 19.5c-.83 1.24-1.71 2.45-3.05 2.47-1.34.03-1.77-.79-3.29-.79-1.53 0-2 .77-3.27.82-1.31.05-2.3-1.32-3.14-2.53C4.25 17 2.94 12.45 4.7 9.39c.87-1.52 2.43-2.48 4.12-2.51 1.28-.02 2.5.87 3.29.87.78 0 2.26-1.07 3.81-.91.65.03 2.47.26 3.64 1.98-.09.06-2.17 1.28-2.15 3.81.03 3.02 2.65 4.03 2.68 4.04-.03.07-.42 1.44-1.38 2.83M15.96 6.32c.67-.81 1.12-1.94 1-3.07-.96.04-2.13.64-2.82 1.45-.61.7-.15 1.85-.99 2.96 1.07.08 2.15-.53 2.81-1.34z"/>
            </svg>
            <span data-i18n="dlMacBtn">{e("dlMacBtn")}</span>
          </a>

          <a id="winDownloadBtn" href="{rel}downloads/OneGlass-Windows-x64.zip" class="btn-download" download>
            <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
              <path d="M3 5.55L10.95 4.4v7.15H3V5.55zm8.85-1.28L21 3v8.55h-9.15V4.27zM3 12.45h7.95v7.15L3 18.45v-6zm8.85 0H21V21l-9.15-1.27v-7.28z"/>
            </svg>
            <span data-i18n="dlWinBtn">{e("dlWinBtn")}</span>
          </a>
        </div>
        <div class="hero-dual-meta" data-i18n="dlDualMeta">{e("dlDualMeta")}</div>
      </div>
    </section>

    <section class="stage frame">
      <!-- MODE A: 1:1 OneGlass Native Window -->
      <div class="og-real-window" id="ogAppWindow">
        <div class="og-win-topbar">
          <div class="og-win-left">
            <div class="og-traffic-lights">
              <span></span><span></span><span></span>
            </div>
            <button type="button" class="og-back-pill hidden" id="ogBackBtn">
              <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 18 9 12 15 6"></polyline></svg>
              <span data-i18n="ogBack">{e("ogBack")}</span>
            </button>
          </div>

          <div class="og-settings-tabs hidden" id="ogSettingsTabs" role="tablist">
            <button type="button" class="og-stab active" data-stab="gen" data-i18n="ogTabGen">{e("ogTabGen")}</button>
            <button type="button" class="og-stab" data-stab="disp" data-i18n="ogTabDisp">{e("ogTabDisp")}</button>
            <button type="button" class="og-stab" data-stab="sec" data-i18n="ogTabSec">{e("ogTabSec")}</button>
            <button type="button" class="og-stab" data-stab="about" data-i18n="ogTabAbout">{e("ogTabAbout")}</button>
          </div>

          <div class="og-win-right">
            <button type="button" class="og-pin-pill" id="ogPinBadge">
              <span data-i18n="ogCode">{e("ogCode")}</span>
              <strong class="mono" id="ogPinTopValue">4826</strong>
            </button>
            <div class="og-self-pill" id="ogSelfBadge">
              <i class="og-green-dot"></i>
              <span>MacBook Pro</span>
            </div>
            <button type="button" class="og-gear-btn" id="ogGearBtn" aria-label="Settings">
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">
                <circle cx="12" cy="12" r="3"></circle>
                <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"></path>
              </svg>
            </button>
          </div>
        </div>

        <div class="og-home-stage" id="ogHomeStage">
          <div class="og-sculpture-wrap">
            <div class="og-sculpture-bezel">
              <div class="og-sculpture-screen">
                <div class="og-sculpture-card" id="ogMonitorHud">
                  <div class="og-hud-eyebrow" id="ogHudEyebrow" data-i18n="ogAvailable">{e("ogAvailable")}</div>
                  <div class="og-hud-title">Windows Studio PC</div>
                  <div class="og-hud-caption" id="ogHudCaption" data-i18n="ogShowingDesktop">{e("ogShowingDesktop")}</div>
                </div>
              </div>
              <div class="og-sculpture-chin">One Glass</div>
            </div>
            <div class="og-sculpture-neck"></div>
            <div class="og-sculpture-foot"></div>
          </div>

          <div class="og-action-row">
            <button type="button" class="og-btn-main" id="ogExtendToggleBtn" data-i18n="ogJoinExtend">{e("ogJoinExtend")}</button>
            <button type="button" class="og-btn-sub hidden" id="ogAudioRouteBtn" data-i18n="ogAudioLocal">{e("ogAudioLocal")}</button>
            <button type="button" class="og-btn-sub" id="ogEnterRemoteBtn" data-i18n="ogRemoteBtn">{e("ogRemoteBtn")}</button>
          </div>

          <div class="og-inline-params">
            <select id="ogModeSelect" class="og-quiet-select" aria-label="Display mode">
              <option value="extend" data-i18n="ogModeExtend">{e("ogModeExtend")}</option>
              <option value="main" data-i18n="ogModeMain">{e("ogModeMain")}</option>
              <option value="mirror" data-i18n="ogModeMirror">{e("ogModeMirror")}</option>
            </select>
            <span class="og-sep-dot">·</span>
            <select id="ogPosSelect" class="og-quiet-select" aria-label="Placement">
              <option value="right" data-i18n="ogPosRight">{e("ogPosRight")}</option>
              <option value="left" data-i18n="ogPosLeft">{e("ogPosLeft")}</option>
            </select>
            <span class="og-sep-dot">·</span>
            <span class="og-telemetry-inline">
              <i class="og-green-dot"></i>
              <span data-i18n="ogDirectLan">{e("ogDirectLan")}</span>
            </span>
          </div>
        </div>

        <div class="og-settings-stage hidden" id="ogSettingsStage">
          <div class="og-settings-inner" id="ogSettingsBody"></div>
        </div>

        <div class="og-modal-backdrop hidden" id="ogWifiModal">
          <div class="og-modal-sheet">
            <div class="og-modal-title" data-i18n="ogWifiModalTitle">{e("ogWifiModalTitle")}</div>
            <p class="og-modal-text" data-i18n="ogWifiModalBody">{e("ogWifiModalBody")}</p>
            <button type="button" class="og-btn-main full" id="ogWifiCloseBtn" data-i18n="ogWifiModalClose">{e("ogWifiModalClose")}</button>
          </div>
        </div>

        <div class="og-toast hidden" id="ogWindowToast"></div>
      </div>

      <!-- MODE B: Frameless Immersive Remote Control Screen -->
      <div class="og-remote-window hidden" id="ogRemoteScreen">
        <div class="og-floating-hud" id="ogRemoteHud">
          <span class="og-fh-name">Windows Studio PC</span>
          <span class="og-fh-div"></span>
          <span class="og-fh-stat mono"><i class="og-green-dot"></i> 1ms · 60 FPS · 78 Mbps</span>
          <button type="button" class="og-fh-btn" id="remToggleFillBtn" data-i18n="remFillOff">{e("remFillOff")}</button>
          <button type="button" class="og-fh-btn" id="remSendFileBtn" data-i18n="remSendFile">{e("remSendFile")}</button>
          <span class="og-fh-div"></span>
          <button type="button" class="og-fh-btn end" id="remExitBtn" data-i18n="remEnd">{e("remEnd")}</button>
        </div>

        <div class="rem-desktop-canvas" id="remDesktopCanvas">
          <div class="rem-explorer-win">
            <div class="rem-exp-bar">
              <span data-i18n="remWinExplorerTitle">{e("remWinExplorerTitle")}</span>
              <div class="rem-exp-winbtns"><span>─</span><span>□</span><span>✕</span></div>
            </div>
            <div class="rem-exp-list">
              <div class="rem-exp-row">
                <span data-i18n="remWinFile1">{e("remWinFile1")}</span>
                <span class="rem-file-size mono">1.8 MB</span>
              </div>
              <div class="rem-exp-row">
                <span data-i18n="remWinFile2">{e("remWinFile2")}</span>
                <span class="rem-file-size mono">412 MB</span>
              </div>
              <div class="rem-exp-row">
                <span data-i18n="remWinFile3">{e("remWinFile3")}</span>
                <span class="rem-file-size mono">6.4 MB</span>
              </div>
            </div>
          </div>

          <div class="rem-win-taskbar">
            <div class="rem-tb-center">
              <span class="rem-tb-winlogo">⊞</span>
              <span class="rem-tb-search" data-i18n="remWinTaskSearch">{e("remWinTaskSearch")}</span>
              <span class="rem-tb-app">📁</span>
            </div>
            <div class="rem-tb-clock mono">16:42</div>
          </div>

          <div class="og-toast hidden" id="remTransferToast"></div>
        </div>
      </div>

      <div class="stage-context hidden" id="stageContextLine">
        <span id="stageRemoteHint" class="hidden" data-i18n="stageRemoteTip">{e("stageRemoteTip")}</span>
        <span id="stackStatusInline" class="mono hidden"></span>
        <button type="button" id="simPeerJoinBtn" class="context-link hidden" data-i18n="stageSimPeerJoin">{e("stageSimPeerJoin")}</button>
        <button type="button" id="simPeerPopBtn" class="context-link hidden" data-i18n="stageSimPeerPop">{e("stageSimPeerPop")}</button>
      </div>
    </section>
  </div>

  <!-- Lower Open Architectural Feature Grid + Minimal FAQ -->
  <main class="white-canvas">
    <section class="features-grid frame">
      <div class="feature-cell">
        <h2 data-i18n="f1Title">{e("f1Title")}</h2>
        <p data-i18n="f1Desc">{e("f1Desc")}</p>
      </div>

      <div class="feature-cell">
        <h2 data-i18n="f2Title">{e("f2Title")}</h2>
        <p data-i18n="f2Desc">{e("f2Desc")}</p>
      </div>

      <div class="feature-cell">
        <h2 data-i18n="f3Title">{e("f3Title")}</h2>
        <p data-i18n="f3Desc">{e("f3Desc")}</p>
      </div>

      <div class="feature-cell">
        <h2 data-i18n="f4Title">{e("f4Title")}</h2>
        <p data-i18n="f4Desc">{e("f4Desc")}</p>
      </div>

      <div class="feature-cell">
        <h2 data-i18n="f5Title">{e("f5Title")}</h2>
        <p data-i18n="f5Desc">{e("f5Desc")}</p>
      </div>

      <div class="feature-cell">
        <h2 data-i18n="f6Title">{e("f6Title")}</h2>
        <p data-i18n="f6Desc">{e("f6Desc")}</p>
      </div>
    </section>

    <section class="ai-bridge-section frame" aria-labelledby="aiBridgeTitle">
      <div class="ai-bridge-header">
        <div class="ai-eyebrow mono" data-i18n="aiEyebrow">{e("aiEyebrow")}</div>
        <h2 id="aiBridgeTitle" class="ai-heading" data-i18n="aiHeading">{e("aiHeading")}</h2>
        <p class="ai-sub" data-i18n="aiSub">{e("aiSub")}</p>
      </div>
      <div class="ai-code-card">
        <div class="ai-code-bar">
          <div class="ai-code-tabs" id="aiCodeTabs" role="tablist">
            <button type="button" class="ai-code-tab active" data-aitab="mcp" data-i18n="aiTabMcp">{e("aiTabMcp")}</button>
            <button type="button" class="ai-code-tab" data-aitab="cli" data-i18n="aiTabCli">{e("aiTabCli")}</button>
          </div>
          <button type="button" class="ai-copy-btn" id="aiCodeCopyBtn" data-i18n="aiCopyBtn">{e("aiCopyBtn")}</button>
        </div>
        <pre class="ai-code-pre"><code id="aiCodeBlock">{{
  "mcpServers": {{
    "oneglass": {{
      "command": "/Applications/OneGlass.app/Contents/MacOS/OneGlass",
      "args": ["--mcp"]
    }}
  }}
}}</code></pre>
      </div>
    </section>

    <section class="faq-section frame" aria-labelledby="faqTitle">
      <h2 id="faqTitle" class="faq-heading" data-i18n="faqHeading">{e("faqHeading")}</h2>
      <div class="faq-list">
        <details class="faq-item">
          <summary data-i18n="faq1Q">{e("faq1Q")}</summary>
          <p class="faq-answer" data-i18n="faq1A">{e("faq1A")}</p>
        </details>
        <details class="faq-item">
          <summary data-i18n="faq2Q">{e("faq2Q")}</summary>
          <p class="faq-answer" data-i18n="faq2A">{e("faq2A")}</p>
        </details>
        <details class="faq-item">
          <summary data-i18n="faq3Q">{e("faq3Q")}</summary>
          <p class="faq-answer" data-i18n="faq3A">{e("faq3A")}</p>
        </details>
        <details class="faq-item">
          <summary data-i18n="faq4Q">{e("faq4Q")}</summary>
          <p class="faq-answer" data-i18n="faq4A">{e("faq4A")}</p>
        </details>
      </div>
    </section>

    <footer class="bottom-bar frame">
      <span class="footer-name">OneGlass <span id="footerVersion" class="mono">v{app_version}</span></span>
      <div class="footer-links">
        <a id="footDlMacLink" href="{rel}downloads/OneGlass-macOS-arm64.zip" download data-i18n="footDlMac">{e("footDlMac")}</a>
        <span>·</span>
        <a id="footDlWinLink" href="{rel}downloads/OneGlass-Windows-x64.zip" download data-i18n="footDlWin">{e("footDlWin")}</a>
        <span>·</span>
        <a href="https://github.com/jimuzhe/OneGlass" target="_blank" rel="noopener noreferrer">GitHub</a>
      </div>
    </footer>
  </main>

  <script src="{rel}i18n.js"></script>
  <script src="{rel}demo.js"></script>
</body>
</html>
"""


def write_crawl_files(base_url: str) -> None:
    # 1. sitemap.xml with full xhtml:link hreflang alternates
    url_entries = []
    for _, sub_path, _ in LOCALE_ROUTES:
        loc_url = f"{base_url}/{sub_path}"
        links = [
            f'    <xhtml:link rel="alternate" hreflang="{lc}" href="{base_url}/{sp}" />'
            for lc, sp, _ in LOCALE_ROUTES
        ]
        links.append(f'    <xhtml:link rel="alternate" hreflang="x-default" href="{base_url}/en/" />')
        prio = "1.0" if sub_path == "" else "0.9"
        url_entries.append(
            f"  <url>\n    <loc>{loc_url}</loc>\n"
            + "\n".join(links)
            + f"\n    <changefreq>weekly</changefreq>\n    <priority>{prio}</priority>\n  </url>"
        )
    sitemap_xml = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"\n'
        '        xmlns:xhtml="http://www.w3.org/1999/xhtml">\n'
        + "\n".join(url_entries)
        + "\n</urlset>\n"
    )
    (WEB / "sitemap.xml").write_text(sitemap_xml, encoding="utf-8")

    # 2. robots.txt
    robots_txt = (
        "User-agent: *\n"
        "Allow: /\n\n"
        f"Sitemap: {base_url}/sitemap.xml\n"
    )
    (WEB / "robots.txt").write_text(robots_txt, encoding="utf-8")

    # 3. manifest.webmanifest
    manifest = {
        "name": "OneGlass",
        "short_name": "OneGlass",
        "description": "Free wireless extended display and full-screen LAN remote desktop for Mac and Windows.",
        "start_url": "/",
        "display": "standalone",
        "background_color": "#ffffff",
        "theme_color": "#1c82ec",
        "icons": [
            {"src": "/assets/apple-touch-icon.png", "sizes": "180x180", "type": "image/png"},
            {"src": "/assets/icon.png", "sizes": "512x512", "type": "image/png"},
        ],
    }
    (WEB / "manifest.webmanifest").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )

    # 4. llms.txt (Standard machine-readable summary for AI search engines)
    llms_txt = f"""# OneGlass

> Free, open-source, ultra-lightweight (~1 MB) native 120Hz wireless extended display, true-aspect LAN remote desktop, and built-in MCP / CLI AI Agent Bridge for macOS and Windows.

## Summary
- **Price**: 100% Free & Open Source (no account required, no time limits, no watermarks).
- **Platforms**:
  - macOS 14.0+ (Apple Silicon native `.app`, Developer ID signed & notarized, 1.6 MB download, built with SwiftUI, ScreenCaptureKit, CoreGraphics Virtual Display, and VideoToolbox).
  - Windows 10 / 11 64-bit (portable single-file `.exe`, 949 KB download, built in Rust with Windows Graphics Capture and Media Foundation).
- **Core Capabilities**:
  1. **Native 2K / 4K 120Hz Wireless Extended Display**: Turn any Windows PC or Mac connected to a monitor into a crisp integer-HiDPI second screen over Wi-Fi or Ethernet—zero HDMI dummy plugs or capture cards, full-range sRGB encoding, native 60Hz/90Hz/120Hz virtual displays, adaptive aspect-ratio fill, and live FPS/bitrate hot-reload.
  2. **True-Aspect Frameless Remote Control & Direct File Drop**: Full-screen remote desktop with an auto-hiding top control bar, original aspect-ratio rendering by default (no stretching across 16:10 / 16:9 screens), automatic Mac Command / Windows Ctrl mapping, and high-speed drag-and-drop LAN file transfer.
  3. **Built-In MCP Server & CLI AI Agent Bridge**: Single binary ships with a standard stdio JSON-RPC 2.0 MCP server (`OneGlass --mcp`, 10 tools) and direct CLI (`OneGlass cli peers|exec|screenshot|click|type|key|push|pull`) so any MCP-compatible AI agent or IDE can operate paired LAN Windows/Mac devices—strictly opt-in (off by default) with HMAC-SHA256 authentication and zero cloud relays.
  4. **Multi-PC Display Handoff (LIFO Stack) & Audio / Clamshell Control**: Share one desk monitor across multiple computers with host-desktop peek, one-click audio routing, clamshell awake only during active sessions, and automatic fallback upon disconnect.

## Links
- Simplified Chinese: {base_url}/
- Traditional Chinese: {base_url}/zh-hant/
- English: {base_url}/en/
- Japanese: {base_url}/ja/
- macOS Download: {base_url}/downloads/OneGlass-macOS-arm64.zip
- Windows Download: {base_url}/downloads/OneGlass-Windows-x64.zip
- Open-Source Repository: https://github.com/jimuzhe/OneGlass
"""
    (WEB / "llms.txt").write_text(llms_txt, encoding="utf-8")

    # 5. Cloudflare Pages _headers for caching, security, and binary downloads
    cf_headers = (
        "/*\n"
        "  X-Content-Type-Options: nosniff\n"
        "  Referrer-Policy: strict-origin-when-cross-origin\n\n"
        "/assets/*\n"
        "  Cache-Control: public, max-age=604800\n\n"
        "/downloads/*.zip\n"
        "  Content-Type: application/zip\n"
        "  Content-Disposition: attachment\n"
        "  Cache-Control: public, max-age=3600\n"
    )
    (WEB / "_headers").write_text(cf_headers, encoding="utf-8")

    # 6. BingSiteAuth.xml (matches msvalidate.01 meta tag)
    bing_xml = (
        '<?xml version="1.0"?>\n'
        "<users>\n"
        "\t<user>9B279688B39A9E1B5B73468D8BC0FE2B</user>\n"
        "</users>\n"
    )
    (WEB / "BingSiteAuth.xml").write_text(bing_xml, encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--domain", default="https://oneglass.name666.top", help="Canonical base URL without trailing slash")
    args = parser.parse_args()
    base_url = args.domain.rstrip("/")

    catalogs = load_web_i18n()
    generate_social_assets()

    for locale, sub_path, og_locale in LOCALE_ROUTES:
        out_dir = WEB / sub_path if sub_path else WEB
        out_dir.mkdir(parents=True, exist_ok=True)
        html_text = render_html_page(locale, sub_path, og_locale, catalogs, base_url)
        (out_dir / "index.html").write_text(html_text, encoding="utf-8")

    write_crawl_files(base_url)
    print(f"[build_seo_pages] Generated 4 pre-rendered locale pages, OG cover, sitemap, robots, and llms.txt (domain: {base_url})")


if __name__ == "__main__":
    main()
