#!/usr/bin/env bash
# Builds Bambu Monitor, installs it to ~/Applications, and restarts it.
#
# The app and its ffmpeg must survive Nix garbage collection, so this script
# relinks libiconv to the macOS copy and keeps ffmpeg alive with a GC root.
set -euo pipefail

cd "$(dirname "$0")/.."
app_name="Bambu Monitor"
label="me.vickers.bambu-monitor"
support="$HOME/Library/Application Support/$label"
dest="$HOME/Applications/$app_name.app"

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

# nixcfg's home-manager owns the login agent (hosts/gardners-mbp/bambu-monitor.nix).
agent_label="org.nix-community.home.bambu-monitor"
legacy_agent="$HOME/Library/LaunchAgents/$label.plist"
domain="gui/$(id -u)"

pkill -x bambu-monitor 2>/dev/null || true
mkdir -p "$HOME/Applications"
rm -rf "$dest"
cp -R "$bundle" "$dest"

if launchctl print "$domain/$agent_label" >/dev/null 2>&1; then
  # Drop the agent earlier versions of this script installed.
  if [ -f "$legacy_agent" ]; then
    launchctl bootout "$domain/$label" 2>/dev/null || true
    rm -f "$legacy_agent"
  fi
  launchctl kickstart -k "$domain/$agent_label"
elif launchctl print "$domain/$label" >/dev/null 2>&1; then
  launchctl kickstart -k "$domain/$label"
else
  echo "No login agent found; apply nixcfg to start Bambu Monitor at login." >&2
  open "$dest"
fi

echo "Installed $dest"
echo "Set ffmpeg = \"$support/ffmpeg-bin/bin/ffmpeg\" in $support/config.toml for RTSPS cameras."
