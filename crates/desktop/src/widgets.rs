//! Interactive controls: buttons with states, checkboxes, text fields.
//! All state and hit-testing live in the same place so the visuals and the
//! click/keyboard handling cannot drift apart.

use crate::paint::{Color, Paint, Rect};
use crate::theme::Palette;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING,
};

/// Pointer state for a control, computed from hover + pressed flags.
#[derive(Clone, Copy, PartialEq)]
pub enum State {
    Normal,
    Hover,
    Pressed,
    Disabled,
}

impl State {
    pub fn from_flags(hovered: bool, pressed: bool, enabled: bool) -> State {
        if !enabled {
            State::Disabled
        } else if pressed {
            State::Pressed
        } else if hovered {
            State::Hover
        } else {
            State::Normal
        }
    }
}

/// Button variants in the design system.
#[derive(Clone, Copy, PartialEq)]
pub enum Variant {
    /// Filled with the accent colour (primary action).
    Accent,
    /// The round accent button (play/pause).
    AccentRound,
    /// Bordered, neutral surface (secondary action).
    Default,
    /// Bordered surface of a toggle that is on.
    Selected,
    /// Bordered surface with a warning label (log out).
    Danger,
    /// No surface until the pointer is over it (icon buttons on a bar).
    Ghost,
    /// A ghost toggle that is on.
    GhostSelected,
}

/// Glyphs of the system icon font.
pub mod icon {
    pub const PLAY: &str = "\u{E768}";
    pub const PAUSE: &str = "\u{E769}";
    pub const PREVIOUS: &str = "\u{E892}";
    pub const NEXT: &str = "\u{E893}";
    pub const REPEAT_ALL: &str = "\u{E8EE}";
    pub const REPEAT_ONE: &str = "\u{E8ED}";
    pub const SHUFFLE: &str = "\u{E8B1}";
    pub const VOLUME: &str = "\u{E767}";
    pub const MUTE: &str = "\u{E74F}";
    pub const REFRESH: &str = "\u{E72C}";
    /// Two lines that merge into an arrow; drawn turned to the right.
    pub const SYNC: &str = "\u{EA3C}";
    pub const NOTE: &str = "\u{E8D6}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const SUN: &str = "\u{E706}";
    pub const MOON: &str = "\u{E708}";
    pub const CLOSE: &str = "\u{E711}";
    pub const CHEVRON_DOWN: &str = "\u{E70D}";
    pub const UP: &str = "\u{E74A}";
    pub const DOWN: &str = "\u{E74B}";
}

fn is_icon(label: &str) -> bool {
    label
        .chars()
        .next()
        .is_some_and(|c| ('\u{E000}'..='\u{F8FF}').contains(&c))
}

/// Draw a button and return the state it was drawn in.
pub fn button(
    paint: &Paint,
    palette: &Palette,
    rect: Rect,
    label: &str,
    variant: Variant,
    state: State,
    font_size: f32,
) {
    let accent = matches!(variant, Variant::Accent | Variant::AccentRound);
    let radius = if variant == Variant::AccentRound {
        rect.h() / 2.0
    } else {
        8.0
    };
    let selected = matches!(variant, Variant::Selected | Variant::GhostSelected);
    let ghost = matches!(variant, Variant::Ghost | Variant::GhostSelected);
    let fill = match (accent, state) {
        (true, State::Disabled) => palette.track,
        (true, State::Hover) => lighten(palette.accent, 0.12),
        (true, State::Pressed) => darken(palette.accent, 0.12),
        (true, State::Normal) => palette.accent,
        (false, State::Hover) => palette.border_soft,
        (false, State::Pressed) => palette.border,
        (false, _) if ghost => palette.panel2.with_alpha(0.0),
        (false, State::Normal) if selected => palette.accent_soft,
        (false, _) => palette.panel2,
    };
    let text = match state {
        State::Disabled if accent => palette.muted,
        State::Disabled => palette.muted.with_alpha(0.5),
        _ if accent => palette.on_accent,
        _ if selected => palette.accent,
        _ if variant == Variant::Danger => palette.danger,
        _ => palette.text,
    };
    paint.fill_round(rect, radius, fill);
    if !accent && !ghost {
        let border = match state {
            State::Disabled => palette.border_soft,
            _ if selected => palette.accent,
            _ => palette.border,
        };
        paint.stroke_round(rect, radius, border, 1.0);
    }
    if label == icon::SYNC {
        paint.icon_turned(label, rect, font_size, text);
        return;
    }
    if is_icon(label) {
        paint.icon(label, rect, font_size, text);
        return;
    }
    let weight = if accent || selected {
        DWRITE_FONT_WEIGHT_SEMI_BOLD
    } else {
        DWRITE_FONT_WEIGHT_NORMAL
    };
    paint.text_center(label, rect, font_size, weight, text);
}

/// Width of a button that fits any of *labels* (translations differ in length),
/// but not less than *min*.
pub fn button_width(paint: &Paint, labels: &[&str], font_size: f32, min: f32) -> f32 {
    let widths = labels
        .iter()
        .map(|label| paint.measure_text(label, font_size, DWRITE_FONT_WEIGHT_SEMI_BOLD) + 32.0);
    widths.fold(min, f32::max).ceil()
}

/// Draw a horizontal slider filled to *ratio* (0..1), over a pale fill to *loaded*.
pub fn slider(paint: &Paint, palette: &Palette, rect: Rect, ratio: f32, loaded: f32, state: State) {
    let (half, thumb) = match state {
        State::Disabled => (2.0, 0.0),
        State::Normal => (2.0, 6.0),
        State::Hover => (3.0, 7.0),
        State::Pressed => (3.0, 8.0),
    };
    let mid = (rect.t + rect.b) / 2.0;
    paint.fill_round(
        Rect::new(rect.l, mid - half, rect.r, mid + half),
        half,
        palette.track,
    );
    if state == State::Disabled {
        return;
    }
    if loaded > 0.0 {
        let end = rect.l + rect.w() * loaded.min(1.0);
        let pale = Color::lerp(palette.track, palette.accent, 0.35);
        paint.fill_round(Rect::new(rect.l, mid - half, end, mid + half), half, pale);
    }
    let x = rect.l + rect.w() * ratio.clamp(0.0, 1.0);
    let color = if state == State::Pressed {
        darken(palette.accent, 0.12)
    } else {
        palette.accent
    };
    paint.fill_round(Rect::new(rect.l, mid - half, x, mid + half), half, color);
    paint.circle(x, mid, thumb, color);
}

impl Rect {
    pub fn offset(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.l + dx, self.t + dy, self.r + dx, self.b + dy)
    }
}

/// A themed checkbox: rounded box, accent fill when checked, tick glyph.
pub fn checkbox(paint: &Paint, palette: &Palette, rect: Rect, checked: bool, state: State) -> Rect {
    let size = 18.0_f32.min(rect.h());
    let box_rect = Rect::new(
        rect.l,
        rect.t + (rect.h() - size) / 2.0,
        rect.l + size,
        rect.t + (rect.h() + size) / 2.0,
    );
    let radius = 5.0;
    match state {
        State::Disabled => {
            paint.fill_round(box_rect, radius, palette.panel2);
            paint.stroke_round(box_rect, radius, palette.border_soft, 1.0);
        }
        State::Hover | State::Pressed => {
            if checked {
                let fill = if matches!(state, State::Pressed) {
                    darken(palette.accent, 0.1)
                } else {
                    lighten(palette.accent, 0.1)
                };
                paint.fill_round(box_rect, radius, fill);
                paint.stroke_round(box_rect, radius, fill, 1.0);
            } else {
                paint.fill_round(box_rect, radius, palette.panel2);
                paint.stroke_round(box_rect, radius, palette.accent, 1.5);
            }
        }
        State::Normal => {
            if checked {
                paint.fill_round(box_rect, radius, palette.accent);
                paint.stroke_round(box_rect, radius, palette.accent, 1.0);
            } else {
                paint.fill_round(box_rect, radius, palette.panel2);
                paint.stroke_round(box_rect, radius, palette.border, 1.0);
            }
        }
    }
    if checked {
        let tick = if matches!(state, State::Disabled) {
            palette.muted
        } else {
            palette.on_accent
        };
        paint.text_center("✓", box_rect, 13.0, DWRITE_FONT_WEIGHT_BOLD, tick);
    }
    box_rect
}

fn lighten(color: Color, amount: f32) -> Color {
    Color::lerp(color, Color(1.0, 1.0, 1.0, color.3), amount)
}

fn darken(color: Color, amount: f32) -> Color {
    Color::lerp(color, Color(0.0, 0.0, 0.0, color.3), amount)
}

// ---------------- text field ----------------

/// Caret + selection model for one single-line text field. Positions are char
/// indices (not bytes) so multi-byte characters stay intact.
#[derive(Default, Clone)]
pub struct TextCursor {
    pos: usize,
    anchor: Option<usize>,
    /// Horizontal scroll (scrolls with the caret when the text overflows).
    pub scroll_x: f32,
}

impl TextCursor {
    pub fn new() -> TextCursor {
        TextCursor::default()
    }
    pub fn selection(&self, text: &str) -> Option<(usize, usize)> {
        let anchor = self.anchor?;
        let len = text.chars().count();
        let (a, b) = (anchor.min(len), self.pos.min(len));
        if a == b {
            None
        } else {
            Some((a.min(b), a.max(b)))
        }
    }
    fn byte_index(text: &str, char_index: usize) -> usize {
        text.char_indices()
            .nth(char_index)
            .map(|(byte, _)| byte)
            .unwrap_or(text.len())
    }
    fn clamp(&mut self, text: &str) {
        let len = text.chars().count();
        self.pos = self.pos.min(len);
        if let Some(anchor) = self.anchor {
            self.anchor = Some(anchor.min(len));
        }
    }
    /// Place the caret at the nearest character boundary to a click at *rel_x*
    /// (already offset by the field's inner padding and the current scroll).
    pub fn set_from_click(
        &mut self,
        paint: &Paint,
        text: &str,
        font_size: f32,
        weight: DWRITE_FONT_WEIGHT,
        rel_x: f32,
    ) {
        let mut best = 0usize;
        let mut best_distance = f32::MAX;
        let total = text.chars().count();
        for index in 0..=total {
            let prefix: String = text.chars().take(index).collect();
            let width = paint.measure_text(&prefix, font_size, weight);
            let distance = (width - rel_x).abs();
            if distance < best_distance {
                best_distance = distance;
                best = index;
            }
        }
        self.pos = best;
    }
    pub fn select_all(&mut self, text: &str) {
        self.anchor = Some(0);
        self.pos = text.chars().count();
    }
    /// Start a mouse selection at the current caret (anchor = caret).
    pub fn begin_selection(&mut self) {
        self.anchor = Some(self.pos);
    }
    /// Move the caret while dragging: the anchor stays where the drag began.
    pub fn drag_to(
        &mut self,
        paint: &Paint,
        text: &str,
        font_size: f32,
        weight: DWRITE_FONT_WEIGHT,
        rel_x: f32,
    ) {
        if self.anchor.is_none() {
            self.anchor = Some(self.pos);
        }
        let anchor = self.anchor;
        self.set_from_click(paint, text, font_size, weight, rel_x);
        self.anchor = anchor;
    }
    /// Select the whole word (or the separator run) under *char_index*; used by
    /// double-click. Returns the selected range.
    pub fn select_word_at(&mut self, text: &str, char_index: usize) {
        let chars: Vec<char> = text.chars().collect();
        if chars.is_empty() {
            return;
        }
        let index = char_index.min(chars.len().saturating_sub(1));
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let target = is_word(chars[index]);
        let mut start = index;
        while start > 0 && is_word(chars[start - 1]) == target {
            start -= 1;
        }
        let mut end = index + 1;
        while end < chars.len() && is_word(chars[end]) == target {
            end += 1;
        }
        self.anchor = Some(start);
        self.pos = end;
    }
    /// Character index from a pixel offset inside the field (same mapping as a
    /// click).
    pub fn index_from_x(
        &self,
        paint: &Paint,
        text: &str,
        font_size: f32,
        weight: DWRITE_FONT_WEIGHT,
        rel_x: f32,
    ) -> usize {
        let mut best = 0usize;
        let mut best_distance = f32::MAX;
        let total = text.chars().count();
        for index in 0..=total {
            let prefix: String = text.chars().take(index).collect();
            let width = paint.measure_text(&prefix, font_size, weight);
            let distance = (width - rel_x).abs();
            if distance < best_distance {
                best_distance = distance;
                best = index;
            }
        }
        best
    }
    /// Handle a printable character (or '\t'-less control chars are ignored).
    pub fn insert_char(&mut self, text: &mut String, ch: char) {
        if ch.is_control() {
            return;
        }
        self.delete_selection(text);
        let byte = Self::byte_index(text, self.pos);
        text.insert(byte, ch);
        self.pos += 1;
        self.anchor = None;
    }
    pub fn insert_str(&mut self, text: &mut String, input: &str) {
        let cleaned: String = input.chars().filter(|c| !c.is_control()).collect();
        if cleaned.is_empty() {
            return;
        }
        self.delete_selection(text);
        let byte = Self::byte_index(text, self.pos);
        text.insert_str(byte, &cleaned);
        self.pos += cleaned.chars().count();
        self.anchor = None;
    }
    pub fn delete_selection(&mut self, text: &mut String) -> bool {
        let Some((start, end)) = self.selection(text) else {
            return false;
        };
        let (a, b) = (Self::byte_index(text, start), Self::byte_index(text, end));
        text.replace_range(a..b, "");
        self.pos = start;
        self.anchor = None;
        true
    }
    /// Backspace: deletes the selection or the character before the caret.
    pub fn backspace(&mut self, text: &mut String, ctrl: bool) -> bool {
        if self.delete_selection(text) {
            return true;
        }
        // A click leaves an empty selection behind; do not let it grow here.
        self.anchor = None;
        if self.pos == 0 {
            return false;
        }
        if ctrl {
            // Ctrl+Backspace: drop the word before the caret.
            let mut start = self.pos;
            while start > 0 && text.chars().nth(start - 1) == Some(' ') {
                start -= 1;
            }
            while start > 0 && text.chars().nth(start - 1) != Some(' ') {
                start -= 1;
            }
            let b = Self::byte_index(text, self.pos);
            let a = Self::byte_index(text, start);
            text.replace_range(a..b, "");
            self.pos = start;
            return true;
        }
        let byte = Self::byte_index(text, self.pos);
        let prev = text[..byte]
            .chars()
            .next_back()
            .map(|c| c.len_utf8())
            .unwrap_or(1);
        text.replace_range(byte - prev..byte, "");
        self.pos -= 1;
        true
    }
    pub fn delete_forward(&mut self, text: &mut String) -> bool {
        if self.delete_selection(text) {
            return true;
        }
        self.anchor = None;
        let len = text.chars().count();
        if self.pos >= len {
            return false;
        }
        let b = Self::byte_index(text, self.pos);
        let next = text[b..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        text.replace_range(b..b + next, "");
        true
    }
    pub fn move_left(&mut self, text: &str, shift: bool, ctrl: bool) {
        let target = match self.selection(text) {
            Some((start, _)) if !shift && !ctrl => start,
            _ if ctrl => Self::word_start_before(text, self.pos),
            _ => self.pos.saturating_sub(1),
        };
        self.move_to(target, shift);
    }
    pub fn move_right(&mut self, text: &str, shift: bool, ctrl: bool) {
        let target = match self.selection(text) {
            Some((_, end)) if !shift && !ctrl => end,
            _ if ctrl => Self::word_start_after(text, self.pos),
            _ => (self.pos + 1).min(text.chars().count()),
        };
        self.move_to(target, shift);
    }
    fn word_start_before(text: &str, pos: usize) -> usize {
        let chars: Vec<char> = text.chars().collect();
        let mut at = pos.min(chars.len());
        while at > 0 && !chars[at - 1].is_alphanumeric() {
            at -= 1;
        }
        while at > 0 && chars[at - 1].is_alphanumeric() {
            at -= 1;
        }
        at
    }
    fn word_start_after(text: &str, pos: usize) -> usize {
        let chars: Vec<char> = text.chars().collect();
        let mut at = pos.min(chars.len());
        while at < chars.len() && chars[at].is_alphanumeric() {
            at += 1;
        }
        while at < chars.len() && !chars[at].is_alphanumeric() {
            at += 1;
        }
        at
    }
    pub fn move_home(&mut self, shift: bool) {
        self.move_to(0, shift);
    }
    pub fn move_end(&mut self, text: &str, shift: bool) {
        self.move_to(text.chars().count(), shift);
    }
    fn move_to(&mut self, target: usize, shift: bool) {
        if shift {
            if self.anchor.is_none() {
                self.anchor = Some(self.pos);
            }
        } else {
            self.anchor = None;
        }
        self.pos = target;
    }
    pub fn clamp_to(&mut self, text: &str) {
        self.clamp(text);
    }
}

/// Draw a single-line text field with caret, selection and placeholder.
/// `focused` controls the accent border and caret; returns the text rect so
/// mouse clicks can be mapped to a character index.
pub struct FieldState<'a> {
    pub text: &'a str,
    pub placeholder: &'a str,
    pub focused: bool,
    pub hovered: bool,
    pub error: bool,
    pub blink_on: bool,
    pub font_size: f32,
}

pub fn text_field(
    paint: &Paint,
    palette: &Palette,
    rect: Rect,
    state: &FieldState<'_>,
    cursor: &mut TextCursor,
) -> Rect {
    let FieldState {
        text,
        placeholder,
        focused,
        hovered,
        error,
        blink_on,
        font_size,
    } = state;
    let (focused, error, blink_on, font_size) = (*focused, *error, *blink_on, *font_size);
    let radius = 8.0;
    let (fill, border, border_width) = if error {
        (palette.panel2, palette.danger, 1.5)
    } else if focused {
        (palette.panel2, palette.accent, 1.5)
    } else if *hovered {
        (palette.panel2, palette.muted, 1.0)
    } else {
        (palette.panel2, palette.border, 1.0)
    };
    paint.fill_round(rect, radius, fill);
    paint.stroke_round(rect, radius, border, border_width);

    let padding = 12.0;
    let text_rect = Rect::new(rect.l + padding, rect.t, rect.r - padding, rect.b);
    let weight = DWRITE_FONT_WEIGHT_NORMAL;

    // Scroll so the caret stays visible when the text is wider than the field.
    let caret_at = if focused {
        let caret_index = cursor.pos.min(text.chars().count());
        let prefix: String = text.chars().take(caret_index).collect();
        paint.measure_text(&prefix, font_size, weight)
    } else {
        0.0
    };
    let usable = (text_rect.w() - 2.0).max(1.0);
    let scroll_x = if focused {
        // Move the view only when the caret leaves it.
        let longest = (paint.measure_text(text, font_size, weight) - usable).max(0.0);
        cursor
            .scroll_x
            .clamp((caret_at - usable).max(0.0), caret_at)
            .min(longest)
    } else {
        0.0
    };
    cursor.scroll_x = scroll_x;
    let mut draw_rect = text_rect.offset(-scroll_x, 0.0);
    if focused {
        // Clipped by the field, not shortened with an ellipsis.
        draw_rect.r = draw_rect.l + 10_000.0;
    }

    paint.push_clip(text_rect);
    if focused {
        if let Some((start, end)) = cursor.selection(text) {
            let prefix_to = |index: usize| -> String { text.chars().take(index).collect() };
            let x0 =
                text_rect.l + paint.measure_text(&prefix_to(start), font_size, weight) - scroll_x;
            let x1 =
                text_rect.l + paint.measure_text(&prefix_to(end), font_size, weight) - scroll_x;
            if x1 > x0 {
                paint.fill_round(
                    Rect::new(x0, text_rect.t + 8.0, x1.max(x0 + 2.0), text_rect.b - 8.0),
                    3.0,
                    palette.accent_soft.with_alpha(0.45),
                );
            }
        }
    }
    if text.is_empty() && !placeholder.is_empty() {
        paint.text(
            placeholder,
            draw_rect,
            font_size,
            weight,
            palette.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
    } else if !text.is_empty() {
        paint.text(
            text,
            draw_rect,
            font_size,
            weight,
            palette.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
    }
    if focused && (blink_on || cursor.selection(text).is_some()) {
        let caret_x = text_rect.l + caret_at - scroll_x;
        paint.fill_rect(
            Rect::new(
                caret_x - 0.8,
                text_rect.t + 8.0,
                caret_x + 0.8,
                text_rect.b - 8.0,
            ),
            palette.text,
        );
    }
    paint.pop_clip();
    text_rect
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pos: usize) -> TextCursor {
        TextCursor {
            pos,
            anchor: Some(pos), // the state after a mouse click
            scroll_x: 0.0,
        }
    }

    #[test]
    fn deleting_after_a_click_does_not_select_text() {
        let mut text = "abcd".to_string();
        let mut cursor = at(4);
        cursor.backspace(&mut text, false);
        cursor.backspace(&mut text, false);
        assert_eq!((text.as_str(), cursor.selection(&text)), ("ab", None));
        let mut cursor = at(0);
        cursor.delete_forward(&mut text);
        assert_eq!((text.as_str(), cursor.selection(&text)), ("b", None));
    }

    #[test]
    fn shift_arrows_keep_extending_and_plain_arrows_collapse() {
        let text = "sound.example.com";
        let mut cursor = at(5);
        cursor.move_left(text, true, false);
        cursor.move_left(text, true, false);
        assert_eq!(cursor.selection(text), Some((3, 5)));
        cursor.move_right(text, false, false);
        assert_eq!((cursor.pos, cursor.selection(text)), (5, None));
        cursor.move_right(text, false, true);
        assert_eq!(cursor.pos, 6);
        cursor.move_left(text, true, true);
        assert_eq!(cursor.selection(text), Some((0, 6)));
        // A selection made backwards must be safe to delete.
        let mut text = text.to_string();
        assert!(cursor.delete_selection(&mut text));
        assert_eq!(text, "example.com");
    }
}
