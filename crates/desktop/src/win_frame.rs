//! Size and frame of the main window: small and fixed for a form, large and
//! resizable for the library.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongW, GetWindowPlacement, IsIconic, IsWindowVisible, SetWindowLongW,
    SetWindowPlacement, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, WINDOWPLACEMENT,
    WINDOW_STYLE, WS_MAXIMIZEBOX, WS_THICKFRAME,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Frame {
    /// A form that fills a fixed window; the size of its content in DIPs.
    Form(f32, f32),
    Library,
}

/// First size of the library window with its frame, in DIPs.
const LIBRARY_SIZE: (f32, f32) = (1180.0, 740.0);

/// Give the window another frame. *saved* keeps the place of the library window
/// while a form is open.
///
/// The window gets messages from here, so the `App` must not be borrowed.
pub fn set_frame(hwnd: HWND, frame: Frame, saved: &mut Option<WINDOWPLACEMENT>) {
    let sizing = WS_THICKFRAME | WS_MAXIMIZEBOX;
    let mut place = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: the window belongs to this thread, and every pointer is to a local
    // structure with its size set.
    unsafe {
        let old = WINDOW_STYLE(GetWindowLongW(hwnd, GWL_STYLE) as u32);
        let visible = IsWindowVisible(hwnd).as_bool();
        let minimized = IsIconic(hwnd).as_bool();
        let _ = GetWindowPlacement(hwnd, &mut place);
        let style = match frame {
            Frame::Form(..) => WINDOW_STYLE(old.0 & !sizing.0),
            Frame::Library => old | sizing,
        };
        if visible && frame != Frame::Library && old.contains(sizing) {
            *saved = Some(place);
        }
        // The style goes first: a sizing frame has a minimum size.
        SetWindowLongW(hwnd, GWL_STYLE, style.0 as i32);
        let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, keep | SWP_FRAMECHANGED);

        let restored = saved.take_if(|_| frame == Frame::Library);
        place = restored.unwrap_or_else(|| {
            let dpi = GetDpiForWindow(hwnd).max(96);
            let pixels = |dip: f32| (dip * dpi as f32 / 96.0).round() as i32;
            let (w, h) = match frame {
                Frame::Library => (pixels(LIBRARY_SIZE.0), pixels(LIBRARY_SIZE.1)),
                Frame::Form(w, h) => {
                    let mut outer = RECT {
                        right: pixels(w),
                        bottom: pixels(h),
                        ..Default::default()
                    };
                    let extended = Default::default();
                    let _ = AdjustWindowRectExForDpi(&mut outer, style, false, extended, dpi);
                    (outer.right - outer.left, outer.bottom - outer.top)
                }
            };
            let mut monitor = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let nearest = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let _ = GetMonitorInfoW(nearest, &mut monitor);
            WINDOWPLACEMENT {
                flags: Default::default(),
                showCmd: SW_SHOWNOACTIVATE.0 as u32,
                rcNormalPosition: centered(monitor.rcMonitor, monitor.rcWork, (w, h)),
                ..place
            }
        });
        if !visible {
            place.showCmd = SW_HIDE.0 as u32;
        } else if minimized {
            place.showCmd = SW_SHOWMINNOACTIVE.0 as u32;
        }
        let _ = SetWindowPlacement(hwnd, &place);
    }
}

/// A window of this *size*, or less on a small screen, in the middle of the work
/// area. A placement counts from the corner of the work area, not of the monitor.
fn centered(monitor: RECT, work: RECT, size: (i32, i32)) -> RECT {
    let (work_w, work_h) = (work.right - work.left, work.bottom - work.top);
    let (w, h) = (size.0.min(work_w), size.1.min(work_h));
    let left = monitor.left + (work_w - w) / 2;
    let top = monitor.top + (work_h - h) / 2;
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_window_is_centred_and_never_larger_than_the_work_area() {
        // The second monitor, with the taskbar at its top.
        let monitor = rect(1000, 0, 2000, 840);
        let work = rect(1000, 40, 2000, 840);
        let small = centered(monitor, work, (600, 400));
        assert_eq!(small, rect(1200, 200, 1800, 600));
        let large = centered(monitor, work, (1180, 900));
        assert_eq!(large, rect(1000, 0, 2000, 800));
    }
}
