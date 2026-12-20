use crate::{
    config::{Config, Mode},
    controls::{Change, Decision, Guard, Touch},
    gesture::{Gesture, Pad, Sample, State},
};
use anyhow::{Result, ensure};
use evdev::{AbsoluteAxisCode as A, EventType as T, InputEvent as E, KeyCode as K};
use std::time::Instant;

fn abs(a: A, v: i32) -> E {
    E::new(T::ABSOLUTE.0, a.0, v)
}
#[derive(Clone, Copy, Default)]
pub struct Contacts {
    pub slot: usize,
    pub pos: [[i32; 2]; 2],
    pub xy: [i32; 2],
    active: [bool; 2],
    double: bool,
    triple: bool,
    buttons: u8,
    width: i32,
    pressure: i32,
}
impl Contacts {
    fn read(&mut self, events: &[E]) -> Result<bool> {
        let mut started = false;
        for e in events {
            let v = e.value();
            match e.event_type() {
                T::KEY if (K::BTN_LEFT.0..=K::BTN_MIDDLE.0).contains(&e.code()) => {
                    let mask = 1 << (e.code() - K::BTN_LEFT.0);
                    if v == 0 {
                        self.buttons &= !mask;
                    } else {
                        self.buttons |= mask;
                    }
                }
                T::KEY if K(e.code()) == K::BTN_TOOL_TRIPLETAP => self.triple = v != 0,
                T::KEY if K(e.code()) == K::BTN_TOOL_DOUBLETAP => self.double = v != 0,
                T::ABSOLUTE => match A(e.code()) {
                    A::ABS_MT_SLOT => {
                        ensure!((0..=1).contains(&v), "Geçersiz slot {v}");
                        self.slot = v as usize
                    }
                    A::ABS_MT_TRACKING_ID => {
                        self.active[self.slot] = v >= 0;
                        started |= v >= 0
                    }
                    A::ABS_MT_POSITION_X => self.pos[self.slot][0] = v,
                    A::ABS_MT_POSITION_Y => self.pos[self.slot][1] = v,
                    A::ABS_PRESSURE => self.pressure = v,
                    A::ABS_TOOL_WIDTH => self.width = v,
                    A::ABS_X => self.xy[0] = v,
                    A::ABS_Y => self.xy[1] = v,
                    _ => (),
                },
                _ => (),
            }
        }
        Ok(started)
    }
    fn sample(self, pad: Pad) -> Option<Sample> {
        (self.double && !self.triple && self.active == [true, true]).then(|| pad.measure(self.pos))
    }
    // Restore the physical slot selector too: subsequent deltas may omit ABS_MT_SLOT.
    fn positions(self, events: &mut Vec<E>) {
        for (i, [x, y]) in self.pos.into_iter().enumerate() {
            if !self.active[i] {
                continue;
            }
            events.extend([
                abs(A::ABS_MT_SLOT, i as i32),
                abs(A::ABS_MT_POSITION_X, x),
                abs(A::ABS_MT_POSITION_Y, y),
            ]);
        }
        events.extend([
            abs(A::ABS_MT_SLOT, self.slot as i32),
            abs(A::ABS_X, self.xy[0]),
            abs(A::ABS_Y, self.xy[1]),
        ]);
    }
}
// Reference alpha is specified at 80 Hz. A smooth transition between
// 0.25 and 3 mm of lag avoids amplifying small semi-MT fluctuations.
fn adaptive_alpha(base: f64, error: f64, seconds: f64) -> f64 {
    let x = ((error.abs() - 0.25) / 2.75).clamp(0., 1.);
    let blend = x * x * (3. - 2. * x);
    let alpha = base + (0.68 - base).max(0.) * blend;
    1. - (1. - alpha).powf((seconds * 80.).clamp(0.25, 2.))
}

fn strip_coordinates(events: &mut Vec<E>) {
    events.retain(|e| {
        e.event_type() != T::ABSOLUTE
            || !matches!(
                A(e.code()),
                A::ABS_X | A::ABS_Y | A::ABS_MT_POSITION_X | A::ABS_MT_POSITION_Y
            )
    });
}

struct Frame {
    at: Instant,
    events: Vec<E>,
    contacts: Contacts,
}
#[derive(Default)]
pub struct Output {
    pub events: Vec<E>,
    pub change: Option<Change>,
    pub wheel: i32,
    pub legacy: i32,
}
pub struct Proxy {
    pub cfg: Config,
    pad: Pad,
    contacts: Contacts,
    pub gesture: Gesture,
    scroll: crate::scroll::Scroll,
    guard: Guard,
    last_pointer_lift: Option<Instant>,
    held: Vec<Vec<E>>,
    pending: Vec<Frame>,
    frozen: [[i32; 2]; 2],
    last: Option<Instant>,
    smooth: f64,
    fraction: f64,
    detent: i32,
}
impl Proxy {
    pub fn new(cfg: Config, pad: Pad, contacts: Contacts) -> Self {
        Self {
            cfg,
            pad,
            contacts,
            gesture: Gesture::default(),
            scroll: Default::default(),
            guard: Guard::Free,
            last_pointer_lift: None,
            held: vec![],
            pending: vec![],
            frozen: [[0; 2]; 2],
            last: None,
            smooth: 0.,
            fraction: 0.,
            detent: 0,
        }
    }
    pub fn idle(&self) -> bool {
        self.contacts.active == [false, false]
            && self.contacts.buttons == 0
            && self.pending.is_empty()
            && self.held.is_empty()
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.guard
            .deadline()
            .or(self.gesture.deadline)
            .or(self.scroll.next)
    }
    fn flush_held(&mut self, emit: &mut impl FnMut(Output) -> Result<()>) -> Result<()> {
        for events in self.held.drain(..) {
            emit(Output {
                events,
                ..Default::default()
            })?;
        }
        Ok(())
    }
    pub fn process(
        &mut self,
        input: Option<Vec<E>>,
        now: Instant,
        mut emit: impl FnMut(Output) -> Result<()>,
    ) -> Result<()> {
        let old = self.gesture.state;
        let stabilize =
            self.cfg.smooth_scroll || !self.cfg.zoom_enabled || self.cfg.pinch_min_mm > 0.;
        if input.is_none() && self.scroll.next.is_some_and(|t| t <= now) {
            let mut c = self.contacts;
            c.pos = self.scroll.advance(now);
            c.xy = c.pos[0];
            let mut out = Output::default();
            c.positions(&mut out.events);
            return emit(out);
        }
        if let Some(mut events) = input {
            let idle = self.contacts.active == [false, false];
            let previous_slot = self.contacts.slot;
            let started = self.contacts.read(&events)?;
            if started {
                events.insert(0, abs(A::ABS_MT_SLOT, previous_slot as i32));
            }
            // Seed sparse Type-B axes and repair the raw stream at pinch exit.
            let synthetic = old == State::Pinch
                || (old == State::Scroll && stabilize)
                || (old == State::Undecided && self.cfg.pinch_min_mm > 0.);
            if started || (synthetic && self.contacts.sample(self.pad).is_none()) {
                self.contacts.positions(&mut events);
            }
            if self.cfg.edge_controls || self.cfg.palm_guard {
                let c = self.contacts;
                let t = Touch {
                    start: idle && started,
                    fingers: c.active.iter().filter(|a| **a).count(),
                    xy: c.pos[usize::from(!c.active[0])],
                    palm: self.cfg.palm_guard && c.width >= 12 && c.pressure >= 65,
                    pressed: c.buttons != 0,
                };
                // Leave a rapid re-touch to libinput's tap-and-drag / drag lock.
                let can_start_edge = self.cfg.edge_controls
                    && self
                        .last_pointer_lift
                        .is_none_or(|last| now.saturating_duration_since(last).as_millis() >= 160);
                if !idle
                    && t.fingers == 0
                    && matches!(self.guard, Guard::Free | Guard::Pending { .. })
                {
                    self.last_pointer_lift = Some(now);
                }
                match self
                    .guard
                    .step(t, self.pad, now, can_start_edge, self.cfg.edge_width_mm)
                {
                    Decision::Pass => self.flush_held(&mut emit)?,
                    Decision::Wait => {
                        ensure!(self.held.len() < 256, "Kenar tamponu doldu");
                        self.held.push(events);
                        return Ok(());
                    }
                    Decision::Consume(change) => {
                        self.held.clear();
                        // A consumed contact never reached libinput. Keep real
                        // switches independent, including their release frame.
                        events.retain(|e| {
                            e.event_type() == T::KEY
                                && (K::BTN_LEFT.0..=K::BTN_TASK.0).contains(&e.code())
                        });
                        if self.cfg.debug && change.is_some() {
                            eprintln!("Kenar: {change:?}");
                        }
                        if change.is_some() || !events.is_empty() {
                            emit(Output {
                                events,
                                change,
                                ..Default::default()
                            })?;
                        }
                        return Ok(());
                    }
                }
            }
            ensure!(self.pending.len() < 1024, "Karar tamponu doldu");
            self.pending.push(Frame {
                at: now,
                events,
                contacts: self.contacts,
            });
        }
        if self.guard.deadline().is_some_and(|until| now >= until) {
            self.guard = Guard::Free;
            self.flush_held(&mut emit)?;
        }
        let state = self
            .gesture
            .step(self.contacts.sample(self.pad), now, &self.cfg);
        if state != State::Scroll {
            self.scroll.next = None;
        }
        if stabilize && old == State::Idle && matches!(state, State::Undecided | State::Scroll) {
            // Tell libinput about contact immediately. Only motion waits for
            // classification. Preserve the same starting geometry for pinch.
            self.scroll.begin(self.contacts.pos, now);
            self.frozen = self.contacts.pos;
            for frame in self.pending.drain(..) {
                emit(Output {
                    events: frame.events,
                    ..Default::default()
                })?;
            }
            return Ok(());
        }
        if state == State::Undecided && self.cfg.pinch_min_mm > 0. {
            // Hold the initial coordinates, not a queue of ambiguous motion.
            // Keep buttons and tracking IDs live even during a long pause.
            for mut frame in self.pending.drain(..) {
                strip_coordinates(&mut frame.events);
                if !frame.events.is_empty() {
                    emit(Output {
                        events: frame.events,
                        ..Default::default()
                    })?;
                }
            }
            return Ok(());
        }
        if stabilize && state == State::Scroll {
            let mut out = Output::default();
            for mut frame in self.pending.drain(..) {
                strip_coordinates(&mut frame.events);
                out.events.extend(frame.events);
            }
            let mut c = self.contacts;
            c.pos = self.scroll.update(c.pos, self.pad, now);
            if !self.cfg.smooth_scroll {
                c.pos = self.scroll.finish();
            }
            c.xy = c.pos[0];
            c.positions(&mut out.events);
            return emit(out);
        }
        if state == State::Undecided {
            return Ok(());
        }
        let origin = self.gesture.origin;
        if state == State::Pinch && old != State::Pinch {
            if !stabilize {
                self.frozen = self.pending[0].contacts.pos;
            }
            self.smooth = origin.d;
            self.last = None;
            self.fraction = 0.;
            self.detent = 0;
        }
        for Frame {
            at,
            mut events,
            mut contacts,
        } in self.pending.drain(..)
        {
            let mut out = Output::default();
            if state == State::Pinch {
                strip_coordinates(&mut events);
                let error = self.pad.measure(contacts.pos).d - self.smooth;
                let alpha = if self.cfg.adaptive_smoothing {
                    let seconds = self.last.map_or(0.0125, |prev| {
                        at.saturating_duration_since(prev).as_secs_f64()
                    });
                    self.last = Some(at);
                    adaptive_alpha(self.cfg.ema_alpha, error, seconds)
                } else {
                    self.cfg.ema_alpha
                };
                let delta = alpha * error;
                self.smooth += delta;
                contacts.pos = match self.cfg.mode {
                    Mode::VirtualTouchpad => {
                        let d = origin.d + (self.smooth - origin.d) * self.cfg.pinch_gain;
                        if self.cfg.adaptive_smoothing {
                            self.pad.aligned(self.frozen, d)
                        } else {
                            self.pad.project(origin, d)
                        }
                    }
                    Mode::CtrlScroll => {
                        // 120 high-resolution units per wheel detent, 4 mm at gain 1.
                        self.fraction += (delta * self.cfg.pinch_gain * 30.).clamp(-1200., 1200.);
                        out.wheel = self.fraction.trunc() as i32;
                        self.fraction -= out.wheel as f64;
                        self.detent += out.wheel;
                        out.legacy = self.detent / 120;
                        self.detent %= 120;
                        self.frozen
                    }
                };
                contacts.xy = contacts.pos[0];
                contacts.positions(&mut events);
            }
            out.events = events;
            emit(out)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gesture::Axis;
    fn proxy(mode: Mode) -> Proxy {
        let a = Axis {
            min: 0,
            max: 1000,
            res: 10.,
        };
        Proxy::new(
            Config {
                mode,
                ..Default::default()
            },
            Pad(a, a),
            Contacts::default(),
        )
    }
    fn key(k: K, v: i32) -> E {
        E::new(T::KEY.0, k.0, v)
    }
    fn start() -> Vec<E> {
        vec![
            abs(A::ABS_MT_TRACKING_ID, 7),
            abs(A::ABS_MT_POSITION_X, 300),
            abs(A::ABS_MT_POSITION_Y, 400),
            abs(A::ABS_MT_SLOT, 1),
            abs(A::ABS_MT_TRACKING_ID, 8),
            abs(A::ABS_MT_POSITION_X, 500),
            abs(A::ABS_MT_POSITION_Y, 400),
            key(K::BTN_TOOL_DOUBLETAP, 1),
        ]
    }
    fn send(proxy: &mut Proxy, events: Vec<E>) -> Vec<Output> {
        let mut result = vec![];
        proxy
            .process(Some(events), Instant::now(), |o| {
                result.push(o);
                Ok(())
            })
            .unwrap();
        result
    }
    fn single(x: i32, y: i32) -> Vec<E> {
        vec![
            abs(A::ABS_MT_TRACKING_ID, 32),
            abs(A::ABS_MT_POSITION_X, x),
            abs(A::ABS_MT_POSITION_Y, y),
            key(K::BTN_TOUCH, 1),
            key(K::BTN_TOOL_FINGER, 1),
        ]
    }
    fn lift() -> Vec<E> {
        vec![
            abs(A::ABS_MT_TRACKING_ID, -1),
            key(K::BTN_TOUCH, 0),
            key(K::BTN_TOOL_FINGER, 0),
        ]
    }
    #[test]
    fn edge_controls_direction_reversal_and_release() {
        use crate::controls::Target::*;
        for (x, target) in [(20, Brightness), (980, Volume)] {
            let mut p = proxy(Mode::VirtualTouchpad);
            p.cfg.edge_controls = true;
            assert!(send(&mut p, single(x, 500)).is_empty());
            let change = send(&mut p, vec![abs(A::ABS_MT_POSITION_Y, 460)]);
            assert_eq!(change[0].change, Some(Change(target, 2)));
            assert!(change[0].events.is_empty());
            assert!(send(&mut p, vec![abs(A::ABS_MT_POSITION_Y, 464)]).is_empty());
            let reverse = send(&mut p, vec![abs(A::ABS_MT_POSITION_Y, 494)]);
            assert_eq!(reverse[0].change, Some(Change(target, -4)));
            assert!(send(&mut p, lift()).is_empty());
            assert_eq!(send(&mut p, single(500, 500)).len(), 1);
        }
    }
    #[test]
    fn edge_tap_timeout_and_inward_motion_pass_through() {
        let mut p = proxy(Mode::VirtualTouchpad);
        p.cfg.edge_controls = true;
        send(&mut p, single(20, 500));
        assert_eq!(send(&mut p, lift()).len(), 2);
        p.last_pointer_lift = None;
        send(&mut p, single(20, 500));
        let mut n = 0;
        p.process(None, p.deadline().unwrap(), |_| {
            n += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(n, 1);
        assert!(p.deadline().is_none());
        send(&mut p, lift());
        p.last_pointer_lift = None;
        send(&mut p, single(20, 500));
        let frames = send(&mut p, vec![abs(A::ABS_MT_POSITION_X, 130)]);
        assert_eq!(frames.len(), 2);
        assert!(frames.iter().all(|f| f.change.is_none()));
    }
    #[test]
    fn second_finger_cancels_edge_and_preserves_pinch() {
        let mut p = proxy(Mode::VirtualTouchpad);
        p.cfg.edge_controls = true;
        send(&mut p, single(20, 500));
        let f = send(
            &mut p,
            vec![
                abs(A::ABS_MT_SLOT, 1),
                abs(A::ABS_MT_TRACKING_ID, 33),
                abs(A::ABS_MT_POSITION_X, 400),
                abs(A::ABS_MT_POSITION_Y, 500),
                key(K::BTN_TOOL_DOUBLETAP, 1),
            ],
        );
        assert_eq!(f.len(), 1);
        assert_eq!(p.gesture.state, State::Undecided);
        let f = send(&mut p, vec![abs(A::ABS_MT_POSITION_X, 470)]);
        assert_eq!(p.gesture.state, State::Pinch);
        assert!(f.iter().all(|o| o.change.is_none()));
    }
    #[test]
    fn palm_filter_preserves_buttons_and_next_finger() {
        let mut p = proxy(Mode::VirtualTouchpad);
        p.cfg.palm_guard = true;
        let mut contact = single(500, 500);
        contact.extend([abs(A::ABS_TOOL_WIDTH, 13), abs(A::ABS_PRESSURE, 95)]);
        assert!(send(&mut p, contact).is_empty());
        for value in [1, 0] {
            let k = key(K::BTN_LEFT, value);
            assert_eq!(send(&mut p, vec![k])[0].events, vec![k]);
        }
        assert!(send(&mut p, lift()).is_empty());
        let mut normal = single(500, 500);
        normal.push(abs(A::ABS_TOOL_WIDTH, 5));
        assert_eq!(send(&mut p, normal).len(), 1);
    }
    #[test]
    fn drag_retouch_has_priority_over_edge() {
        let mut p = proxy(Mode::VirtualTouchpad);
        p.cfg.edge_controls = true;
        send(&mut p, single(450, 500));
        send(&mut p, lift());
        assert_eq!(send(&mut p, single(20, 500)).len(), 1);
        assert!(
            send(&mut p, vec![abs(A::ABS_MT_POSITION_Y, 440)])[0]
                .change
                .is_none()
        );
    }
    #[test]
    fn physical_drag_cannot_enter_edge_control() {
        let mut p = proxy(Mode::VirtualTouchpad);
        p.cfg.edge_controls = true;
        send(&mut p, vec![key(K::BTN_LEFT, 1)]);
        assert_eq!(send(&mut p, single(20, 500)).len(), 1);
        let f = send(&mut p, vec![abs(A::ABS_MT_POSITION_Y, 450)]);
        assert!(f[0].change.is_none());
    }
    #[test]
    fn third_finger_is_forwarded_without_latching() {
        let mut p = proxy(Mode::VirtualTouchpad);
        let mut c = Contacts::default();
        assert!(send(&mut p, start()).is_empty());
        let triple = vec![key(K::BTN_TOOL_DOUBLETAP, 0), key(K::BTN_TOOL_TRIPLETAP, 1)];
        let frames = send(&mut p, triple.clone());
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[1].events, triple);
        for f in frames {
            c.read(&f.events).unwrap();
        }
        assert!(c.triple && !c.double);
        let back = vec![key(K::BTN_TOOL_TRIPLETAP, 0), key(K::BTN_TOOL_DOUBLETAP, 1)];
        assert!(send(&mut p, back.clone()).is_empty());
        let frames = send(&mut p, vec![abs(A::ABS_MT_POSITION_X, 550)]);
        assert_eq!(p.gesture.state, State::Pinch);
        for f in frames {
            c.read(&f.events).unwrap();
        }
        assert!(c.double && !c.triple);
    }
    #[test]
    fn sparse_pinch_and_lift() {
        let mut p = proxy(Mode::VirtualTouchpad);
        assert!(send(&mut p, start()).is_empty());
        let frames = send(
            &mut p,
            vec![abs(A::ABS_MT_POSITION_X, 580), abs(A::ABS_X, 305)],
        );
        assert_eq!(frames.len(), 2);
        let mut c = Contacts::default();
        for f in &frames {
            c.read(&f.events).unwrap();
        }
        assert_eq!(c.pos, [[286, 400], [514, 400]]);
        assert_eq!(c.xy, c.pos[0]);
        assert_eq!(c.slot, 1);
        let end = send(
            &mut p,
            vec![
                abs(A::ABS_MT_TRACKING_ID, -1),
                key(K::BTN_TOOL_DOUBLETAP, 0),
            ],
        );
        c.read(&end[0].events).unwrap();
        assert_eq!(c.active, [true, false]);
        assert_eq!(c.pos[0], [300, 400]);
        assert_eq!(c.xy[0], 305);
        assert_eq!(p.gesture.state, State::Idle);
    }
    #[test]
    fn ctrl_scroll_accumulates_detents() {
        let mut p = proxy(Mode::CtrlScroll);
        send(&mut p, start());
        let frames = send(&mut p, vec![abs(A::ABS_MT_POSITION_X, 580)]);
        assert_eq!((frames[1].wheel, frames[1].legacy), (84, 0));
        let frames = send(&mut p, vec![abs(A::ABS_MT_POSITION_X, 580)]);
        assert_eq!((frames[0].wheel, frames[0].legacy), (54, 1));
        let mut c = Contacts::default();
        c.read(&frames[0].events).unwrap();
        assert_eq!(c.pos, [[300, 400], [500, 400]]);
    }
    #[test]
    fn smooth_scroll_cancels_timer_on_release() {
        let mut p = proxy(Mode::VirtualTouchpad);
        p.cfg.smooth_scroll = true;
        let t = Instant::now();
        let mut c = Contacts::default();
        let mut apply = |o: Output| {
            c.read(&o.events)?;
            Ok(())
        };
        p.process(Some(start()), t, &mut apply).unwrap();
        let movement = vec![
            abs(A::ABS_MT_POSITION_Y, 430),
            abs(A::ABS_MT_SLOT, 0),
            abs(A::ABS_MT_POSITION_Y, 430),
        ];
        p.process(
            Some(movement),
            t + std::time::Duration::from_millis(28),
            &mut apply,
        )
        .unwrap();
        assert_eq!(c.pos, [[300, 410], [500, 410]]);
        assert!(p.deadline().is_some());
        let up = vec![
            abs(A::ABS_MT_TRACKING_ID, -1),
            key(K::BTN_TOOL_DOUBLETAP, 0),
        ];
        p.process(Some(up), t + std::time::Duration::from_millis(31), |o| {
            c.read(&o.events)?;
            Ok(())
        })
        .unwrap();
        assert!(p.deadline().is_none());
        assert_eq!(c.pos[1], [500, 430]);
        assert_eq!(c.active, [false, true]);
    }
    #[test]
    fn zoom_off_keeps_span_with_or_without_interpolation() {
        for smooth in [true, false] {
            let mut p = proxy(Mode::VirtualTouchpad);
            p.cfg.zoom_enabled = false;
            p.cfg.smooth_scroll = smooth;
            let mut c = Contacts::default();
            for input in [
                start(),
                vec![
                    abs(A::ABS_MT_POSITION_X, 540),
                    abs(A::ABS_MT_SLOT, 0),
                    abs(A::ABS_MT_POSITION_X, 260),
                ],
                vec![
                    abs(A::ABS_MT_POSITION_X, 220),
                    abs(A::ABS_MT_SLOT, 1),
                    abs(A::ABS_MT_POSITION_X, 580),
                ],
            ] {
                for o in send(&mut p, input) {
                    c.read(&o.events).unwrap();
                    assert_eq!(c.pos[1][0] - c.pos[0][0], 200);
                    assert_eq!(o.wheel, 0);
                }
                assert_eq!(p.gesture.state, State::Scroll);
            }
        }
    }
    #[test]
    fn wider_edge_accepts_slow_start_and_outside_coordinates() {
        for x in [-3, 65, 940, 1002] {
            let mut p = proxy(Mode::VirtualTouchpad);
            p.cfg.edge_controls = true;
            let t = Instant::now();
            p.process(Some(single(x, 500)), t, |_| panic!("edge leaked"))
                .unwrap();
            let mut change = None;
            p.process(
                Some(vec![abs(A::ABS_MT_POSITION_Y, 470)]),
                t + std::time::Duration::from_millis(260),
                |out| {
                    change = out.change;
                    Ok(())
                },
            )
            .unwrap();
            assert!(change.is_some());
        }
    }
    #[test]
    fn smooth_scroll_keeps_pinch_separate() {
        let mut p = proxy(Mode::VirtualTouchpad);
        p.cfg.smooth_scroll = true;
        p.cfg.adaptive_smoothing = true;
        assert_eq!(send(&mut p, start()).len(), 1);
        assert_eq!(send(&mut p, vec![abs(A::ABS_MT_POSITION_X, 580)]).len(), 1);
        assert_eq!(p.gesture.state, State::Pinch);
        assert!(p.deadline().is_none());
    }
    #[test]
    fn scroll_replays_and_click_is_immediate() {
        let mut p = proxy(Mode::VirtualTouchpad);
        let click = vec![key(K::BTN_LEFT, 1)];
        assert_eq!(send(&mut p, click.clone())[0].events, click);
        send(&mut p, start());
        let movement = vec![
            abs(A::ABS_MT_POSITION_Y, 430),
            abs(A::ABS_MT_SLOT, 0),
            abs(A::ABS_MT_POSITION_Y, 430),
        ];
        let f = send(&mut p, movement.clone());
        assert_eq!(p.gesture.state, State::Scroll);
        assert_eq!(f.len(), 2);
        assert_eq!(f[1].events, movement);
    }
    #[test]
    fn short_tap_and_invalid_slot() {
        let mut p = proxy(Mode::VirtualTouchpad);
        send(&mut p, start());
        assert_eq!(
            send(
                &mut p,
                vec![
                    key(K::BTN_TOOL_DOUBLETAP, 0),
                    abs(A::ABS_MT_TRACKING_ID, -1)
                ]
            )
            .len(),
            2
        );
        assert!(p.contacts.read(&[abs(A::ABS_MT_SLOT, 2)]).is_err());
    }
}

#[test]
fn adaptive_response() {
    let small = adaptive_alpha(0.24, 0.15, 0.0125);
    let fast = adaptive_alpha(0.24, 3., 0.0125);
    assert!(small < 0.35 && fast > 0.6 && fast < 1.);
    assert_eq!(fast, adaptive_alpha(0.24, -3., 0.0125));
    let half = adaptive_alpha(0.24, 0.15, 0.00625);
    assert!((1. - (1. - half).powi(2) - small).abs() < 1e-8);
    assert_eq!(adaptive_alpha(1., 5., 0.01), 1.);
}
