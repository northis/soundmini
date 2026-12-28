//! The mouse pointer: what it is over, what it holds and what it drags.

use std::time::Instant;

/// A press that follows the pointer until the release.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Drag {
    /// Position (0..1) under the held seek thumb, applied on release.
    Seek(f32),
    Volume,
    /// Where the scroll bar thumb was grabbed, from its top.
    Scroll(f32),
    /// Selects text in the focused field.
    Text,
}

/// Hover and pressed states of all controls come from here, so every control
/// behaves the same way.
pub(super) struct Pointer {
    pub(super) at: (f32, f32),
    pub(super) drag: Option<Drag>,
    /// The control under the pointer, and since when (delays the tooltip).
    over: Option<&'static str>,
    over_since: Instant,
    /// The track row under the pointer.
    row: Option<i64>,
    held: Option<&'static str>,
    held_row: Option<i64>,
    /// Time of the last press in a text field, to detect a double click.
    last_field_press: Option<Instant>,
}

impl Pointer {
    pub(super) fn new() -> Pointer {
        Pointer {
            at: (0.0, 0.0),
            drag: None,
            over: None,
            over_since: Instant::now(),
            row: None,
            held: None,
            held_row: None,
            last_field_press: None,
        }
    }

    pub(super) fn over(&self) -> Option<&'static str> {
        self.over
    }

    /// How long the pointer rests on the control, in milliseconds.
    pub(super) fn rests_ms(&self) -> u128 {
        self.over_since.elapsed().as_millis()
    }

    pub(super) fn held(&self) -> Option<&'static str> {
        self.held
    }

    pub(super) fn is_over_row(&self, track: i64) -> bool {
        self.row == Some(track)
    }

    pub(super) fn holds_row(&self, track: i64) -> bool {
        self.held_row == Some(track)
    }

    pub(super) fn move_over(&mut self, control: Option<&'static str>, row: Option<i64>) {
        if control != self.over {
            self.over_since = Instant::now();
        }
        self.over = control;
        self.row = row;
    }

    pub(super) fn leave(&mut self) {
        self.over = None;
        self.row = None;
    }

    pub(super) fn press(&mut self, control: Option<&'static str>) {
        self.held = control;
    }

    pub(super) fn press_row(&mut self, row: Option<i64>) {
        self.held_row = row;
    }

    /// A press in a text field. True for the second press of a double click.
    pub(super) fn press_field(&mut self) -> bool {
        let last = self.last_field_press.replace(Instant::now());
        let double = last.is_some_and(|at| at.elapsed().as_millis() <= 400);
        self.drag = (!double).then_some(Drag::Text);
        double
    }

    /// End the press and return the control and the row that were held.
    pub(super) fn release(&mut self) -> (Option<&'static str>, Option<i64>) {
        self.drag = None;
        (self.held.take(), self.held_row.take())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Catches: a slider that still follows the pointer after the release.
    #[test]
    fn a_release_ends_the_press_and_the_drag() {
        let mut pointer = Pointer::new();
        pointer.press(Some("tracks"));
        pointer.press_row(Some(7));
        pointer.drag = Some(Drag::Volume);
        assert!(pointer.holds_row(7));
        assert_eq!(pointer.release(), (Some("tracks"), Some(7)));
        assert_eq!((pointer.held(), pointer.drag), (None, None));
        assert_eq!(pointer.release(), (None, None));
    }

    #[test]
    fn the_second_quick_press_in_a_field_is_a_double_click() {
        let mut pointer = Pointer::new();
        assert!(!pointer.press_field());
        assert_eq!(pointer.drag, Some(Drag::Text));
        // It selects a word, and a drag must not change that.
        assert!(pointer.press_field());
        assert_eq!(pointer.drag, None);
    }
}
