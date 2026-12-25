//! Audio through librespot: session, player and software volume.

use anyhow::{Context, Result};
use librespot_core::{Error, authentication::Credentials, cache::Cache, config::SessionConfig, error::ErrorKind, session::Session};
use librespot_playback::{
    audio_backend,
    config::{AudioFormat, Bitrate, NormalisationMethod, PlayerConfig},
    mixer::{Mixer, MixerConfig, softmixer::SoftMixer},
    player::Player,
};
use std::{path::PathBuf, sync::Arc};

use crate::lang;
use crate::util::config_dir;

/// librespot's own client; the fallback sign-in for the playback session uses it.
pub const PLAYER_CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
pub const PLAYER_REDIRECT: &str = "http://127.0.0.1:8989/login";

pub struct Engine {
    pub session: Session,
    pub player: Arc<Player>,
    pub mixer: Arc<SoftMixer>,
}

pub fn cache() -> Result<Cache> {
    let dir = config_dir();
    Cache::new(Some(dir.join("librespot")), Some(dir.join("librespot")), Some(dir.join("audio-cache")), Some(1 << 30))
        .context(lang::t("librespot önbelleği açılamadı", "the librespot cache couldn't be opened"))
}

/// Which client the saved playback credential was obtained with. Spotify's metadata service (login5)
/// accepts a saved credential only with the id of the client that created it.
fn client_id_file() -> PathBuf {
    config_dir().join("librespot").join("client_id.txt")
}

pub fn saved_client_id() -> Option<String> {
    let s = std::fs::read_to_string(client_id_file()).ok()?;
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

pub fn forget_credentials() {
    let dir = config_dir().join("librespot");
    let _ = std::fs::remove_file(dir.join("credentials.json"));
    let _ = std::fs::remove_file(dir.join("client_id.txt"));
}

/// Opens the playback session. Without `client_id`, librespot's own client is used.
/// The session isn't considered ready until it is confirmed that a metadata token can be obtained:
/// without that token neither track info nor audio arrives, the connection only looks open.
pub async fn connect(creds: Credentials, client_id: Option<&str>) -> Result<Session> {
    let mut config = SessionConfig::default();
    if let Some(id) = client_id {
        config.client_id = id.to_string();
    }
    let used = config.client_id.clone();
    let session = Session::new(config, Some(cache()?));
    session.connect(creds, true).await?;
    if let Err(e) = session.login5().auth_token().await {
        session.shutdown();
        return Err(
            anyhow::Error::from(e).context(lang::t("meta veri anahtarı alınamadı", "the metadata key couldn't be loaded"))
        );
    }
    let _ = std::fs::write(client_id_file(), used);
    Ok(session)
}

/// Whether Spotify refused the credential. Everything else that can go wrong (no network yet after the
/// computer woke up, a server that is down) says nothing about it.
pub fn refused(e: &anyhow::Error) -> bool {
    let Some(e) = e.downcast_ref::<Error>() else { return false };
    let no = matches!(
        e.kind,
        ErrorKind::PermissionDenied | ErrorKind::Unauthenticated | ErrorKind::InvalidArgument | ErrorKind::FailedPrecondition | ErrorKind::Unimplemented
    );
    // A firewall can deny permission as well.
    no && !e.error.is::<std::io::Error>()
}

pub fn build(session: Session, volume: f32) -> Result<Engine> {
    let mixer = Arc::new(SoftMixer::open(MixerConfig::default())?);
    mixer.set_volume((volume.clamp(0.0, 1.0) * 65535.0) as u16);
    let backend = audio_backend::find(None).context(lang::t("ses çıkışı bulunamadı", "no audio output was found"))?;
    let config = PlayerConfig {
        bitrate: Bitrate::Bitrate320,
        gapless: true,
        normalisation: true,
        normalisation_method: NormalisationMethod::Basic,
        ..Default::default()
    };
    let player = Player::new(config, session.clone(), mixer.get_soft_volume(), move || {
        backend(None, AudioFormat::default())
    });
    Ok(Engine { session, player, mixer })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_refusal_costs_the_saved_credential() {
        let e = |e: Error| refused(&anyhow::Error::from(e).context("no token"));
        assert!(e(Error::permission_denied("Login failed with reason: Bad credentials")));
        assert!(e(Error::failed_precondition("Login request was denied")));
        // The network isn't there (yet), or a firewall is in the way.
        assert!(!e(Error::unavailable("no route to host")));
        assert!(!e(Error::deadline_exceeded("timed out")));
        assert!(!e(Error::from(std::io::Error::from(std::io::ErrorKind::PermissionDenied))));
        assert!(!refused(&anyhow::anyhow!("something else")));
    }
}
