# Clipo

Clipboard history for Linux on Wayland. Browse and search copied text and images, filter by date and type, pin clips, and restore them from the window or system tray.

## Install on Arch Linux or Omarchy

Download the x86-64 package from [Releases](https://github.com/lizasodev/clipo/releases) and run this in the download directory:

```sh
sudo pacman -U ./clipo-0.1.0-1-x86_64.pkg.tar.zst
systemctl --user enable --now clipo.service
```

To build the Arch package yourself, run `./bin/install` from the repository.

## Install from source on Linux

You need a Wayland session with clipboard data-control support, systemd user services, a current stable Rust toolchain, a C compiler and linker, and `wl-clipboard`. The GUI needs Wayland and libxkbcommon runtime libraries and working graphics drivers. The tray menu needs a StatusNotifierItem host.

```sh
git clone https://github.com/lizasodev/clipo.git
cd clipo
./bin/install-linux
```

Run the source installer as your desktop user. It installs the binary in `~/.local/bin`, adds a launcher entry, and starts the watcher. Automatic startup uses `graphical-session.target`.

## Use Clipo

Open **Clipo** from the app launcher, or use the tray icon for quick access to recent clips. A single click selects a clip for preview. Double-click or press **Enter** to copy it and close the window. Press **/** to search, **P** to pin, **Esc** or **Ctrl+W** to close, and **?** for the full shortcut list.

The daemon saves text and images locally while the window is closed. Up to 1,000 unpinned clips are kept. Copies marked with the KDE password-manager hint are skipped. The default history location is `~/.local/share/clipo/`.

## Develop

```sh
cargo test --locked
cargo build --release --locked
```

Clipo is released under the MIT license.
