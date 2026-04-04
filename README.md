# hu-sync-helper (husync)

`husync` 是一个轻量级的跨平台文件传输辅助工具，旨在简化本地与远程服务器（SSH）之间繁琐的文件同步操作。

本软件的本质是一个**交互式命令行指令生成器**。它通过直观的 UI 引导你完成服务器选择、路径浏览和传输方向确认，最后为你生成并执行最优的底层传输指令（如 `scp` 或 `rsync`）。

你不再需要手动输入复杂的路径、端口和认证参数，一切通过可视化的 [yazi](https://github.com/sxyazi/yazi) 界面交互完成。

---

## 🛠️ 前置要求 (Prerequisites)

在运行 `husync` 之前，请确保满足以下条件:

1.  **安装 Yazi**：本地系统和远程服务器都必须安装好 **[yazi](https://yazi-rs.github.io/docs/installation)**。
2.  **SSH 客户端**：确保 `ssh` 已经在你的系统 `PATH` 中。
3.  **rsync (可选)**：在 Linux/macOS 上推荐安装 `rsync` 以获得更高效的目录传输；如果未安装，程序会自动回退到 `tar | ssh` 模式。

### 各平台安装 Yazi 示例：
- **macOS**: `brew install yazi`
- **Linux (Ubuntu)**: `sudo snap install yazi --classic`
- **Windows**: `scoop install yazi` 或 `winget install yazi`

其它平台/其它安装方式请见官方文档 [如何安装yazi](https://yazi-rs.github.io/docs/installation)

---

## 📦 安装 (Installation)

目前你可以通过 Rust 的包管理器 `cargo` 直接从源码安装：

### 安装 `cargo`

```bash
# Linux / MacOS 安装
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh 
# 上面指令执行完后记得重启终端
rustup update

# 如果是 Windows，访问 https://rustup.rs/ 下载并运行 rustup‑init.exe
```
### 安装 `hu-sync-helper`
```bash
# 从 Github 源码编译并安装
cargo install --git https://github.com/HuhuMeow/hu-sync-helper.git --force
```
## 卸载
```bash
cargo uninstall hu-sync-helper
```
---

## 💡 使用方法 (Usage)

直接在终端输入 `husync` 运行程序：

```bash
husync
```

程序将引导你完成以下步骤：

1.  **选择或添加服务器**：列出最近使用的服务器或添加新主机（支持自定义端口）。
2.  **身份认证**：输入 SSH 密码（`husync` 会通过内部安全脚本辅助认证，避免在历史记录中留下明文）。
3.  **本地文件选择**：自动唤起本地 `yazi`，选中要传输的文件/文件夹，按 `q` 退出并确认。
4.  **远程路径选择**：通过 SSH 远程唤起服务器上的 `yazi`，选择目标路径。
5.  **确定传输方向**：智能推断是 **上传** 还是 **下载**。
6.  **预览并确认**：展示即将执行的完整命令行指令及传输方式。
7.  **执行与校验**：执行传输并实时展示进度，完成后自动进行初步的完整性校验（只会检查文件体积与数量是否一致）。

---

## ⚙️ 传输逻辑 (Transfer Methods)

| 场景 (Scenario) | 采用方法 (Method) |
|---|---|
| 单个文件 (Single file) | `scp` |
| 目录/多个文件 (支持 rsync) | `rsync` |
| 目录/多个文件 (不支持 rsync) | `tar ｜ ssh` |

---

## 🖥️ 平台支持 (Platform Support)

- **macOS** - 完整支持。
- **Linux** - 完整支持。
- **Windows** - 需要**在 PowerShell 环境下运行**；默认使用 `tar | ssh` 模式。

---

## 📁 配置文件 (Config)

服务器历史记录存储在：
- **Linux**: `~/.config/husync/servers.json`
- **macOS**: `~/Library/Application Support/husync/servers.json`
- **Windows**: `%APPDATA%\husync\servers.json`
