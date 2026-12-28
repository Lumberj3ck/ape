//! Turns fingers into what the toolkit expects of a mouse: moving one scrolls, holding it opens
//! menus or selects a word, and going sideways opens what is beside the notes.

use eframe::egui::{Context, Event, Id, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, TouchDeviceId, TouchId, TouchPhase, Ui, Vec2};
use std::time::Duration;

/// How far a finger that stays in place can still move.
const SLOP: f32 = 9.0;
/// Seconds until it counts as held.
const HOLD: f64 = 0.45;
/// Seconds until what is below it lights up. Before, it may be about to scroll.
const REST: f64 = 0.08;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub id: u64,
    pub phase: TouchPhase,
    pub at: Pos2,
}

/// Places that treat fingers differently, as of the last frame.
#[derive(Clone, Default)]
struct Zones {
    /// Moved as with a mouse, such as sliders and the graph.
    direct: Vec<Rect>,
    /// The same, but holding them opens a menu.
    held: Vec<Rect>,
    /// Scrolled sideways.
    wide: Vec<Rect>,
    /// Text in which words can be selected.
    edit: Option<Rect>,
    /// Where going sideways means something.
    swipe: Option<Rect>,
}

fn zones(ctx: &Context, change: impl FnOnce(&mut Zones)) {
    ctx.data_mut(|d| change(d.get_temp_mut_or_default(Id::new("touch zones"))));
}

/// Call before anything is drawn.
pub fn begin(ctx: &Context, swipe: Option<Rect>) {
    zones(ctx, |z| *z = Zones { swipe, ..Default::default() });
}

pub fn direct(ui: &Ui, rect: Rect) {
    zones(ui.ctx(), |z| z.direct.push(rect.intersect(ui.clip_rect())));
}

/// Like `direct`, for what has menus.
pub fn held(ui: &Ui, rect: Rect) {
    zones(ui.ctx(), |z| z.held.push(rect.intersect(ui.clip_rect())));
}

pub fn wide(ui: &Ui, rect: Rect) {
    zones(ui.ctx(), |z| z.wide.push(rect.intersect(ui.clip_rect())));
}

pub fn edit(ctx: &Context, rect: Rect) {
    zones(ctx, |z| z.edit = Some(rect));
}

/// Whether a finger is on something and does not scroll.
pub fn rests(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(Id::new("finger rests"))).unwrap_or(false)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Swipe {
    Left,
    Right,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Up,
    Down { since: f64, stopped: bool },
    Scroll { last: Pos2, time: f64, speed: Vec2 },
    /// The toolkit sees it as a pressed mouse button.
    Direct,
    Swipe { last: Pos2, time: f64, speed: f32 },
    /// A word was selected, and moving on selects more.
    Selecting,
    /// Nothing more comes of it.
    Done,
}

#[derive(Default)]
pub struct Touches {
    state: State,
    /// The finger that counts, and where it came down.
    first: Option<(u64, Pos2)>,
    /// Keeps on scrolling after the finger is gone: how fast, and since when.
    fling: Option<(Vec2, f64)>,
    /// What must wait for the next frame.
    later: Vec<Event>,
    swipe: Option<Swipe>,
}

fn button(at: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton { pos: at, button, pressed, modifiers }
}

/// Scrolls at once. The toolkit spreads steps of 8 points and more over a tenth of a second, which
/// feels as if the page were behind the finger, so they go in smaller ones.
pub fn wheel(delta: Vec2, modifiers: Modifiers) -> impl Iterator<Item = Event> {
    let steps = (delta.length() / 7.5).ceil().max(1.0);
    std::iter::repeat_n(Event::MouseWheel { unit: MouseWheelUnit::Point, delta: delta / steps, phase: TouchPhase::Move, modifiers }, steps as usize)
}

impl Touches {
    /// How far a finger that goes sideways is from where it began.
    pub fn sideways(&self) -> Option<f32> {
        match (&self.state, self.first) {
            (State::Swipe { last, .. }, Some((_, at))) => Some(last.x - at.x),
            _ => None,
        }
    }

    pub fn swiped(&mut self) -> Option<Swipe> {
        self.swipe.take()
    }

    /// Adds what the touches mean to the input of a frame. `more` is whether there are others that
    /// have to wait.
    pub fn apply(&mut self, ctx: &Context, raw: &mut RawInput, touches: &[Touch], more: bool) {
        let now = raw.time.unwrap_or_default();
        let zones: Zones = ctx.data(|d| d.get_temp(Id::new("touch zones"))).unwrap_or_default();
        let (out, modifiers) = (&mut raw.events, &mut raw.modifiers);
        out.append(&mut self.later);
        for t in touches {
            // For gestures with more than one finger.
            out.push(Event::Touch { device_id: TouchDeviceId(0), id: TouchId(t.id), phase: t.phase, pos: t.at, force: None });
            match t.phase {
                TouchPhase::Start if self.first.is_some() => {
                    if !matches!(self.state, State::Direct) {
                        self.state = State::Done;
                    }
                }
                TouchPhase::Start => {
                    self.first = Some((t.id, t.at));
                    out.push(Event::PointerMoved(t.at));
                    let stopped = self.fling.take().is_some_and(|f| f.0.length() > 60.0);
                    self.state = if zones.direct.iter().any(|r| r.contains(t.at)) {
                        out.push(button(t.at, PointerButton::Primary, true, Modifiers::NONE));
                        State::Direct
                    } else {
                        State::Down { since: now, stopped }
                    };
                }
                _ if self.first.is_none_or(|f| f.0 != t.id) => {}
                TouchPhase::Move => self.moved(t.at, now, &zones, modifiers, out),
                TouchPhase::End | TouchPhase::Cancel => {
                    let (_, at) = self.first.take().unwrap();
                    match std::mem::take(&mut self.state) {
                        State::Down { stopped: false, .. } if t.phase == TouchPhase::End => {
                            out.extend([true, false].map(|p| button(at, PointerButton::Primary, p, Modifiers::NONE)));
                            // Gone at once, it would not count as a click.
                            self.later.push(Event::PointerGone);
                        }
                        State::Direct => {
                            out.push(button(t.at, PointerButton::Primary, false, Modifiers::NONE));
                            self.later.push(Event::PointerGone);
                        }
                        // The pointer stays, since what is under it scrolls.
                        State::Scroll { speed, time, .. } if speed.length() > 80.0 && now - time < 0.06 => self.fling = Some((speed, now)),
                        State::Swipe { speed, .. } => {
                            let way = t.at.x - at.x;
                            // One that goes back again at the end means nothing.
                            if way.abs() > 50.0 && speed * way.signum() > -200.0 || way.abs() > 20.0 && speed * way.signum() > 700.0 {
                                self.swipe = Some(if way > 0.0 { Swipe::Right } else { Swipe::Left });
                            }
                            out.push(Event::PointerGone);
                        }
                        _ => out.push(Event::PointerGone),
                    }
                }
            }
        }
        if let (State::Down { since, .. }, Some((_, at))) = (&self.state, self.first) {
            let left = since + HOLD - now;
            if more {
                ctx.request_repaint();
            } else if left > 0.0 {
                ctx.request_repaint_after(Duration::from_secs_f64(left));
            } else if zones.edit.is_some_and(|r| r.contains(at)) {
                // Two clicks select a word.
                for pressed in [true, false, true, false] {
                    out.push(button(at, PointerButton::Primary, pressed, Modifiers::NONE));
                }
                self.state = State::Selecting;
            } else {
                out.extend([true, false].map(|p| button(at, PointerButton::Secondary, p, Modifiers::NONE)));
                self.state = State::Done;
            }
        }
        if let Some((speed, last)) = &mut self.fling {
            let passed = (now - *last).clamp(0.0, 0.1) as f32;
            out.extend(wheel(*speed * passed, Modifiers::NONE));
            (*speed, *last) = (*speed * (-2.4 * passed).exp(), now);
            if speed.length() < 18.0 {
                self.fling = None;
                self.later.push(Event::PointerGone);
            }
            ctx.request_repaint();
        }
        if !self.later.is_empty() {
            ctx.request_repaint();
        }
        let rests = match self.state {
            State::Down { since, stopped: false } => {
                if now - since < REST {
                    ctx.request_repaint_after(Duration::from_secs_f64(REST - (now - since)));
                }
                now - since >= REST
            }
            State::Direct | State::Done => true,
            _ => false,
        };
        ctx.data_mut(|d| d.insert_temp(Id::new("finger rests"), rests));
    }

    fn moved(&mut self, to: Pos2, now: f64, zones: &Zones, modifiers: &mut Modifiers, out: &mut Vec<Event>) {
        let Some((_, at)) = self.first else { return };
        let way = to - at;
        match &mut self.state {
            State::Down { .. } if way.length() > SLOP => {
                let inside = |r: &Rect| r.contains(at);
                let held = zones.held.iter().any(inside);
                self.state = if !held && (way.x.abs() <= way.y.abs() || zones.wide.iter().any(inside)) {
                    out.extend(wheel(way, Modifiers::NONE));
                    State::Scroll { last: to, time: now, speed: Vec2::ZERO }
                } else if !held && zones.swipe.as_ref().is_some_and(inside) {
                    State::Swipe { last: to, time: now, speed: 0.0 }
                } else {
                    out.extend([button(at, PointerButton::Primary, true, Modifiers::NONE), Event::PointerMoved(to)]);
                    State::Direct
                };
            }
            State::Scroll { last, time, speed } => {
                let step = to - *last;
                out.extend(wheel(step, Modifiers::NONE));
                let passed = (now - *time) as f32;
                if passed > 0.0 {
                    *speed = *speed * 0.4 + step / passed.max(0.004) * 0.6;
                    *time = now;
                }
                *last = to;
            }
            State::Swipe { last, time, speed } => {
                let passed = (now - *time) as f32;
                if passed > 0.0 {
                    *speed = *speed * 0.4 + (to.x - last.x) / passed.max(0.004) * 0.6;
                    *time = now;
                }
                *last = to;
            }
            State::Direct => out.push(Event::PointerMoved(to)),
            State::Selecting if way.length() > SLOP => {
                // With Shift, a click leaves the start of the selection where it is.
                *modifiers = Modifiers::SHIFT;
                out.extend([Event::PointerMoved(to), button(to, PointerButton::Primary, true, Modifiers::SHIFT)]);
                self.state = State::Direct;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    struct Finger {
        ctx: Context,
        touches: Touches,
        now: f64,
    }

    impl Finger {
        fn new() -> Finger {
            Finger { ctx: Context::default(), touches: Touches::default(), now: 1.0 }
        }

        /// What the toolkit gets for one frame, without the touches themselves.
        fn frame(&mut self, touch: Option<(TouchPhase, f32, f32)>) -> Vec<Event> {
            self.now += 0.016;
            let mut raw = RawInput { time: Some(self.now), ..Default::default() };
            let touches: Vec<_> = touch.into_iter().map(|(phase, x, y)| Touch { id: 0, phase, at: pos2(x, y) }).collect();
            self.touches.apply(&self.ctx, &mut raw, &touches, false);
            raw.events.retain(|e| !matches!(e, Event::Touch { .. }));
            raw.events
        }
    }

    fn clicks(events: &[Event], which: PointerButton) -> usize {
        events.iter().filter(|e| matches!(e, Event::PointerButton { pressed: true, button, .. } if *button == which)).count()
    }

    fn scrolled(events: &[Event]) -> Vec2 {
        events.iter().map(|e| if let Event::MouseWheel { delta, .. } = e { *delta } else { Vec2::ZERO }).fold(Vec2::ZERO, |a, b| a + b)
    }

    #[test]
    fn taps_and_scrolls_are_told_apart() {
        let mut f = Finger::new();
        assert_eq!(clicks(&f.frame(Some((TouchPhase::Start, 50.0, 50.0))), PointerButton::Primary), 0);
        f.frame(Some((TouchPhase::Move, 52.0, 54.0)));
        assert_eq!(clicks(&f.frame(Some((TouchPhase::End, 52.0, 54.0))), PointerButton::Primary), 1);
        assert_eq!(f.frame(None), [Event::PointerGone]);

        f.frame(Some((TouchPhase::Start, 50.0, 300.0)));
        let mut way = Vec2::ZERO;
        for y in 1..=10 {
            way += scrolled(&f.frame(Some((TouchPhase::Move, 50.0, 300.0 - 12.0 * y as f32))));
        }
        assert!((way.y + 120.0).abs() < 0.1, "{way:?}");
        assert_eq!(clicks(&f.frame(Some((TouchPhase::End, 50.0, 180.0))), PointerButton::Primary), 0);
        // It goes on by itself, slower and slower, until a finger stops it, which is not a click.
        let (first, _, third) = (scrolled(&f.frame(None)).y, f.frame(None), scrolled(&f.frame(None)).y);
        assert!(first < third && third < -5.0, "{first} {third}");
        f.frame(Some((TouchPhase::Start, 50.0, 300.0)));
        assert_eq!(clicks(&f.frame(Some((TouchPhase::End, 50.0, 300.0))), PointerButton::Primary), 0);
        assert_eq!(scrolled(&f.frame(None)), Vec2::ZERO);
    }

    #[test]
    fn holding_and_going_sideways() {
        let mut f = Finger::new();
        let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 800.0));
        let hold = |f: &mut Finger| {
            f.frame(Some((TouchPhase::Start, 50.0, 50.0)));
            (0..40).flat_map(|_| f.frame(None)).collect::<Vec<_>>()
        };
        assert_eq!(clicks(&hold(&mut f), PointerButton::Secondary), 1);
        assert_eq!(clicks(&f.frame(Some((TouchPhase::End, 50.0, 50.0))), PointerButton::Primary), 0);

        // In text, it selects a word, and then more.
        begin(&f.ctx, Some(screen));
        edit(&f.ctx, screen);
        assert_eq!(clicks(&hold(&mut f), PointerButton::Primary), 2);
        let more = f.frame(Some((TouchPhase::Move, 90.0, 50.0)));
        assert!(more.iter().any(|e| matches!(e, Event::PointerButton { pressed: true, modifiers: Modifiers::SHIFT, .. })));
        f.frame(Some((TouchPhase::End, 90.0, 50.0)));

        let swipe = |f: &mut Finger, to: f32| {
            f.frame(Some((TouchPhase::Start, 200.0, 50.0)));
            for part in 1..=5 {
                f.frame(Some((TouchPhase::Move, 200.0 + (to - 200.0) * part as f32 / 5.0, 52.0)));
            }
            f.frame(Some((TouchPhase::End, to, 52.0)));
            f.touches.swiped()
        };
        assert_eq!((swipe(&mut f, 320.0), swipe(&mut f, 80.0), swipe(&mut f, 230.0)), (Some(Swipe::Right), Some(Swipe::Left), None));

        // A slider follows the finger.
        zones(&f.ctx, |z| z.direct.push(screen));
        assert_eq!(clicks(&f.frame(Some((TouchPhase::Start, 200.0, 50.0))), PointerButton::Primary), 1);
        assert!(f.frame(Some((TouchPhase::Move, 260.0, 90.0))).contains(&Event::PointerMoved(pos2(260.0, 90.0))));
        f.frame(Some((TouchPhase::End, 260.0, 90.0)));
        assert_eq!(f.touches.swiped(), None);
    }
}
