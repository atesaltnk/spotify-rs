//! Kurulum, güncelleme ve kaldırma için ortak Windows parçaları: kurulum klasörü, Başlat menüsü
//! ve masaüstü kısayol yolları, Ayarlar > Uygulamalar'daki kaldırma kaydı, çalışan kopyaları
//! bulup kapatma. Hem uygulama (`src/main.rs`) hem kurulum sihirbazı (`installer/`) bu dosyayı
//! kullanır; ek bağımlılık yok, yalnız birkaç Win32 işlevi.
#![allow(dead_code)]

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub const APP: &str = "spotify-rs";
pub const EXE: &str = "spotify-rs.exe";
/// Çalışan exe silinemez ama yeniden adlandırılabilir: yenisi yazılırken eskisi bu ada taşınır,
/// uygulama bir sonraki açılışta onu siler.
pub const OLD_EXE: &str = "spotify-rs.old.exe";
pub const REPO: &str = "atesaltnk/spotify-rs";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\spotify-rs";

/// Yönetici izni gerektirmeyen, kullanıcıya ait kurulum yeri: `%LOCALAPPDATA%\Programs\spotify-rs`.
pub fn default_install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Programs").join(APP)
}

pub fn start_menu_link() -> Option<PathBuf> {
    known_folder(&FOLDERID_PROGRAMS).map(|p| p.join("spotify-rs.lnk"))
}

pub fn desktop_link() -> Option<PathBuf> {
    known_folder(&FOLDERID_DESKTOP).map(|p| p.join("spotify-rs.lnk"))
}

/// Kaldırma kaydına yazılanlar.
pub struct Registration<'a> {
    pub dir: &'a Path,
    pub version: &'a str,
    pub size_kb: u32,
}

/// Bu uygulamanın kayıtlı kurulumu: klasör ve sürüm.
pub struct Installed {
    pub dir: PathBuf,
    pub version: String,
}

/// Bu süreç dışındaki çalışan `spotify-rs.exe`'ler; `inside` verilirse yalnız o klasördekiler.
pub fn running(inside: Option<&Path>) -> Vec<u32> {
    let me = std::process::id();
    sys::processes()
        .into_iter()
        .filter(|(pid, name, _)| *pid != me && name.eq_ignore_ascii_case(EXE))
        .filter(|(_, _, path)| match (inside, path) {
            (None, _) => true,
            (Some(dir), Some(p)) => same_dir(p.parent(), dir),
            (Some(_), None) => false,
        })
        .map(|(pid, _, _)| pid)
        .collect()
}

fn same_dir(a: Option<&Path>, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    a.is_some_and(|a| norm(a) == norm(b))
}

/// Pencerelerine "kapan" iletisi gönderir (uygulama ayarlarını yazıp düzgün kapanır), `timeout`
/// içinde kapanmayanları sonlandırır. Hepsi kapandıysa `true`.
pub fn close_and_wait(pids: &[u32], timeout: Duration) -> bool {
    for &pid in pids {
        sys::post_close(pid);
    }
    let mut all = true;
    for &pid in pids {
        if !sys::wait_exit(pid, timeout) {
            sys::terminate(pid);
            all &= sys::wait_exit(pid, Duration::from_secs(5));
        }
    }
    all
}

pub fn wait_exit(pid: u32, timeout: Duration) -> bool {
    sys::wait_exit(pid, timeout)
}

pub fn register(r: &Registration) -> Result<(), String> {
    let exe = r.dir.join(EXE);
    let exe_s = exe.to_string_lossy();
    sys::write_key(
        UNINSTALL_KEY,
        &[
            ("DisplayName", Val::Str(APP.into())),
            ("DisplayVersion", Val::Str(r.version.into())),
            ("Publisher", Val::Str(APP.into())),
            ("DisplayIcon", Val::Str(format!("{exe_s},0"))),
            ("InstallLocation", Val::Str(r.dir.to_string_lossy().into())),
            ("UninstallString", Val::Str(format!("\"{exe_s}\" --uninstall"))),
            ("QuietUninstallString", Val::Str(format!("\"{exe_s}\" --uninstall --silent"))),
            ("URLInfoAbout", Val::Str(format!("https://github.com/{REPO}"))),
            ("NoModify", Val::Dword(1)),
            ("NoRepair", Val::Dword(1)),
            ("EstimatedSize", Val::Dword(r.size_kb)),
        ],
    )
}

pub fn installed() -> Option<Installed> {
    let dir = sys::read_str(UNINSTALL_KEY, "InstallLocation")?;
    let version = sys::read_str(UNINSTALL_KEY, "DisplayVersion").unwrap_or_default();
    Some(Installed { dir: PathBuf::from(dir), version })
}

pub fn unregister() {
    sys::delete_key(UNINSTALL_KEY);
}

pub enum Val {
    Str(String),
    Dword(u32),
}

/// {B4BFCC3A-DB2C-424C-B029-7FE99A87C641}
const FOLDERID_DESKTOP: sys::Guid =
    sys::Guid { a: 0xB4BF_CC3A, b: 0xDB2C, c: 0x424C, d: [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41] };
/// {A77F5D77-2E2B-44C3-A6A2-ABA601054A51}: Başlat menüsü > Programlar.
const FOLDERID_PROGRAMS: sys::Guid =
    sys::Guid { a: 0xA77F_5D77, b: 0x2E2B, c: 0x44C3, d: [0xA6, 0xA2, 0xAB, 0xA6, 0x01, 0x05, 0x4A, 0x51] };

fn known_folder(id: &sys::Guid) -> Option<PathBuf> {
    sys::known_folder(id)
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
mod sys {
    use super::{Val, wide};
    use std::{ffi::c_void, os::windows::ffi::OsStringExt, path::PathBuf, time::Duration};

    type Handle = *mut c_void;
    type Hkey = *mut c_void;
    type Hwnd = *mut c_void;

    #[repr(C)]
    pub struct Guid {
        pub a: u32,
        pub b: u16,
        pub c: u16,
        pub d: [u8; 8],
    }

    #[repr(C)]
    struct ProcessEntry {
        size: u32,
        usage: u32,
        pid: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        exe: [u16; 260],
    }

    const TH32CS_SNAPPROCESS: u32 = 0x2;
    const PROCESS_TERMINATE: u32 = 0x0001;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const WAIT_OBJECT_0: u32 = 0;
    const WM_CLOSE: u32 = 0x0010;
    const GW_OWNER: u32 = 4;
    /// KEY_READ | KEY_WRITE
    const KEY_READ_WRITE: u32 = 0x2001F;
    const REG_SZ: u32 = 1;
    const REG_DWORD: u32 = 4;
    const RRF_RT_REG_SZ: u32 = 0x2;

    fn hkcu() -> Hkey {
        // HKEY_CURRENT_USER: (HKEY)(ULONG_PTR)(LONG)0x80000001, 64 bitte işaretle genişletilir.
        (0x8000_0001u32 as i32) as isize as Hkey
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
        fn Process32FirstW(snap: Handle, entry: *mut ProcessEntry) -> i32;
        fn Process32NextW(snap: Handle, entry: *mut ProcessEntry) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn QueryFullProcessImageNameW(h: Handle, flags: u32, buf: *mut u16, len: *mut u32) -> i32;
        fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
        fn TerminateProcess(h: Handle, code: u32) -> i32;
        fn CloseHandle(h: Handle) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumWindows(cb: unsafe extern "system" fn(Hwnd, isize) -> i32, lparam: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
        fn GetWindow(hwnd: Hwnd, cmd: u32) -> Hwnd;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn PostMessageW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> i32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegCreateKeyExW(
            key: Hkey,
            sub: *const u16,
            reserved: u32,
            class: *const u16,
            options: u32,
            sam: u32,
            security: *const c_void,
            out: *mut Hkey,
            disposition: *mut u32,
        ) -> i32;
        fn RegSetValueExW(key: Hkey, name: *const u16, reserved: u32, kind: u32, data: *const u8, len: u32) -> i32;
        fn RegGetValueW(
            key: Hkey,
            sub: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            len: *mut u32,
        ) -> i32;
        fn RegDeleteTreeW(key: Hkey, sub: *const u16) -> i32;
        fn RegCloseKey(key: Hkey) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: Handle, path: *mut *mut u16) -> i32;
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoTaskMemFree(p: *mut c_void);
    }

    /// (pid, exe adı, tam yol) — yol, erişilebilen süreçlerde.
    pub fn processes() -> Vec<(u32, String, Option<PathBuf>)> {
        let mut out = Vec::new();
        // SAFETY: anlık görüntü tutamacı yalnız burada kullanılıp kapatılır; yapı boyutu
        // Win32'nin PROCESSENTRY32W düzeniyle aynı.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap.is_null() || snap as isize == -1 {
                return out;
            }
            let mut e: ProcessEntry = std::mem::zeroed();
            e.size = std::mem::size_of::<ProcessEntry>() as u32;
            let mut ok = Process32FirstW(snap, &mut e);
            while ok != 0 {
                let len = e.exe.iter().position(|&c| c == 0).unwrap_or(e.exe.len());
                let name = String::from_utf16_lossy(&e.exe[..len]);
                out.push((e.pid, name, image_path(e.pid)));
                ok = Process32NextW(snap, &mut e);
            }
            CloseHandle(snap);
        }
        out
    }

    fn image_path(pid: u32) -> Option<PathBuf> {
        // SAFETY: tutamaç yalnız sorgu için açılıp kapatılır; arabellek uzunluğu doğru verilir.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(h);
            (ok != 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize])))
        }
    }

    pub fn post_close(pid: u32) {
        unsafe extern "system" fn collect(h: Hwnd, lp: isize) -> i32 {
            // SAFETY: `lp`, aşağıdaki yerel Vec'in adresi; EnumWindows boyunca yaşıyor.
            unsafe { (*(lp as *mut Vec<Hwnd>)).push(h) };
            1
        }
        // SAFETY: pencere tutamaçları yalnız Win32'ye geri verilir.
        unsafe {
            let mut all: Vec<Hwnd> = Vec::new();
            EnumWindows(collect, &mut all as *mut Vec<Hwnd> as isize);
            // Yalnız görünen ana pencere: winit'in gizli yardımcı penceresi WM_CLOSE alırsa yok
            // olur ve olay döngüsü kapanamaz (uygulama ancak zorla sonlandırılır).
            for h in all {
                let mut owner = 0u32;
                GetWindowThreadProcessId(h, &mut owner);
                if owner == pid && IsWindowVisible(h) != 0 && GetWindow(h, GW_OWNER).is_null() {
                    PostMessageW(h, WM_CLOSE, 0, 0);
                }
            }
        }
    }

    pub fn wait_exit(pid: u32, timeout: Duration) -> bool {
        // SAFETY: tutamaç yalnız beklemek için açılıp kapatılır.
        unsafe {
            let h = OpenProcess(SYNCHRONIZE, 0, pid);
            if h.is_null() {
                return true; // süreç yok (ya da çoktan kapandı)
            }
            let r = WaitForSingleObject(h, timeout.as_millis().min(u32::MAX as u128) as u32);
            CloseHandle(h);
            r == WAIT_OBJECT_0
        }
    }

    pub fn terminate(pid: u32) {
        // SAFETY: tutamaç yalnız sonlandırmak için açılıp kapatılır.
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !h.is_null() {
                TerminateProcess(h, 1);
                CloseHandle(h);
            }
        }
    }

    pub fn write_key(sub: &str, values: &[(&str, Val)]) -> Result<(), String> {
        let sub_w = wide(sub);
        // SAFETY: anahtar tutamacı yalnız burada kullanılıp kapatılır; veri arabellekleri
        // çağrı boyunca yaşıyor ve uzunlukları bayt olarak doğru veriliyor.
        unsafe {
            let mut key: Hkey = std::ptr::null_mut();
            let r = RegCreateKeyExW(
                hkcu(),
                sub_w.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_READ_WRITE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            );
            if r != 0 {
                return Err(format!("kayıt defteri anahtarı açılamadı (hata {r})"));
            }
            let mut err = None;
            for (name, v) in values {
                let name_w = wide(name);
                let r = match v {
                    Val::Str(s) => {
                        let data = wide(s);
                        RegSetValueExW(key, name_w.as_ptr(), 0, REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32)
                    }
                    Val::Dword(d) => RegSetValueExW(key, name_w.as_ptr(), 0, REG_DWORD, (d as *const u32).cast(), 4),
                };
                if r != 0 && err.is_none() {
                    err = Some(format!("kayıt defterine \"{name}\" yazılamadı (hata {r})"));
                }
            }
            RegCloseKey(key);
            err.map_or(Ok(()), Err)
        }
    }

    pub fn read_str(sub: &str, value: &str) -> Option<String> {
        let (sub_w, val_w) = (wide(sub), wide(value));
        let mut buf = vec![0u16; 2048];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: arabellek uzunluğu bayt olarak veriliyor; RegGetValueW dizeyi sıfırla bitirir.
        let r = unsafe {
            RegGetValueW(
                hkcu(),
                sub_w.as_ptr(),
                val_w.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if r != 0 {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    }

    pub fn delete_key(sub: &str) {
        let sub_w = wide(sub);
        // SAFETY: sabit bir alt anahtar adı; yoksa işlev yalnız hata döndürür.
        unsafe {
            RegDeleteTreeW(hkcu(), sub_w.as_ptr());
        }
    }

    pub fn known_folder(id: &Guid) -> Option<PathBuf> {
        // SAFETY: dönen dize CoTaskMemFree ile bırakılır; başarısızlıkta da bırakılması gerekir.
        unsafe {
            let mut p: *mut u16 = std::ptr::null_mut();
            let r = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p);
            let out = if r == 0 && !p.is_null() {
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                Some(PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, n))))
            } else {
                None
            };
            if !p.is_null() {
                CoTaskMemFree(p.cast());
            }
            out
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use super::Val;
    use std::{path::PathBuf, time::Duration};

    pub struct Guid {
        pub a: u32,
        pub b: u16,
        pub c: u16,
        pub d: [u8; 8],
    }
    pub fn processes() -> Vec<(u32, String, Option<PathBuf>)> {
        Vec::new()
    }
    pub fn post_close(_pid: u32) {}
    pub fn wait_exit(_pid: u32, _t: Duration) -> bool {
        true
    }
    pub fn terminate(_pid: u32) {}
    pub fn write_key(_sub: &str, _v: &[(&str, Val)]) -> Result<(), String> {
        Err("yalnız Windows".into())
    }
    pub fn read_str(_sub: &str, _v: &str) -> Option<String> {
        None
    }
    pub fn delete_key(_sub: &str) {}
    pub fn known_folder(_id: &Guid) -> Option<PathBuf> {
        None
    }
}
