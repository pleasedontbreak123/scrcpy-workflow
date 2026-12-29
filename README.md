# Scrcpy Workflow v1.0

一个本地优先的 Windows 手机协调工作流：

- **官方 Scrcpy** 负责 Android 投屏与反控。
- **Rust 守护程序** 负责 ADB Wi‑Fi 自动发现、可信网络门禁、设备白名单和自动启动。
- **Tauri v2 管理应用** 提供配对手机、信任网络、Scrcpy 参数、会话控制和运行日志管理。
- 管理界面采用 **GNOME Adwaita-inspired** 组件语法：统一无边框 Header Bar、NavigationSplitView 侧栏、Preferences Group / Boxed List、离线 Inter 字体和可持久化的单按钮浅色/深色主题切换。
- 不使用云端中继，不开放入站网络端口。

## 当前架构

```text
Scrcpy Manager (Tauri v2 + 系统 WebView2)
        │  读写 config.ini
        │  写入 state/command.txt
        ▼
scrcpy-supervisor.exe (Rust, 约 265 KB)
        │  ADB Wi‑Fi / mDNS / 可信网络检查
        ▼
官方 Scrcpy v5.2
```

Tauri 管理应用不会承担投屏数据面。它关闭后，守护程序和已建立的 Scrcpy 会话仍可继续运行。

## 管理功能

- 查看已绑定手机的型号、硬件序列号、Android 版本、电量、IP 和连接状态。
- 绑定当前手机或取消本地绑定。
- 重启 Scrcpy、暂停/恢复自动控制、重新连接设备。
- 查看手机当前 SSID 与子网，并将其加入或移出可信网络白名单。
- “配对手机”页提供持久化“连接手机”开关，默认关闭；关闭时只保留 ADB 状态检测，不自动启动 Scrcpy。
- 管理并记忆 Scrcpy 运行时参数：分辨率、帧率、码率、保持唤醒、剪贴板与音频统一写入 `config.ini`；手机物理屏幕通过“配对手机”页按钮实时开关，使用 Scrcpy 专用 `MOD+O`（关闭）与 `MOD+Shift+O`（打开）显示电源控制，并从 SurfaceFlinger `powerMode` 读取真实手机状态；无需重启会话。
- 查看守护程序最近日志。
- 页面仅保留主要值和控件，序列号、IP、PID、参数说明等次级信息通过悬浮提示或键盘聚焦查看。

管理页面只通过 Tauri IPC 与本机后端通信。Tauri 前端使用原生 HTML/CSS/JavaScript，没有 React、Electron 或外部 CDN 资源。

## 仓库结构

```text
.
├─ config.example.ini           配置模板
├─ config.ini                   本机实际配置（被 Git 忽略）
├─ src/main.rs                  守护程序源码
├─ web/                         （位于 manager/web）Tauri 静态前端
├─ manager/
│  ├─ web/                      管理页面
│  └─ src-tauri/                Tauri Rust 后端
├─ vendor/scrcpy/               官方 Scrcpy v5.2 完整源码
└─ runtime/                     本机便携版二进制（被 Git 忽略）
```

`config.ini` 包含手机硬件序列号和 Wi‑Fi SSID，因此不纳入版本控制。首次克隆后从 `config.example.ini` 创建自己的配置。

## 运行

在本机已部署依赖后，直接打开项目根目录的：

```text
Scrcpy Manager.lnk
```

或运行：

```powershell
.\scrcpy-manager.exe
```

守护程序由 Windows 登录启动项静默运行。管理应用在发现守护程序未运行时也会自动启动它。

## 构建

守护程序：

```powershell
cargo build --release --manifest-path Cargo.toml
```

Tauri 管理应用：

```powershell
cd manager
npm install
cargo build --release --manifest-path src-tauri/Cargo.toml
```

Tauri 使用系统 WebView2。当前锁文件将 `cargo-platform` 固定为 `0.3.2`，以兼容 Rust 1.92。

## Scrcpy 上游源码

`vendor/scrcpy/` 保存官方 Scrcpy `v5.2` 源码：

- 上游：<https://github.com/Genymobile/scrcpy>
- 提交：`ac19d5fc07d4fa6c14afd90c9f882952f7a5b59b`
- 说明：`vendor/scrcpy/UPSTREAM.md`
- 上游许可证：`vendor/scrcpy/LICENSE`（Apache-2.0）

本项目保留上游版权与许可证，并将 Scrcpy 作为项目内可修改的源码基线。

## 安全边界

- 自动控制前同时检查手机硬件序列号、当前 SSID 和子网。
- 只连接 mDNS 广播的 `_adb-tls-connect._tcp` 端点，不使用传统固定 `5555` 端口。
- 默认关闭自动剪贴板和音频。
- 管理命令通过项目内 `state/command.txt` 传递，仅本机用户可写。
- 手机端仍需在可信网络上允许无线调试，并开启 HyperOS“USB 调试（安全设置）”以支持输入注入。

## Product roadmap

- [v2.0 Companion roadmap](docs/ROADMAP_V2.md)
- [PhoneFS v2 requirement note](docs/requirements/PHONEFS.md)
