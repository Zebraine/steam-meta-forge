<p align="center">
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-1.100-orange?style=for-the-badge&logo=rust&logoColor=white" alt="Rust 1.100"></a>
  <a href="https://github.com/Zebraine/steam-meta-forge/releases"><img src="https://img.shields.io/github/v/release/Zebraine/steam-meta-forge?include_prereleases&style=for-the-badge&label=version" alt="Version"></a>
  <a href="https://github.com/Zebraine/steam-meta-forge/releases"><img src="https://img.shields.io/github/downloads/Zebraine/steam-meta-forge/total?style=for-the-badge&logo=github" alt="Downloads"></a>
</p>

<p align="center">
  <strong>English</strong> | <a href="README.zh-CN.md">简体中文</a>
</p>

# Steam Meta Forge

A modern Steam library editor built with Rust and [GPUI](https://www.gpui.rs/), available as both a Steam-styled desktop app (`smf-gui`) and a CLI (`smf`).

Customize game titles, localized names, sorting names, developers, publishers, launch options, and custom artwork across Linux, macOS, and Windows—with automatic backups and reusable profiles so your tweaks survive Steam updates.

## Features

- **Metadata & localized titles:** edit game names, sort names, per-language titles, developers, publishers, release dates, and raw properties
- **Launch menu editor:** add, reorder, or tweak launch options with OS/DLC selectors and native file pickers
- **Custom artwork:** replace covers, heroes, logos, headers, and sidebar icons in place
- **Profiles & backups:** keep edits in separate profiles, share them as `.smf.zip` bundles, preview changes before applying, and restore snapshots anytime
- **Desktop & CLI:** Steam Library-style GUI with 12 built-in light/dark themes, bilingual UI, and customizable shortcuts, plus a scriptable CLI for one-command re-apply

## Usage

### GUI

Launch `smf-gui` to auto-detect your Steam installation, edit your library, and click **Apply** once Steam is closed.

![Steam Meta Forge GUI (English)](docs/assets/smf-gui-en.png)

![Steam Meta Forge GUI (Chinese)](docs/assets/smf-gui-zh.png)

### CLI

```bash
smf list --query "portal"                          # Find an app
smf patch set-meta 620 --sort-as "Portal 02"       # Stage an edit in the active profile
smf artwork set 620 hero ./hero.png                # Replace custom artwork
smf diff && smf apply                              # Preview and apply (backs up automatically)
smf apply --silent                                 # Re-apply quietly after Steam updates
```

Run `smf --help` for all commands (`inspect`, `profile`, `backup`, etc.).

## Install

Download pre-built binaries for Linux, macOS, or Windows from [Releases](https://github.com/Zebraine/steam-meta-forge/releases).

To build from source (requires Rust 1.100):

```bash
git clone https://github.com/Zebraine/steam-meta-forge.git
cd steam-meta-forge
cargo build --release --bin smf --bin smf-gui
```

<details>
<summary>Linux GUI build dependencies</summary>

Only needed when building `smf-gui` (`smf` CLI needs none):

- **Debian / Ubuntu:** `sudo apt-get install pkg-config cmake libfontconfig1-dev libfreetype-dev libvulkan-dev libwayland-dev libx11-dev libx11-xcb-dev libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev`
- **Arch:** `sudo pacman -S --needed base-devel pkgconf cmake fontconfig freetype2 vulkan-headers wayland libx11 libxcb libxkbcommon libxkbcommon-x11`
- **Fedora:** `sudo dnf install pkgconf-pkg-config cmake fontconfig-devel freetype-devel vulkan-headers wayland-devel libX11-devel libxcb-devel libxkbcommon-devel libxkbcommon-x11-devel`

</details>

## Acknowledgements

Steam Meta Forge would not exist without these projects:

- [Steam-Metadata-Editor](https://github.com/tralph3/Steam-Metadata-Editor): the original inspiration and workflow foundation that this project modernizes.
- [GPUI](https://www.gpui.rs/) and [gpui-kit](https://crates.io/crates/gpui-kit): powering the native desktop interface.

Thank you to all their authors and contributors.

## License

GNU General Public License v3.0 or later (`GPL-3.0-or-later`). See [LICENSE](LICENSE) for details.
