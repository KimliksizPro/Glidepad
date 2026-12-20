use crate::config::Config;
use std::time::{Duration, Instant};
#[derive(Clone, Copy, Debug)]
pub struct Axis {
    pub min: i32,
    pub max: i32,
    pub res: f64,
}
impl Axis {
    fn mm(self, v: i32) -> f64 {
        (v as f64 - self.min as f64) / self.res
    }
    fn raw(self, v: f64) -> i32 {
        (v * self.res + self.min as f64)
            .round()
            .clamp(self.min as f64, self.max as f64) as i32
    }
}
#[derive(Clone, Copy)]
pub struct Pad(pub Axis, pub Axis);
#[derive(Debug, Clone, Copy, Default)]
pub struct Sample {
    pub x: f64,
    pub y: f64,
    pub d: f64,
}
impl Pad {
    pub fn measure(self, p: [[i32; 2]; 2]) -> Sample {
        let [[x, y], [u, v]] = p.map(|[x, y]| [self.0.mm(x), self.1.mm(y)]);
        Sample {
            x: (x + u) / 2.,
            y: (y + v) / 2.,
            d: (x - u).hypot(y - v),
        }
    }
    // Keep the original contact order and angle so entering pinch does
    // not move both contacts to a new horizontal line in a single report.
    pub fn aligned(self, start: [[i32; 2]; 2], distance: f64) -> [[i32; 2]; 2] {
        let c = self.measure(start);
        if c.d < 0.01 {
            return self.project(c, distance);
        }
        let ux = (self.0.mm(start[1][0]) - self.0.mm(start[0][0])) / c.d;
        let uy = (self.1.mm(start[1][1]) - self.1.mm(start[0][1])) / c.d;
        let mut half = distance.max(0.) * 0.5;
        for (axis, center, u) in [(self.0, c.x, ux), (self.1, c.y, uy)] {
            if u.abs() > 1e-9 {
                half = half.min(center.min(axis.mm(axis.max) - center).max(0.) / u.abs());
            }
        }
        [-half, half].map(|h| [self.0.raw(c.x + ux * h), self.1.raw(c.y + uy * h)])
    }
    pub fn project(self, c: Sample, d: f64) -> [[i32; 2]; 2] {
        let x = c.x.clamp(0., self.0.mm(self.0.max));
        let half = (d.max(0.) / 2.).min(x).min(self.0.mm(self.0.max) - x);
        [x - half, x + half].map(|v| [self.0.raw(v), self.1.raw(c.y)])
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Idle,
    Undecided,
    Scroll,
    Pinch,
}
use State::*;
#[derive(Default)]
pub struct Gesture {
    pub origin: Sample,
    pub deadline: Option<Instant>,
    pub state: State,
    candidate: Option<f64>,
}
impl Gesture {
    pub fn step(&mut self, s: Option<Sample>, now: Instant, c: &Config) -> State {
        let old = self.state;
        if let Some(p) = s {
            if old == Idle {
                self.origin = p;
                self.deadline = Some(now + Duration::from_millis(c.decision_window_ms));
                self.state = Undecided;
            }
            let dc = (p.x - self.origin.x).hypot(p.y - self.origin.y);
            let dd = (p.d - self.origin.d).abs();
            if self.state == Undecided {
                let expired = self.deadline.is_some_and(|t| now >= t);
                let radial = dd > c.pinch_ratio * dc;
                if !c.zoom_enabled {
                    self.state = Scroll;
                } else if c.pinch_min_mm > 0. {
                    // One moving corner of a semi-MT box can momentarily look
                    // like a pinch. A timer or a repeated sample is no evidence.
                    let signed = p.d - self.origin.d;
                    let threshold = if expired || self.deadline.is_none() {
                        0.55_f64.min(c.deadzone_mm)
                    } else {
                        c.deadzone_mm
                    };
                    if !radial && dc >= threshold {
                        self.state = Scroll;
                    } else if radial && dd >= 0.65 {
                        match self.candidate {
                            Some(first) if first.signum() == signed.signum() => {
                                if dd >= c.pinch_min_mm && dd >= first.abs() + 0.45 {
                                    self.state = Pinch;
                                } else if dd + 0.45 < first.abs() {
                                    self.candidate = Some(signed);
                                }
                            }
                            _ => self.candidate = Some(signed),
                        }
                    } else {
                        self.candidate = None;
                    }
                    // A stationary pair remains eligible for either gesture.
                    // Disarm the timer so poll can sleep until motion resumes.
                    if expired {
                        self.deadline = None;
                    }
                } else if dc.max(dd) >= c.deadzone_mm || expired {
                    self.state = if radial { Pinch } else { Scroll };
                }
                if self.state != Undecided {
                    self.deadline = None;
                }
            }
            if c.debug {
                eprintln!("Δc={dc:.3} mm |Δd|={dd:.3} mm");
            }
        } else {
            self.candidate = None;
            self.state = Idle;
            self.deadline = None;
        }
        if old != self.state && c.debug {
            eprintln!("{old:?} → {:?}", self.state);
        }
        self.state
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn units_and_clamp() {
        let pad = Pad(
            Axis {
                min: 100,
                max: 1100,
                res: 10.,
            },
            Axis {
                min: 200,
                max: 1200,
                res: 20.,
            },
        );
        let s = pad.measure([[100, 200], [400, 1000]]);
        assert_eq!(s.d, 50.);
        assert_eq!(pad.project(s, 80.), [[100, 600], [400, 600]]);
        assert_eq!(pad.project(s, 10.), [[200, 600], [300, 600]]);
    }
    #[test]
    fn locks_and_release() {
        let mut g = Gesture::default();
        let c = Config::default();
        let t = Instant::now();
        let mut step = |x, d| g.step(Some(Sample { x, y: 0., d }), t, &c);
        assert_eq!(step(0., 10.), Undecided);
        assert_eq!(step(2., 13.), Scroll);
        assert_eq!(step(0., 50.), Scroll);
        assert_eq!(g.step(None, t, &c), Idle);
        g.step(Some(Sample::default()), t, &c);
        assert_eq!(
            g.step(
                Some(Sample {
                    d: 3.,
                    ..Default::default()
                }),
                t,
                &c
            ),
            Pinch
        );
        assert_eq!(
            g.step(
                Some(Sample {
                    x: 30.,
                    ..Default::default()
                }),
                t,
                &c
            ),
            Pinch
        );
    }
    #[test]
    fn timeout() {
        let mut g = Gesture::default();
        let t = Instant::now();
        let c = Config::default();
        for (ms, want) in [(0, Undecided), (34, Undecided), (35, Scroll)] {
            assert_eq!(
                g.step(Some(Sample::default()), t + Duration::from_millis(ms), &c),
                want
            );
        }
    }
}

#[test]
fn aligned_preserves_order_center_and_limits() {
    let pad = Pad(
        Axis {
            min: 100,
            max: 1100,
            res: 10.,
        },
        Axis {
            min: 200,
            max: 1200,
            res: 20.,
        },
    );
    let p = [[700, 1000], [400, 200]];
    assert_eq!(pad.aligned(p, 50.), p);
    assert_eq!(pad.aligned(p, 100.), p);
    assert_eq!(pad.aligned(p, 25.), [[625, 800], [475, 400]]);
}

#[cfg(test)]
mod guarded {
    use super::*;
    fn classify(seq: &[(u64, f64, f64)]) -> Vec<State> {
        let mut cfg: Config = toml::from_str(include_str!("../packaging/config.toml")).unwrap();
        cfg.zoom_enabled = true;
        let mut g = Gesture::default();
        let t = Instant::now();
        seq.iter()
            .map(|&(ms, y, span)| {
                g.step(
                    Some(Sample {
                        x: 25.,
                        y,
                        d: 20. + span,
                    }),
                    t + Duration::from_millis(ms),
                    &cfg,
                )
            })
            .collect()
    }
    #[test]
    fn jitter_and_timeout_do_not_zoom() {
        assert_eq!(
            classify(&[
                (0, 0., 0.),
                (28, 0.1, 0.6),
                (30, 0.1, 0.6),
                (55, 0.9, 0.5),
                (84, 1., 6.)
            ]),
            [Undecided, Undecided, Undecided, Scroll, Scroll]
        );
    }
    #[test]
    fn single_corner_spike_is_not_confirmation() {
        assert_eq!(
            classify(&[(0, 0., 0.), (27, 2., 4.), (30, 2., 4.), (56, 4., 0.)]),
            [Undecided, Undecided, Undecided, Scroll]
        );
    }
    #[test]
    fn intentional_zoom_both_ways_after_pause() {
        for sign in [-1., 1.] {
            assert_eq!(
                classify(&[
                    (0, 0., 0.),
                    (30, 0., 0.),
                    (240, 0.2, sign * 1.7),
                    (268, 0.4, sign * 3.6),
                    (288, 4., 0.)
                ]),
                [Undecided, Undecided, Undecided, Pinch, Pinch]
            );
        }
    }
    #[test]
    fn reversal_does_not_confirm() {
        assert_eq!(
            classify(&[(0, 0., 0.), (28, 0., 1.2), (56, 0.2, -4.), (84, 2., -1.)]),
            [Undecided, Undecided, Undecided, Scroll]
        );
    }
}
