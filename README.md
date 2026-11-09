# Bambu Monitor

A small macOS menu bar app for checking on Bambu Lab printers over the LAN:
live camera, print progress, temperatures, and pause/stop/light controls.
Built in Rust with Tauri.

<img src="docs/screenshot.png" alt="Bambu Monitor popover showing a live P1S camera feed" width="420">

## Setup

Run the app once and it creates
`~/Library/Application Support/me.vickers.bambu-monitor/config.toml`. Add a
block per printer, using the IP, serial and LAN access code from the
printer's network settings, then choose Reload config from the `…` menu.

```toml
[[printer]]
name = "P1S"
model = "p1s"
host = "192.168.1.50"
serial = "01P00A000000000"
access_code = "12345678"
```

The camera on X1/H2 printers needs `ffmpeg` and, in cloud mode, "LAN Only
Liveview" turned on. Controls need Developer Mode on recent firmware.

## Build

```sh
nix develop      # or direnv allow
cargo run        # run from source
./scripts/install.sh   # install to ~/Applications
```
