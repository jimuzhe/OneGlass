# OneGlass 2.0 (Pure Native Edition)

> **Three computers. One glass.**  
> 专为「1 台常连外接显示器的 Windows 主机 + 多台 MacBook」桌面打造的纯原生局域网高刷扩展副屏、LIFO 多机接管栈与双端无光标冲突远程控制工具（零 Electron 依赖，双端安装包仅数 MB）。

---

## 分发产物位置

- **macOS 原生应用（Apple Silicon, macOS 14.0+）**：`dist/OneGlass.app` / `dist/OneGlass-macOS-arm64.zip`
- **Windows 单文件免安装版（Windows 10/11 x64）**：`dist/OneGlass.exe` / `dist/OneGlass-Windows-x64.zip`

---

## 纯原生双端架构

1. **显卡硬件平面级无光标抓屏（彻底解决受控端物理鼠标消失问题）**
   - **Windows**：基于 `Windows.Graphics.Capture` 原生调用 `SetIsCursorCaptureEnabled(false)` 与 `SetIsBorderRequired(false)`。受控电脑物理显示器上的真实系统鼠标 **24 小时 100% 正常显示且随时可动**，而编码视频流中完全不含鼠标图层，彻底告别重影与物理鼠标被隐藏的问题。
   - **macOS**：基于 `ScreenCaptureKit` 原生配置 `SCStreamConfiguration.showsCursor = false`，同步实现本机光标正常可见、远控画面零重影。
2. **全链路低延迟硬件编解码与 16 字节二进制 UDP 媒体通道**
   - 双端统一采用低延迟无 B 帧 **H.264 Annex-B** 硬件加速编解码（macOS `VideoToolbox` + `AVSampleBufferDisplayLayer`；Windows `MediaFoundation` `CODECAPI_AVLowLatencyMode` + OpenGL 纹理直渲染）。
   - UDP `:42891` 传输 16 字节 `OG` 头视频分片、48kHz 立体声 PCM 音频与无重传归一化指针坐标；TCP `:42890` 负责控制信令、4 位连接码首次配对（`HMAC-SHA256` 免密重连）与流式双向文件传输。
3. **多显示器独立 LIFO 接管栈与四种接入模式**
   - 支持 `CGVirtualDisplay` 免驱动创建 2K HiDPI 虚拟扩展副屏、设为主屏、仅第二屏幕及镜像复制；多台电脑依次接入同一块大屏时自动排队挂起，栈顶退出瞬间无缝切回上一台设备。

---

## 构建与自动化验收命令

- 重新生成四语词库（简 / 繁 / 英 / 日）：`python3 scripts/gen_i18n.py`
- 全量四语对齐、隐私脱敏与原生协议端到端自动化测试：`python3 scripts/verify_v2.py`
- 一键编译打包 macOS + Windows 双端原生包并同步 `/Applications/OneGlass.app`：`bash scripts/package_v2.sh`
