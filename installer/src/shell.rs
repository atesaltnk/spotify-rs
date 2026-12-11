//! Kabuk işleri (COM): kısayol (.lnk) oluşturma ve klasör seçme penceresi.

use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile,
        },
        UI::{
            Shell::{
                FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, IShellLinkW,
                SHCNE_ASSOCCHANGED, SHCNE_UPDATEITEM, SHCNF_FLUSH, SHCNF_IDLIST, SHCNF_PATHW, SHChangeNotify,
                SHCreateItemFromParsingName, SIGDN_FILESYSPATH, ShellLink,
            },
            WindowsAndMessaging::GetForegroundWindow,
        },
    },
    core::{HSTRING, Interface},
};

/// Bu iş parçacığında COM'u (tek iş parçacıklı daire) başlatır; zaten başlatılmışsa bir şey yapmaz.
pub fn init() {
    // SAFETY: yalnız COM'u başlatır; dönen kod (zaten başlatılmış vb.) önemsiz.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

/// `link` yoluna `target`'ı açan bir kısayol yazar (simgesi exe'nin kendi simgesi).
pub fn create_link(link: &Path, target: &Path, workdir: &Path, desc: &str) -> windows::core::Result<()> {
    // SAFETY: COM nesneleri yalnız bu işlev içinde, başlatılmış bir dairede kullanılır.
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        sl.SetPath(&HSTRING::from(target.as_os_str()))?;
        sl.SetWorkingDirectory(&HSTRING::from(workdir.as_os_str()))?;
        sl.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
        sl.SetDescription(&HSTRING::from(desc))?;
        let file: IPersistFile = sl.cast()?;
        file.Save(&HSTRING::from(link.as_os_str()), true.into())?;
    }
    Ok(())
}

/// Kabuğa dosyaların değiştiğini bildirir: Windows simge önbelleğini yeniler. Yoksa görev çubuğuna
/// sabitlenmiş kısayol, aynı yoldaki exe'nin simgesi değişse de eski simgeyi göstermeye devam eder.
pub fn refresh_icons(paths: &[&Path]) {
    // SAFETY: yollar işlev boyunca yaşayan, sıfırla biten UTF-16 dizileridir; SHCNF_FLUSH ile
    // bildirim işlenmeden dönülmez.
    unsafe {
        for p in paths {
            let w: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW | SHCNF_FLUSH, Some(w.as_ptr().cast()), None);
        }
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST | SHCNF_FLUSH, None, None);
    }
}

/// Windows'un klasör seçme penceresi; `start` (ya da var olan ilk üst klasörü) açık gelir.
pub fn pick_folder(start: &Path) -> Option<PathBuf> {
    // SAFETY: COM nesneleri yalnız bu işlev içinde, arayüz iş parçacığında kullanılır; dönen
    // dize CoTaskMemFree ile bırakılır.
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dlg.GetOptions().ok()?;
        dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        let _ = dlg.SetTitle(&HSTRING::from("spotify-rs'in kurulacağı klasörü seç"));
        let mut p = Some(start);
        while let Some(dir) = p {
            if dir.is_dir() {
                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir.as_os_str()), None) {
                    let _ = dlg.SetFolder(&item);
                }
                break;
            }
            p = dir.parent();
        }
        dlg.Show(Some(GetForegroundWindow())).ok()?;
        let item = dlg.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let out = name.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(name.0 as *const _));
        out
    }
}
