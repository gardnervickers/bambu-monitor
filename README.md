# Bambu Monitor

A small macOS menu bar app for keeping an eye on Bambu Lab printers over your
local network.

<p align="center">
  <img src="docs/menubar.png" alt="Bambu Monitor open from the macOS menu bar, showing a live H2D camera feed and print progress" width="480">
</p>

The menu bar shows the progress of active prints. Click it to open a popover
with a tab for each printer. The camera only streams while the popover is open.

## Features

- Live camera feed for each printer
- Print progress, layer count and time remaining, shown in the menu bar too
- Nozzle, bed and chamber temperatures
- Pause, stop and chamber light controls
- Supports multiple printers in tabs (tested with P1S and H2D)

Built in Rust with [Tauri](https://tauri.app).

## Install

You need macOS and [Nix](https://nixos.org/download) with flakes enabled. Nix
provides the Rust toolchain, Tauri and ffmpeg, so you don't have to install
them yourself.

```sh
git clone https://github.com/gardnervickers/bambu-monitor.git
cd bambu-monitor
./scripts/install.sh
```

The script builds the app, installs it to `~/Applications/Bambu Monitor.app`
and launches it. At the end it prints an `ffmpeg = "..."` line. Add that line
to your config (see below) so X1 and H2 cameras work. To update, pull and run
the script again.

To start the app at login, add it under **System Settings > General > Login
Items**.

## Setup

1. Launch the app. The first time it runs, it creates
   `~/Library/Application Support/me.vickers.bambu-monitor/config.toml`.
2. Add a block for each printer. You'll find the IP, serial and LAN access
   code in the printer's network settings.

   ```toml
   [[printer]]
   name = "P1S"
   model = "p1s"
   host = "192.168.1.50"
   serial = "01P00A000000000"
   access_code = "12345678"
   ```

3. Choose **Reload config** from the `…` menu.

The config file is created with `0600` permissions and stays outside the repo.

## Printer requirements

- **Cameras:** P1 and A1 cameras work out of the box. X1 and H2 cameras need
  `ffmpeg`, plus **LAN Only Liveview** turned on if the printer is in cloud
  mode.
- **Controls:** pause, stop and the light need **Developer Mode** on recent
  firmware. Monitoring works without it.

## Development

```sh
nix develop    # or: direnv allow
cargo run      # run from source
cargo test     # status parsing tests
```

Set `BAMBU_MONITOR_SHOW=1` to open the popover at launch, or
`BAMBU_MONITOR_DEBUG=1` to log every status update.
