//! Hide the main window and keep the process alive behind a system tray icon.
//!
//! Windows uses a native notification-area icon (no second GUI toolkit). Other
//! platforms minimize the window so the user can still restore it from the
//! task switcher; there is no tray surface there.

use gpui_kit::Window;

/// User action coming from the tray icon or its menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// Left-click, or the 显示 menu item.
    Show,
    /// The 退出 menu item.
    Quit,
}

/// Hide `window` and make sure a tray icon exists so it can be restored.
///
/// Returns `false` when the window could not be hidden. The process stays
/// alive either way; callers should leave the window open on failure.
pub fn hide_to_tray(window: &Window) -> bool {
    hide_to_tray_impl(window)
}

/// Show the main window again and bring it to the foreground.
pub fn restore_window(window: &Window) {
    restore_window_impl(window);
}

/// Drain tray clicks queued by the native message handler.
pub fn take_events() -> Vec<TrayEvent> {
    take_events_impl()
}

/// Remove the tray icon before the process exits.
pub fn shutdown() {
    shutdown_impl();
}

#[cfg(windows)]
mod win {
    use super::TrayEvent;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
    use std::sync::Mutex;

    use gpui_kit::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        GetCursorPos, IsIconic, LoadIconW, PostMessageW, RegisterClassW, RegisterWindowMessageW,
        SetForegroundWindow, ShowWindow, TrackPopupMenu, CS_HREDRAW, HICON, HWND_MESSAGE,
        IDI_APPLICATION, MF_STRING, SW_HIDE, SW_RESTORE, SW_SHOW, TPM_RETURNCMD, TPM_RIGHTBUTTON,
        WM_APP, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_USER,
        WNDCLASSW,
    };

    const TRAY_CALLBACK: u32 = WM_APP + 1;
    const TRAY_UID: u32 = 1;
    const ID_SHOW: usize = 1;
    const ID_QUIT: usize = 2;
    const NIN_SELECT: u32 = WM_USER;

    // Atomics, not a mutex: CreateWindowExW / DestroyWindow / Shell_NotifyIcon
    // re-enter the tray WndProc on the same thread, and `std::sync::Mutex` is
    // not reentrant.
    static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
    static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
    static ICON_ADDED: AtomicBool = AtomicBool::new(false);
    static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
    static EVENTS: Mutex<Vec<TrayEvent>> = Mutex::new(Vec::new());

    fn hwnd_from_isize(raw: isize) -> HWND {
        HWND(raw as *mut core::ffi::c_void)
    }

    fn native_hwnd(window: &Window) -> Option<isize> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
            _ => None,
        }
    }

    fn push_event(event: TrayEvent) {
        if event == TrayEvent::Show {
            show_main_hwnd();
        }
        if let Ok(mut events) = EVENTS.lock() {
            events.push(event);
        }
    }

    fn show_main_hwnd() {
        let raw = MAIN_HWND.load(Ordering::SeqCst);
        if raw == 0 {
            return;
        }
        unsafe {
            let hwnd = hwnd_from_isize(raw);
            let _ = ShowWindow(hwnd, SW_SHOW);
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn copy_tip(dest: &mut [u16; 128], text: &str) {
        let encoded: Vec<u16> = text.encode_utf16().collect();
        let n = encoded.len().min(dest.len() - 1);
        dest[..n].copy_from_slice(&encoded[..n]);
        dest[n] = 0;
    }

    /// `PCWSTR(1 as *const u16)` is `MAKEINTRESOURCE(1)`: a resource id, not an
    /// address. Clippy's `std::ptr::dangling::<u16>()` looks equivalent but is
    /// not -- it returns `align_of::<u16>()` (2), which would load resource 2.
    #[allow(clippy::manual_dangling_ptr)]
    fn app_icon() -> HICON {
        unsafe {
            let instance = GetModuleHandleW(None).ok().map(|module| module.into());
            LoadIconW(instance, PCWSTR(1usize as *const u16))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))
                .unwrap_or_default()
        }
    }

    fn notify_data(hwnd: HWND) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY_CALLBACK,
            hIcon: app_icon(),
            ..Default::default()
        };
        copy_tip(&mut data.szTip, "rift-agent");
        data
    }

    fn add_icon(hwnd: HWND) -> bool {
        let data = notify_data(hwnd);
        unsafe { Shell_NotifyIconW(NIM_ADD, &data).as_bool() }
    }

    fn delete_icon(hwnd: HWND) {
        let data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            ..Default::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
    }

    fn show_menu(hwnd: HWND) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let show = wide("显示");
            let open = wide("打开");
            let quit = wide("退出");
            let _ = AppendMenuW(menu, MF_STRING, ID_SHOW, PCWSTR(show.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, ID_SHOW, PCWSTR(open.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, ID_QUIT, PCWSTR(quit.as_ptr()));

            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            let _ = SetForegroundWindow(hwnd);
            let chosen = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                Some(0),
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);

            match chosen.0 as usize {
                ID_SHOW => push_event(TrayEvent::Show),
                ID_QUIT => push_event(TrayEvent::Quit),
                _ => {}
            }
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let taskbar_created = TASKBAR_CREATED.load(Ordering::SeqCst);
        if taskbar_created != 0 && msg == taskbar_created {
            let tray = TRAY_HWND.load(Ordering::SeqCst);
            if tray != 0 {
                ICON_ADDED.store(add_icon(hwnd_from_isize(tray)), Ordering::SeqCst);
            }
            return LRESULT(0);
        }

        if msg == TRAY_CALLBACK {
            let mouse = lparam.0 as u32;
            match mouse {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT => push_event(TrayEvent::Show),
                // Right-click also raises WM_CONTEXTMENU; handling both would
                // open the menu twice.
                WM_RBUTTONUP => show_menu(hwnd),
                _ => {}
            }
            return LRESULT(0);
        }

        if msg == WM_DESTROY {
            if ICON_ADDED.swap(false, Ordering::SeqCst) {
                delete_icon(hwnd);
            }
            return LRESULT(0);
        }

        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn ensure_tray_window() -> bool {
        let existing = TRAY_HWND.load(Ordering::SeqCst);
        if existing != 0 {
            if !ICON_ADDED.load(Ordering::SeqCst) {
                ICON_ADDED.store(add_icon(hwnd_from_isize(existing)), Ordering::SeqCst);
            }
            return ICON_ADDED.load(Ordering::SeqCst);
        }

        unsafe {
            let instance = match GetModuleHandleW(None) {
                Ok(module) => module.into(),
                Err(_) => return false,
            };
            let class = WNDCLASSW {
                style: CS_HREDRAW,
                lpfnWndProc: Some(tray_wnd_proc),
                hInstance: instance,
                lpszClassName: w!("RiftAgentTrayWindow"),
                ..Default::default()
            };
            let _ = RegisterClassW(&class);
            if TASKBAR_CREATED.load(Ordering::SeqCst) == 0 {
                TASKBAR_CREATED.store(
                    RegisterWindowMessageW(w!("TaskbarCreated")),
                    Ordering::SeqCst,
                );
            }
            let hwnd = match CreateWindowExW(
                Default::default(),
                w!("RiftAgentTrayWindow"),
                w!("rift-agent-tray"),
                Default::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance),
                None,
            ) {
                Ok(hwnd) => hwnd,
                Err(_) => return false,
            };
            TRAY_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
            let added = add_icon(hwnd);
            ICON_ADDED.store(added, Ordering::SeqCst);
            added
        }
    }

    pub fn hide_to_tray(window: &Window) -> bool {
        let Some(raw) = native_hwnd(window) else {
            window.minimize_window();
            return true;
        };
        if !ensure_tray_window() {
            tracing::warn!("failed to create the Windows tray icon");
            return false;
        }
        MAIN_HWND.store(raw, Ordering::SeqCst);
        unsafe {
            let _ = ShowWindow(hwnd_from_isize(raw), SW_HIDE);
        }
        true
    }

    pub fn restore_window(window: &Window) {
        let stored = MAIN_HWND.load(Ordering::SeqCst);
        let raw = if stored != 0 {
            Some(stored)
        } else {
            native_hwnd(window)
        };
        if let Some(raw) = raw {
            unsafe {
                let hwnd = hwnd_from_isize(raw);
                let _ = ShowWindow(hwnd, SW_SHOW);
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
        }
        window.activate_window();
    }

    pub fn take_events() -> Vec<TrayEvent> {
        EVENTS
            .lock()
            .map(|mut events| events.drain(..).collect())
            .unwrap_or_default()
    }

    pub fn shutdown() {
        let tray = TRAY_HWND.swap(0, Ordering::SeqCst);
        if tray != 0 {
            let hwnd = hwnd_from_isize(tray);
            if ICON_ADDED.swap(false, Ordering::SeqCst) {
                delete_icon(hwnd);
            }
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

#[cfg(windows)]
fn hide_to_tray_impl(window: &Window) -> bool {
    win::hide_to_tray(window)
}

#[cfg(windows)]
fn restore_window_impl(window: &Window) {
    win::restore_window(window);
}

#[cfg(windows)]
fn take_events_impl() -> Vec<TrayEvent> {
    win::take_events()
}

#[cfg(windows)]
fn shutdown_impl() {
    win::shutdown();
}

#[cfg(not(windows))]
fn hide_to_tray_impl(window: &Window) -> bool {
    // No portable hide API: minimize so the dock / taskbar can restore it.
    window.minimize_window();
    true
}

#[cfg(not(windows))]
fn restore_window_impl(window: &Window) {
    window.activate_window();
}

#[cfg(not(windows))]
fn take_events_impl() -> Vec<TrayEvent> {
    Vec::new()
}

#[cfg(not(windows))]
fn shutdown_impl() {}
