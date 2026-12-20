use crate::{
    config::{Config, Mode},
    frame::{Contacts, Output},
    gesture::{Axis, Pad},
};
use anyhow::{Context, Result, ensure};
use evdev::{
    AbsoluteAxisCode as A, AttributeSet, BusType, EventType as T, InputEvent as E, InputId,
    KeyCode as K, PropType as P, RelativeAxisCode as R, UinputAbsSetup, raw_stream::RawDevice,
    uinput::VirtualDevice as Virtual,
};
use std::{fs, os::fd::AsRawFd};

pub fn find(name: &str) -> Result<RawDevice> {
    for entry in fs::read_dir("/sys/class/input")? {
        let path = entry?.path();
        let file = path.file_name().unwrap();
        if !file.as_encoded_bytes().starts_with(b"event")
            || fs::read_to_string(path.join("device/name"))
                .unwrap_or_default()
                .trim_end()
                != name
        {
            continue;
        }
        let node = std::path::Path::new("/dev/input").join(file);
        let dev = RawDevice::open(&node)
            .with_context(|| format!("{} açılamadı. input grubunu kontrol edin", node.display()))?;
        if dev.name() == Some(name) && dev.properties().contains(P::SEMI_MT) {
            eprintln!("{}: {name}", node.display());
            return Ok(dev);
        }
    }
    anyhow::bail!("İki slotlu semi-MT cihaz bulunamadı: {name}")
}

// evdev 0.13 has no safe EVIOCGMTSLOTS wrapper.
nix::ioctl_read_buf!(mt_slots, b'E', 0x0a, i32);
fn slots(dev: &RawDevice, axis: A) -> Result<[i32; 2]> {
    let mut data = [axis.0 as i32, 0, 0];
    // SAFETY: live evdev descriptor, writable buffer of the encoded request
    // size. The kernel reads data[0] and returns at most two signed values.
    unsafe {
        mt_slots(dev.as_raw_fd(), &mut data)?;
    }
    Ok([data[1], data[2]])
}
pub fn initial(dev: &RawDevice) -> Result<Option<Contacts>> {
    if dev.get_key_state()?.iter().next().is_some()
        || slots(dev, A::ABS_MT_TRACKING_ID)? != [-1, -1]
    {
        return Ok(None);
    }
    let state = dev.get_abs_state()?;
    let value = |a: A| state[a.0 as usize].value;
    let x = slots(dev, A::ABS_MT_POSITION_X)?;
    let y = slots(dev, A::ABS_MT_POSITION_Y)?;
    let mut c = Contacts::default();
    c.slot = value(A::ABS_MT_SLOT) as usize;
    ensure!(c.slot < 2, "Geçersiz slot");
    c.pos = [[x[0], y[0]], [x[1], y[1]]];
    c.xy = [value(A::ABS_X), value(A::ABS_Y)];
    Ok(Some(c))
}
// Leave the hardware available if udev fails to classify the virtual device.
fn ready(device: &mut Virtual, kind: &str) -> Result<()> {
    let node = device
        .enumerate_dev_nodes_blocking()?
        .next()
        .context("Sanal event düğümü yok")??;
    let status = std::process::Command::new("udevadm")
        .args(["wait", "--timeout=3"])
        .arg(&node)
        .status()?;
    ensure!(status.success(), "udev hazır değil: {}", node.display());
    let info = std::process::Command::new("udevadm")
        .args(["info", "-q", "property", "--property", kind, "--value"])
        .arg(&node)
        .output()?;
    ensure!(
        info.status.success() && info.stdout.trim_ascii() == b"1",
        "{} için {kind} doğrulanamadı",
        node.display()
    );
    eprintln!("{}: {kind}", node.display());
    Ok(())
}

pub struct Devices {
    pad: Virtual,
    worker: Option<crate::controls::Worker>,
    wheel: Option<Virtual>,
}
impl Devices {
    pub fn build(dev: &RawDevice, cfg: &Config) -> Result<(Self, Pad)> {
        let keys = dev.supported_keys().context("EV_KEY eksik")?;
        ensure!(
            keys.contains(K::BTN_TOOL_DOUBLETAP) && keys.contains(K::BTN_TOUCH),
            "İki parmak desteği eksik"
        );
        let axes: Vec<_> = dev.get_absinfo()?.collect();
        let info = |a: A| {
            axes.iter()
                .find(|(k, _)| *k == a)
                .map(|(_, v)| v)
                .with_context(|| format!("{a:?} eksik"))
        };
        let slot = info(A::ABS_MT_SLOT)?;
        ensure!(
            slot.minimum() == 0 && slot.maximum() == 1,
            "İki slot gerekli"
        );
        info(A::ABS_MT_TRACKING_ID)?;
        let axis = |a: A, base: A| -> Result<Axis> {
            let v = info(a)?;
            let b = info(base)?;
            ensure!(
                v.maximum() > v.minimum()
                    && (v.minimum(), v.maximum()) == (b.minimum(), b.maximum()),
                "Uyumsuz eksen: {a:?}"
            );
            let res = if v.resolution() > 0 {
                v.resolution()
            } else {
                b.resolution()
            };
            ensure!(res > 0, "{a:?} çözünürlüğü eksik");
            Ok(Axis {
                min: v.minimum(),
                max: v.maximum(),
                res: res.into(),
            })
        };
        let pad = Pad(
            axis(A::ABS_MT_POSITION_X, A::ABS_X)?,
            axis(A::ABS_MT_POSITION_Y, A::ABS_Y)?,
        );
        let mut props = AttributeSet::new();
        props.insert(P::POINTER);
        if dev.properties().contains(P::BUTTONPAD) {
            props.insert(P::BUTTONPAD)
        }
        let mut builder = Virtual::builder()
            .context("/dev/uinput açılamadı")?
            .name("Pinch Proxy Touchpad")
            .input_id(InputId::new(BusType::BUS_VIRTUAL, 0x1, 0x4540, 1))
            .with_keys(keys)?
            .with_properties(&props)?;
        for (a, v) in axes {
            if cfg.debug {
                eprintln!("{a:?}: {v:?}")
            }
            builder = builder.with_absolute_axis(&UinputAbsSetup::new(a, v))?;
        }
        let mut pad_device = builder.build()?;
        ready(&mut pad_device, "ID_INPUT_TOUCHPAD")?;
        let mut wheel = if cfg.mode == Mode::CtrlScroll {
            let mut rel = AttributeSet::new();
            for a in [R::REL_X, R::REL_Y, R::REL_WHEEL, R::REL_WHEEL_HI_RES] {
                rel.insert(a)
            }
            let mut keys = AttributeSet::new();
            keys.insert(K::KEY_LEFTCTRL);
            keys.insert(K::BTN_LEFT);
            Some(
                Virtual::builder()?
                    .name("Pinch Proxy Wheel")
                    .with_keys(&keys)?
                    .with_relative_axes(&rel)?
                    .build()?,
            )
        } else {
            None
        };
        if let Some(w) = wheel.as_mut() {
            ready(w, "ID_INPUT_MOUSE")?;
            ready(w, "ID_INPUT_KEYBOARD")?;
        }
        Ok((
            Self {
                worker: Some(crate::controls::Worker::new()?),
                pad: pad_device,
                wheel,
            },
            pad,
        ))
    }
    pub fn emit(&mut self, out: Output) -> Result<()> {
        if let (Some(worker), Some(change)) = (&self.worker, out.change) {
            worker.send(change);
        }
        if !out.events.is_empty() {
            self.pad.emit(&out.events)?;
        }
        if let Some(w) = &mut self.wheel
            && out.wheel != 0
        {
            let ctrl = |v| E::new(T::KEY.0, K::KEY_LEFTCTRL.0, v);
            let mut motion = vec![E::new(T::RELATIVE.0, R::REL_WHEEL_HI_RES.0, out.wheel)];
            if out.legacy != 0 {
                motion.push(E::new(T::RELATIVE.0, R::REL_WHEEL.0, out.legacy))
            }
            w.emit(&[ctrl(1)])?;
            let result = w.emit(&motion);
            w.emit(&[ctrl(0)])?;
            result?;
        }
        Ok(())
    }
}
