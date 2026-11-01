#!/usr/bin/env bash
# Builds Bambu Monitor, installs it to ~/Applications, and starts it at login.
#
# The app and its ffmpeg must survive Nix garbage collection, so this script
# relinks libiconv to the macOS copy and keeps ffmpeg alive with a GC root.
set -euo pipefail

cd "$(dirname "$0")/.."
app_name="Bambu Monitor"
label="me.vickers.bambu-monitor"
support="$HOME/Library/Application Support/$label"
dest="$HOME/Applications/$app_name.app"
agent="$HOME/Library/LaunchAgents/$label.plist"

nix develop -c cargo tauri build
bundle="target/release/bundle/macos/$app_name.app"
binary="$bundle/Contents/MacOS/bambu-monitor"

# Nix's rustc links libiconv from the store; macOS ships a compatible one.
for lib in $(otool -L "$binary" | awk '/\/nix\/store\/.*libiconv/ {print $1}'); do
  install_name_tool -change "$lib" /usr/lib/libiconv.2.dylib "$binary"
done
if otool -L "$binary" | grep -q /nix/store; then
  echo "binary still links Nix store libraries:" >&2
  otool -L "$binary" | grep /nix/store >&2
  exit 1
fi
codesign --force --deep --sign - "$bundle"

# GC root for the ffmpeg that decodes RTSPS cameras. Nix names the link
# ffmpeg-bin after the output it points to.
mkdir -p "$support"
nix build --inputs-from . nixpkgs#ffmpeg-headless.bin --out-link "$support/ffmpeg"

launchctl bootout "gui/$(id -u)/$label" 2>/dev/null || true
pkill -x bambu-monitor 2>/dev/null || true
mkdir -p "$HOME/Applications"
rm -rf "$dest"
cp -R "$bundle" "$dest"

mkdir -p "$(dirname "$agent")"
cat > "$agent" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$label</string>
  <key>ProgramArguments</key>
  <array><string>$dest/Contents/MacOS/bambu-monitor</string></array>
  <key>RunAtLoad</key><true/>
  <!-- Restart after a crash, but not after Quit. -->
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
PLIST
launchctl bootstrap "gui/$(id -u)" "$agent"

echo "Installed $dest"
echo "Set ffmpeg = \"$support/ffmpeg-bin/bin/ffmpeg\" in $support/config.toml for RTSPS cameras."
