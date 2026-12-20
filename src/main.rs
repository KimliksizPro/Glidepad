mod config;
mod controls;
mod device;
mod frame;
mod gesture;
mod scroll;
use anyhow::{Result, bail, ensure};
use evdev::{EventType, SynchronizationCode as Syn};
use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, poll},
    unistd::Uid,
};
use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGTERM},
    flag,
};
use std::{
    os::fd::AsFd,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

fn main() -> Result<()> {
    let Some(cfg) = config::Config::load()? else {
        return Ok(());
    };
    ensure!(
        !Uid::effective().is_root(),
        "Normal kullanıcı olarak çalıştırın"
    );
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [SIGTERM, SIGINT] {
        flag::register(sig, stop.clone())?;
    }
    let reload = Arc::new(AtomicBool::new(false));
    flag::register(SIGHUP, reload.clone())?;
    let probe = device::find(&cfg.device_name)?;
    let (mut devices, pad) = device::Devices::build(&probe, &cfg)?;
    // Reopen so events already delivered during udev setup are never replayed.
    let mut dev = device::find(&cfg.device_name)?;
    ensure!(
        probe.physical_path() == dev.physical_path() && probe.input_id() == dev.input_id(),
        "Başlatma sırasında cihaz değişti"
    );
    drop(probe);
    // Keep the physical device usable while waiting for an idle snapshot.
    // Drop queued frames already delivered to the compositor before grabbing.
    let initial = loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let mut fds = [PollFd::new(dev.as_fd(), PollFlags::POLLIN)];
        match poll(&mut fds, 20u16) {
            Err(Errno::EINTR) => continue,
            Err(e) => return Err(e.into()),
            Ok(0) => {
                if let Some(initial) = device::initial(&dev)? {
                    break initial;
                }
            }
            _ => {
                ensure!(
                    fds[0].revents() == Some(PollFlags::POLLIN),
                    "Cihaz bağlantısı kesildi"
                );
                dev.fetch_events()?.for_each(drop);
            }
        }
    };
    let mut proxy = frame::Proxy::new(cfg, pad, initial);
    let mut events = Vec::new();
    dev.grab()?;
    eprintln!("Proxy etkin ({:?})", proxy.cfg.mode);
    while !stop.load(Ordering::Relaxed) {
        if events.is_empty() && proxy.idle() && reload.swap(false, Ordering::Relaxed) {
            match config::Config::load() {
                Ok(Some(new))
                    if new.mode == proxy.cfg.mode && new.device_name == proxy.cfg.device_name =>
                {
                    proxy.cfg = new;
                    eprintln!(
                        "Ayarlar uygulandı: zoom={} kenar={} akıcı={}",
                        proxy.cfg.zoom_enabled, proxy.cfg.edge_controls, proxy.cfg.smooth_scroll
                    );
                }
                Ok(_) => eprintln!("Cihaz veya mod için servisi yeniden başlatın"),
                Err(e) => eprintln!("Ayarlar korunuyor: {e:#}"),
            }
        }
        let mut fds = [PollFd::new(dev.as_fd(), PollFlags::POLLIN)];
        let wait = proxy.deadline().map_or(250, |t| {
            t.saturating_duration_since(Instant::now())
                .as_micros()
                .div_ceil(1000) as u16
        });
        match poll(&mut fds, wait) {
            Err(Errno::EINTR) => continue,
            Err(e) => return Err(e.into()),
            Ok(0) => {
                if proxy.deadline().is_some_and(|t| Instant::now() >= t) {
                    proxy.process(None, Instant::now(), |out| devices.emit(out))?;
                }
                continue;
            }
            _ => ensure!(
                fds[0].revents() == Some(PollFlags::POLLIN),
                "Cihaz bağlantısı kesildi"
            ),
        }
        for e in dev.fetch_events()? {
            if e.event_type() == EventType::SYNCHRONIZATION {
                match Syn(e.code()) {
                    Syn::SYN_DROPPED => {
                        bail!("SYN_DROPPED: slot durumu kayboldu, grab bırakılıyor")
                    }
                    Syn::SYN_REPORT => {
                        proxy.process(Some(std::mem::take(&mut events)), Instant::now(), |out| {
                            devices.emit(out)
                        })?
                    }
                    _ => (),
                }
            } else if matches!(e.event_type(), EventType::KEY | EventType::ABSOLUTE) {
                ensure!(events.len() < 1024, "Geçersiz kare");
                events.push(e);
            }
        }
    }
    dev.ungrab()?;
    Ok(())
}
