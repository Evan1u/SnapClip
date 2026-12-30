<div align="center">

<img src="docs/assets/readme/icon.png" width="112" alt="SnapClip 图标">

# SnapClip

<a href="README.md"><img src="docs/assets/readme/lang-zh-on.png" height="32" alt="简体中文"></a>
<a href="README.en.md"><img src="docs/assets/readme/lang-en-off.png" height="32" alt="English"></a>

**截图、标注、复制，都在原地完成。**

macOS 和 Windows 上的原生截图工具，安静地待在菜单栏或系统托盘里。<br>
没有账号，没有云端，截图不离开你的电脑。

<a href="https://github.com/Evan1u/SnapClip/releases"><img alt="版本" src="https://img.shields.io/github/v/release/Evan1u/SnapClip?include_prereleases&style=flat-square&label=release&color=E96548"></a>
<img alt="macOS 14+" src="https://img.shields.io/badge/macOS-14%2B-363635?style=flat-square&logo=apple&logoColor=white">
<img alt="Windows 10+" src="https://img.shields.io/badge/Windows-10%2B-363635?style=flat-square">
<a href="LICENSE"><img alt="MIT 许可" src="https://img.shields.io/badge/license-MIT-C8C4BC?style=flat-square"></a>

[**下载**](#下载) · [功能](#功能) · [快捷键](#快捷键) · [隐私](#隐私与权限) · [从源码构建](#从源码构建)

<br>

<img src="docs/assets/readme/hero.webp" width="880" alt="屏幕冻结变暗，选区保持明亮，上面有方框、箭头、文字和涂黑，工具栏贴在选区下方">

</div>

<br>

按下快捷键，屏幕冻结；框出一块，就在原来的位置标注；点 ✓，图片已经在剪贴板里。整个过程不会弹出另一个窗口。

## 功能

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/assets/readme/annotate.webp" alt="在截图上画方框、箭头、文字，并涂黑手机号">
<h3>原地标注</h3>
矩形、椭圆、直线、箭头、画笔和文字，颜色粗细随手调。讲步骤时，单击依次放上 1、2、3，删掉一个，后面的自动补上。敏感信息用马赛克工具一抹就黑，也可以改成像素化。
</td>
<td width="50%" valign="top">
<img src="docs/assets/readme/highlight.webp" alt="三张卡片中只有中间一张明亮，其余被压暗">
<h3>高亮选框</h3>
框内保持原样，其余压暗，让人一眼看到重点。有矩形、圆角矩形和圆形三种，遮罩浓度可调。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/assets/readme/long.webp" alt="左侧是滚动中的选区，右侧是实时拼接的长图预览">
<h3>长截图</h3>
在选区里滚动，旁边实时显示拼好的长图。固定的顶栏和底栏只留一份，往回滚也不会重复。最长 30000 像素。
</td>
<td width="50%" valign="top">
<img src="docs/assets/readme/pin.webp" alt="一张订单截图钉在代码窗口上方">
<h3>贴图</h3>
把截图钉在所有窗口最前面，边看边写。拖动移动，滚轮缩放，还能调成半透明。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/assets/readme/recognize.webp" alt="选中图片里的文字，并识别出二维码链接">
<h3>文字与二维码识别</h3>
直接选取图片里的文字，或一次复制全部。二维码先显示内容，由你决定要不要打开链接。识别全部在本机完成。
</td>
<td width="50%" valign="top">
<img src="docs/assets/readme/history.webp" alt="菜单里列出最近的截图，可以编辑、复制文字、保存或贴图">
<h3>历史截图</h3>
截过的图随时可以重新复制、编辑、保存或贴出来，退出后还在。菜单里列出最近几张，更多的在“截图仓库”里。默认保留 20 张，也可以选 50、100、200 张或不限，保存位置也能自己选。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<h3>复制表格</h3>
识别带表格的截图时，会列出行和列，一键复制到 Excel，或复制成 Markdown。容易认错的格子标成橙色，方便核对。识别在本机完成。
</td>
<td width="50%" valign="top">
<h3>录屏</h3>
框选一块区域，录成 MP4 或 GIF。可以录电脑声音、麦克风和摄像头画面，也可以标出鼠标点击。录制中能暂停，结束后文件存到桌面，直接就能粘贴。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<h3>截图翻译（仅 macOS）</h3>
点工具栏上的“翻译”，截图里的文字直接译成中文或英文，断开的行会先接成段落，译文可以复制。用 macOS 自带的翻译，在本机完成，需要 macOS 15 或更高；第一次使用时，系统可能会先下载语言包。
</td>
<td width="50%" valign="top">
<h3>只留你用的功能</h3>
在 <b>设置 → 功能</b> 里隐藏用不到的功能，工具栏会跟着变短，对应的快捷键也会停用。
</td>
</tr>
</table>

<p align="center"><sub>配图为功能示意图，实际界面以应用为准。</sub></p>

## 下载

<!-- downloads:start -->
| 平台 | 下载 | 系统要求 |
|---|---|---|
| **macOS** | [**SnapClip-v2.6.1-arm64.dmg**](https://github.com/Evan1u/SnapClip/releases/download/v2.6.1/SnapClip-v2.6.1-arm64.dmg) · [zip](https://github.com/Evan1u/SnapClip/releases/download/v2.6.1/SnapClip-v2.6.1-arm64.zip) | Apple 芯片，macOS 14 或更高 |
| **Windows** | [**SnapClip-v2.6.1-windows-x64.exe**](https://github.com/Evan1u/SnapClip/releases/download/v2.6.1/SnapClip-v2.6.1-windows-x64.exe) | x64，Windows 10 1809 或更高 |

<details>
<summary>SHA-256 校验值</summary>

```text
b27a9c2f32764fdd64088b322c3f021e097a2102e8549e7de239b8d93acf60f3  SnapClip-v2.6.1-arm64.dmg
2cbb009ad26584b8975cd3e6daf0a3384b9114f9d3370826c2f0f64c1293be7b  SnapClip-v2.6.1-arm64.zip
7be9f549a720b8d3633622671d6848cb2ead11b8dbe29a7f54f3ca408f1565dd  SnapClip-v2.6.1-windows-x64.exe
```

</details>
<!-- downloads:end -->

**macOS**：打开 DMG，把 SnapClip 拖进“应用程序”，启动后按提示授予权限。

**Windows**：把 exe 放进一个你有写入权限的文件夹，双击运行，不需要安装。

> [!NOTE]
> 目前的安装包没有经过 Apple 公证，Windows 版也没有代码签名，首次打开时系统可能会拦截。
> - **macOS**：前往 **系统设置 → 隐私与安全性**，点 **仍要打开**。
> - **Windows**：在 SmartScreen 提示里点 **更多信息 → 仍要运行**。

### 自动更新

SnapClip 在启动时和之后每 6 小时检查一次新版本，核对校验值后安装。有贴图或正在截图时不会打断你，只在菜单里提示“更新并重启”。可以在设置里关闭。

v1.5.1 及更早的版本没有自动更新，需要手动安装一次新版。

## 快捷键

| 操作 | macOS | Windows |
|---|---|---|
| 截取选区 | <kbd>⇧</kbd> <kbd>⌘</kbd> <kbd>4</kbd> | <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>A</kbd> |
| 截取主显示器 | <kbd>⇧</kbd> <kbd>⌘</kbd> <kbd>3</kbd> | <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>A</kbd> |
| 截取窗口 | 直接点窗口 | 直接点窗口 |
| 逐像素移动鼠标 | 方向键，加 <kbd>Shift</kbd> 为 10 像素 | 方向键，加 <kbd>Shift</kbd> 为 10 像素 |
| 完成并复制 | 双击画面或点 ✓ | 双击画面、<kbd>Enter</kbd> 或点 ✓ |
| 序号标注 | <kbd>N</kbd> | <kbd>N</kbd> |
| 长截图 | <kbd>L</kbd> | <kbd>L</kbd> |
| 贴图 | <kbd>P</kbd> | <kbd>P</kbd> |
| 录屏 | 截图时点屏幕上方的“录屏” | 截图时点屏幕上方的“录屏” |
| 结束录屏 | 再按一次截取选区的快捷键，或点停止 | 再按一次截取选区的快捷键，或点停止 |
| 撤销 / 重做 | <kbd>⌘</kbd> <kbd>Z</kbd> / <kbd>⌘</kbd> <kbd>Y</kbd> | <kbd>Ctrl</kbd> <kbd>Z</kbd> / <kbd>Ctrl</kbd> <kbd>Y</kbd> |
| 取消 | <kbd>Esc</kbd> 或右键 | <kbd>Esc</kbd> 或右键 |

两个截图快捷键都可以在设置里修改。

界面支持简体中文和英文，默认跟随系统语言，可以在 **设置 → 通用 → 语言** 中切换。

<details>
<summary>贴图窗口的操作</summary>

| 操作 | macOS | Windows |
|---|---|---|
| 移动 / 缩放 | 拖动 / 滚轮 | 拖动 / 滚轮 |
| 调透明度 | <kbd>⌘</kbd> + 滚轮 | <kbd>Ctrl</kbd> + 滚轮 |
| 复制 / 保存到桌面 | <kbd>⌘</kbd> <kbd>C</kbd> / <kbd>⌘</kbd> <kbd>S</kbd> | <kbd>Ctrl</kbd> <kbd>C</kbd> / <kbd>Ctrl</kbd> <kbd>S</kbd> |
| 关闭 | 左上角 ×、双击或 <kbd>Esc</kbd> | 左上角 ×、双击或 <kbd>Esc</kbd> |

</details>

## 隐私与权限

- **截图和录屏不上传。** 标注、文字识别、翻译、二维码识别和长图拼接都在本机完成。
- **历史存在本机，没有加密。** 截图以 PNG 文件默认存在当前用户的文件夹里，退出后还在，超出保留张数时删掉最旧的。能用你的账户打开文件的人和程序也能看到它们。你也可以在 **设置 → 历史截图** 里换位置；如果选了会同步或共享的文件夹，图片会跟着同步出去。
- **历史可以随时清空。** 在“截图仓库”窗口或 **设置 → 历史截图** 里点“清空…”，会删除全部历史文件，无法恢复。你另外保存到桌面的图片不受影响。
- **没有账号，没有统计。** SnapClip 自己只在检查和下载更新时访问 GitHub，可以关闭。

默认的历史文件夹：macOS 是 `~/Library/Application Support/com.local.SnapClip/History`，Windows 是 `%LOCALAPPDATA%\SnapClip\History`。

macOS 版需要前两项系统权限，后两项只在录屏中打开时才会询问：

| 权限 | 用来做什么 | 不会做什么 |
|---|---|---|
| 屏幕录制 | 冻结画面；长截图和录屏时连续读取选区，录屏时也录电脑声音 | 不在长截图和录屏以外持续读取屏幕或声音 |
| 辅助功能 | 接管 <kbd>⇧</kbd> <kbd>⌘</kbd> <kbd>3</kbd> / <kbd>4</kbd>，避免系统重复截图 | 不记录其他按键，不修改系统快捷键设置 |
| 麦克风（可选） | 录屏时录下你的声音 | 默认关闭，不录屏时不使用 |
| 摄像头（可选） | 录屏时在画面里显示你 | 从不自己打开，不拍照 |

<details>
<summary>已经授权，但 macOS 仍然拒绝截图？</summary>

<br>

屏幕录制权限和应用的代码签名绑定。如果之前运行过其他签名的构建，先重置旧记录，再重新打开 SnapClip 授权一次：

```sh
tccutil reset ScreenCapture com.local.SnapClip
```

</details>

## 从源码构建

两个版本都用各自平台的原生技术写成，没有 Electron，也没有 WebView。

| | macOS | Windows |
|---|---|---|
| 语言 | Swift | Rust |
| 界面 | AppKit、SwiftUI | Win32、Direct2D |
| 截屏与识别 | ScreenCaptureKit、Vision、VisionKit | Win32、Windows 自带 OCR |
| 翻译 | Apple Translation | 暂无 |
| 录屏 | ScreenCaptureKit、AVFoundation | Desktop Duplication、Media Foundation |
| 源码 | [`SnapClip/`](SnapClip) | [`windows/`](windows) |

**macOS**：需要 Apple 芯片的 Mac 和完整的 Xcode。

```sh
git clone https://github.com/Evan1u/SnapClip.git
cd SnapClip
open SnapClip.xcodeproj
```

在 **Signing & Capabilities** 里换成你自己的 Team，选择 **My Mac** 运行。不要用 Sign to Run Locally，否则每次重新编译后系统可能会要求重新授权。

运行测试：

```sh
xcodebuild -project SnapClip.xcodeproj -scheme SnapClip \
  -destination 'platform=macOS,arch=arm64' -jobs 1 test
```

**Windows**：需要 Rust 和 Visual Studio Build Tools（C++ 桌面开发）。

```powershell
cd windows
cargo build --release   # 生成 target\release\SnapClip.exe
cargo test
```

<details>
<summary>用脚本更新 macOS 版</summary>

<br>

应用内更新用的就是这个脚本。它会核对 SHA-256、Bundle ID、版本、架构和签名，全部通过才替换应用，失败时恢复原版本。

```sh
./scripts/update-snapclip.sh --check     # 只检查
./scripts/update-snapclip.sh --dry-run   # 只显示将要执行的动作
./scripts/update-snapclip.sh             # 下载并安装
```

安装位置不是 `/Applications/SnapClip.app` 时，用 `SNAPCLIP_APP_PATH` 指定。遇到 GitHub 限流时，可以用 `GITHUB_TOKEN` 提供访问令牌。应用内更新的日志在 `~/Library/Logs/SnapClip-Update.log`。

</details>

更多文档：[产品需求](docs/PRD.md) · [视觉规范](docs/brand-spec.md) · [Windows 版说明](windows/README.md)

## 许可

[MIT](LICENSE) © 2026 Evan Lu。Windows 版的图标来自 [Lucide](https://lucide.dev)（[许可](windows/assets/lucide-license.txt)）。
