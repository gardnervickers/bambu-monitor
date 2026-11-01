# Bambu Monitor

A macOS menu bar app for keeping an eye on Bambu Lab printers over the LAN:
live camera, print progress, temperatures, and basic controls (pause, resume,
stop, chamber light). Built in Rust with Tauri.

The menu bar shows the progress of every active print next to the icon. Click
it to open the popover; the camera only streams while the popover is open.

## Setup

1. On each printer, note the IP address, serial number and LAN access code
   (Settings > Network on the printer screen). Give each printer a DHCP
   reservation so its IP doesn't change.
2. Run the app once. It writes an example config to
   `~/Library/Application Support/me.vickers.bambu-monitor/config.toml`
   (also reachable from the popover's `…` menu > Edit printers).
3. Fill in a `[[printer]]` block per printer and choose Reload config.

```toml
[[printer]]
name = "P1S"
model = "p1s"
host = "192.168.1.50"
serial = "01P00A000000000"
access_code = "12345678"

[[printer]]
name = "H2D"
model = "h2d"
host = "192.168.1.51"
serial = "0948AD000000000"
access_code = "87654321"
```

The config file holds access codes, so it is created with mode 0600 and lives
outside the repository.

## Printer requirements

- Status uses MQTT on port 8883. It works in LAN-only mode, and in cloud mode
  on firmware that still allows local MQTT.
- Cameras: P1/A1 printers stream JPEG frames on port 6000; X1/H2 printers use
  RTSPS on port 322, which the app decodes with `ffmpeg`. In cloud mode, turn
  on "LAN Only Liveview" on the printer.
- Pause, resume, stop and the light need Developer Mode on recent firmware.
  Without it, the printer ignores commands but monitoring still works.
- Printer certificates are signed by Bambu's private CA, so the app accepts
  any certificate from the configured host; the access code still
  authenticates the connection.

## Install

```sh
./scripts/install.sh
```

Builds a release bundle, installs it to `~/Applications/Bambu Monitor.app`, and
registers a LaunchAgent (`me.vickers.bambu-monitor`) that starts it at login
and restarts it after a crash (but not after Quit). It also pins ffmpeg with a
Nix GC root next to the config; point `ffmpeg` in the config at the path it
prints. Rerun it after pulling changes.

To uninstall:

```sh
launchctl bootout gui/$(id -u)/me.vickers.bambu-monitor
rm -rf ~/Applications/"Bambu Monitor.app" ~/Library/LaunchAgents/me.vickers.bambu-monitor.plist
```

## Development

```sh
nix develop          # or `direnv allow`
cargo run            # run from source
cargo test           # status parsing tests
cargo tauri build    # bundle target/release/bundle/macos/Bambu Monitor.app
```

`nix develop` puts `ffmpeg` on the path and sets `BAMBU_MONITOR_FFMPEG`. The
installed app doesn't see that shell, so it relies on the `ffmpeg` config path.

`BAMBU_MONITOR_SHOW=1` opens the popover at launch and `BAMBU_MONITOR_DEBUG=1`
logs every status update to stderr.

`icons/make_icons.py` regenerates the app and menu bar icons.
