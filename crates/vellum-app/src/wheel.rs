//! Turns wheels and touchpads into scrolling as it is elsewhere: a notch goes further than the
//! toolkit's own, and a touchpad is followed at once and rolls on after a push.

use crate::touch::wheel;
use eframe::egui::{Context, Event, MouseWheelUnit, Pos2, RawInput, TouchPhase, Vec2, vec2};

/// Points for a notch of a wheel. The toolkit has 40.
const NOTCH: f32 = 100.0;
/// Points for as much on a touchpad.
const PAD: f32 = 60.0;
/// How fast rolling on ends.
const FRICTION: f32 = 3.5;

#[derive(Default)]
pub struct Wheel {
    /// When a touchpad was last used, and how fast it scrolled then.
    pad: Option<(f64, f32)>,
    /// Rolls on: how fast, since when, and where the pointer was.
    roll: Option<(f32, f64, Option<Pos2>)>,
}

impl Wheel {
    /// Changes the input of a frame. `speed` is 1 unless something else was chosen.
    pub fn apply(&mut self, ctx: &Context, raw: &mut RawInput, speed: f32) {
        ctx.options_mut(|o| {
            // Zooming with a wheel stays as it is.
            (o.input_options.line_scroll_speed, o.input_options.scroll_zoom_speed) = (NOTCH * speed, 0.2 / (NOTCH * speed));
        });
        let now = raw.time.unwrap_or_default();
        let recent = |pad: Option<(f64, f32)>| pad.filter(|p| now - p.0 < 0.2);
        let (mut moved, mut stopped, mut plain) = (Vec2::ZERO, false, true);
        let mut out = Vec::with_capacity(raw.events.len());
        for event in std::mem::take(&mut raw.events) {
            match event {
                Event::MouseWheel { unit, delta, phase, modifiers } => {
                    self.roll = None;
                    // Only touchpads send parts of a notch, and pixels.
                    let parts = delta.x.fract() != 0.0 || delta.y.fract() != 0.0;
                    let step = match unit {
                        MouseWheelUnit::Line if parts || recent(self.pad).is_some() || moved != Vec2::ZERO => delta * PAD * speed,
                        MouseWheelUnit::Point => delta * speed,
                        _ => {
                            out.push(event);
                            continue;
                        }
                    };
                    plain &= modifiers.is_none();
                    // The last event, when the fingers go up, has no way in it.
                    stopped = step == Vec2::ZERO || phase == TouchPhase::End;
                    moved += step;
                    out.extend(wheel(step, modifiers));
                }
                Event::PointerButton { .. } | Event::Key { .. } | Event::Text(_) => {
                    self.roll = None;
                    out.push(event);
                }
                event => out.push(event),
            }
        }
        if moved != Vec2::ZERO {
            // The first step says nothing about the speed.
            let old = recent(self.pad);
            let fast = old.map_or(0.0, |(time, fast)| fast * 0.5 + moved.y / ((now - time) as f32).max(0.004) * 0.5);
            self.pad = Some((now, if plain { fast } else { 0.0 }));
        }
        let pointer = ctx.pointer_latest_pos();
        // Macs roll on by themselves.
        if stopped && !cfg!(target_os = "macos") && let Some((time, fast)) = self.pad.take()
            && now - time < 0.07 && fast.abs() > 150.0
        {
            self.roll = Some((fast.clamp(-8000.0, 8000.0), now, pointer));
        }
        if let Some((fast, last, at)) = &mut self.roll {
            let passed = (now - *last).clamp(0.0, 0.1) as f32;
            out.extend(wheel(vec2(0.0, *fast * passed), Default::default()));
            (*fast, *last) = (*fast * (-FRICTION * passed).exp(), now);
            let away = at.zip(pointer).is_some_and(|(a, b)| a.distance(b) > 40.0);
            if fast.abs() < 20.0 || away {
                self.roll = None;
            }
            ctx.request_repaint();
        }
        raw.events = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{self, Modifiers};

    /// Scrolls a long page and says where it is after each frame.
    fn page(frames: &[Vec<(MouseWheelUnit, f32)>]) -> Vec<f32> {
        let (ctx, mut wheel, mut time) = (Context::default(), Wheel::default(), 1.0);
        let mut at = Vec::new();
        let before = vec![vec![], vec![]];
        for (i, events) in before.iter().chain(frames).enumerate() {
            time += 0.016;
            let screen_rect = Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0)));
            let mut raw = RawInput { time: Some(time), screen_rect, ..Default::default() };
            if i == 0 {
                raw.events.push(Event::PointerMoved(Pos2::new(200.0, 200.0)));
            }
            raw.events.extend(events.iter().map(|&(unit, y)| Event::MouseWheel { unit, delta: vec2(0.0, y), phase: TouchPhase::Move, modifiers: Modifiers::NONE }));
            wheel.apply(&ctx, &mut raw, 1.0);
            let mut offset = 0.0;
            let _ = ctx.run_ui(raw, |ui| {
                offset = egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| ui.allocate_space(vec2(100.0, 20000.0))).state.offset.y;
            });
            at.push(offset);
        }
        at.split_off(before.len())
    }

    #[test]
    fn a_notch_goes_far_enough() {
        let mut frames = vec![vec![(MouseWheelUnit::Line, -1.0)]];
        frames.resize(30, vec![]);
        let at = page(&frames);
        assert!((at[29] - NOTCH).abs() < 1.0 && at[0] < NOTCH * 0.6, "{at:?}");
    }

    #[test]
    fn a_touchpad_is_followed_and_rolls_on() {
        let pad = |y: f32| vec![(MouseWheelUnit::Line, y)];
        // At once, however fast.
        let mut frames = vec![pad(-0.55); 6];
        let at = page(&[frames.clone(), vec![vec![]; 3]].concat());
        assert!((at[5] - 6.0 * 0.55 * PAD).abs() < 1.0 && at[8] == at[5], "{at:?}");
        // With the fingers up, it rolls on and ends by itself.
        frames.push(pad(0.0));
        frames.resize(200, vec![]);
        let at = page(&frames);
        assert!(at[20] > at[6] + 200.0 && at[199] == at[198] && at[199] < 1500.0, "{at:?}");
        // Slow at the end, it stays where it is.
        let at = page(&[vec![pad(-0.55); 3], vec![pad(-0.01); 8], vec![pad(0.0)], vec![vec![]; 20]].concat());
        assert_eq!(at[31], at[11], "{at:?}");
        // Another notch stops it.
        frames[12] = vec![(MouseWheelUnit::Line, 1.0)];
        let at = page(&frames);
        assert_eq!(at[199], at[60], "{at:?}");
    }
}
