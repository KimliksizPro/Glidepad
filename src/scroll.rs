//! Split each measured displacement into evenly timed steps. Never predict
//! motion beyond the most recent sample or add inertia after a finger lifts.
use crate::gesture::Pad;
use std::time::{Duration, Instant};

type Points = [[i32; 2]; 2];

#[derive(Default)]
pub struct Scroll {
    previous: Points,
    output: Points,
    target: Points,
    sampled: Option<Instant>,
    interval: Duration,
    steps: i32,
    pub next: Option<Instant>,
}
impl Scroll {
    pub fn begin(&mut self, p: Points, now: Instant) {
        *self = Self {
            previous: p,
            output: p,
            target: p,
            sampled: Some(now),
            ..Default::default()
        };
    }
    pub fn update(&mut self, p: Points, pad: Pad, now: Instant) -> Points {
        let dt = now.saturating_duration_since(self.sampled.replace(now).unwrap_or(now));
        // Translate the two contacts together. A noisy change in span should
        // not compete with libinput's scroll recognizer after classification.
        for (i, axis) in [pad.0, pad.1].into_iter().enumerate() {
            let [a, b] = [0, 1].map(|j| p[j][i] - self.previous[j][i]);
            let dx = if (a - b).abs() as f64 > 5. * axis.res {
                if a.signum() == b.signum() {
                    a.signum() * a.abs().min(b.abs())
                } else {
                    0
                }
            } else {
                (p[0][i] + p[1][i]).div_euclid(2)
                    - (self.previous[0][i] + self.previous[1][i]).div_euclid(2)
            };
            let [u, v] = self.target.map(|point| point[i]);
            let shift = dx.clamp(axis.min - u.min(v), axis.max - u.max(v));
            for slot in &mut self.target {
                slot[i] += shift;
            }
        }
        self.previous = p;
        let ms = dt.as_secs_f64() * 1000.;
        self.steps = if ms < 14. {
            1
        } else if ms < 24. {
            2
        } else {
            3
        };
        self.interval = Duration::from_secs_f64((ms / self.steps as f64).clamp(7., 10.) / 1000.);
        self.advance(now)
    }
    pub fn finish(&mut self) -> Points {
        self.next = None;
        self.output = self.target;
        self.output
    }
    pub fn advance(&mut self, now: Instant) -> Points {
        // Late scheduler wakeups coalesce rather than replaying overdue ticks.
        if self.next.is_some_and(|t| now >= t + self.interval) {
            self.steps = 1;
        }
        for (out, target) in self
            .output
            .iter_mut()
            .flatten()
            .zip(self.target.iter().flatten())
        {
            *out += ((*target - *out) as f64 / self.steps.max(1) as f64).round() as i32;
        }
        self.steps -= 1;
        self.next = (self.steps > 0 && self.output != self.target).then_some(now + self.interval);
        self.output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gesture::Axis;
    fn pad() -> Pad {
        let a = Axis {
            min: 0,
            max: 1000,
            res: 10.,
        };
        Pad(a, a)
    }
    #[test]
    fn slow_input_is_even_and_exact() {
        let mut s = Scroll::default();
        let t = Instant::now();
        s.begin([[200, 400], [500, 400]], t);
        let first = s.update(
            [[200, 427], [500, 433]],
            pad(),
            t + Duration::from_millis(28),
        );
        assert_eq!(first, [[200, 410], [500, 410]]);
        let second = s.advance(s.next.unwrap());
        assert_eq!(second, [[200, 420], [500, 420]]);
        assert_eq!(s.advance(s.next.unwrap()), [[200, 430], [500, 430]]);
        assert!(s.next.is_none());
    }
    #[test]
    fn reversal_replaces_unfinished_steps() {
        let mut s = Scroll::default();
        let t = Instant::now();
        s.begin([[100, 100], [500, 100]], t);
        s.update(
            [[130, 100], [530, 100]],
            pad(),
            t + Duration::from_millis(30),
        );
        assert_eq!(
            s.update(
                [[90, 100], [490, 100]],
                pad(),
                t + Duration::from_millis(38)
            ),
            [[90, 100], [490, 100]]
        );
        assert!(s.next.is_none());
    }
    #[test]
    fn late_tick_does_not_burst() {
        let mut s = Scroll::default();
        let t = Instant::now();
        s.begin([[100, 100], [500, 100]], t);
        s.update(
            [[130, 100], [530, 100]],
            pad(),
            t + Duration::from_millis(30),
        );
        assert_eq!(
            s.advance(t + Duration::from_millis(55)),
            [[130, 100], [530, 100]]
        );
        assert!(s.next.is_none());
    }
}
