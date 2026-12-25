//! Build of the setup wizard: the UI, the embedded (compressed) app and the exe resources.
//!
//! The app to embed is read from the `SPOTIFY_RS_PAYLOAD` environment variable, otherwise from
//! `../target/release/spotify-rs.exe`: first build the app with `cargo build --release`,
//! then this wizard with `cargo build --release -p spotify-rs-setup`.
//! The version follows the app's rule: `x.y.<build>` when `SPOTIFY_RS_BUILD` is set.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_bundled_translations("../lang")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/setup.slint", config).expect("could not compile the Slint interface");

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR yok"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR yok"));

    println!("cargo:rerun-if-env-changed=SPOTIFY_RS_PAYLOAD");
    println!("cargo:rerun-if-env-changed=SPOTIFY_RS_BUILD");
    let version = version(&manifest);
    println!("cargo:rustc-env=SPOTIFY_RS_VERSION={version}");

    let payload = std::env::var_os("SPOTIFY_RS_PAYLOAD")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest.join("..").join("target").join("release").join("spotify-rs.exe"));
    println!("cargo:rerun-if-changed={}", payload.display());
    let data = std::fs::read(&payload).unwrap_or_else(|e| {
        panic!(
            "could not read the app to embed ({}): {e}. Build the app with `cargo build --release` first.",
            payload.display()
        )
    });
    // zlib format: the Adler-32 checksum is verified too when unpacking.
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&data, 9);
    std::fs::write(out.join("payload.bin"), &packed).expect("could not write payload.bin");
    println!("cargo:rustc-env=SPOTIFY_RS_PAYLOAD_SIZE={}", data.len());

    windows_resources(&manifest, &out, &version);
}

/// The first two parts of the version in the app's `Cargo.toml` + `SPOTIFY_RS_BUILD`.
fn version(manifest: &Path) -> String {
    let app = manifest.join("..").join("Cargo.toml");
    println!("cargo:rerun-if-changed={}", app.display());
    let text = std::fs::read_to_string(&app).unwrap_or_default();
    let base = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("version = \"").and_then(|v| v.strip_suffix('"')))
        .unwrap_or("0.1.0")
        .to_string();
    match std::env::var("SPOTIFY_RS_BUILD").ok().filter(|b| b.trim().parse::<u32>().is_ok()) {
        Some(b) => {
            let mut p = base.split('.');
            format!("{}.{}.{}", p.next().unwrap_or("0"), p.next().unwrap_or("1"), b.trim())
        }
        None => base,
    }
}

/// Windows manifest: no administrator rights (even though the name contains "setup"), declares
/// current Windows support, per-monitor DPI.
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

/// Icon, version info and manifest for the exe (same route as the app's build.rs: Windows SDK rc.exe).
fn windows_resources(manifest: &Path, out: &Path, version: &str) {
    let ico = manifest.join("..").join("assets").join("icon.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    println!("cargo:rerun-if-env-changed=RC");
    let target_ok = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !target_ok {
        return;
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe (Windows SDK) was not found; the setup wizard gets no icon");
        return;
    };
    // rc.exe only gets relative ASCII paths: the project path contains Turkish and special characters.
    std::fs::copy(&ico, out.join("icon.ico")).expect("could not copy assets/icon.ico");
    std::fs::write(out.join("setup.manifest"), MANIFEST).expect("could not write setup.manifest");
    let n: Vec<u16> = version.split('.').map(|p| p.parse().unwrap_or(0)).chain(std::iter::repeat(0)).take(4).collect();
    let rc_text = format!(
        r#"1 ICON "icon.ico"
1 24 "setup.manifest"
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
      VALUE "FileDescription", "spotify-rs setup"
      VALUE "ProductName", "spotify-rs"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "spotify-rs-setup.exe"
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
    std::fs::write(out.join("setup.rc"), rc_text).expect("could not write setup.rc");
    let ok = Command::new(&rc)
        .current_dir(out)
        .args(["/nologo", "/fo", "setup.res", "setup.rc"])
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        println!("cargo:rustc-link-arg-bins={}", out.join("setup.res").display());
    } else {
        println!("cargo:warning=rc.exe could not compile the icon resource; the setup wizard gets no icon");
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
