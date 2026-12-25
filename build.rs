use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    // The English texts of the interface are in `lang/`; the Turkish ones are in the .slint files.
    let config = slint_build::CompilerConfiguration::new()
        .with_bundled_translations("lang")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).expect("could not compile the Slint interface");
    // Version: GitHub Actions passes the build number in `SPOTIFY_RS_BUILD` → `0.1.<n>`;
    // local builds use the version in Cargo.toml (and the update check is off, see update.rs).
    println!("cargo:rerun-if-env-changed=SPOTIFY_RS_BUILD");
    let base = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let build = std::env::var("SPOTIFY_RS_BUILD").ok().and_then(|b| b.trim().parse::<u32>().ok());
    let version = match build {
        Some(b) => {
            let mut p = base.split('.');
            format!("{}.{}.{b}", p.next().unwrap_or("0"), p.next().unwrap_or("1"))
        }
        None => base,
    };
    println!("cargo:rustc-env=SPOTIFY_RS_VERSION={version}");
    if let Some(b) = build {
        println!("cargo:rustc-env=SPOTIFY_RS_BUILD_NUM={b}");
    }
    windows_resources(&version);
}

/// Windows manifest: no administrator rights, declares current Windows support (no
/// compatibility-assistant prompts), per-monitor DPI.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security>
  </trustInfo>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#;

/// On Windows, embeds the icon (`assets/icon.ico`, multi-size), version info and the manifest in the exe.
/// The .res is produced with rc.exe from the Windows SDK and passed straight to the linker (no extra
/// dependency). If rc.exe is not found, the exe is built without an icon; the build does not stop.
fn windows_resources(v: &str) {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-env-changed=RC");
    let target_ok = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !target_ok {
        return;
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe (Windows SDK) was not found; the exe gets no icon");
        return;
    };
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR yok"));
    // rc.exe only gets relative ASCII paths: the project path contains Turkish and special characters.
    std::fs::copy("assets/icon.ico", out.join("icon.ico")).expect("could not copy assets/icon.ico");
    std::fs::write(out.join("app.manifest"), MANIFEST).expect("could not write app.manifest");
    let n: Vec<u16> = v.split('.').map(|p| p.parse().unwrap_or(0)).chain(std::iter::repeat(0)).take(4).collect();
    let rc_text = format!(
        r#"1 ICON "icon.ico"
1 24 "app.manifest"
1 VERSIONINFO
FILEVERSION {a},{b},{c},{d}
PRODUCTVERSION {a},{b},{c},{d}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "spotify-rs"
      VALUE "ProductName", "spotify-rs"
      VALUE "FileVersion", "{v}"
      VALUE "ProductVersion", "{v}"
      VALUE "OriginalFilename", "spotify-rs.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        a = n[0],
        b = n[1],
        c = n[2],
        d = n[3],
    );
    std::fs::write(out.join("app.rc"), rc_text).expect("could not write app.rc");
    let ok = Command::new(&rc)
        .current_dir(&out)
        .args(["/nologo", "/fo", "app.res", "app.rc"])
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        println!("cargo:rustc-link-arg-bins={}", out.join("app.res").display());
    } else {
        println!("cargo:warning=rc.exe could not compile the icon resource; the exe gets no icon");
    }
}

/// The `RC` environment variable, or the x64 rc.exe from the newest Windows SDK version.
fn find_rc() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("RC").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let base = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from)?.join(r"Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&base)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join(r"x64\rc.exe").is_file())
        .collect();
    versions.sort_by_key(|p| version_key(p));
    versions.pop().map(|p| p.join(r"x64\rc.exe")).or_else(|| Some(base.join(r"x64\rc.exe")).filter(|p| p.is_file()))
}

fn version_key(p: &Path) -> Vec<u32> {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("").split('.').map(|x| x.parse().unwrap_or(0)).collect()
}
