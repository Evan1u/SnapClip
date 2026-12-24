# SnapClip for Windows

macOS 版 SnapClip 的 Windows 原生重写：同样的“冻结屏幕 → 框选 → 原地编辑 → 复制”流程，只驻留系统托盘。

- **语言**：Rust，直接调用 Win32、Direct2D 和 DirectWrite。没有 Electron、WebView 或 .NET，不需要安装运行库。
- **产物**：单个 `SnapClip.exe`，约 1 MB，双击即用。
- **系统要求**：Windows 10 1809 或更高版本，x64。

## 使用

| 操作 | 默认方式 |
|---|---|
| 截取选区或窗口 | `Ctrl+Shift+A`，按空格切换窗口模式 |
| 截取主显示器 | `Alt+Shift+A` |
| 完成并复制 | 双击画面、回车或点 ✓ |
| 取消 | `Esc`，或空闲时点右键 |
| 撤销 / 重做 | `Ctrl+Z` / `Ctrl+Y`、`Ctrl+Shift+Z` |
| 保存到桌面 | `Ctrl+S` |
| 长截图 | 框选后按 `L` 或点工具栏按钮 |
| 贴图 | 框选后按 `P` 或点工具栏按钮；历史记录里也有“贴图” |
| 正方形、正圆、45° 线、15° 旋转 | 拖动时按住 `Shift` |

两组快捷键都能在设置里修改，`PrtSc` 可以单独使用。如果快捷键被别的程序（比如飞书）占用，启动时会弹出通知。

**长截图**：选区外会留一圈边框，旁边实时显示拼接预览，位置按空间自动选右、左、上、下。自己滚动页面，或点一下预览自动滚动。预览下方三个按钮：编辑（直接打开长图标注）、取消、完成，也可以按回车完成，`Esc` 取消。向上、向下滚都能接上，固定的顶栏和底栏只保留一份。滚得太快、前后画面没有重叠时会提示往回滚一点，不会硬拼。只支持纵向，最长 30000 像素。历史里的长图点“编辑”后可以用滚轮上下移动。

**画笔**：自由手绘，颜色和粗细与矩形、箭头共用。用选择工具可以移动、改色或删除。

**高亮选框**：框内保持原样，其余部分压暗，有矩形、圆角矩形、圆形三种，按住 `Shift` 是正方形或正圆。滑块调遮罩的浓度（10%–95%）。可以画多个，共用一层遮罩。其他标注画在遮罩上面，不会变暗。

**贴图**：钉在所有窗口最前面。拖动移动，滚轮缩放，`Ctrl`+滚轮调透明度，`Ctrl+C` 复制，`Ctrl+S` 保存，点左上角的 ×、双击或 `Esc` 关闭，右键有完整菜单。贴图不会改动剪贴板。

首次运行时，Windows SmartScreen 可能提示“未知发布者”，因为 exe 没有代码签名。点“更多信息 → 仍要运行”即可。

## 自动更新

启动时和之后每 6 小时检查一次 GitHub Release（包括 Pre-release）。新版下载并核对 SHA-256 后，在没有截图记录且空闲时自动替换并重启；否则托盘面板和菜单里会出现“更新到 vX.Y.Z 并重启”。exe 需要放在当前用户可写的文件夹里。

发布时在 Release 里附上名为 `SnapClip-vX.Y.Z-windows-x64.exe` 的文件，并先把 `Cargo.toml` 的 `version` 改成同一版本号，版本不符的文件会被拒绝安装。

exe 没有代码签名，更新的可信度来自 HTTPS 和 GitHub 提供的 SHA-256。

## 与 macOS 版的差异

- 窗口截图取自冻结画面，所见即所得；被其他窗口挡住的部分不会还原。
- 历史截图的“编辑”在当前屏幕中央打开，不使用独立窗口。
- 长截图可以自动滚动。选区占满屏幕时，预览会浮在选区上但不会被截进去；Windows 10 2004 以前的系统做不到这一点，此时不显示预览，只用按键操作。
- 重新裁剪不会清空撤销记录。
- 文字识别使用 Windows 自带的离线 OCR。中文需要系统装有中文语言包的“光学字符识别”组件，中文版 Windows 通常已自带。

## 构建与测试

需要 [Rust](https://rustup.rs) 和 Visual Studio Build Tools（C++ 桌面开发）：

```powershell
cd windows
cargo build --release          # target\release\SnapClip.exe
cargo test                     # 核心逻辑与渲染测试
cargo test --test e2e -- --ignored --nocapture   # 真实操作测试，会接管鼠标键盘约一分钟
```

核心逻辑不依赖 Windows，在 macOS 或 Linux 上也能 `cargo test`。

| 目录 | 内容 |
|---|---|
| `src/core` | 标注、裁剪、撤销、历史、二维码、文字排序等纯逻辑 |
| `src/win/overlay.rs` | 冻结选区与原地编辑 |
| `src/core/stitch.rs`、`src/win/long.rs` | 长截图的拼接算法和界面 |
| `src/win/pin.rs` | 贴图窗口 |
| `src/win/panel.rs` | 托盘面板与设置窗口 |
| `src/win/gfx.rs` | Direct2D 绘制与导出，预览和导出共用同一套代码 |
| `src/win/sys.rs` | 截屏、剪贴板、设置、文件 |
| `src/win/update.rs` | 自动更新：检查、下载校验、替换 exe、重启 |
| `src/win/mod.rs` | 托盘、全局快捷键、消息分发 |

图标来自 [Lucide](https://lucide.dev)，许可见 `assets/lucide-license.txt`，也内置在 exe 的资源里。

## 隐私

除了检查和下载更新时访问 GitHub（可在设置中关闭），不联网，不写临时文件。历史最多三张，只在内存里，退出即清空。设置保存在 `HKCU\Software\SnapClip`；开启登录启动时会写入当前用户的 `Run` 项。
