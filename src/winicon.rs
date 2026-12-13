//! Window icon (Windows). The small and large sizes are loaded separately, for the window's DPI,
//! from the multi-size icon embedded in the exe (build.rs, `assets/icon.ico`) and given to the window.
//! Slint's `icon` property scales a single image; this way it looks sharp in the taskbar and Alt+Tab.
//! Slint leaves the window icon alone as long as `icon` is empty.

/// Gives the icon to this process's visible top-level windows; `true` if it could set at least one.
#[cfg(windows)]
pub fn apply() -> bool {
    use std::ffi::c_void;

    type Hwnd = *mut c_void;
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const IMAGE_ICON: u32 = 1;
    const SM_CXICON: i32 = 11;
    const SM_CXSMICON: i32 = 49;
    const GW_OWNER: u32 = 4;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumWindows(cb: unsafe extern "system" fn(Hwnd, isize) -> i32, lparam: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
        fn GetWindow(hwnd: Hwnd, cmd: u32) -> Hwnd;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn GetDpiForWindow(hwnd: Hwnd) -> u32;
        fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
        fn LoadImageW(inst: *mut c_void, name: *const u16, kind: u32, cx: i32, cy: i32, flags: u32) -> *mut c_void;
        fn SendMessageW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetCurrentProcessId() -> u32;
    }

    unsafe extern "system" fn collect(h: Hwnd, lp: isize) -> i32 {
        // SAFETY: `lp` is the address of the local Vec below; it lives for the whole EnumWindows call.
        unsafe { (*(lp as *mut Vec<Hwnd>)).push(h) };
        1
    }

    // SAFETY: the handles are only read or passed back to Win32; on an invalid handle these functions
    // just return an error. The resource name is MAKEINTRESOURCE(1) (the first icon group in the exe).
    unsafe {
        let me = GetCurrentProcessId();
        let module = GetModuleHandleW(std::ptr::null());
        let mut all: Vec<Hwnd> = Vec::new();
        EnumWindows(collect, &mut all as *mut Vec<Hwnd> as isize);
        let mut done = false;
        for h in all {
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, &mut pid);
            if pid != me || IsWindowVisible(h) == 0 || !GetWindow(h, GW_OWNER).is_null() {
                continue;
            }
            let dpi = GetDpiForWindow(h).max(96);
            for (which, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
                let px = GetSystemMetricsForDpi(metric, dpi);
                let icon = LoadImageW(module, std::ptr::without_provenance(1), IMAGE_ICON, px, px, 0);
                if !icon.is_null() {
                    SendMessageW(h, WM_SETICON, which, icon as isize);
                    done = true;
                }
            }
        }
        done
    }
}

#[cfg(not(windows))]
pub fn apply() -> bool {
    true
}
