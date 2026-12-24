# SnapClip for Windows

macOS 版 SnapClip 的 Windows 原生重写：同样的“冻结屏幕 → 框选 → 原地编辑 → 复制”流程，只驻留系统托盘。

- **语言**：Rust，直接调用 Win32、Direct2D 和 DirectWrite。没有 Electron、WebView 或 .NET，不需要安装运行库。
- **产物**：单个 `SnapClip.exe`，约 1 MB，双击即用。
- **系统要求**：Windows 10 1809 或更高版本，x64。

## 使用

| 操作 | 默认方式 |
|---|---|
| 截取选区或窗口 | `Alt+Shift+4`，按空格切换窗口模式 |
| 截取主显示器 | `Alt+Shift+3` |
| 完成并复制 | 双击画面、回车或点 ✓ |
| 取消 | `Esc`，或空闲时点右键 |
| 撤销 / 重做 | `Ctrl+Z` / `Ctrl+Y`、`Ctrl+Shift+Z` |
| 保存到桌面 | `Ctrl+S` |
| 正方形、正圆、45° 线、15° 旋转 | 拖动时按住 `Shift` |

`Alt` 在 PC 键盘上的位置就是 Mac 的 `⌘`，所以手势与 `⇧⌘4` 相同，也不会撞上 Excel 的 `Ctrl+Shift+4` 或任务栏的 `Win+Shift+数字`。两组快捷键都能在设置里修改，`PrtSc` 可以单独使用。

首次运行时，Windows SmartScreen 可能提示“未知发布者”，因为 exe 没有代码签名。点“更多信息 → 仍要运行”即可。

## 与 macOS 版的差异

- 窗口截图取自冻结画面，所见即所得；被其他窗口挡住的部分不会还原。
- 历史截图的“编辑”在当前屏幕中央打开，不使用独立窗口。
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
| `src/win/panel.rs` | 托盘面板与设置窗口 |
| `src/win/gfx.rs` | Direct2D 绘制与导出，预览和导出共用同一套代码 |
| `src/win/sys.rs` | 截屏、剪贴板、设置、文件 |
| `src/win/mod.rs` | 托盘、全局快捷键、消息分发 |

## 隐私

不联网，不写临时文件。历史最多三张，只在内存里，退出即清空。设置保存在 `HKCU\Software\SnapClip`；开启登录启动时会写入当前用户的 `Run` 项。
