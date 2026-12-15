<p align="center">
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-1.100-orange?style=for-the-badge&logo=rust&logoColor=white" alt="Rust 1.100"></a>
  <a href="https://github.com/Zebraine/steam-meta-forge/releases"><img src="https://img.shields.io/github/v/release/Zebraine/steam-meta-forge?include_prereleases&style=for-the-badge&label=version" alt="当前版本"></a>
  <a href="https://github.com/Zebraine/steam-meta-forge/releases"><img src="https://img.shields.io/github/downloads/Zebraine/steam-meta-forge/total?style=for-the-badge&logo=github" alt="下载数"></a>
</p>

<p align="center">
  <a href="README.md">English</a> | <strong>简体中文</strong>
</p>

# Steam Meta Forge

基于 Rust 与 [GPUI](https://www.gpui.rs/) 打造的现代化 Steam 游戏库编辑器，同时提供类 Steam 风格的桌面端（`smf-gui`）与命令行工具（`smf`）。

支持在 Linux、macOS 和 Windows 上自定义游戏名称、多语言译名、排序名、开发商、发行商、启动选项及自定义封面图标，并自带自动备份与多 Profile 方案，Steam 更新后也可一键恢复。

## 特性

- **元数据与多语言名称**：修改游戏名称、排序名、各语言标题、开发商、发行商、发布日期及原始属性
- **启动菜单编辑**：增删、排序、修改启动项，提供操作系统与 DLC 选择器及原生路径选择
- **自定义封面图**：原位更换竖版封面、Hero 背景、Logo、横版头图与侧栏小图标
- **多 Profile 与自动备份**：修改以独立 Profile 管理，支持 `.smf.zip` 打包分享、应用前差异预览与随时一键还原
- **桌面端与 CLI**：内置 12 套浅/深色主题、中英双语和按键录制快捷键，同时支持命令行脚本自动化

## 使用示例

### GUI

直接运行 `smf-gui` 即可自动识别本机 Steam，编辑完成后在关闭 Steam 的状态下点击 **应用** 写入。

![Steam Meta Forge 界面截图（中文）](docs/assets/smf-gui-zh.png)

![Steam Meta Forge 界面截图（英文）](docs/assets/smf-gui-en.png)

### CLI

```bash
smf list --query "portal"                          # 查找游戏
smf patch set-meta 620 --sort-as "Portal 02"       # 在当前 Profile 中暂存修改
smf artwork set 620 hero ./hero.png                # 替换自定义封面
smf diff && smf apply                              # 预览差异并应用（自动备份）
smf apply --silent                                 # Steam 更新后静默重应用
```

执行 `smf --help` 查看全部命令（`inspect`、`profile`、`backup` 等）。

## 安装

可直接前往 [Releases](https://github.com/Zebraine/steam-meta-forge/releases) 下载 Linux、macOS 或 Windows 预编译版本。

从源码编译（使用 Rust 1.100）：

```bash
git clone https://github.com/Zebraine/steam-meta-forge.git
cd steam-meta-forge
cargo build --release --bin smf --bin smf-gui
```

<details>
<summary>Linux 编译 GUI 所需系统依赖</summary>

仅编译 `smf-gui` 时需要（单独编译 `smf` 命令行工具无需安装）：

- **Debian / Ubuntu：** `sudo apt-get install pkg-config cmake libfontconfig1-dev libfreetype-dev libvulkan-dev libwayland-dev libx11-dev libx11-xcb-dev libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev`
- **Arch：** `sudo pacman -S --needed base-devel pkgconf cmake fontconfig freetype2 vulkan-headers wayland libx11 libxcb libxkbcommon libxkbcommon-x11`
- **Fedora：** `sudo dnf install pkgconf-pkg-config cmake fontconfig-devel freetype-devel vulkan-headers wayland-devel libX11-devel libxcb-devel libxkbcommon-devel libxkbcommon-x11-devel`

</details>

## Acknowledgements（致谢）

Steam Meta Forge 离不开以下项目的启发与支持：

- [Steam-Metadata-Editor](https://github.com/tralph3/Steam-Metadata-Editor)：本项目的原始灵感来源与实用工作流基础。
- [GPUI](https://www.gpui.rs/) 与 [gpui-kit](https://crates.io/crates/gpui-kit)：驱动本项目的原生桌面界面框架。

感谢这些项目的作者与所有贡献者。

## License（许可证）

GNU General Public License v3.0 or later（`GPL-3.0-or-later`），详见 [LICENSE](LICENSE)。
