//! Tiny Win32 helpers for the attention bubble (no-ops on other platforms).
//! All rectangles here are physical pixels in virtual-screen coordinates.

/// Restores (if minimized) and foregrounds the main Aqro window.
pub fn bring_to_front(hwnd: isize) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
        };
        if hwnd == 0 {
            return;
        }
        let h = hwnd as windows_sys::Win32::Foundation::HWND;
        // SAFETY: plain user32 calls on a window handle owned by this process.
        unsafe {
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            } else {
                ShowWindow(h, SW_SHOW);
            }
            SetForegroundWindow(h);
        }
    }
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// Finds a top-level window with this exact title that belongs to our own process.
pub fn find_own_window(title: &str) -> Option<isize> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
        let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: valid null-terminated string; read-only queries.
        unsafe {
            let h = FindWindowW(std::ptr::null(), wide.as_ptr());
            if h.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, &mut pid);
            (pid == std::process::id()).then_some(h as isize)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = title;
        None
    }
}

/// Makes the bubble a non-activating tool window: clicking or dragging it never steals keyboard
/// focus from whatever the user is typing in, and it stays out of Alt+Tab and the taskbar.
pub fn make_non_activating(hwnd: isize) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, ShowWindow, GWL_EXSTYLE, SW_HIDE,
            SW_SHOWNOACTIVATE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        };
        let h = hwnd as windows_sys::Win32::Foundation::HWND;
        // SAFETY: style tweak on our own window handle.
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            let new_ex = (ex | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
            if new_ex != ex {
                SetWindowLongPtrW(h, GWL_EXSTYLE, new_ex as isize);
                // Re-show so the shell picks up the tool-window style (drops it from Alt+Tab).
                ShowWindow(h, SW_HIDE);
                ShowWindow(h, SW_SHOWNOACTIVATE);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// Window rect as `[left, top, right, bottom]`.
/// Un-minimizes the bubble if something (Win+M, a window manager, automation) minimized it.
/// Returns true if it had to restore.
pub fn restore_if_minimized(hwnd: isize) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, ShowWindow, SW_SHOWNOACTIVATE};
        // SAFETY: plain user32 calls on our own window.
        unsafe {
            if IsIconic(hwnd as _) != 0 {
                ShowWindow(hwnd as _, SW_SHOWNOACTIVATE);
                return true;
            }
        }
        false
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

/// Window rect as `[left, top, right, bottom]`.
pub fn window_rect(hwnd: isize) -> Option<[i32; 4]> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: GetWindowRect writes into the provided RECT.
        let ok = unsafe { GetWindowRect(hwnd as _, &mut r) };
        (ok != 0).then_some([r.left, r.top, r.right, r.bottom])
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        None
    }
}

/// Moves + resizes in ONE call (no intermediate frame where only one of the two applied),
/// keeping the window centered on `center`. Never activates or reorders the window.
pub fn place_centered(hwnd: isize, center: [f32; 2], size: [f32; 2]) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
        };
        let w = size[0].round() as i32;
        let h = size[1].round() as i32;
        let x = (center[0] - w as f32 * 0.5).round() as i32;
        let y = (center[1] - h as f32 * 0.5).round() as i32;
        // SAFETY: repositioning our own window.
        unsafe {
            SetWindowPos(
                hwnd as _,
                std::ptr::null_mut(),
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = (hwnd, center, size);
}

/// Primary monitor work area (excludes the taskbar) as `[left, top, right, bottom]`.
pub fn work_area() -> Option<[i32; 4]> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA};
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: SPI_GETWORKAREA writes a RECT into the provided buffer.
        let ok = unsafe {
            SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut RECT as *mut _, 0)
        };
        (ok != 0 && r.right > r.left).then_some([r.left, r.top, r.right, r.bottom])
    }
    #[cfg(not(windows))]
    None
}

/// Virtual screen bounds (all monitors) as `[left, top, right, bottom]`.
pub fn virtual_screen() -> Option<[i32; 4]> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
        };
        // SAFETY: GetSystemMetrics has no preconditions.
        let (x, y, w, h) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        (w > 0 && h > 0).then_some([x, y, x + w, y + h])
    }
    #[cfg(not(windows))]
    None
}
