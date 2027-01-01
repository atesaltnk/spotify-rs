//! librespot metadata fallbacks for data the Web API doesn't give in developer mode:
//! the contents of playlists the user doesn't own, and an artist's popular songs.

use anyhow::Result;
use librespot_core::{Error, error::ErrorKind, session::Session, spotify_uri::SpotifyUri};
use librespot_metadata::{
    Album, Artist, Metadata, Playlist, Track as MTrack,
    image::{ImageSize, Images},
};
use librespot_protocol::{
    entity_extension_data::EntityExtensionData,
    extended_metadata::{BatchedEntityRequest, EntityRequest, ExtensionQuery},
    extension_kind::ExtensionKind,
    metadata as proto,
};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{sync::Semaphore, task::JoinSet};

use crate::api::{Card, Track};
use crate::lang;

pub fn img_url(images: &Images, want: ImageSize) -> String {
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

/// librespot allows itself 300 requests in 30 seconds and refuses the next ones at once, without
/// waiting. A short pause is enough then. It also waits for ever for an answer that got lost, e.g. while
/// the computer slept.
pub async fn patient<T, F, Fut>(ask: F) -> Result<T, Error>
where
    F: Fn() -> Fut,
    Fut: Future<Output = Result<T, Error>>,
{
    let mut wait = 250;
    loop {
        let r = tokio::time::timeout(Duration::from_secs(45), ask()).await;
        match r.unwrap_or_else(|_| Err(Error::deadline_exceeded("no answer"))) {
            Err(e) if e.kind == ErrorKind::ResourceExhausted && wait <= 4000 => {
                tokio::time::sleep(Duration::from_millis(wait)).await;
                wait = wait * 3 / 2;
            }
            r => return r,
        }
    }
}

/// What a failed request says about the thing that was asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trouble {
    /// There is no such thing.
    None,
    /// Something went wrong; worth another try in a while.
    Later,
    /// The request wasn't even sent, because there were too many.
    Limit,
}

pub fn trouble(e: &anyhow::Error) -> Trouble {
    match e.downcast_ref::<Error>().map(|e| e.kind) {
        Some(ErrorKind::ResourceExhausted) => Trouble::Limit,
        Some(ErrorKind::NotFound | ErrorKind::PermissionDenied | ErrorKind::InvalidArgument) | None => Trouble::None,
        Some(_) => Trouble::Later,
    }
}

/// Asks for many songs or artists in one request. What isn't in the answer is simply missing.
async fn batch(session: &Session, kind: ExtensionKind, uris: &[String]) -> Result<Vec<EntityExtensionData>, Error> {
    let mut req = BatchedEntityRequest::new();
    for uri in uris {
        let mut query = ExtensionQuery::new();
        query.extension_kind = kind.into();
        let mut entity = EntityRequest::new();
        entity.entity_uri = uri.clone();
        entity.query.push(query);
        req.entity_request.push(entity);
    }
    let res = patient(|| session.spclient().get_extended_metadata(req.clone())).await?;
    Ok(res.extended_metadata.into_iter().flat_map(|a| a.extension_data).collect())
}

/// The address and the song in one entry of the answer.
fn song_in(mut d: EntityExtensionData) -> Option<(String, Track)> {
    let mut data = d.extension_data.take()?;
    // The name is only compared with that of the type it is read as.
    data.type_url = "type.googleapis.com/spotify.metadata.Track".into();
    let msg = data.unpack::<proto::Track>().ok()??;
    Some((d.entity_uri, convert(&MTrack::try_from(&msg).ok()?)))
}

fn artist_in(mut d: EntityExtensionData) -> Option<(String, Artist)> {
    let mut data = d.extension_data.take()?;
    data.type_url = "type.googleapis.com/spotify.metadata.Artist".into();
    let msg = data.unpack::<proto::Artist>().ok()??;
    Some((d.entity_uri, Artist::try_from(&msg).ok()?))
}

/// Track info in the given order, 50 songs with each request. Songs that are missing in the answer
/// are asked for one by one; without that a list would silently come out short, or empty.
pub async fn tracks(session: &Session, uris: Vec<(SpotifyUri, i64)>) -> Vec<Track> {
    let song = |u: &SpotifyUri| if matches!(u, SpotifyUri::Track { .. }) { u.to_uri().ok() } else { None };
    let wanted: Vec<(String, i64)> = uris.iter().filter_map(|(u, added)| Some((song(u)?, *added))).collect();
    let mut found: HashMap<String, Track> = HashMap::new();
    let mut all: Vec<String> = wanted.iter().map(|w| w.0.clone()).collect();
    // A song can be in a list twice.
    all.sort_unstable();
    all.dedup();
    for part in all.chunks(50) {
        match batch(session, ExtensionKind::TRACK_V4, part).await {
            Ok(list) => found.extend(list.into_iter().filter_map(song_in)),
            Err(e) => crate::util::log(format!("could not read {} songs at once: {e}", part.len())),
        }
    }
    let missing: Vec<String> = all.into_iter().filter(|u| !found.contains_key(u)).collect();
    if !missing.is_empty() {
        let total = missing.len();
        let more = one_by_one(session, missing).await;
        crate::util::log(format!("{total} of {} songs asked for one by one, {} of them read", wanted.len(), more.len()));
        found.extend(more);
    }
    wanted.into_iter().filter_map(|(uri, added)| Some(Track { added, ..found.get(&uri)?.clone() })).collect()
}

async fn one_by_one(session: &Session, uris: Vec<String>) -> Vec<(String, Track)> {
    let sem = Arc::new(Semaphore::new(6));
    let mut set = JoinSet::new();
    for uri in uris {
        let (session, sem) = (session.clone(), sem.clone());
        set.spawn(async move {
            let _permit = sem.acquire_owned().await;
            let id = SpotifyUri::from_uri(&uri).ok()?;
            let t = patient(|| MTrack::get(&session, &id)).await.ok()?;
            Some((uri, convert(&t)))
        });
    }
    let mut out = Vec::new();
    while let Some(r) = set.join_next().await {
        out.extend(r.ok().flatten());
    }
    out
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

fn card_of(id: &str, a: &Artist) -> Card {
    let pics = if a.portraits.is_empty() { &a.portrait_group } else { &a.portraits };
    Card {
        id: format!("artist:{id}"),
        title: a.name.clone(),
        subtitle: lang::t("Sanatçı", "Artist").into(),
        img_s: img_url(pics, ImageSize::SMALL),
        img_l: img_url(pics, ImageSize::DEFAULT),
        round: true,
        ..Default::default()
    }
}

pub async fn artist_card(session: &Session, id: &str) -> Result<Card> {
    let uri = SpotifyUri::from_uri(&format!("spotify:artist:{id}"))?;
    Ok(card_of(id, &patient(|| Artist::get(session, &uri)).await?))
}

/// Cards of many artists by their ids, 25 with each request.
pub async fn artist_cards(session: &Session, ids: &[String]) -> HashMap<String, Card> {
    let mut out = HashMap::new();
    for part in ids.chunks(25) {
        let uris: Vec<String> = part.iter().map(|id| format!("spotify:artist:{id}")).collect();
        match batch(session, ExtensionKind::ARTIST_V4, &uris).await {
            Ok(list) => out.extend(list.into_iter().filter_map(artist_in).filter_map(|(uri, a)| {
                let id = uri.strip_prefix("spotify:artist:")?.to_string();
                let card = card_of(&id, &a);
                Some((id, card))
            })),
            Err(e) => crate::util::log(format!("could not read {} artists at once: {e}", part.len())),
        }
    }
    out
}

pub async fn album_card(session: &Session, id: &str) -> Result<Card> {
    let uri = SpotifyUri::from_uri(&format!("spotify:album:{id}"))?;
    let a = patient(|| Album::get(session, &uri)).await?;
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
    let pl = patient(|| Playlist::get(session, &uri)).await?;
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
    let a = patient(|| Artist::get(session, &uri)).await?;
    let list = a.top_tracks.for_country(&session.country());
    let uris: Vec<(SpotifyUri, i64)> = list.iter().take(10).map(|u| (u.clone(), 0)).collect();
    let some = !uris.is_empty();
    let songs = tracks(session, uris).await;
    if some && songs.is_empty() {
        anyhow::bail!("none of the songs could be read");
    }
    Ok(songs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry as it comes in the answer; the type's name may differ.
    fn entry(uri: &str, value: Vec<u8>) -> EntityExtensionData {
        let mut d = EntityExtensionData::new();
        d.entity_uri = uri.into();
        let data = d.extension_data.mut_or_insert_default();
        data.type_url = "type.googleapis.com/another.Name".into();
        data.value = value;
        d
    }

    #[test]
    fn songs_are_read_from_a_shared_answer() {
        // A track with nothing but its id (field 1, 16 bytes), its name (field 2) and the id of its album (field 3).
        let mut value = vec![0x0A, 16];
        value.extend([7u8; 16]);
        value.extend([0x12, 5]);
        value.extend(b"Title");
        value.extend([0x1A, 18, 0x0A, 16]);
        value.extend([9u8; 16]);
        let (uri, t) = song_in(entry("spotify:track:x", value)).expect("a song");
        assert_eq!((uri.as_str(), t.title.as_str()), ("spotify:track:x", "Title"));
        // A song Spotify has nothing about comes without content, and one with damaged content doesn't count.
        assert!(song_in(EntityExtensionData::new()).is_none());
        assert!(song_in(entry("spotify:track:y", vec![0x0A, 200])).is_none());
    }

    #[test]
    fn a_refused_request_says_nothing_about_the_thing() {
        let e = |e: Error| trouble(&anyhow::Error::from(e));
        assert_eq!(e(Error::resource_exhausted("too many")), Trouble::Limit);
        assert_eq!(e(Error::not_found("404")), Trouble::None);
        assert_eq!(e(Error::unavailable("offline")), Trouble::Later);
        assert_eq!(trouble(&anyhow::anyhow!("no radio")), Trouble::None);
    }

    #[test]
    fn a_refused_request_is_sent_again() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let count = std::cell::Cell::new(0);
        let r = rt.block_on(patient(|| {
            count.set(count.get() + 1);
            let n = count.get();
            async move { if n < 3 { Err(Error::resource_exhausted("too many")) } else { Ok(n) } }
        }));
        assert_eq!(r.ok(), Some(3));
        // Other errors aren't worth waiting for.
        let r: Result<(), Error> = rt.block_on(patient(|| async { Err(Error::not_found("404")) }));
        assert_eq!(r.unwrap_err().kind, ErrorKind::NotFound);
    }
}
