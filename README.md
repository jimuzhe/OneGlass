# OneGlass（一屏）

> **Three computers. One glass.**  
> 专为「1 台常连显示器的 Windows + 多台 MacBook」桌面设计的局域网高刷屏幕接管、虚拟拓展屏与双向音画远控工具。

---

## 安装包位置

- **macOS 正式版应用**：`dist/OneGlass-darwin-arm64/OneGlass.app`
- **macOS 分发压缩包**：`dist/OneGlass-macOS-arm64.zip`
- **Windows 免安装压缩包**：`dist/OneGlass-Windows-x64.zip`（解压后直接双击 `OneGlass.exe`）

---

## 核心特性

1. **一键作为 2K 120Hz 拓展显示器接入**：基于 macOS 原生 `CGVirtualDisplay` 免驱动创建 `OneGlass Display` 虚拟副屏，退出后按接入顺序自动回退至上一台电脑或恢复 Windows 桌面。
2. **远程控制（120Hz 硬件编解码 + 零重传 UDP 鼠标通道）**：单光标防重影，支持 `⌘ ↔ Ctrl` 快捷键映射与自动剪贴板同步。
3. **跨机媒体音频路由**：
   - 拓展屏模式下可一键切换 **「声音：显示器 / 声音：本机」**（走显示器时自动静音 Mac 本机扬声器，无回音）；
   - 远程控制模式下实时播放受控电脑声音，并支持自动静音受控电脑本机外放。
4. **4 位连接码首次配对信任**：验证一次后永久自动免密秒连。

---

## 常用开发命令

- 本地启动：`npm start`
- 重新生成多平台图标：`node scripts/build_icons.js`
- 打包 macOS 版：`npm run pack:mac`
- 打包 Windows 版：`npm run pack:win`
