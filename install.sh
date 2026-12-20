#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "$(realpath -- "$0")")"
name=synaptics-pinch-proxy
if (( EUID == 0 )); then echo "Betik normal kullanıcıyla çalıştırılmalı." >&2; exit 1; fi
cargo build --locked --release
install -Dm755 "target/release/$name" "$HOME/.local/bin/$name"
install -Dm644 "packaging/$name.service" "$HOME/.config/systemd/user/$name.service"
if [[ ! -e "$HOME/.config/$name/config.toml" ]]; then
    install -Dm644 packaging/config.toml "$HOME/.config/$name/config.toml"
fi
systemctl --user daemon-reload
if [[ ${1:-} == --user-only ]]; then exit 0; fi
echo 'input grubu tüm klavye olaylarını okuyabilir ve uinput üzerinden giriş üretebilir.'
sudo modprobe uinput
sudo install -Dm644 "packaging/$name.conf" "/etc/modules-load.d/$name.conf"
sudo install -Dm644 packaging/99-uinput-touchpad.rules /etc/udev/rules.d/99-uinput-touchpad.rules
sudo usermod -aG input "$(id -un)"
sudo udevadm control --reload-rules
sudo udevadm trigger --action=change --subsystem-match=misc --sysname-match=uinput
sudo udevadm settle
systemctl --user enable "$name.service"
if systemd-run --user --wait --pipe --quiet /usr/bin/test -w /dev/uinput; then
    systemctl --user restart "$name.service"
    sleep 1
    systemctl --user is-active "$name.service"
else
    echo 'Grup üyeliğinin etkinleşmesi için sistemi yeniden başlatın. Servis oturum açınca başlayacak.'
fi
