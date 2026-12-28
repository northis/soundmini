//! Places of the controls in the current frame, for the pointer and the Tab key.

use crate::paint::Rect;

/// The enabled controls of the current frame. A disabled control is not here,
/// so it takes no pointer, focus or key.
#[derive(Clone, Default)]
pub(super) struct Controls(pub(super) Vec<(&'static str, Rect)>);

impl Controls {
    pub(super) fn insert(&mut self, id: &'static str, rect: Rect) {
        self.0.push((id, rect));
    }
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
    pub(super) fn get(&self, id: &str) -> Option<Rect> {
        self.0.iter().find(|(key, _)| *key == id).map(|(_, r)| *r)
    }
    /// The topmost control at a point.
    pub(super) fn at(&self, x: f32, y: f32) -> Option<&'static str> {
        let hit = self.0.iter().rev().find(|(_, r)| r.contains(x, y));
        hit.map(|(id, _)| *id)
    }
    /// The control after (or before) *id* in the Tab order, wrapping around.
    pub(super) fn next(&self, id: Option<&'static str>, back: bool) -> Option<&'static str> {
        let len = self.0.len();
        if len == 0 {
            return None;
        }
        let at = self.0.iter().position(|(key, _)| Some(*key) == id);
        let index = match (at, back) {
            (Some(i), false) => (i + 1) % len,
            (Some(i), true) => (i + len - 1) % len,
            (None, false) => 0,
            (None, true) => len - 1,
        };
        // The arrow keys scroll the list, so its bar takes no focus.
        match self.0[index].0 {
            "scrollbar" if len > 1 => self.next(Some("scrollbar"), back),
            id => Some(id),
        }
    }
}

pub(super) fn is_field(id: &str) -> bool {
    matches!(id, "install_dir" | "domain_field")
}

/// Text links to GitHub.
pub(super) fn is_link(id: &str) -> bool {
    matches!(
        id,
        "version" | "app_version" | "app_commit" | "server_version" | "server_commit"
    )
}

#[derive(Clone)]
pub(super) struct Layout {
    pub(super) topbar: Rect,
    pub(super) list: Rect,
    pub(super) head: Rect,
    pub(super) player: Rect,
    pub(super) seek: Rect,
    pub(super) volume: Rect,
    /// Enabled controls in drawing order, which is also the Tab order.
    pub(super) buttons: Controls,
    /// Text area of the text field on the screen.
    pub(super) field_text: Rect,
    pub(super) rows: Vec<(i64, Rect)>,
    pub(super) settings: Rect,
    pub(super) playlist_menu: Rect,
    /// Picture and text of the cover view.
    pub(super) preview: Rect,
}

impl Layout {
    fn empty() -> Rect {
        Rect::new(0.0, 0.0, 0.0, 0.0)
    }
    pub(super) fn new() -> Layout {
        Layout {
            topbar: Layout::empty(),
            list: Layout::empty(),
            head: Layout::empty(),
            player: Layout::empty(),
            seek: Layout::empty(),
            volume: Layout::empty(),
            buttons: Controls::default(),
            field_text: Layout::empty(),
            rows: Vec::new(),
            settings: Layout::empty(),
            playlist_menu: Layout::empty(),
            preview: Layout::empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_order_wraps_and_the_topmost_control_gets_the_pointer() {
        let mut controls = Controls::default();
        assert_eq!(controls.next(None, false), None);
        controls.insert("list", Rect::new(0.0, 0.0, 100.0, 100.0));
        controls.insert("button", Rect::new(10.0, 10.0, 20.0, 20.0));
        assert_eq!(controls.at(15.0, 15.0), Some("button"));
        assert_eq!(controls.at(50.0, 50.0), Some("list"));
        assert_eq!(controls.next(Some("button"), false), Some("list"));
        assert_eq!(controls.next(Some("list"), true), Some("button"));
        // The focused control became disabled: start over.
        assert_eq!(controls.next(Some("gone"), false), Some("list"));
    }
}
