#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackdropKind {
    Acrylic,
    Mica,
    #[default]
    Solid,
}

impl BackdropKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Acrylic => "Windows 11 Acrylic",
            Self::Mica => "Windows 11 Mica",
            Self::Solid => "Solid matte",
        }
    }

    pub fn is_translucent(self) -> bool {
        !matches!(self, Self::Solid)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BackdropReport {
    pub hwnd_found: bool,
    pub dark_titlebar: bool,
    pub rounded_corners: bool,
    pub backdrop: BackdropKind,
}

/// Applies native Windows 11 frameless chrome polish: dark mode, rounded corners,
/// subtle dark border, and Acrylic (falling back to Mica, then solid matte).
#[cfg(windows)]
pub fn apply_native_window_effects() -> BackdropReport {
    use core::ffi::c_void;
    use windows_sys::Win32::{
        Graphics::Dwm::{
            DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_MAINWINDOW,
            DWMSBT_TRANSIENTWINDOW, DWMWA_BORDER_COLOR, DWMWA_SYSTEMBACKDROP_TYPE,
            DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        },
        UI::Controls::MARGINS,
    };

    let Some(hwnd) = find_process_main_window() else {
        return BackdropReport::default();
    };

    let mut report = BackdropReport {
        hwnd_found: true,
        ..BackdropReport::default()
    };

    // Immersive dark mode (Windows 10 20H1+ & Windows 11).
    let use_dark: i32 = 1;
    // SAFETY: `hwnd` is a live top-level window in this process; `&use_dark` is a 4-byte BOOL.
    let dark_hr = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const use_dark).cast::<c_void>(),
            core::mem::size_of::<i32>() as u32,
        )
    };
    report.dark_titlebar = dark_hr == 0;

    // Native Windows 11 rounded corners (`DWMWCP_ROUND`).
    let corners: i32 = DWMWCP_ROUND;
    // SAFETY: `&corners` matches the 4-byte enum expected by `DWMWA_WINDOW_CORNER_PREFERENCE`.
    let corner_hr = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const corners).cast::<c_void>(),
            core::mem::size_of::<i32>() as u32,
        )
    };
    report.rounded_corners = corner_hr == 0;

    // Subtle dark outer window border (`COLORREF` is `0x00BBGGRR`, here `#2B323D`).
    let border_color: u32 = 0x003D_322B;
    // SAFETY: `&border_color` matches the 4-byte COLORREF expected by `DWMWA_BORDER_COLOR`.
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            (&raw const border_color).cast::<c_void>(),
            core::mem::size_of::<u32>() as u32,
        )
    };

    // Prefer Windows 11 Acrylic (`DWMSBT_TRANSIENTWINDOW`), fall back cleanly to Mica.
    let acrylic: i32 = DWMSBT_TRANSIENTWINDOW;
    // SAFETY: `&acrylic` matches the 4-byte enum expected by `DWMWA_SYSTEMBACKDROP_TYPE`.
    let acrylic_hr = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            (&raw const acrylic).cast::<c_void>(),
            core::mem::size_of::<i32>() as u32,
        )
    };
    if acrylic_hr == 0 {
        report.backdrop = BackdropKind::Acrylic;
    } else {
        let mica: i32 = DWMSBT_MAINWINDOW;
        // SAFETY: `&mica` matches the 4-byte enum expected by `DWMWA_SYSTEMBACKDROP_TYPE`.
        let mica_hr = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE as u32,
                (&raw const mica).cast::<c_void>(),
                core::mem::size_of::<i32>() as u32,
            )
        };
        if mica_hr == 0 {
            report.backdrop = BackdropKind::Mica;
        }
    }

    if report.backdrop.is_translucent() {
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        // SAFETY: `margins` is a valid initialized stack `MARGINS` struct.
        let ext_hr = unsafe { DwmExtendFrameIntoClientArea(hwnd, &raw const margins) };
        if ext_hr != 0 {
            report.backdrop = BackdropKind::Solid;
        }
    }

    report
}

#[cfg(not(windows))]
pub fn apply_native_window_effects() -> BackdropReport {
    BackdropReport::default()
}

#[cfg(windows)]
fn find_process_main_window() -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
        },
    };

    struct SearchState {
        target_pid: u32,
        found: Option<HWND>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if lparam == 0 {
            return 1;
        }
        // SAFETY: `lparam` points to the live stack `SearchState` passed to `EnumWindows`.
        let state = unsafe { &mut *(lparam as *mut SearchState) };
        let mut pid: u32 = 0;
        // SAFETY: `hwnd` is provided by `EnumWindows`, and `pid` is a valid local out-pointer.
        unsafe {
            GetWindowThreadProcessId(hwnd, &raw mut pid);
        }
        if pid != state.target_pid {
            return 1;
        }
        // SAFETY: `hwnd` is valid for inspection during enumeration.
        let owner = unsafe { GetWindow(hwnd, GW_OWNER) };
        // SAFETY: `hwnd` is valid for visibility query.
        let visible = unsafe { IsWindowVisible(hwnd) };
        if owner.is_null() && visible != 0 {
            state.found = Some(hwnd);
            return 0;
        }
        1
    }

    let mut state = SearchState {
        target_pid: std::process::id(),
        found: None,
    };
    // SAFETY: `enum_proc` matches `WNDENUMPROC` and `&mut state` remains valid for the call.
    unsafe {
        EnumWindows(Some(enum_proc), (&raw mut state) as LPARAM);
    }
    state.found
}
