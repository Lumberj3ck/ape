//! Keeps keys in the order they were pressed in, however much was typed during a slow frame.

use eframe::egui::{Event, Key};

/// The app handles shortcuts before text, and some keys before others. So each of these gets a frame
/// of its own, after the text that was typed before it.
#[derive(Default)]
pub struct Queue(Vec<Event>);

fn is_key(event: &Event) -> bool {
    matches!(event, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut | Event::Ime(_))
}

/// Whether it does more than to put in a letter or to move.
fn is_special(event: &Event) -> bool {
    match event {
        Event::Key { key, pressed: true, modifiers, .. } => modifiers.command || modifiers.alt || matches!(key, Key::Enter | Key::Tab | Key::Backspace | Key::Escape | Key::PageUp | Key::PageDown | Key::Home),
        Event::Text(t) => matches!(t.as_str(), "]" | "`"),
        Event::Paste(_) | Event::Copy | Event::Cut => true,
        _ => false,
    }
}

impl Queue {
    /// Leaves what one frame can handle. Returns whether there is more.
    pub fn take(&mut self, events: &mut Vec<Event>) -> bool {
        let new = std::mem::take(events);
        let mut waiting = std::mem::take(&mut self.0);
        for event in new {
            if is_key(&event) { waiting.push(event) } else { events.push(event) }
        }
        let (mut typed, mut full) = (false, false);
        let mut waiting = waiting.into_iter();
        for event in waiting.by_ref() {
            // Letting a key go changes nothing.
            let quiet = matches!(event, Event::Key { pressed: false, .. });
            let special = is_special(&event);
            if !quiet && (full || special && typed) {
                self.0.push(event);
                break;
            }
            // A key comes with its letter, and changes nothing itself if it has one.
            typed |= !quiet && !matches!(&event, Event::Key { key, .. } if key.name().len() == 1 && !special);
            full |= special;
            events.push(event);
        }
        self.0.extend(waiting);
        !self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Modifiers;

    #[test]
    fn nothing_overtakes_what_was_typed_before() {
        let key = |key, modifiers, pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        let (none, text) = (Modifiers::NONE, |t: &str| Event::Text(t.into()));
        let all = vec![
            key(Key::A, none, true),
            text("a"),
            key(Key::A, none, false),
            text("b"),
            key(Key::Enter, none, true),
            key(Key::Enter, none, false),
            text("c"),
            key(Key::S, Modifiers::COMMAND, true),
            key(Key::Backspace, none, true),
            key(Key::Backspace, none, true),
            text("d"),
        ];
        let (mut queue, mut events) = (Queue::default(), all.clone());
        events.insert(2, Event::PointerGone);
        let mut frames = Vec::new();
        loop {
            let more = queue.take(&mut events);
            frames.push(std::mem::take(&mut events));
            if !more {
                break;
            }
            // What comes in the meantime is later.
            if frames.len() == 2 {
                events.push(text("e"));
            }
        }
        // The mouse does not wait.
        assert_eq!(frames[0].remove(0), Event::PointerGone);
        let count: Vec<usize> = frames.iter().map(Vec::len).collect();
        assert_eq!(count, [4, 2, 1, 1, 1, 1, 2]);
        let mut said = frames.concat();
        assert_eq!(said.pop(), Some(text("e")));
        assert_eq!(said, all);
    }
}
