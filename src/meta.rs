//! librespot metadata fallbacks for data the Web API doesn't give in developer mode:
//! the contents of playlists the user doesn't own, and an artist's popular songs.

use anyhow::Result;
use librespot_core::{session::Session, spotify_uri::SpotifyUri};
use librespot_metadata::{
    Album, Artist, Metadata, Playlist, Track as MTrack,
    image::{ImageSize, Images},
};
use std::sync::Arc;
use tokio::{sync::Semaphore, task::JoinSet};

use crate::api::{Card, Track};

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

/// Fetches track info in order, with at most 12 requests at a time.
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
    /// "" if it has none of its own (Spotify then shows the first four albums).
    pub cover: String,
    pub items: Vec<(SpotifyUri, i64)>,
}

fn playlist_cover(pl: &Playlist) -> String {
    let a = &pl.attributes;
    let https = |u: &&String| u.starts_with("https://");
    if let Some(u) = a.format_attributes.get("image_url").filter(https) {
        return u.clone();
    }
    let sizes = &a.picture_sizes;
    let size = sizes.iter().find(|s| s.target_name == "large").or_else(|| sizes.iter().find(|s| s.target_name == "default"));
    if let Some(u) = size.map(|s| &s.url).filter(https) {
        return u.clone();
    }
    if a.picture.len() == 20 {
        let hex: String = a.picture.iter().map(|b| format!("{b:02x}")).collect();
        return format!("https://i.scdn.co/image/{hex}");
    }
    String::new()
}

pub async fn artist_card(session: &Session, id: &str) -> Result<Card> {
    let a = Artist::get(session, &SpotifyUri::from_uri(&format!("spotify:artist:{id}"))?).await?;
    let pics = if a.portraits.is_empty() { &a.portrait_group } else { &a.portraits };
    Ok(Card {
        id: format!("artist:{id}"),
        title: a.name.clone(),
        subtitle: "Sanatçı".into(),
        img_s: img_url(pics, ImageSize::SMALL),
        img_l: img_url(pics, ImageSize::DEFAULT),
        round: true,
        ..Default::default()
    })
}

pub async fn album_card(session: &Session, id: &str) -> Result<Card> {
    let a = Album::get(session, &SpotifyUri::from_uri(&format!("spotify:album:{id}"))?).await?;
    let pics = if a.covers.is_empty() { &a.cover_group } else { &a.covers };
    Ok(Card {
        id: format!("album:{id}"),
        title: a.name.clone(),
        subtitle: a.artists.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", "),
        img_s: img_url(pics, ImageSize::SMALL),
        img_l: img_url(pics, ImageSize::DEFAULT),
        ..Default::default()
    })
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
        cover: playlist_cover(&pl),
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
