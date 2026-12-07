# OneGlass

[![CI — Build & Verify](https://github.com/jimuzhe/OneGlass/actions/workflows/ci.yml/badge.svg)](https://github.com/jimuzhe/OneGlass/actions/workflows/ci.yml)
[![Latest Release](https://img.shields.io/github/v/release/jimuzhe/OneGlass?label=release)](https://github.com/jimuzhe/OneGlass/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](./LICENSE)
[![Website](https://img.shields.io/badge/Website-oneglass.name666.top-1c82ec)](https://oneglass.name666.top)

**Three computers. One glass.**  
免费开源的纯原生局域网无线扩展副屏、多机接力显示栈与无白边全屏远程桌面（macOS 14+ & Windows 10/11，零 Electron 依赖，双端安装包仅 ~1 MB）。

Free, open-source, ultra-lightweight (~1 MB) native wireless extended display, multi-PC display handoff stack, and frameless fullscreen LAN remote desktop for **macOS** and **Windows**.

- **官网与在线交互体验 / Website & Live Demo**: https://oneglass.name666.top
- **下载最新版本 / Direct Downloads**:
  - **macOS (Apple Silicon, macOS 14.0+)**: [OneGlass-macOS-arm64.zip](https://github.com/jimuzhe/OneGlass/releases/latest/download/OneGlass-macOS-arm64.zip) · [CDN Mirror](https://oneglass.name666.top/downloads/OneGlass-macOS-arm64.zip)
  - **Windows (Windows 10/11 x64 Portable `.exe`)**: [OneGlass-Windows-x64.zip](https://github.com/jimuzhe/OneGlass/releases/latest/download/OneGlass-Windows-x64.zip) · [CDN Mirror](https://oneglass.name666.top/downloads/OneGlass-Windows-x64.zip)

---

## 核心特性 / Highlights

1. **1080p / 2K / 4K 无线扩展副屏（免采集卡、免虚拟显卡驱动）**
   - **macOS** 原生调用 `CGVirtualDisplay` 动态生成与目标显示器物理分辨率匹配的 HiDPI 虚拟屏幕（支持扩展副屏、设为主屏、仅第二屏幕、镜像复制四种模式），自动适应比例消除黑边。
2. **受控端物理鼠标不消失、画面零重影的沉浸式全屏远控**
   - **Windows** 基于 `Windows.Graphics.Capture` 原生设置 `IsCursorCaptureEnabled(false)`；**macOS** 基于 `ScreenCaptureKit` 设置 `showsCursor = false`。受控电脑显示器上的物理鼠标始终正常可见，远控端支持自动隐藏暗色顶栏、Command / Ctrl 智能映射与局域网拖拽直传大文件。
3. **多机 LIFO 显示器接力栈与「不断连一键暂切主机桌面」（Multi-PC Handoff & Instant Host Desktop Peek）**
   - 多台笔记本共享桌面同一块大屏时支持随时抢占接管；连接期间支持一键或按 `Ctrl + Alt + Shift + D` 临时切回主机原生桌面（保留副屏虚拟显示器与窗口布局不断连，再按秒切回扩展画面）。
4. **笔记本合盖不休眠、开机静默常驻与应用内一键自更新**
   - **macOS** 与 **Windows 10/11** 双端支持「笔记本合盖不休眠」（仅连接期间生效，断连/强杀 1 秒内自动恢复系统休眠）；支持开机自启并静默驻留 macOS 菜单栏 / Windows 系统托盘，支持扩展副屏下双向剪贴板自动同步、主界面直接拖拽传文件与 `SHA-256` 校验的应用内自动更新重启。
5. **纯内网点对点硬件直连（100% Local LAN P2P）**
   - 双端采用无 B 帧低延迟 H.264 硬件编解码（macOS `VideoToolbox` + `AVSampleBufferDisplayLayer`；Windows `Media Foundation` + WebCodecs D3D11VA）与 48kHz 系统音频同步（macOS `CoreAudio Process Tap` / Windows `WASAPI Loopback`）。
   - 首次输入一次 4 位连接码完成 `HMAC-SHA256` 配对，后续同网秒连；画面、音频与文件全程不经过任何云服务器。
6. **原生 4 语言支持（4-Locale Native Parity）**
   - 内置简体中文（`zh-Hans`）、繁体中文（`zh-Hant`）、English（`en`）、日本語（`ja`），支持跟随系统或应用内实时切换。

---

## 目录结构 / Repository Layout

```text
.
├── VERSION               # 单一版本号真值源 (Single source of truth for SemVer)
├── macos/                # 纯原生 SwiftUI + Objective-C CoreGraphics/CoreAudio 桥接层
├── windows/              # 纯原生 Rust (WGC + Media Foundation + WASAPI + WebView2 Host)
├── protocol/             # 跨平台控制/媒体协议规范 (SPEC.md) 与四语词库 (locales.json)
├── website/              # 预渲染四语静态官网、交互式窗口 Demo 与 SEO 结构化数据
├── assets/               # 应用图标与壁纸资源
└── scripts/
    ├── gen_i18n.py           # 从 protocol/locales.json 生成 Swift 与 Rust 强类型多语言表
    ├── fetch_webview2_lib.py # 自动从官方 NuGet 拉取 WebView2LoaderStatic.lib
    ├── build_seo_pages.py    # 预渲染四语官网 HTML、JSON-LD、sitemap.xml 与 llms.txt
    ├── verify_v2.py          # 全量四语对齐、脱敏审计与端到端网络协议自动化测试
    ├── package_v2.sh         # 本地一键打包 macOS (.app) 与 Windows (.exe)
    └── release.py            # 一键升版、打 Tag 并触发 GitHub Release CI/CD
```

---

## 从源码构建 / Build from Source

### 1. macOS (macOS 14.0+, Xcode Command Line Tools)

```bash
python3 scripts/gen_i18n.py
mkdir -p macos/.build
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
```

### 2. Windows (Windows 10/11 x64, Rust MSVC Toolchain)

```bash
python scripts/gen_i18n.py
python scripts/fetch_webview2_lib.py
cargo build --release --manifest-path windows/Cargo.toml
# Output: windows/target/release/OneGlass.exe
```

### 3. 运行全量自动化校验 / Run E2E Verification Suite

```bash
python3 scripts/verify_v2.py
```

---

## 版本发布与 CI/CD / Release & Version Management

仓库已配置完整的 GitHub Actions CI/CD（[`.github/workflows/ci.yml`](./.github/workflows/ci.yml) 与 [`.github/workflows/release.yml`](./.github/workflows/release.yml)）：

- **日常提交 / PR**：自动执行四语词库对齐、脱敏审计、前端与 SEO 结构化数据校验，并在 `windows-latest` 原生运行器上编译 `OneGlass.exe`。
- **一键发布新版本（含 Apple Developer ID 签名包 + GitHub Release + 官网 CDN 同步）**：
  ```bash
  python3 scripts/release.py 2.0.1 --publish
  ```
  一条命令会自动同步更新 `VERSION`、`Cargo.toml`、双端关于页版本号与官网结构化数据，编译签名双端安装包、生成 `SHA256SUMS.txt`、推送 `v2.0.1` Tag、上传 **GitHub Releases** 附件并同步部署到 `https://oneglass.name666.top`（也可使用 `--push` 仅推送 Tag 触发云端 Windows 自动发版流水线）。

---

## License

Released under the [MIT License](./LICENSE).
