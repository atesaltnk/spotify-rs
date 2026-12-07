//! Web API'nin geliştirici modunda vermediği veriler için librespot metadata yedekleri:
//! sahibi olunmayan listelerin içeriği ve sanatçının popüler şarkıları.

use anyhow::Result;
use librespot_core::{session::Session, spotify_uri::SpotifyUri};
use librespot_metadata::{
    Artist, Metadata, Playlist, Track as MTrack,
    image::{ImageSize, Images},
};
use std::sync::Arc;
use tokio::{sync::Semaphore, task::JoinSet};

use crate::api::Track;

fn img_url(images: &Images, want: ImageSize) -> String {
    let pick = images.iter().find(|i| i.size == want).or_else(|| images.iter().next());
    pick.and_then(|i| i.id.to_base16().ok())
        .map(|h| format!("https://i.scdn.co/image/{h}"))
        .unwrap_or_default()
}

pub fn convert(t: &MTrack) -> Track {
    let covers = if t.album.covers.is_empty() { &t.album.cover_group } else { &t.album.covers };
    Track {
        uri: t.id.to_uri().unwrap_or_default(),
        id: t.id.to_id().unwrap_or_default(),
        title: t.name.clone(),
        artists: t.artists.iter().map(|a| (a.id.to_id().unwrap_or_default(), a.name.clone())).collect(),
        album: t.album.name.clone(),
        album_id: t.album.id.to_id().unwrap_or_default(),
        img_s: img_url(covers, ImageSize::SMALL),
        img_l: img_url(covers, ImageSize::DEFAULT),
        duration_ms: t.duration.max(0) as u32,
        explicit: t.is_explicit,
        added: 0,
        number: t.number.max(0) as u32,
    }
}

/// Parça bilgilerini sırayı koruyarak, aynı anda en fazla 12 istekle getirir.
pub async fn tracks(session: &Session, uris: Vec<(SpotifyUri, i64)>) -> Vec<Track> {
    let sem = Arc::new(Semaphore::new(12));
    let mut set = JoinSet::new();
    for (i, (uri, added)) in uris.into_iter().enumerate() {
        let session = session.clone();
        let sem = sem.clone();
        set.spawn(async move {
            let _permit = sem.acquire_owned().await.ok()?;
            let t = MTrack::get(&session, &uri).await.ok()?;
            let mut tr = convert(&t);
            tr.added = added;
            Some((i, tr))
        });
    }
    let mut out = Vec::new();
    while let Some(r) = set.join_next().await {
        if let Ok(Some(x)) = r {
            out.push(x);
        }
    }
    out.sort_by_key(|x| x.0);
    out.into_iter().map(|x| x.1).collect()
}

pub struct PlaylistInfo {
    pub name: String,
    pub desc: String,
    pub items: Vec<(SpotifyUri, i64)>,
}

pub async fn playlist(session: &Session, id: &str) -> Result<PlaylistInfo> {
    let uri = SpotifyUri::from_uri(&format!("spotify:playlist:{id}"))?;
    let pl = Playlist::get(session, &uri).await?;
    let items = pl
        .contents
        .items
        .iter()
        .filter(|it| matches!(it.id, SpotifyUri::Track { .. }))
        .map(|it| (it.id.clone(), it.attributes.timestamp.as_timestamp_ms() / 1000))
        .collect();
    Ok(PlaylistInfo {
        name: pl.attributes.name.clone(),
        desc: crate::util::clean_desc(&pl.attributes.description),
        items,
    })
}

pub async fn artist_top(session: &Session, id: &str) -> Result<Vec<Track>> {
    let uri = SpotifyUri::from_uri(&format!("spotify:artist:{id}"))?;
    let a = Artist::get(session, &uri).await?;
    let list = a.top_tracks.for_country(&session.country());
    let uris = list.iter().take(10).map(|u| (u.clone(), 0)).collect();
    Ok(tracks(session, uris).await)
}
