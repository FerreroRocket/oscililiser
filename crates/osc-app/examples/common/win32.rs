//! Raw Win32 windows for the overlay spikes.
//!
//! winit is not used here on purpose: winit 0.30 recomputes a window's extended style from its
//! own flags whenever it changes state, which would silently drop WS_EX_NOACTIVATE and
//! WS_EX_TOOLWINDOW. These windows are created with exactly the styles we ask for.

use std::num::NonZeroIsize;

use anyhow::{Context, Result};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("oscililiser_spike");

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // Belt and braces for click-through: even if hit-testing reaches us, say "not here".
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // The GPU owns every pixel; never let GDI paint a background.
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Physical pixels everywhere, so strip thickness and screen size are real pixels.
pub fn set_dpi_aware() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Primary monitor rectangle in physical pixels (x, y, w, h).
pub fn primary_monitor() -> (i32, i32, i32, i32) {
    unsafe {
        (
            0,
            0,
            GetSystemMetrics(SM_CXSCREEN),
            GetSystemMetrics(SM_CYSCREEN),
        )
    }
}

fn register_class() -> Result<()> {
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        // Registering twice fails harmlessly (ERROR_CLASS_ALREADY_EXISTS).
        RegisterClassExW(&wc);
    }
    Ok(())
}

pub struct OverlayOptions {
    pub click_through: bool,
    /// WS_EX_NOREDIRECTIONBITMAP: no GDI surface at all; required for a see-through DComp window.
    pub no_redirection_bitmap: bool,
}

/// A borderless, always-on-top, no-activate, toolwindow popup at (x, y, w, h).
/// With `click_through`, also WS_EX_TRANSPARENT | WS_EX_LAYERED (+ opaque layered alpha so it shows).
pub fn create_overlay(
    title: &str,
    (x, y, w, h): (i32, i32, i32, i32),
    opts: &OverlayOptions,
) -> Result<HWND> {
    register_class()?;
    let mut ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
    if opts.click_through {
        ex |= WS_EX_TRANSPARENT | WS_EX_LAYERED;
    }
    if opts.no_redirection_bitmap {
        ex |= WS_EX_NOREDIRECTIONBITMAP;
    }
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let hwnd = CreateWindowExW(
            ex,
            CLASS,
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .context("CreateWindowExW")?;
        if opts.click_through {
            // A layered window with no attributes is never drawn.
            SetLayeredWindowAttributes(hwnd, Default::default(), 255, LWA_ALPHA)
                .context("SetLayeredWindowAttributes")?;
        }
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )?;
        Ok(hwnd)
    }
}

/// Pump pending messages without blocking. Returns false once WM_QUIT arrives.
pub fn pump() -> bool {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    true
}

pub fn destroy(hwnd: HWND) {
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

/// wgpu surface target for an HWND we own.
///
/// # Safety
/// The window must outlive the surface.
pub unsafe fn surface_target(hwnd: HWND) -> wgpu::SurfaceTargetUnsafe {
    let handle = wgpu::rwh::Win32WindowHandle::new(
        NonZeroIsize::new(hwnd.0 as isize).expect("non-null HWND"),
    );
    wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(wgpu::rwh::RawDisplayHandle::Windows(
            wgpu::rwh::WindowsDisplayHandle::new(),
        )),
        raw_window_handle: wgpu::rwh::RawWindowHandle::Win32(handle),
    }
}

pub fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// Which window would receive a click at `pt`? If it isn't `hwnd`, clicks pass through.
pub fn window_at(pt: (i32, i32)) -> HWND {
    unsafe { WindowFromPoint(POINT { x: pt.0, y: pt.1 }) }
}

pub fn window_label(hwnd: HWND) -> String {
    if hwnd.is_invalid() {
        return "<none>".into();
    }
    let mut class = [0u16; 128];
    let mut title = [0u16; 128];
    unsafe {
        let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
        let t = GetWindowTextW(hwnd, &mut title).max(0) as usize;
        format!(
            "{:?} class=\"{}\" title=\"{}\"",
            hwnd.0,
            String::from_utf16_lossy(&class[..n]),
            String::from_utf16_lossy(&title[..t])
        )
    }
}

/// The extended-style bits we care about, as actually set on the window.
pub fn ex_style_report(hwnd: HWND) -> String {
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let names = [
        (WS_EX_TOPMOST.0, "TOPMOST"),
        (WS_EX_TRANSPARENT.0, "TRANSPARENT"),
        (WS_EX_LAYERED.0, "LAYERED"),
        (WS_EX_NOACTIVATE.0, "NOACTIVATE"),
        (WS_EX_TOOLWINDOW.0, "TOOLWINDOW"),
        (WS_EX_NOREDIRECTIONBITMAP.0, "NOREDIRECTIONBITMAP"),
    ];
    names
        .iter()
        .filter(|(bit, _)| ex & bit != 0)
        .map(|(_, n)| *n)
        .collect::<Vec<_>>()
        .join("|")
}

pub fn window_rect(hwnd: HWND) -> (i32, i32, i32, i32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    (r.left, r.top, r.right - r.left, r.bottom - r.top)
}
