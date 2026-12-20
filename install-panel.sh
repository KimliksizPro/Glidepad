#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "$(realpath -- "$0")")"
if (( EUID == 0 )); then echo "Run this as the desktop user." >&2; exit 1; fi
for tool in omarchy hyprctl python3; do command -v "$tool" >/dev/null; done
plugin=semih.touchpad
dir="$HOME/.config/omarchy/plugins/$plugin"
input="$HOME/.config/hypr/input.lua"
config="$HOME/.config/synaptics-pinch-proxy/config.toml"
[[ -f "$input" && -f "$config" ]] || { echo "Install the daemon first and check your Hyprland Lua setup." >&2; exit 1; }
omarchy plugin validate "$PWD/packaging/$plugin"
mkdir -p "$HOME/.local/state"
backup=$(mktemp -d "$HOME/.local/state/glidepad-XXXXXXXX")
cp -p "$input" "$config" "$backup/"
if [[ -d "$dir" ]]; then cp -r "$dir" "$backup/"; fi
if [[ -f "$HOME/.config/omarchy/shell.json" ]]; then cp -p "$HOME/.config/omarchy/shell.json" "$backup/"; fi
echo "Backup: $backup"
mkdir -p "$dir/i18n"
install -m644 packaging/"$plugin"/i18n/*.json "$dir/i18n/"
install -m644 packaging/"$plugin"/{control.py,TouchpadPanel.qml,manifest.json} "$dir/"
install -Dm644 packaging/touchpad.lua "$HOME/.config/synaptics-pinch-proxy/touchpad.lua"
if ! grep -qF '/.config/synaptics-pinch-proxy/touchpad.lua' "$input"; then
    printf '\n%s\n' 'dofile(os.getenv("HOME") .. "/.config/synaptics-pinch-proxy/touchpad.lua")' >> "$input"
fi
hyprctl reload
sleep 0.5
if [[ -n $(hyprctl configerrors) ]]; then
    cp -p "$backup/input.lua" "$input"
    hyprctl reload
    hyprctl configerrors
    echo "Check Hyprland configuration. Restored input.lua." >&2
    exit 1
fi
omarchy plugin enable "$plugin" --before omarchy.audio
