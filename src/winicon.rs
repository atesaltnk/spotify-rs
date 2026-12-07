//! Pencere simgesi (Windows). Exe'ye gömülü çok boyutlu simgeden (build.rs, `assets/icon.ico`)
//! küçük ve büyük boyut, pencerenin DPI'ına göre ayrı ayrı yüklenip pencereye verilir. Slint'in
//! `icon` özelliği tek bir resmi ölçekler; böylesi görev çubuğunda ve Alt+Tab'da keskin görünür.
//! Slint, `icon` boş kaldıkça pencere simgesine dokunmaz.

/// Bu sürecin görünür üst düzey pencerelerine simgeyi verir; en az birine verebildiyse `true`.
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
        // SAFETY: `lp`, aşağıdaki yerel Vec'in adresi; EnumWindows boyunca yaşıyor.
        unsafe { (*(lp as *mut Vec<Hwnd>)).push(h) };
        1
    }

    // SAFETY: tutamaçlar yalnız okunur ya da Win32'ye geri verilir; geçersiz bir tutamaçta bu
    // işlevler yalnız hata döndürür. Kaynak adı MAKEINTRESOURCE(1) (exe'deki ilk simge grubu).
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
