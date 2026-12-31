<p align="center">
  <img src="assets/aurora.svg" width="84" height="84" alt="AuroraPDF Logo" />
</p>

<h1 align="center">AuroraPDF</h1>

<p align="center">
  <strong>基于 Rust (GPUI + Wry) 构建的跨平台原生 AI 伴读 PDF、OFD 和 EPUB 桌面阅读器</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.93%2B-orange?logo=rust" alt="Rust 1.93+" />
  <img src="https://img.shields.io/badge/UI-GPUI%20%2B%20Wry-2b8a96" alt="GPUI + Wry" />
  <img src="https://img.shields.io/badge/Platform-macOS%20%7C%20Windows%20%7C%20Linux-blue" alt="Platforms" />
  <img src="https://img.shields.io/badge/License-PolyForm%20Noncommercial%201.0.0-lightgrey" alt="License" />
</p>

---

## 界面预览

![AuroraPDF 主界面预览](docs/screenshots/main-workspace.png)

---

## 软件特色功能

### 1. 原生高性能 PDF、OFD 和 EPUB 阅读
- **原生渲染**：基于 Rust + GPUI 原生 GPU 渲染，启动迅速、内存占用低；macOS 使用系统 PDFKit 和 Core Graphics，Windows、Linux 通过 Rust 直接调用原生 PDFium。PDF 页面由 GPUI 显示，WebView 仅用于云端 AI。
- **OFD 版式文档**：通过打开文件按钮或 `⌘O` / `Ctrl+O` 选择 `.ofd` 文件。支持连续翻页、缩放、适合页面、缩略图和内置大纲跳转。没有大纲时可使用书签或缩略图。第一阶段暂未提供 OFD 划词、搜索、签章验证。
- **高效阅读辅助**：支持多文档标签页、PDF 大纲目录与缩略图导航、关键词搜索（`⌘F` / `Ctrl+F`）、适合页面自适应缩放。
- **流畅手势与窗口交互**：
  - 鼠标位于 PDF / OFD 面板时，支持 **macOS 触控板双指捏合缩放** 与 **`⌘/Ctrl + 滚轮` 缩放**（缩放范围 `50% ~ 300%`）。
  - 标题栏与工具栏合并为40点高的单行顶栏，沿用BiliMusic的浅青渐变和细边线，随主题色调整。顶栏只保留窗口控件和工作区功能，不显示应用图标或名称。macOS原生窗口按钮位于左侧，全屏时自动收起。Windows和使用客户端装饰的Linux窗口将按钮放在右侧。
  - 支持 **标题栏双击最大化/还原窗口**，且自动过滤按钮、标签页与搜索框区域，防止误触。

### 2. 多平台云端 AI 与本地 LLM 伴读
- **多模型网页集成**：右侧内置可折叠 AI 面板，直接集成 **豆包、DeepSeek、ChatGPT、Gemini** 网页版，支持独立窗口登录并本地持久化保存会话凭证。
- **本地 LLM 原生对话**：支持接入 **Ollama** 与 **llama.cpp / OpenAI 兼容服务**，支持自动探测可用模型、服务连通性测试、流式回复输出以及生成过程中**一键中断并保留已生成内容**。

### 3. 划词提问与图片型 PDF 框选截图
- **自定义右键菜单指令**：在 PDF 或 EPUB 中选中词语或段落后，可通过右键菜单一键发送到右侧 AI；内置「帮我理解这个词的含义」「帮我解释这句话的意思」等指令，可在设置中自由增删改，并支持 `{{selection}}`、`{{book_title}}`、`{{page}}` 模板变量。
- **图片/扫描版 PDF 框选提问**：支持区域截图模式（`⌘⇧A` / `Ctrl+Shift+A`），拖拽选框即可将公式、图表或扫描页区域截图发送给支持多模态的 AI 模型。

### 4. 文档批注与个性化定制
- **完整批注系统**：支持多色高亮、下划线与文字批注，内置独立批注管理面板，支持保存至本地（`⌘S` / `Ctrl+S`）及关闭前未保存提醒。
- **主题与排版自定义**：默认清雅青色主题，内置多套预设配色与自定义 HEX 主题色，并支持自定义界面字体、EPUB 正文字体与字号。

---

## 常用快捷键

| 功能 | macOS | Windows / Linux |
| --- | --- | --- |
| 打开文档 | `⌘ O` | `Ctrl + O` |
| 保存批注 | `⌘ S` | `Ctrl + S` |
| PDF 搜索 | `⌘ F` | `Ctrl + F` |
| 区域截图模式 | `⌘ ⇧ A` | `Ctrl + Shift + A` |
| PDF / OFD 面板缩放 | 双指捏合 / `⌘ + 滚轮` | `Ctrl + 滚轮` |
| 窗口最大化 / 还原 | 双击标题栏空白处 | 双击标题栏空白处 |
| 退出截图 / 菜单 | `Esc` | `Esc` |

---

## 开发环境准备

- **Rust 工具链**：`1.93` 及以上（推荐通过 [rustup](https://rustup.rs/) 安装最新 stable 版本）
- **Git**：用于克隆源码

```bash
git clone <your-repo-url>
cd AuroraPDF

# Windows / Linux 开发和测试前执行一次。macOS 跳过此步。
python3 packaging/fetch_pdfium.py

# 开发模式运行
cargo run

# 运行单元测试
cargo test
```

---

## 编译不同平台安装包

### PDFium 运行库（Windows 和 Linux）

`packaging/fetch_pdfium.py` 使用 Python 3 标准库，从固定版本的 [pypdfium2 5.16.0](https://pypi.org/project/pypdfium2/5.16.0/) 分发包提取原生库及许可文件，校验 SHA-256。应用运行时直接加载本地动态库，无需 Python、浏览器或网络。支持 Windows 和 glibc Linux 的 x64、ARM64 构建。交叉打包可指定 `--target windows-arm64` 等参数，并用 `--out` 指向可执行文件目录。

默认从可执行文件同目录加载 `pdfium.dll` 或 `libpdfium.so`。Linux 也支持相对可执行文件目录的 `../lib/aurora-pdf/`。可通过 `AURORA_PDFIUM_PATH` 指定可信动态库的绝对文件路径，重启后生效。开发版和发布版使用不同目录。运行库加载失败时，PDF 打开对话会提示原因，OFD 与 EPUB 可继续使用。

可在 GitHub Actions 手动运行 **Native PDF tests**，分别在 Windows、Linux、macOS 运行测试。

### macOS（打包 `.app` 与 `.dmg`）

**前置依赖**：Xcode Command Line Tools（`xcode-select --install`）。

1. **编译 Release 二进制**：

```bash
cargo build --release
```

2. **组装 `AuroraPDF.app` 应用包**：

```bash
APP_DIR="target/release/bundle/macos/AuroraPDF.app"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp target/release/aurora-pdf "$APP_DIR/Contents/MacOS/aurora-pdf"
cp assets/icons/icon.icns "$APP_DIR/Contents/Resources/icon.icns"
printf 'APPL????' > "$APP_DIR/Contents/PkgInfo"

cat <<'EOF' > "$APP_DIR/Contents/Info.plist"
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>zh_CN</string>
	<key>CFBundleDisplayName</key>
	<string>AuroraPDF</string>
	<key>CFBundleExecutable</key>
	<string>aurora-pdf</string>
	<key>CFBundleIconFile</key>
	<string>icon.icns</string>
	<key>CFBundleIdentifier</key>
	<string>com.theonegis.aurorapdf</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>AuroraPDF</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>1.0.0</string>
	<key>CFBundleVersion</key>
	<string>1.0.0</string>
	<key>LSMinimumSystemVersion</key>
	<string>12.0</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSSupportsAutomaticGraphicsSwitching</key>
	<true/>
	<key>NSAppTransportSecurity</key>
	<dict>
		<key>NSAllowsArbitraryLoads</key>
		<true/>
		<key>NSAllowsLocalNetworking</key>
		<true/>
	</dict>
</dict>
</plist>
EOF
```

3. **签名并校验**：

```bash
# 本地自签名（对外分发时请替换为 Apple Developer ID 证书并公证）
codesign --force --deep --sign - "$APP_DIR"
codesign --verify --deep --strict --verbose=2 "$APP_DIR"
```

4. **（可选）打包为 `.dmg` 安装镜像**：

```bash
DMG_STAGE="target/release/bundle/macos/dmg-stage"
rm -rf "$DMG_STAGE" target/release/bundle/macos/AuroraPDF-1.0.0.dmg
mkdir -p "$DMG_STAGE"
cp -R "$APP_DIR" "$DMG_STAGE/"
ln -s /Applications "$DMG_STAGE/Applications"

hdiutil create -volname "AuroraPDF" \
  -srcfolder "$DMG_STAGE" \
  -ov -format UDZO \
  target/release/bundle/macos/AuroraPDF-1.0.0.dmg
```

---

### Windows（打包 `.exe` / `.msi` 安装包）

**前置依赖**：
- [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)（勾选 **使用 C++ 的桌面开发** 及 Windows 10/11 SDK）
- Rust `x86_64-pc-windows-msvc` 目标工具链
- 系统已安装 [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)（Windows 11 默认自带）

1. **编译 Release 可执行文件**：

```powershell
python packaging/fetch_pdfium.py --out target/release
cargo build --release --locked
Compress-Archive -Path target/release/aurora-pdf.exe,target/release/pdfium.dll,target/release/PDFium-LICENSES.txt -DestinationPath target/AuroraPDF-Windows.zip -Force
```

2. **打包为 `.msi` 安装包（使用 `cargo-wix`）**：

```powershell
# 首次需安装 WiX Toolset 与 cargo-wix
cargo install cargo-wix
cargo wix init   # 首次生成 wix\main.wxs（可引用 assets\icons\icon.ico 作为图标）
# 在 main.wxs 中将 pdfium.dll 和 PDFium-LICENSES.txt 与 exe 安装到同一目录
cargo wix --nocapture
# 产物路径：target\wix\aurora-pdf-1.0.0-x86_64.msi
```

> 安装包须同时包含可执行文件、同架构的 `pdfium.dll` 和 `PDFium-LICENSES.txt`。

---

### Linux（打包 `.deb` / `.AppImage`）

**前置依赖（以 Ubuntu / Debian 为例）**：

```bash
sudo apt update
sudo apt install -y \
  build-essential pkg-config clang cmake \
  libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libvulkan-dev libasound2-dev libfontconfig1-dev libssl-dev
```

1. **编译 Release 可执行文件**：

```bash
python3 packaging/fetch_pdfium.py --out target/release
cargo build --release --locked
# 产物路径：target/release/aurora-pdf
```

2. **打包为 `.deb` 安装包（使用 `cargo-deb`）**：

```bash
cargo install cargo-deb
cargo deb
# 产物路径：target/debian/aurora-pdf_1.0.0_amd64.deb（或 arm64）
```

3. **（可选）制作通用 `.AppImage`**：
   将 `target/release/aurora-pdf`、`assets/icons/icon.png` 与 `.desktop` 文件放入 `AppDir/` 后，使用 [`linuxdeploy`](https://github.com/linuxdeploy/linuxdeploy) 打包：

```bash
mkdir -p AppDir/usr/bin AppDir/usr/share/icons/hicolor/256x256/apps AppDir/usr/share/applications
cp target/release/aurora-pdf AppDir/usr/bin/aurora-pdf
mkdir -p AppDir/usr/lib/aurora-pdf
cp target/release/libpdfium.so target/release/PDFium-LICENSES.txt AppDir/usr/lib/aurora-pdf/
cp assets/icons/icon.png AppDir/usr/share/icons/hicolor/256x256/apps/aurora-pdf.png

cat <<'EOF' > AppDir/usr/share/applications/aurora-pdf.desktop
[Desktop Entry]
Type=Application
Name=AuroraPDF
Exec=env -u WAYLAND_DISPLAY GDK_BACKEND=x11 XDG_SESSION_TYPE=x11 aurora-pdf %F
Icon=aurora-pdf
Terminal=false
Categories=Office;Viewer;
MimeType=application/pdf;application/epub+zip;
StartupWMClass=aurora-pdf
EOF

linuxdeploy --appdir AppDir --output appimage
```

---

## 许可证

本项目采用 **PolyForm Noncommercial License 1.0.0** 协议开源，详见 [LICENSE](LICENSE) 与 [COMMERCIAL-LICENSE.md](COMMERCIAL-LICENSE.md)。
个人学习、教学、研究和非营利交流可免费使用；商用、再分发或用于营利服务请事先联系作者取得书面授权。
