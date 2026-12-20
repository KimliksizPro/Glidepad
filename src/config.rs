use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::{env, fs, io::ErrorKind, path::PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    VirtualTouchpad,
    CtrlScroll,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub device_name: String,
    pub mode: Mode,
    pub decision_window_ms: u64,
    pub deadzone_mm: f64,
    pub pinch_ratio: f64,
    pub pinch_min_mm: f64,
    pub edge_controls: bool,
    pub palm_guard: bool,
    pub smooth_scroll: bool,
    pub zoom_enabled: bool,
    pub edge_width_mm: f64,
    pub pointer_speed: u8,
    pub adaptive_smoothing: bool,
    pub ema_alpha: f64,
    pub pinch_gain: f64,
    #[serde(skip)]
    pub debug: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            device_name: "SynPS/2 Synaptics TouchPad".into(),
            mode: Mode::VirtualTouchpad,
            decision_window_ms: 35,
            deadzone_mm: 2.,
            pinch_ratio: 1.5,
            pinch_min_mm: 0.,
            edge_controls: false,
            palm_guard: false,
            smooth_scroll: false,
            zoom_enabled: true,
            edge_width_mm: 7.,
            pointer_speed: 56,
            adaptive_smoothing: false,
            ema_alpha: 0.35,
            pinch_gain: 1.,
            debug: false,
        }
    }
}
impl Config {
    pub fn load() -> Result<Option<Self>> {
        let mut args = env::args().skip(1);
        let (mut name, mut mode, mut debug) = (None, None, false);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--device-name" => name = Some(args.next().context("Cihaz adı eksik")?),
                "--debug" => debug = true,
                "--mode" => {
                    mode = Some(match args.next().as_deref() {
                        Some("virtual-touchpad") => Mode::VirtualTouchpad,
                        Some("ctrl-scroll") => Mode::CtrlScroll,
                        _ => bail!("--mode virtual-touchpad|ctrl-scroll"),
                    })
                }
                "--help" | "-h" => {
                    println!(
                        "synaptics-pinch-proxy [--device-name AD] [--mode virtual-touchpad|ctrl-scroll] [--debug]"
                    );
                    return Ok(None);
                }
                _ => bail!("Bilinmeyen seçenek: {arg}"),
            }
        }
        let path = PathBuf::from(env::var_os("HOME").context("HOME eksik")?)
            .join(".config/synaptics-pinch-proxy/config.toml");
        let mut c: Self = match fs::read_to_string(&path) {
            Ok(s) => toml::from_str(&s).with_context(|| path.display().to_string())?,
            Err(e) if e.kind() == ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e.into()),
        };
        if let Some(n) = name {
            c.device_name = n
        }
        if let Some(m) = mode {
            c.mode = m
        }
        c.debug = debug;
        c.validate()?;
        Ok(Some(c))
    }
    fn validate(&self) -> Result<()> {
        ensure!(!self.device_name.trim().is_empty(), "device_name boş");
        ensure!(
            (1..=500).contains(&self.decision_window_ms),
            "decision_window_ms: 1..500"
        );
        for (key, v) in [
            ("deadzone_mm", self.deadzone_mm),
            ("pinch_ratio", self.pinch_ratio),
            ("ema_alpha", self.ema_alpha),
            ("pinch_gain", self.pinch_gain),
        ] {
            ensure!(v.is_finite() && v > 0., "{key} pozitif ve sonlu olmalı");
        }
        ensure!(
            (0.0..=30.0).contains(&self.pinch_min_mm),
            "pinch_min_mm: 0..30"
        );
        ensure!(
            (3.0..=12.0).contains(&self.edge_width_mm),
            "edge_width_mm: 3..12"
        );
        ensure!(self.pointer_speed <= 100, "pointer_speed: 0..100");
        ensure!(self.ema_alpha <= 1., "ema_alpha en fazla 1");
        Ok(())
    }
}
#[test]
fn example_config() {
    let mut cfg: Config = toml::from_str(include_str!("../packaging/config.toml")).unwrap();
    cfg.validate().unwrap();
    cfg.ema_alpha = f64::NAN;
    assert!(cfg.validate().is_err());
}

#[test]
fn pointer_speed_bounds() {
    let mut c = Config::default();
    for n in [0, 50, 56, 100, 101, 255] {
        c.pointer_speed = n;
        assert_eq!(c.validate().is_ok(), n <= 100);
    }
}
