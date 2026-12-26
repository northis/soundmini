//! In-app folder picker: a themed directory browser drawn with the same
//! controls as the app.
//!
//! The shell dialogs cannot be trusted here: on this machine a third-party
//! file manager hooks `IFileOpenDialog` (it spins forever inside its own
//! message loop) and `SHBrowseForFolderW` comes up hidden. An owning picker
//! behaves the same everywhere and matches the app theme.

use crate::paint::{Paint, Rect};
use crate::theme::{self, Palette};
use crate::widgets::{self, State, TextCursor};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    LoadCursorW, PostQuitMessage, RegisterClassExW, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, IDC_ARROW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WNDCLASSEXW, WS_CAPTION, WS_POPUP,
    WS_SYSMENU, WS_VISIBLE,
};

const CLASS: windows::core::PCWSTR = windows::core::w!("SoundminiPlayerFolderPicker");
const WINDOW_TITLE: windows::core::PCWSTR = windows::core::w!("Выбор папки");
const W: f32 = 620.0;
const H: f32 = 520.0;
const ROW_H: f32 = 30.0;
const FOOTER_H: f32 = 58.0;

struct Entry {
    name: String,
    path: PathBuf,
    is_drive: bool,
}

struct Picker {
    current: PathBuf,
    entries: Vec<Entry>,
    selected: Option<usize>,
    scroll: f32,
    hover: Option<&'static str>,
    pressed: Option<&'static str>,
    hover_row: Option<usize>,
    paint: Option<Paint>,
    scale: f32,
    dark: bool,
    // rects recomputed on paint
    path_rect: Rect,
    list_rect: Rect,
    up_rect: Rect,
    ok_rect: Rect,
    cancel_rect: Rect,
    path_cursor: TextCursor,
    path_edit: String,
    path_focused: bool,
    path_error: bool,
    answer: Option<PathBuf>,
}

thread_local! {
    static PICKER: RefCell<Option<Rc<RefCell<Picker>>>> = const { RefCell::new(None) };
}

/// Show the modal folder picker at *initial* (a path or empty). Returns the
/// chosen folder or None when cancelled.
pub fn pick_folder(owner: HWND, initial: &str) -> Option<PathBuf> {
    let dark = theme::is_dark(&crate::config::Config::load_default().theme);
    let start = resolve_start(initial);
    let state = Rc::new(RefCell::new(Picker {
        current: start,
        entries: Vec::new(),
        selected: None,
        scroll: 0.0,
        hover: None,
        pressed: None,
        hover_row: None,
        paint: None,
        scale: 1.0,
        dark,
        path_rect: Rect::default(),
        list_rect: Rect::default(),
        up_rect: Rect::default(),
        ok_rect: Rect::default(),
        cancel_rect: Rect::default(),
        path_cursor: TextCursor::new(),
        path_edit: String::new(),
        path_focused: false,
        path_error: false,
        answer: None,
    }));
    state.borrow_mut().reload();
    PICKER.with(|slot| *slot.borrow_mut() = Some(state.clone()));

    let Ok(module) = crate::win::module_handle() else {
        return None;
    };
    unsafe {
        let _ = RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(picker_proc),
            hInstance: module,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        });
    }
    let screen_w =
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(SM_CXSCREEN) };
    let screen_h =
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(SM_CYSCREEN) };
    let dpi_scale = crate::win::dpi_scale(owner);
    // Size is in DIPs; the window is created in physical pixels.
    let (width, height) = (
        ((W * dpi_scale) as i32).min(screen_w),
        ((H * dpi_scale) as i32).min(screen_h),
    );
    let x = ((screen_w - width) / 2).max(0);
    let y = ((screen_h - height) / 2).max(0);
    let hwnd = unsafe {
        match CreateWindowExW(
            Default::default(),
            CLASS,
            WINDOW_TITLE,
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            x,
            y,
            width,
            height,
            owner,
            None,
            module,
            None,
        ) {
            Ok(hwnd) => hwnd,
            Err(_) => return None,
        }
    };
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
        windows::Win32::UI::WindowsAndMessaging::SetTimer(hwnd, 1, 60, None);
    }

    let mut message = windows::Win32::UI::WindowsAndMessaging::MSG::default();
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    PICKER.with(|slot| *slot.borrow_mut() = None);
    let answer = state.borrow().answer.clone();
    answer
}

fn resolve_start(initial: &str) -> PathBuf {
    let trimmed = initial.trim().trim_matches('"');
    let mut candidate = PathBuf::from(trimmed);
    while candidate.parent().is_some() {
        if candidate.is_dir() {
            return candidate;
        }
        candidate = candidate.parent().map(PathBuf::from).unwrap_or_default();
    }
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| PathBuf::from("C:\\"))
}

fn drives() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for letter in b'A'..=b'Z' {
        let path = PathBuf::from(format!("{}:\\", letter as char));
        if path.is_dir() {
            out.push(path);
        }
    }
    out
}

impl Picker {
    fn reload(&mut self) {
        self.entries.clear();
        self.selected = None;
        self.scroll = 0.0;
        if self.current.parent().is_none() {
            // A drive list as the root of the tree.
            for drive in drives() {
                self.entries.push(Entry {
                    name: drive.to_string_lossy().to_string(),
                    path: drive,
                    is_drive: true,
                });
            }
            return;
        }
        if let Ok(read) = std::fs::read_dir(&self.current) {
            let mut dirs: Vec<(String, PathBuf)> = read
                .flatten()
                .filter_map(|entry| {
                    let path = entry.path();
                    let meta = std::fs::metadata(&path).ok()?;
                    if !meta.is_dir() {
                        return None;
                    }
                    let name = entry.file_name().to_string_lossy().to_string();
                    Some((name, path))
                })
                .collect();
            dirs.sort_by_key(|(name, _)| name.to_lowercase());
            for (name, path) in dirs {
                self.entries.push(Entry {
                    name,
                    path,
                    is_drive: false,
                });
            }
        }
    }

    fn can_go_up(&self) -> bool {
        self.current.parent().is_some() && !self.entries.iter().all(|e| e.is_drive)
    }

    fn go_up(&mut self) {
        if self.entries.first().map(|e| e.is_drive).unwrap_or(false) {
            return;
        }
        if let Some(parent) = self.current.parent() {
            self.current = parent.to_path_buf();
            self.reload();
        }
    }

    fn enter(&mut self, index: usize) {
        if let Some(entry) = self.entries.get(index) {
            self.current = entry.path.clone();
            self.reload();
        }
    }

    fn pick_current(&mut self) {
        self.answer = Some(self.current.clone());
        unsafe {
            let hwnd = find_hwnd();
            if let Some(hwnd) = hwnd {
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    /// Apply a typed path: go there when it is a folder, else flag an error.
    fn apply_path_edit(&mut self) -> bool {
        let text = self.path_edit.trim().trim_matches('"').to_string();
        if text.is_empty() {
            self.path_error = true;
            return false;
        }
        let path = PathBuf::from(&text);
        if path.is_dir() {
            self.current = if path.parent().is_none() {
                // Drive root: show the drive list instead of an empty folder.
                path
            } else {
                path
            };
            if self.current.parent().is_none() {
                self.entries.clear();
                for drive in drives() {
                    self.entries.push(Entry {
                        name: drive.to_string_lossy().to_string(),
                        path: drive,
                        is_drive: true,
                    });
                }
                self.selected = None;
                self.scroll = 0.0;
            } else {
                self.reload();
            }
            self.path_error = false;
            self.path_edit = self.current.to_string_lossy().to_string();
            return true;
        }
        self.path_error = true;
        false
    }
}

fn find_hwnd() -> Option<HWND> {
    unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(CLASS, WINDOW_TITLE).ok() }
}

fn lparam_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam.0 & 0xffff) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xffff) as i16 as f32;
    (x, y)
}

fn client_size(hwnd: HWND) -> (u32, u32) {
    let mut rect = Default::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rect);
    }
    (
        (rect.right - rect.left).max(1) as u32,
        (rect.bottom - rect.top).max(1) as u32,
    )
}

fn hit(st: &Picker, mx: f32, my: f32) -> Option<&'static str> {
    if st.path_rect.contains(mx, my) {
        Some("path")
    } else if st.up_rect.contains(mx, my) {
        Some("up")
    } else if st.ok_rect.contains(mx, my) {
        Some("ok")
    } else if st.cancel_rect.contains(mx, my) {
        Some("cancel")
    } else if st.list_rect.contains(mx, my) {
        Some("list")
    } else {
        None
    }
}

fn row_at(st: &Picker, mx: f32, my: f32) -> Option<usize> {
    if !st.list_rect.contains(mx, my) {
        return None;
    }
    let offset = (my - st.list_rect.t + st.scroll) / ROW_H;
    let index = offset.floor() as usize;
    if index < st.entries.len() {
        Some(index)
    } else {
        None
    }
}

extern "system" fn picker_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{
        WM_CHAR, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT, WM_SIZE, WM_TIMER,
    };
    let state = PICKER.with(|slot| slot.borrow().clone());
    let Some(state) = state else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    match msg {
        WM_PAINT => {
            let (w, h) = client_size(hwnd);
            let mut st = state.borrow_mut();
            if st.paint.is_none() {
                st.paint = Paint::new().ok();
            }
            let scale = crate::win::dpi_scale(hwnd);
            let ok = st
                .paint
                .as_mut()
                .map(|paint| paint.ensure_target(hwnd, w, h, 96.0 * scale))
                .unwrap_or(false);
            if !ok {
                return LRESULT(0);
            }
            let palette = if st.dark {
                theme::dark()
            } else {
                theme::light()
            };
            draw(&mut st, &palette, w as f32 / scale, h as f32 / scale, scale);
            if let Some(paint) = st.paint.as_mut() {
                paint.end();
            }
            LRESULT(0)
        }
        WM_SIZE => {
            if let Some(paint) = state.borrow_mut().paint.as_mut() {
                let (w, h) = client_size(hwnd);
                paint.resize(w, h);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = lparam_xy(lparam);
            let mut st = state.borrow_mut();
            let (mx, my) = (x / st.scale, y / st.scale);
            st.hover = hit(&st, mx, my);
            st.hover_row = row_at(&st, mx, my);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lparam_xy(lparam);
            let mut st = state.borrow_mut();
            let (mx, my) = (x / st.scale, y / st.scale);
            st.pressed = hit(&st, mx, my);
            st.path_focused = st.pressed == Some("path");
            if let Some(index) = row_at(&st, mx, my) {
                st.selected = Some(index);
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let (x, y) = lparam_xy(lparam);
            let mut st = state.borrow_mut();
            let (mx, my) = (x / st.scale, y / st.scale);
            if let Some(index) = row_at(&st, mx, my) {
                st.enter(index);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lparam_xy(lparam);
            let mut st = state.borrow_mut();
            let (mx, my) = (x / st.scale, y / st.scale);
            let pressed = st.pressed.take();
            if let Some(id) = pressed {
                if hit(&st, mx, my) == Some(id) {
                    match id {
                        "up" => st.go_up(),
                        "ok" => {
                            if st.path_focused {
                                // While editing the path, OK applies the typed text.
                                if st.apply_path_edit() {
                                    st.path_focused = false;
                                }
                            } else {
                                st.pick_current();
                            }
                        }
                        "cancel" => {
                            drop(st);
                            unsafe {
                                let _ = DestroyWindow(hwnd);
                            }
                        }
                        "list" => {
                            if let Some(index) = row_at(&st, mx, my) {
                                st.selected = Some(index);
                            }
                        }
                        _ => {}
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xffff) as i16 as f32;
            let mut st = state.borrow_mut();
            let content = st.entries.len() as f32 * ROW_H;
            let view = st.list_rect.h();
            let max = (content - view).max(0.0);
            st.scroll = (st.scroll - delta / 120.0 * ROW_H * 2.0).clamp(0.0, max);
            LRESULT(0)
        }
        WM_CHAR => {
            let mut st = state.borrow_mut();
            if st.path_focused {
                if let Some(ch) = char::from_u32(wparam.0 as u32) {
                    let mut text = std::mem::take(&mut st.path_edit);
                    st.path_cursor.insert_char(&mut text, ch);
                    st.path_edit = text;
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let mut st = state.borrow_mut();
            match wparam.0 as u16 {
                0x0D => {
                    if st.path_focused {
                        if st.apply_path_edit() {
                            st.path_focused = false;
                        }
                    } else if let Some(index) = st.selected {
                        st.enter(index);
                    } else {
                        st.pick_current();
                    }
                }
                0x1B => {
                    drop(st);
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                0x26 => {
                    // Up: select the previous row.
                    st.selected = Some(match st.selected {
                        Some(0) => 0,
                        Some(i) => i - 1,
                        None => 0,
                    });
                }
                0x28 => {
                    let last = st.entries.len().saturating_sub(1);
                    st.selected = Some(match st.selected {
                        Some(i) => (i + 1).min(last),
                        None => 0,
                    });
                }
                0x08 => {
                    if st.path_focused {
                        let mut text = std::mem::take(&mut st.path_edit);
                        st.path_cursor.backspace(&mut text, false);
                        st.path_edit = text;
                    } else {
                        st.go_up();
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            LRESULT(1) // HTCLIENT: the whole window is the painted surface
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn draw(st: &mut Picker, p: &Palette, w: f32, h: f32, scale: f32) {
    let Some(paint) = st.paint.as_ref() else {
        return;
    };
    st.scale = scale;
    let _ = w;
    let _ = h;
    paint.begin(w, h, p.bg);
    // Header: title + path field + up button.
    let title_rect = Rect::new(18.0, 10.0, w - 18.0, 34.0);
    paint.text(
        "Выбор папки",
        title_rect,
        15.0,
        DWRITE_FONT_WEIGHT_BOLD,
        p.text,
        windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING,
    );
    let up_w = 38.0;
    let path_rect = Rect::new(18.0, 42.0, w - 18.0 - up_w - 8.0, 74.0);
    let up_rect = Rect::new(path_rect.r + 8.0, path_rect.t, w - 18.0, path_rect.b);
    st.path_rect = path_rect;
    st.up_rect = up_rect;
    // Keep the path field in sync with the current folder while not editing.
    if !st.path_focused {
        st.path_edit = st.current.to_string_lossy().to_string();
        st.path_cursor.clamp_to(&st.path_edit);
    }
    let blink_on = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_millis() % 1060) < 620)
        .unwrap_or(true);
    widgets::text_field(
        paint,
        p,
        path_rect,
        &widgets::FieldState {
            text: &st.path_edit,
            placeholder: "Путь к папке",
            focused: st.path_focused,
            error: st.path_error,
            blink_on,
            font_size: 13.0,
        },
        &mut st.path_cursor,
    );
    let up_state = State::from_flags(
        st.hover == Some("up") && st.can_go_up(),
        st.pressed == Some("up"),
        st.can_go_up(),
    );
    widgets::button(
        paint,
        p,
        up_rect,
        "↑",
        widgets::Variant::Default,
        up_state,
        15.0,
    );

    // Folder list.
    let list_rect = Rect::new(18.0, 84.0, w - 18.0, h - FOOTER_H - 8.0);
    st.list_rect = list_rect;
    paint.fill_round(list_rect, 8.0, p.panel);
    paint.stroke_round(list_rect, 8.0, p.border, 1.0);
    paint.push_clip(list_rect.inset(1.0, 1.0));
    let first = (st.scroll / ROW_H).floor() as usize;
    let visible = (list_rect.h() / ROW_H).ceil() as usize + 2;
    for index in first..(first + visible).min(st.entries.len()) {
        let top = list_rect.t + index as f32 * ROW_H - st.scroll;
        let row = Rect::new(list_rect.l + 4.0, top, list_rect.r - 4.0, top + ROW_H);
        let selected = st.selected == Some(index);
        let hovered = st.hover_row == Some(index);
        if selected {
            paint.fill_round(row, 6.0, p.accent_soft);
        } else if hovered {
            paint.fill_round(row, 6.0, p.panel2);
        }
        let entry = &st.entries[index];
        paint.text(
            &entry.name,
            Rect::new(row.l + 10.0, row.t, row.r - 10.0, row.b),
            13.0,
            if selected {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            },
            if selected { p.accent } else { p.text },
            windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING,
        );
    }
    paint.pop_clip();
    if st.entries.is_empty() {
        paint.text_center(
            "Папок нет",
            Rect::new(
                list_rect.l,
                list_rect.t + 30.0,
                list_rect.r,
                list_rect.t + 60.0,
            ),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );
    }

    // Footer: Cancel + Select.
    let ok_rect = Rect::new(w - 18.0 - 150.0, h - 46.0, w - 18.0, h - 12.0);
    let cancel_rect = Rect::new(
        ok_rect.l - 12.0 - 150.0,
        ok_rect.t,
        ok_rect.l - 12.0,
        ok_rect.b,
    );
    st.ok_rect = ok_rect;
    st.cancel_rect = cancel_rect;
    widgets::button(
        paint,
        p,
        cancel_rect,
        "Отмена",
        widgets::Variant::Default,
        State::from_flags(
            st.hover == Some("cancel"),
            st.pressed == Some("cancel"),
            true,
        ),
        13.0,
    );
    widgets::button(
        paint,
        p,
        ok_rect,
        "Выбрать папку",
        widgets::Variant::Accent,
        State::from_flags(st.hover == Some("ok"), st.pressed == Some("ok"), true),
        13.0,
    );
}
