//! A themed modal confirm dialog drawn with the same Direct2D controls as the
//! app (no Win32 MessageBox: its chrome and font ignore the app theme and look
//! out of place next to a dark UI).

use crate::paint::{Paint, Rect};
use crate::theme::{self, Palette};
use crate::widgets::{self, State};
use std::cell::RefCell;
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_BOLD;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    LoadCursorW, PostQuitMessage, RegisterClassExW, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, HTCAPTION, IDC_ARROW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WNDCLASSEXW, WS_POPUP,
};

const CLASS: windows::core::PCWSTR = windows::core::w!("SoundminiPlayerDialog");
/// Least width; longer buttons make the dialog wider.
const DIALOG_W: f32 = 460.0;
const MESSAGE_TOP: f32 = 52.0;
const PAD: f32 = 24.0;
const BUTTON_H: f32 = 36.0;
const BUTTON_GAP: f32 = 12.0;
const BUTTON_FONT: f32 = 13.0;

/// Answer of a themed confirm dialog.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Answer {
    Primary,
    Secondary,
    /// Closed without a choice (Esc or the close button).
    Closed,
}

struct DialogState {
    title: String,
    message: String,
    primary: String,
    secondary: String,
    /// An info dialog has only the primary button.
    info_only: bool,
    /// Both buttons act, so closing is separate: it has its own button.
    closable: bool,
    answer: Option<Answer>,
    hover: Option<&'static str>,
    pressed: Option<&'static str>,
    /// The button Enter and Space press; Tab and the arrows move it.
    focus: &'static str,
    /// Draw the focus ring (only after keyboard use).
    focus_visible: bool,
    paint: Option<Paint>,
    scale: f32,
    /// The system rounds the corners and draws the border.
    rounded: bool,
    primary_rect: Rect,
    secondary_rect: Rect,
    close_rect: Rect,
    dark: bool,
}

thread_local! {
    static DIALOG: RefCell<Option<Rc<RefCell<DialogState>>>> = const { RefCell::new(None) };
}

/// Show a modal two-button dialog in the app's theme and return the answer.
/// The question is about deleting, so `secondary` is the default (Enter).
pub fn confirm(
    owner: Option<HWND>,
    title: &str,
    message: &str,
    primary: &str,
    secondary: &str,
) -> Answer {
    show(owner, title, message, primary, secondary, false, false)
}

/// Show a modal dialog with two actions and a close button. `primary` is the
/// default (Enter); Esc closes it without a choice.
pub fn choose(title: &str, message: &str, primary: &str, secondary: &str) -> Answer {
    show(None, title, message, primary, secondary, false, true)
}

/// Show a modal one-button notice in the app's theme.
pub fn info(owner: Option<HWND>, title: &str, message: &str, primary: &str) -> Answer {
    show(owner, title, message, primary, "", true, false)
}

fn show(
    owner: Option<HWND>,
    title: &str,
    message: &str,
    primary: &str,
    secondary: &str,
    info_only: bool,
    closable: bool,
) -> Answer {
    let dark = theme::is_dark(&crate::config::Config::load_default().theme);
    let state = Rc::new(RefCell::new(DialogState {
        title: title.to_string(),
        message: message.to_string(),
        primary: primary.to_string(),
        secondary: secondary.to_string(),
        info_only,
        closable,
        answer: None,
        hover: None,
        pressed: None,
        // A `confirm` question is about deleting: Enter must not delete.
        focus: if info_only || closable {
            "primary"
        } else {
            "secondary"
        },
        focus_visible: !info_only,
        paint: None,
        scale: 1.0,
        rounded: false,
        primary_rect: Rect::default(),
        secondary_rect: Rect::default(),
        close_rect: Rect::default(),
        dark,
    }));
    DIALOG.with(|slot| *slot.borrow_mut() = Some(state.clone()));

    let Ok(module) = crate::win::module_handle() else {
        return Answer::Closed;
    };
    unsafe {
        let _ = RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(dialog_proc),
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
    let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } as f32 / 96.0;
    let paint = Paint::new().ok();
    let (w, h) = paint.as_ref().map_or((DIALOG_W, 180.0), |paint| {
        let (primary, secondary) = button_widths(paint, &state.borrow());
        let w = DIALOG_W.max(PAD * 2.0 + primary + BUTTON_GAP + secondary);
        let message_h = paint.wrapped_height(message, w - PAD * 2.0, 13.0);
        (w, MESSAGE_TOP + message_h.ceil() + PAD + BUTTON_H + 18.0)
    });
    state.borrow_mut().paint = paint;
    let w = (w * scale).ceil() as i32;
    let h = (h * scale).ceil() as i32;
    let x = ((screen_w - w) / 2).max(0);
    let y = ((screen_h - h) / 2).max(0);
    let title_wide = wide(title);
    let hwnd = unsafe {
        match CreateWindowExW(
            Default::default(),
            CLASS,
            windows::core::PCWSTR(title_wide.as_ptr()),
            WS_POPUP,
            x,
            y,
            w,
            h,
            owner.unwrap_or_default(),
            None,
            module,
            None,
        ) {
            Ok(hwnd) => hwnd,
            Err(_) => return Answer::Closed,
        }
    };
    // Before the window shows: the taskbar button takes the icon from it.
    crate::win::set_window_icon(hwnd);
    state.borrow_mut().rounded = crate::win::round_corners(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        // A popup has no system caption; the window can still be dragged with
        // the HTCAPTION result and the taskbar shows its title.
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
    DIALOG.with(|slot| *slot.borrow_mut() = None);
    let answer = state.borrow().answer;
    answer.unwrap_or(Answer::Closed)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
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

extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{
        WM_CHAR, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST,
        WM_NCMOUSEMOVE, WM_PAINT, WM_TIMER,
    };
    let state = DIALOG.with(|slot| slot.borrow().clone());
    let Some(state) = state else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    match msg {
        WM_PAINT => {
            // Without this WM_PAINT repeats at once and starves the timer.
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::ValidateRect(hwnd, None);
            }
            let (w, h) = client_size(hwnd);
            let mut st = state.borrow_mut();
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
            st.hover = hit_button(&st, mx, my);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lparam_xy(lparam);
            let mut st = state.borrow_mut();
            let (mx, my) = (x / st.scale, y / st.scale);
            st.pressed = hit_button(&st, mx, my);
            st.focus_visible = false;
            drop(st);
            unsafe {
                windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lparam_xy(lparam);
            let mut st = state.borrow_mut();
            let (mx, my) = (x / st.scale, y / st.scale);
            let pressed = st.pressed.take();
            unsafe {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
            }
            if let Some(id) = pressed {
                if hit_button(&st, mx, my) == Some(id) {
                    st.answer = Some(match id {
                        "primary" => Answer::Primary,
                        "secondary" => Answer::Secondary,
                        _ => Answer::Closed,
                    });
                    drop(st);
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            match wparam.0 as u16 {
                // Enter, Space.
                0x0D | 0x20 => {
                    let mut st = state.borrow_mut();
                    st.answer = Some(if st.focus == "primary" {
                        Answer::Primary
                    } else {
                        Answer::Secondary
                    });
                    drop(st);
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                0x1B => {
                    state.borrow_mut().answer = Some(Answer::Closed);
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                // Tab, Left, Right.
                0x09 | 0x25 | 0x27 => {
                    let mut st = state.borrow_mut();
                    st.focus_visible = true;
                    if !st.info_only {
                        st.focus = if st.focus == "primary" {
                            "secondary"
                        } else {
                            "primary"
                        };
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        // The pointer is on the card, outside the buttons.
        WM_NCMOUSEMOVE => {
            state.borrow_mut().hover = None;
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CHAR => LRESULT(0),
        WM_NCHITTEST => {
            // Drag the caption-less card by its body.
            // This message carries screen coordinates.
            let (x, y) = lparam_xy(lparam);
            let origin = crate::win::client_to_screen(hwnd, 0, 0);
            let st = state.borrow();
            let (mx, my) = (
                (x - origin.0 as f32) / st.scale,
                (y - origin.1 as f32) / st.scale,
            );
            let on_button = hit_button(&st, mx, my).is_some();
            if on_button {
                LRESULT(1) // HTCLIENT
            } else {
                LRESULT(HTCAPTION as isize)
            }
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Widths of the primary and the secondary button; both fit their labels.
fn button_widths(paint: &Paint, st: &DialogState) -> (f32, f32) {
    let width = |label: &str| widgets::button_width(paint, &[label], BUTTON_FONT, 110.0);
    let secondary = if st.info_only {
        0.0
    } else {
        width(&st.secondary)
    };
    (width(&st.primary), secondary)
}

fn hit_button(st: &DialogState, mx: f32, my: f32) -> Option<&'static str> {
    if st.primary_rect.contains(mx, my) {
        Some("primary")
    } else if !st.info_only && st.secondary_rect.contains(mx, my) {
        Some("secondary")
    } else if st.closable && st.close_rect.contains(mx, my) {
        Some("close")
    } else {
        None
    }
}

fn draw(st: &mut DialogState, p: &Palette, w: f32, h: f32, scale: f32) {
    let Some(paint) = st.paint.as_ref() else {
        return;
    };
    st.scale = scale;
    paint.begin(w, h, p.panel);
    if !st.rounded {
        let edge = Rect::new(0.0, 0.0, w, h).inset(0.5, 0.5);
        paint.stroke_round(edge, 0.0, p.border, 1.0);
    }
    paint.text(
        &st.title,
        Rect::new(24.0, 18.0, w - 24.0, 44.0),
        16.0,
        DWRITE_FONT_WEIGHT_BOLD,
        p.text,
        windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING,
    );
    paint.text_wrap(
        &st.message,
        Rect::new(PAD, MESSAGE_TOP, w - PAD, h - 18.0 - BUTTON_H),
        13.0,
        windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_NORMAL,
        p.muted,
    );
    let (primary_w, secondary_w) = button_widths(paint, st);
    let (top, bottom) = (h - 18.0 - BUTTON_H, h - 18.0);
    let primary = Rect::new(w - PAD - primary_w, top, w - PAD, bottom);
    let right = primary.l - BUTTON_GAP;
    let secondary = if st.info_only {
        Rect::default()
    } else {
        Rect::new(right - secondary_w, top, right, bottom)
    };
    st.primary_rect = primary;
    st.secondary_rect = secondary;
    if st.closable {
        st.close_rect = Rect::new(w - 44.0, 12.0, w - 12.0, 44.0);
        widgets::button(
            paint,
            p,
            st.close_rect,
            widgets::icon::CLOSE,
            widgets::Variant::Ghost,
            State::from_flags(st.hover == Some("close"), st.pressed == Some("close"), true),
            BUTTON_FONT,
        );
    }
    if !st.info_only {
        widgets::button(
            paint,
            p,
            secondary,
            &st.secondary,
            widgets::Variant::Default,
            State::from_flags(
                st.hover == Some("secondary"),
                st.pressed == Some("secondary"),
                true,
            ),
            BUTTON_FONT,
        );
    }
    widgets::button(
        paint,
        p,
        primary,
        &st.primary,
        widgets::Variant::Accent,
        State::from_flags(
            st.hover == Some("primary"),
            st.pressed == Some("primary"),
            true,
        ),
        BUTTON_FONT,
    );
    if st.focus_visible {
        let rect = if st.focus == "primary" {
            primary
        } else {
            secondary
        };
        paint.stroke_round(rect.inset(-3.0, -3.0), 11.0, p.accent, 2.0);
    }
}
