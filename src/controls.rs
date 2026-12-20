//! Consume only strokes that start at the edge. Keep external commands off
//! the evdev thread and coalesce successive deltas while a command runs.
use crate::gesture::Pad;
use std::{
    process::Command,
    sync::mpsc::{self, SyncSender},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Brightness,
    Volume,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change(pub Target, pub i32);

pub struct Worker(SyncSender<Change>);
impl Worker {
    pub fn new() -> std::io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<Change>(16);
        thread::Builder::new()
            .name("edge-controls".into())
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    let mut brightness = 0;
                    let mut volume = 0;
                    for Change(target, amount) in
                        std::iter::once(first).chain(rx.try_iter().take(15))
                    {
                        match target {
                            Target::Brightness => brightness += amount,
                            Target::Volume => volume += amount,
                        }
                    }
                    for Change(t, n) in [
                        Change(Target::Brightness, brightness),
                        Change(Target::Volume, volume),
                    ] {
                        if n != 0
                            && let Err(err) = apply(t, n.clamp(-12, 12))
                        {
                            eprintln!("{t:?}: {err}");
                        }
                    }
                    thread::sleep(Duration::from_millis(35));
                }
            })?;
        Ok(Self(tx))
    }
    pub fn send(&self, c: Change) {
        let _ = self.0.try_send(c);
    }
}
fn brightness(current: i32, max: i32, percent: i32) -> i32 {
    let floor = (max / 20).min(current);
    (current + (max as f64 * percent as f64 / 100.).round() as i32).clamp(floor, max)
}
fn apply(target: Target, amount: i32) -> anyhow::Result<()> {
    let status = match target {
        Target::Volume => {
            let delta = format!("{}%{}", amount.abs(), if amount > 0 { "+" } else { "-" });
            Command::new("/usr/bin/wpctl")
                .args(["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", &delta])
                .status()?
        }
        Target::Brightness => {
            let read =
                |name: &str| -> anyhow::Result<i32> {
                    Ok(std::fs::read_to_string(format!(
                        "/sys/class/backlight/intel_backlight/{name}"
                    ))?
                    .trim()
                    .parse()?)
                };
            let max = read("max_brightness")?;
            let level = brightness(read("brightness")?, max, amount);
            let result = Command::new("/usr/bin/brightnessctl")
                .args(["-q", "-d", "intel_backlight", "set", &level.to_string()])
                .status()?;
            if result.success() && max > 0 {
                let pct = (level as f64 * 100. / max as f64).round() as i32;
                let payload = format!(
                    r#"{{"icon":"brightness","value":{pct},"max":100,"progressText":"{pct}%"}}"#
                );
                let _ = Command::new("/usr/bin/omarchy-shell")
                    .args(["-q", "osd", "show", &payload])
                    .status();
            }
            result
        }
    };
    anyhow::ensure!(status.success(), "komut başarısız: {status}");
    Ok(())
}

#[derive(Default)]
pub enum Guard {
    #[default]
    Free,
    Pending {
        target: Target,
        x: f64,
        y: f64,
        until: Instant,
    },
    Sliding {
        target: Target,
        anchor: f64,
    },
    Ignore,
}
#[derive(PartialEq, Debug)]
pub enum Decision {
    Pass,
    Wait,
    Consume(Option<Change>),
}
pub struct Touch {
    pub start: bool,
    pub fingers: usize,
    pub xy: [i32; 2],
    pub palm: bool,
    pub pressed: bool,
}
impl Guard {
    pub fn deadline(&self) -> Option<Instant> {
        if let Self::Pending { until, .. } = self {
            Some(*until)
        } else {
            None
        }
    }
    pub fn step(&mut self, t: Touch, pad: Pad, now: Instant, edges: bool, edge: f64) -> Decision {
        use Decision::*;
        let x = (t.xy[0].clamp(pad.0.min, pad.0.max) - pad.0.min) as f64 / pad.0.res;
        let y = (t.xy[1] - pad.1.min) as f64 / pad.1.res;
        let width = (pad.0.max - pad.0.min) as f64 / pad.0.res;
        let height = (pad.1.max - pad.1.min) as f64 / pad.1.res;
        let inward = |target| {
            if target == Target::Brightness {
                x
            } else {
                width - x
            }
        };
        match *self {
            Self::Free => {
                if !t.start || t.fingers != 1 || t.pressed {
                    return Pass;
                }
                if t.palm {
                    *self = Self::Ignore;
                    return Consume(None);
                }
                let target = if x < width / 2. {
                    Target::Brightness
                } else {
                    Target::Volume
                };
                if edges
                    && (0.0..=edge).contains(&inward(target))
                    && (-5.0..height + 5.).contains(&y)
                {
                    *self = Self::Pending {
                        target,
                        x,
                        y,
                        until: now + Duration::from_millis(360),
                    };
                    return Wait;
                }
                Pass
            }
            Self::Pending {
                target,
                x: x0,
                y: y0,
                until,
            } => {
                if t.palm && t.fingers == 1 && !t.pressed {
                    *self = Self::Ignore;
                    return Consume(None);
                }
                let dx = (x - x0).abs();
                let dy = y0 - y;
                if t.fingers != 1
                    || t.pressed
                    || now >= until
                    || dx > 4.5
                    || inward(target) > edge + 2.5
                {
                    *self = Self::Free;
                    return Pass;
                }
                if dy.abs() < 2.5 || dy.abs() < dx * 1.35 {
                    return Wait;
                }
                *self = Self::Sliding { target, anchor: y };
                Consume(Some(Change(target, if dy > 0. { 2 } else { -2 })))
            }
            Self::Sliding { target, anchor } => {
                if t.fingers == 0 {
                    *self = Self::Free;
                    return Consume(None);
                }
                if t.fingers != 1 || t.palm || t.pressed || inward(target) > edge + 5. {
                    *self = Self::Ignore;
                    return Consume(None);
                }
                let dy = anchor - y;
                if dy.abs() > 15. {
                    *self = Self::Ignore;
                    return Consume(None);
                }
                let steps = (dy / 1.6).trunc() as i32;
                if steps == 0 {
                    return Consume(None);
                }
                *self = Self::Sliding {
                    target,
                    anchor: anchor - steps as f64 * 1.6,
                };
                Consume(Some(Change(target, steps * 2)))
            }
            Self::Ignore => {
                if t.fingers == 0 {
                    *self = Self::Free;
                }
                Consume(None)
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brightness_bounds() {
        assert_eq!(brightness(60, 1000, -8), 50);
        assert_eq!(brightness(20, 1000, -8), 20);
        assert_eq!(brightness(990, 1000, 4), 1000);
    }
}
