#!/usr/bin/python3
"""Glidepad settings bridge for the Omarchy bar."""
import json
import os
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

CFG = Path.home() / ".config/synaptics-pinch-proxy/config.toml"
UNIT = "synaptics-pinch-proxy.service"
SWITCHES = ("edge_controls", "palm_guard", "smooth_scroll", "zoom_enabled")
BACKLIGHT = Path("/sys/class/backlight/intel_backlight")
SINK = "@DEFAULT_AUDIO_SINK@"


def run(*args):
    return subprocess.check_output(args, text=True, timeout=5).strip()


def active():
    return run("systemctl", "--user", "show", "-p", "ActiveState", "--value", UNIT) == "active"


def status():
    stored = tomllib.loads(CFG.read_text())
    data = {key: stored.get(key, False) for key in SWITCHES}
    data["edge_width_mm"] = stored.get("edge_width_mm", 7)
    data["pointer_speed"] = stored.get("pointer_speed", 56)
    data["running"] = active()
    try:
        current = int((BACKLIGHT / "brightness").read_text())
        maximum = int((BACKLIGHT / "max_brightness").read_text())
        data["brightness"] = round(100 * current / maximum)
    except (OSError, ValueError, ZeroDivisionError):
        data["brightness"] = None
    try:
        volume = run("wpctl", "get-volume", SINK)
        data["volume"] = round(100 * float(volume.split()[1]))
        data["muted"] = "MUTED" in volume
    except (OSError, subprocess.SubprocessError, ValueError, IndexError):
        data["volume"] = None
    print(json.dumps(data))


def write(text):
    tomllib.loads(text)
    with tempfile.NamedTemporaryFile("w", dir=CFG.parent, delete=False) as file:
        file.write(text)
    Path(file.name).replace(CFG)


def update(text, key, value):
    if key == "pointer_speed":
        val = str(max(0, min(100, value)))
    elif key == "edge_width_mm":
        val = str(max(3, min(12, value)))
    elif key in SWITCHES:
        val = str(bool(value)).lower()
    else:
        raise ValueError(key)
    pattern = rf"(?m)^[ \t]*{key}[ \t]*=[ \t]*[^#\n \t]+"
    new, count = re.subn(pattern, f"{key} = {val}", text)
    if not count:
        new = f"{key} = {val}\n" + text
    if tomllib.loads(new)[key] != tomllib.loads("v = " + val)["v"]:
        raise ValueError(key)
    return new


def change(key, value):
    if key == "running":
        run("systemctl", "--user", "enable" if value else "disable", "--now", UNIT)
    elif key == "brightness":
        run("brightnessctl", "-q", "-d", "intel_backlight", "set", f"{max(5,min(100,value))}%")
    elif key == "volume":
        run("wpctl", "set-volume", "-l", "1.0", SINK, f"{max(0,min(100,value))}%")
    elif key == "muted":
        run("wpctl", "set-mute", SINK, str(int(bool(value))))
    else:
        old = CFG.read_text()
        new = update(old, key, value)
        if new == old:
            return
        reload_hypr = key in ("pointer_speed", "zoom_enabled")
        write(new)
        try:
            if reload_hypr:
                run("hyprctl", "reload")
                if run("hyprctl", "configerrors"):
                    raise RuntimeError("Hyprland configuration error")
            if key != "pointer_speed" and active():
                run("systemctl", "--user", "kill", "--kill-whom=main", "--signal=HUP", UNIT)
        except Exception:
            write(old)
            if reload_hypr:
                run("hyprctl", "reload")
            raise


if __name__ == "__main__":
    os.environ["LC_ALL"] = "C"
    if len(sys.argv) == 3:
        change(sys.argv[1], int(sys.argv[2]))
    status()
