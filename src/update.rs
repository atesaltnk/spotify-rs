//! Updates. On every push to `main`, GitHub Actions (`.github/workflows/release.yml`) builds the app
//! and the setup wizard and publishes them as `build-<n>`, with a `latest.json` next to them.
//! The app checks that file shortly after launch and every half hour. If there is a version with a
//! higher build number than its own, an "Update available" button appears in the top bar; pressing it
//! downloads the installer, verifies its size and SHA-256, starts the wizard with `--update` and
//! closes the app. The wizard replaces the files and reopens the app.

use crate::{App, AppState, AppWindow, lang, lock, setupkit, util::log};
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use slint::ComponentHandle;
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

/// The displayed version: `0.1.<build>`; for local builds, the version in Cargo.toml.
pub const VERSION: &str = env!("SPOTIFY_RS_VERSION");

const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);

/// The build number given by GitHub Actions. Absent in local builds: no update check.
pub fn build() -> Option<u32> {
    option_env!("SPOTIFY_RS_BUILD_NUM").and_then(|b| b.parse().ok())
}

#[derive(Clone, Debug, serde::Deserialize)]
pub struct Release {
    pub build: u32,
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

impl App {
    /// In the background: checks for a new version shortly after launch and every half hour.
    pub(crate) async fn update_loop(self: Arc<Self>) {
        let Some(me) = build() else {
            log("local build: not checking for updates");
            return;
        };
        tokio::time::sleep(Duration::from_secs(5)).await;
        // Right after an update the installer was still running at launch (it started the app);
        // by now it has exited, so the downloaded installer and the old exe can be deleted.
        cleanup();
        loop {
            match latest(&self.http).await {
                Ok(Some(r)) if r.build > me => {
                    let seen = lock(&self.update).as_ref().map(|o| o.build);
                    if seen != Some(r.build) {
                        log(format!("new version available: {} (current {VERSION})", r.version));
                    }
                    *lock(&self.update) = Some(r.clone());
                    self.ui_do(move |_, ui| {
                        let g = ui.global::<AppState>();
                        if g.get_update_state().is_empty() {
                            g.set_update_state("available".into());
                        }
                        g.set_update_version(r.version.into());
                    });
                }
                Ok(_) => {}
                Err(e) => log(format!("update check failed: {e:#}")),
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    }

    /// The "Update available" button.
    pub(crate) fn update_clicked(self: &Arc<Self>, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        let state = g.get_update_state();
        if state != "available" && state != "error" {
            return;
        }
        let Some(rel) = lock(&self.update).clone() else { return };
        g.set_update_state("downloading".into());
        g.set_update_progress(0.0);
        log(format!("downloading update: {}", rel.version));
        let app = self.clone();
        self.rt.spawn(async move {
            let shown = AtomicU32::new(0);
            let r = download(&app.http, &rel, |f| {
                let pct = (f * 100.0) as u32;
                if shown.swap(pct, Ordering::Relaxed) != pct {
                    app.ui_do(move |_, ui| ui.global::<AppState>().set_update_progress(f));
                }
            })
            .await
            .and_then(|setup| start_setup(&setup));
            match r {
                Ok(()) => {
                    log(format!("update started: {}; closing the app", rel.version));
                    app.ui_do(|_, ui| {
                        ui.global::<AppState>().set_update_state("installing".into());
                        // Once this process exits, the wizard replaces the files and reopens the app.
                        let _ = slint::quit_event_loop();
                    });
                }
                Err(e) => {
                    log(format!("update failed: {e:#}"));
                    app.ui_do(|app, ui| {
                        ui.global::<AppState>().set_update_state("error".into());
                        app.toast(
                            ui,
                            lang::t(
                                "Güncelleme indirilemedi. Tekrar denemek için düğmeye bas.",
                                "The update couldn't be downloaded. Press the button to try again.",
                            ),
                        );
                    });
                }
            }
        });
    }
}

async fn latest(http: &reqwest::Client) -> Result<Option<Release>> {
    let url = format!("https://github.com/{}/releases/latest/download/latest.json", setupkit::REPO);
    let resp = http.get(&url).send().await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None); // no version published yet
    }
    Ok(Some(resp.error_for_status()?.json().await?))
}

async fn download(http: &reqwest::Client, r: &Release, progress: impl Fn(f32)) -> Result<PathBuf> {
    let prefix = format!("https://github.com/{}/releases/download/", setupkit::REPO);
    if !r.url.starts_with(&prefix) {
        bail!("unexpected download address: {}", r.url);
    }
    let dir = std::env::temp_dir().join("spotify-rs-update");
    std::fs::create_dir_all(&dir).context("could not create the temporary folder")?;
    let path = dir.join(format!("spotify-rs-setup-{}.exe", r.build));
    let mut resp = http.get(&r.url).timeout(Duration::from_secs(900)).send().await?.error_for_status()?;
    let total = resp.content_length().unwrap_or(r.size).max(1);
    let mut file = std::fs::File::create(&path).with_context(|| format!("could not write {}", path.display()))?;
    let mut hash = Sha256::new();
    let mut got = 0u64;
    while let Some(chunk) = resp.chunk().await? {
        hash.update(&chunk);
        file.write_all(&chunk)?;
        got += chunk.len() as u64;
        progress((got as f32 / total as f32).min(1.0));
    }
    file.flush()?;
    drop(file);
    let hex: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != r.size || !hex.eq_ignore_ascii_case(r.sha256.trim()) {
        let _ = std::fs::remove_file(&path);
        bail!("the downloaded file is not the right one ({got} bytes, expected {})", r.size);
    }
    Ok(path)
}

/// Starts the wizard in update mode: once this process exits, it installs into this exe's folder.
fn start_setup(setup: &Path) -> Result<()> {
    let exe = std::env::current_exe().context("could not get the path of the exe")?;
    let dir = exe.parent().context("the exe has no folder")?.to_path_buf();
    let spawn = |flags: u32| {
        let mut c = std::process::Command::new(setup);
        c.arg("--update").arg("--pid").arg(std::process::id().to_string()).arg("--dir").arg(&dir).arg("--lang").arg(lang::code());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(flags);
        }
        c.spawn()
    };
    // If the app runs in a job object, the wizard must not close with it (opens normally if that isn't allowed).
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    spawn(CREATE_BREAKAWAY_FROM_JOB).or_else(|_| spawn(0)).context("could not start the setup wizard")?;
    Ok(())
}

/// At launch: deletes the old exe left over from an update and the downloaded installers
/// (the one of a wizard that is still running can't be deleted; it waits for the next launch).
pub fn cleanup() {
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_lowercase();
                if n.starts_with("spotify-rs.old") && n.ends_with(".exe") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join("spotify-rs-update"));
}
