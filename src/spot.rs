//! Spotify's own client endpoints (through the librespot session) for things the Web API doesn't
//! give new apps: autoplay (similar songs), song radio, time-synced lyrics, song credits, artist
//! biography and similar artists.

use crate::lang;
use crate::meta::{img_url, patient};
use anyhow::{Result, anyhow};
use librespot_core::{session::Session, spotify_uri::SpotifyUri};
use librespot_metadata::{Artist, Metadata, image::ImageSize};
use librespot_protocol::autoplay_context_request::AutoplayContextRequest;
use serde_json::Value;

/// Similar songs to play when a context (playlist, album, artist or a single song) ends.
/// `recent`: the latest played tracks (so they aren't recommended again). The second value
/// returned is the address of the next page (empty if there is none).
pub async fn autoplay(session: &Session, context_uri: &str, recent: &[String]) -> Result<(Vec<String>, String)> {
    let mut req = AutoplayContextRequest::new();
    req.set_context_uri(context_uri.to_string());
    req.recent_track_uri = recent.to_vec();
    let ctx = patient(|| session.spclient().get_autoplay_context(&req)).await?;
    let mut uris = Vec::new();
    let mut next = String::new();
    for p in &ctx.pages {
        uris.extend(p.tracks.iter().map(|t| t.uri().to_string()).filter(|u| u.starts_with("spotify:track:")));
        if next.is_empty() {
            next = p.next_page_url().to_string();
        }
    }
    Ok((uris, next))
}

/// The next page of autoplay (`hm://radio-apollo/...`).
pub async fn autoplay_more(session: &Session, next_url: &str) -> Result<(Vec<String>, String)> {
    let b = session.spclient().get_next_page(next_url).await.map_err(|e| anyhow!("{e}"))?;
    let v: Value = serde_json::from_slice(&b)?;
    let uris = v["tracks"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| t["uri"].as_str())
                .filter(|u| u.starts_with("spotify:track:"))
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    Ok((uris, v["next_page_url"].as_str().unwrap_or("").to_string()))
}

/// Radio of a song, artist, album or playlist: Spotify gives it as a playlist; returns the playlist id.
pub async fn radio_playlist(session: &Session, track_uri: &str) -> Result<String> {
    let uri = SpotifyUri::from_uri(track_uri)?;
    let b = patient(|| session.spclient().get_radio_for_track(&uri)).await?;
    let v: Value = serde_json::from_slice(&b)?;
    v["mediaItems"]
        .as_array()
        .and_then(|a| a.iter().find_map(|m| m["uri"].as_str()))
        .and_then(|u| u.strip_prefix("spotify:playlist:"))
        .map(String::from)
        .ok_or_else(|| anyhow!(lang::t("Spotify bunun için radyo vermedi", "Spotify has no radio for this")))
}

/// When playlists were added to the library: `spotify:playlist:ID` → Unix seconds. The Web API doesn't
/// give this; it is in the account's root list.
pub async fn playlist_dates(session: &Session) -> Result<std::collections::HashMap<String, i64>> {
    let user = session.username();
    let path = format!("/playlist/v2/user/{user}/rootlist?decorate=attributes&from=0&length=500");
    let b = patient(|| session.spclient().request_as_json(&reqwest::Method::GET, &path, None, None)).await?;
    let v: Value = serde_json::from_slice(&b)?;
    let mut out = std::collections::HashMap::new();
    for it in v["contents"]["items"].as_array().into_iter().flatten() {
        let ts = &it["attributes"]["timestamp"];
        let ms = ts.as_i64().or_else(|| ts.as_str().and_then(|s| s.parse().ok())).unwrap_or(0);
        if let (Some(u), true) = (it["uri"].as_str(), ms > 0) {
            out.insert(u.to_string(), ms / 1000);
        }
    }
    Ok(out)
}

/// Somebody who worked on a song.
#[derive(Clone, Debug, Default)]
pub struct Credit {
    /// The heading of the role in the credits dialog.
    pub group: String,
    /// What this person did, for the card in the "Now playing" panel.
    pub role: String,
    pub name: String,
    /// Artist id or "".
    pub id: String,
    /// One of the artists of the song.
    pub artist: bool,
}

impl Credit {
    /// An artist of the song, when Spotify has no credits for it.
    pub fn performer(id: &str, name: &str) -> Self {
        Credit {
            group: lang::t("Seslendirenler", "Performed by").into(),
            role: lang::t("Ana sanatçı", "Main artist").into(),
            name: name.into(),
            id: id.into(),
            artist: true,
        }
    }
}

/// Who worked on a song, and where the information comes from.
pub async fn credits(session: &Session, track_id: &str) -> Result<(Vec<Credit>, String)> {
    let path = format!("/track-credits-view/v0/experimental/{track_id}/credits");
    let b = patient(|| session.spclient().request_as_json(&reqwest::Method::GET, &path, None, None)).await?;
    let v: Value = serde_json::from_slice(&b)?;
    let mut out = Vec::new();
    for role in v["roleCredits"].as_array().into_iter().flatten() {
        let title = role["roleTitle"].as_str().unwrap_or("");
        let (group, did) = match title {
            "Performers" => (lang::t("Seslendirenler", "Performed by"), lang::t("Ana sanatçı", "Main artist")),
            "Writers" | "Songwriters" | "Composition & Lyrics" => (lang::t("Yazanlar", "Written by"), lang::t("Yazar", "Writer")),
            "Producers" | "Production & Engineering" => {
                (lang::t("Prodüktörler", "Produced by"), lang::t("Prodüktör", "Producer"))
            }
            other => (other, other),
        };
        for a in role["artists"].as_array().into_iter().flatten() {
            let name = a["name"].as_str().unwrap_or("");
            let id = a["uri"].as_str().and_then(|u| u.strip_prefix("spotify:artist:")).unwrap_or("");
            if !name.is_empty() {
                let guest = a["subroles"].as_array().into_iter().flatten().any(|s| {
                    s.as_str().is_some_and(|s| s.to_ascii_lowercase().contains("featured"))
                });
                out.push(Credit {
                    group: group.into(),
                    role: if guest { lang::t("Konuk sanatçı", "Featured artist") } else { did }.into(),
                    name: name.into(),
                    id: id.into(),
                    artist: title == "Performers",
                });
            }
        }
    }
    let sources: Vec<&str> = v["sourceNames"].as_array().into_iter().flatten().filter_map(|s| s.as_str()).collect();
    let source = if sources.is_empty() { String::new() } else { tr!("Kaynak: {}", "Source: {}", sources.join(", ")) };
    Ok((out, source))
}

/// The podcast's publisher, which the Web API no longer gives.
pub async fn show_publisher(session: &Session, id: &str) -> Result<String> {
    let uri = SpotifyUri::from_uri(&format!("spotify:show:{id}"))?;
    Ok(librespot_metadata::Show::get(session, &uri).await?.publisher)
}

#[derive(Clone, Debug, Default)]
pub struct LyricLine {
    pub start_ms: u32,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Lyrics {
    /// Whether the lines are time-synced (LINE_SYNCED); if not, only the text is shown.
    pub synced: bool,
    pub lines: Vec<LyricLine>,
    /// ARGB; Spotify picks it from the cover colour.
    pub bg: u32,
    pub text: u32,
    pub highlight: u32,
    pub provider: String,
}

fn argb(v: &Value, fallback: u32) -> u32 {
    v.as_i64().map(|x| x as u32).unwrap_or(fallback)
}

/// Time-synced lyrics. `Ok(None)` if there are no lyrics.
pub async fn lyrics(session: &Session, track_uri: &str) -> Result<Option<Lyrics>> {
    let SpotifyUri::Track { id } = SpotifyUri::from_uri(track_uri)? else { return Ok(None) };
    let b = match session.spclient().get_lyrics(&id).await {
        Ok(b) => b,
        // Spotify returns 404 for a track without lyrics.
        Err(e) if e.to_string().contains("404") || e.to_string().to_lowercase().contains("not found") => return Ok(None),
        Err(e) => return Err(anyhow!("{e}")),
    };
    let v: Value = serde_json::from_slice(&b)?;
    let l = &v["lyrics"];
    let lines: Vec<LyricLine> = l["lines"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| LyricLine {
                    start_ms: x["startTimeMs"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
                    text: x["words"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    if lines.is_empty() {
        return Ok(None);
    }
    Ok(Some(Lyrics {
        synced: l["syncType"].as_str() == Some("LINE_SYNCED"),
        lines,
        bg: argb(&v["colors"]["background"], 0xff53_5353),
        text: argb(&v["colors"]["text"], 0xff00_0000),
        highlight: argb(&v["colors"]["highlightText"], 0xffff_ffff),
        provider: l["providerDisplayName"].as_str().unwrap_or("").to_string(),
    }))
}

/// Strips link tags and HTML character references from the biography text.
pub fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    unescape(&out).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The characters that HTML character references stand for.
pub fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

/// The artist's biography as Spotify gives it (HTML), and the addresses of the pictures next to it.
pub async fn biography(session: &Session, artist_id: &str) -> Result<(String, Vec<String>)> {
    let uri = SpotifyUri::from_uri(&format!("spotify:artist:{artist_id}"))?;
    let a = patient(|| Artist::get(session, &uri)).await?;
    let Some(b) = a.biographies.first() else { return Ok(Default::default()) };
    let mut pictures: Vec<String> = Vec::new();
    for group in &b.portrait_group {
        let url = img_url(group, ImageSize::LARGE);
        if !url.is_empty() && !pictures.contains(&url) {
            pictures.push(url);
        }
    }
    Ok((b.text.clone(), pictures))
}

#[derive(Clone, Debug, Default)]
pub struct ArtistExtras {
    pub bio: String,
    /// (id, name)
    pub related: Vec<(String, String)>,
}

/// The artist's biography and "Fans also like" (from Spotify's artist station).
pub async fn artist_extras(session: &Session, artist_id: &str) -> Result<ArtistExtras> {
    let uri_s = format!("spotify:artist:{artist_id}");
    let uri = SpotifyUri::from_uri(&uri_s)?;
    let mut out = ArtistExtras::default();
    if let Ok(a) = patient(|| Artist::get(session, &uri)).await {
        if let Some(b) = a.biographies.first() {
            out.bio = strip_html(&b.text);
        }
    }
    out.related = related(session, artist_id).await.unwrap_or_default();
    Ok(out)
}

/// Artists like this one: (id, name).
pub async fn related(session: &Session, artist_id: &str) -> Result<Vec<(String, String)>> {
    let uri = format!("spotify:artist:{artist_id}");
    let b = patient(|| session.spclient().get_apollo_station("stations", &uri, Some(1), vec![], false)).await?;
    let v: Value = serde_json::from_slice(&b)?;
    let list = v["related_artists"].as_array().into_iter().flatten();
    Ok(list
        .filter_map(|r| {
            let id = r["artistUri"].as_str().and_then(|u| u.strip_prefix("spotify:artist:")).unwrap_or("");
            let name = r["artistName"].as_str().unwrap_or("");
            (!id.is_empty() && id != artist_id && !name.is_empty()).then(|| (id.to_string(), name.to_string()))
        })
        .collect())
}

/// What the account played lately on any device: address and time (Unix seconds), newest first.
pub async fn played_contexts(session: &Session) -> Result<Vec<(String, i64)>> {
    let user = session.username();
    let path = format!(
        "/recently-played/v3/user/{user}/recently-played?format=json&offset=0&limit=50&filter=default,collection-new-episodes&market=from_token"
    );
    let b = patient(|| session.spclient().request_as_json(&reqwest::Method::GET, &path, None, None)).await?;
    let v: Value = serde_json::from_slice(&b)?;
    let list = v["playContexts"].as_array().into_iter().flatten();
    Ok(list
        .filter_map(|c| {
            let t = &c["lastPlayedTime"];
            let ms = t.as_i64().or_else(|| t.as_str().and_then(|s| s.parse().ok())).unwrap_or(0);
            Some((c["uri"].as_str()?.to_string(), if ms > 100_000_000_000 { ms / 1000 } else { ms }))
        })
        .collect())
}

/// Addresses of all playlists in the library, also those the Web API leaves out.
pub async fn library_uris(session: &Session) -> Result<Vec<String>> {
    Ok(playlist_dates(session).await?.into_keys().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_links_and_entities() {
        assert_eq!(strip_html("A <a href=\"x\">B</a> &amp; C\n D"), "A B & C D");
    }
}
