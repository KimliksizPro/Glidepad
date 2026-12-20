# Glidepad

**Smoother two-finger scrolling and a touchpad control panel for Omarchy.**

[Türkçe](README.tr.md) · [Installation](#installation) · [Settings](#settings) · [Troubleshooting](#troubleshooting)

<img src="docs/glidepad.png" align="right" width="288" alt="Glidepad panel with pointer speed, brightness, volume, and gesture controls">

Glidepad started on an HP ProBook 4540s. Its Synaptics touchpad reports the corners of a box around two fingers. Those corners can jump as the fingers move. Glidepad uses the motion of the box to scroll and the change in its diagonal to recognize an optional pinch.

### From the bar

- **Pointer speed** adjusts the virtual touchpad independently of a USB mouse.
- **Smooth scrolling** spreads uneven input over short, timed steps. Lifting a finger cancels pending steps.
- **Edge gestures** adjust screen brightness on the left and speaker volume on the right.
- **Palm rejection** filters wide, high-pressure touches.
- **Desktop zoom** magnifies the area around the pointer. It starts off to avoid accidental zoom while scrolling.

The top switch stops or starts the user service and changes whether it starts at login. The original touchpad remains available when Glidepad is off.

<br clear="right">

## Compatibility

| Layer | Tested setup |
| --- | --- |
| Hardware | HP ProBook 4540s · SynPS/2 Synaptics TouchPad |
| Input | Linux evdev, two Type-B slots, `INPUT_PROP_SEMI_MT`, usable X/Y resolution |
| Desktop | Omarchy on Arch Linux · Hyprland 0.56.2 with Lua configuration |
| Bar | Omarchy Shell / Quickshell, tested with Omacale |
| Controls | PipeWire / WirePlumber and `intel_backlight` |

This project targets older semi-MT hardware. A different device name alone cannot make an incompatible touchpad work. Three-finger workspace switching is intentionally absent because the tested controller reports the third finger intermittently.

## Installation

Check the touchpad name and capabilities first.

```sh
grep -A 9 -i 'touchpad' /proc/bus/input/devices
```

Use a current Rust toolchain with Cargo, a C linker, systemd, udev and Git. The panel also uses Python 3.11+, Omarchy Shell, `brightnessctl` and `wpctl`. The default profile expects the backlight at `/sys/class/backlight/intel_backlight`.

> [!IMPORTANT]
> The installer adds your user to the **input** group and grants that group access to **uinput**. Programs running under your account can then read input devices, including keyboards, and inject input. Review [install.sh](install.sh) and the [udev rule](packaging/99-uinput-touchpad.rules) before proceeding. Run the scripts as your normal desktop user.

```sh
git clone https://github.com/KimliksizPro/Glidepad.git
cd Glidepad
cargo test --locked
./install.sh
./install-panel.sh
```

Restart the computer once if the installer reports that group membership is pending. The daemon uses the existing service name `synaptics-pinch-proxy`. The optional panel installer backs up your configuration, adds a Lua include to `~/.config/hypr/input.lua` and enables the widget. On a custom Omacale layout, add **Glidepad** to the bar if it is hidden. Its widget ID is `semih.touchpad`.

## Settings

Use the panel or edit `~/.config/synaptics-pinch-proxy/config.toml`. The [example profile](packaging/config.toml) contains every installed default.

| Setting | Default | Effect |
| --- | ---: | --- |
| `pointer_speed` | 56 | 0–100 maps to Hyprland sensitivity −1 to +1. 50 is neutral. |
| `smooth_scroll` | true | Interpolate movement without changing the hardware sample rate. |
| `edge_controls` | true | Start a vertical stroke with one finger at either edge. |
| `edge_width_mm` | 7 | Adjustable from 3 to 12 mm. |
| `palm_guard` | true | Ignore wide, firm contacts until release. |
| `zoom_enabled` | false | Enable pinch recognition and the Hyprland desktop gesture. |
| `pinch_min_mm` | 3.2 | Require consistent movement across multiple samples before zoom. |

A stroke must **start** inside the edge strip. Move at least 2.5 mm vertically within 360 ms. Sliding into the strip from the center keeps normal pointer control. Click the speaker icon to mute or unmute.

The panel saves settings when you release a slider. Manual edits require a service restart and a Hyprland reload for speed or zoom changes.

```sh
systemctl --user restart synaptics-pinch-proxy
hyprctl reload
hyprctl configerrors
```

## Troubleshooting

**No cursor or unexpected behavior?** Stop the service from a terminal. Closing its file descriptor releases the physical device.

```sh
systemctl --user disable --now synaptics-pinch-proxy
journalctl --user -u synaptics-pinch-proxy -b -n 30
```

**Need to see how gestures are classified?** Stop the service before running the daemon in the foreground. Press Ctrl+C when finished.

```sh
systemctl --user stop synaptics-pinch-proxy
~/.local/bin/synaptics-pinch-proxy --debug
systemctl --user enable --now synaptics-pinch-proxy
```

**Removing the panel?** Run `omarchy plugin disable semih.touchpad` and remove the Glidepad `dofile` line from `~/.config/hypr/input.lua` before deleting its Lua file. Disabling the service does not revoke the input group permissions. Review other users of uinput before removing the installed rule or group membership.

## Development

The [Rust daemon](src/main.rs) reads complete input frames, builds a virtual touchpad and forwards physical button events. The [panel](packaging/semih.touchpad) uses local commands and the same TOML file. No background network service is required.

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
python3 -m unittest discover -s tests
lua tests/test_device.lua
omarchy plugin validate "$PWD/packaging/semih.touchpad"
```
