# Lever

A native AppImage manager for Linux. It integrates `.AppImage` files into the desktop — launcher entry, icon, a fixed place to live — and keeps them updated from their upstream releases.

Pure Rust with [iced](https://iced.rs) on wgpu. No GTK, no Python, no extraction binary to install.

![Lever with a few AppImages integrated](assets/screenshot-list.png)

## Why

An AppImage is a single file, but a desktop wants more: an entry in the launcher, an icon, somewhere to keep it, and a way to know a new release exists. Lever does all of that in one window.

- **Integrate** — reads the `.desktop` and icon out of the SquashFS image, writes a sanitized entry, and keeps the file in `~/AppImages` (the folder is changeable in Settings, or by double-clicking an AppImage once the handler is registered).
- **Update** — reads the AppImage's own `X-AppImage-UpdateInformation`; when the field is missing, it finds the GitHub repository by name and confirms it publishes a Linux AppImage.
- **Verify** — every download must be an ELF, match the server's length, and match the SHA-1 published in the release's `.zsync` before it replaces the previous binary; an embedded `.sha256_sig` is reported as verified or mismatched.
- **Adjust** — per-app launch arguments and environment variables, a one-click revert to the previous version, and an update source that accepts the AppImage's own `zsync|…` metadata, not only GitHub releases.
- **Follow the desktop** — palette, corner radius and text size come from Omarchy and update live; the interface follows the system language (English source, `pt-BR` included).
- **Get out of the way** — one window, one settings page, a `F1` shortcut sheet, and a `lever` CLI for scripts.

## Install

From source (Rust 1.92+, edition 2024):

```bash
git clone https://github.com/vander-x/lever
cd lever
cargo build --release
install -Dm755 target/release/lever ~/.local/bin/lever
install -Dm755 target/release/lever-gui ~/.local/bin/lever-gui
install -Dm644 assets/lever.desktop ~/.local/share/applications/lever.desktop
install -Dm644 assets/lever.svg ~/.local/share/icons/hicolor/scalable/apps/lever.svg
```

Arch packaging is pending.

### Signatures

Embedded `.sha256_sig` is checked as a SHA-256 hash, a PGP signature (via `gpg`),
or a minisign signature. For minisign, put the publisher key in
`~/.config/lever/minisign.pub` or set `LEVER_MINISIGN_PUBKEY` (base64).

### Daily update notice

The package ships a systemd user timer. Enable it once:

```bash
systemctl --user enable --now lever-notify.timer
```

It runs `lever notify` daily; the command does nothing when "Notify updates" is off in Settings. For a source install, copy `assets/lever-notify.{service,timer}` to `~/.config/systemd/user/` and point `ExecStart` at the binary (`~/.local/bin/lever`).

Running the integrated AppImages needs `fuse2` (their runtime mounts itself); the window needs Wayland (it is built Wayland-only, as Omarchy is) and renders on the CPU through tiny-skia, so it needs no Vulkan driver. `./scripts/build-release.sh` builds without embedding the builder's home path and fails if one leaks into the binary.

## Usage

Open `lever-gui`, then drag an `.AppImage` into the window or press **Add**.

```bash
lever integrate ~/Downloads/App.AppImage   # launcher entry + move to ~/AppImages
lever list                                 # name, version, update status
lever check-all                            # ask upstream for the latest versions
lever update <id>                          # download, verify, replace
lever revert <id>                          # go back to the previous version
lever pin <id>                             # stop updating this app
lever prune [days]                         # delete .old backups older than 30 days
lever unpin <id>                           # allow updates again
lever list --json                          # machine-readable state
lever autodetect --apply                   # find GitHub sources for imported apps
lever remove <id>                          # undo the integration
```

![Per-app options: update source, signature, launch arguments](assets/screenshot-options.png)

![Settings](assets/screenshot-settings.png)

![Keyboard shortcuts](assets/screenshot-help.png)

## Updates and trust

- All network access is HTTPS to `github.com`.
- The update source is the AppImage's own update information. When it is missing, Lever searches GitHub for a repository whose name matches the app and only accepts one that publishes a Linux AppImage.
- A download is written next to the old file and only replaces it after the ELF signature, the `Content-Length` and, when published, the `.zsync` SHA-1 all match. A mismatch aborts first.
- When the release publishes a `.zsync`, updates are deltas: Lever matches the blocks of the current AppImage and downloads only the missing ranges with HTTP Range, then checks the full SHA-1 before the swap. Anything unexpected (no Range support, a short range, a block or the final SHA mismatch) falls back to the full file; `LEVER_NO_DELTA=1` forces that path.
- No telemetry. What leaves the machine is the app/repository names sent to GitHub (update checks and source detection) and the download itself. Settings, app list and cache stay in `~/.config/lever` and `~/.local/share/lever`.

## Status

Early but usable: 61 unit tests and 2 CLI integration tests, used daily on Wayland with 20+ AppImages. Format support is deliberately narrow — type 2 AppImages with SquashFS; anything else is refused with an error instead of guessed. Icons are read as PNG or rasterized from SVG; only a missing/broken icon falls back to the generic mark.

Checks run in parallel (6 workers over a shared connection pool), so checking 18 apps takes about 3.5 s instead of 21 s. Startup does not scan every installed font: the UI uses the embedded Fira Sans, so when `/usr/share/fonts` has huge directories (Noto CJK is ~300 MB) Lever points fontconfig only at a few Noto files (emoji and symbols, plus CJK under a CJK locale). Without that, the text stack reads the whole font set before the first frame, which on a busy HDD takes tens of seconds.

## License

MIT.
