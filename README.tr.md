# Glidepad

[English](README.md) · [Örnek ayarlar](packaging/config.toml)

<img src="docs/glidepad.png" align="right" width="260" alt="Glidepad dokunmatik yüzey paneli">

Glidepad, eski Synaptics touchpad’lerde iki parmakla kaydırmayı yumuşatan bir Rust servisi ve Omarchy bar eklentisidir. HP ProBook 4540s üzerinde, Hyprland 0.56.2 ve Omacale ile denendi.

- **İmleç hassasiyeti** yalnızca sanal touchpad’i etkiler. 50 nötr hızdır. Başlangıç ayarı 56’dır.
- **Sol kenar** ekran parlaklığını, **sağ kenar** sesi değiştirir. Tek parmakla kenardan başlayıp yukarı veya aşağı kaydırın.
- **Akıcı kaydırma** ölçümler arasına kısa adımlar ekler. Parmak kalkınca bekleyen adımlar iptal edilir.
- **Avuç içi koruması** geniş ve basınçlı temasları süzer.
- **Ekran yakınlaştırma** varsayılan olarak kapalıdır. Açıldığında imleç çevresini büyütür.

Üstteki anahtar servisi ve oturumda otomatik başlamasını yönetir. Kapattığınızda fiziksel touchpad çalışmaya devam eder.

<br clear="right">

## Kurulum

İki Type-B slotu, `INPUT_PROP_SEMI_MT` özelliği ve geçerli eksen çözünürlükleri gerekir. Cihaz adını görmek için `grep -A 9 -i touchpad /proc/bus/input/devices` çalıştırın. Aynı model adı her donanımda aynı özellikleri garanti etmez. Üçüncü parmak bu cihazda tutarsız bildirildiği için üç parmakla masaüstü geçişi yoktur.

Güncel Rust ve Cargo, Git, C bağlayıcısı, systemd, udev, Omarchy Shell, Lua yapılandırmalı Hyprland, Python 3.11+, `wpctl` ve `brightnessctl` gerekir. Parlaklık kontrolü `intel_backlight` aygıtını kullanır.

> [!IMPORTANT]
> Kurulum kullanıcıyı **input** grubuna ekler ve bu gruba **uinput** erişimi verir. Böylece hesabınızla çalışan programlar klavye dahil giriş aygıtlarını okuyabilir ve sanal giriş üretebilir. [Kurulum betiğini](install.sh) ve [udev kuralını](packaging/99-uinput-touchpad.rules) inceleyin. Betikleri normal kullanıcı olarak çalıştırın.

```sh
git clone https://github.com/KimliksizPro/Glidepad.git
cd Glidepad
cargo test --locked
./install.sh
./install-panel.sh
```

Grup üyeliği henüz etkin değilse bilgisayarı yeniden başlatın. Panel kurulumu ayarları yedekler ve Hyprland giriş dosyasına bir Lua yükleme satırı ekler. Özel Omacale düzeninde görünmezse bar düzenine `plugin:semih.touchpad` öğesini ekleyin.

## Kullanım ve kurtarma

Kenar genişliğini panelden 3–12 mm arasında seçebilirsiniz. İlk ayar 7 mm’dir. Parmağınızı kenara koyduktan sonra 360 ms içinde en az 2,5 mm dikey hareket ettirin. Ses simgesine tıklayarak sesi kapatıp açabilirsiniz.

Ayarlar `~/.config/synaptics-pinch-proxy/config.toml` içinde saklanır. Elle düzenlediğinizde servisi yeniden başlatın. Hız veya yakınlaştırma değiştiyse `hyprctl reload` ve ardından `hyprctl configerrors` çalıştırın.

Sorun yaşarsanız fiziksel cihaza dönmek ve kayıtları görmek için aşağıdaki komutları kullanın.

```sh
systemctl --user disable --now synaptics-pinch-proxy
journalctl --user -u synaptics-pinch-proxy -b -n 30
```

Tekrar açmak için `systemctl --user enable --now synaptics-pinch-proxy` çalıştırın. Paneli kapatmak için `omarchy plugin disable semih.touchpad` kullanın. Servisi durdurmak grup izinlerini geri almaz.
