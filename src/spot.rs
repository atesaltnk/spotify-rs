//! Spotify's own client endpoints (through the librespot session) for things the Web API doesn't
//! give new apps: autoplay (similar songs), song radio, time-synced lyrics, artist biography and
//! similar artists.

use anyhow::{Result, anyhow};
use librespot_core::{session::Session, spotify_uri::SpotifyUri};
use librespot_metadata::{Artist, Metadata};
use librespot_protocol::autoplay_context_request::AutoplayContextRequest;
use serde_json::Value;

/// Similar songs to play when a context (playlist, album, artist or a single song) ends.
/// `recent`: the latest played tracks (so they aren't recommended again). The second value
/// returned is the address of the next page (empty if there is none).
pub async fn autoplay(session: &Session, context_uri: &str, recent: &[String]) -> Result<(Vec<String>, String)> {
    let mut req = AutoplayContextRequest::new();
    req.set_context_uri(context_uri.to_string());
    req.recent_track_uri = recent.to_vec();
    let ctx = session.spclient().get_autoplay_context(&req).await.map_err(|e| anyhow!("{e}"))?;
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

/// Song radio: Spotify gives it as a playlist; returns the playlist id.
pub async fn radio_playlist(session: &Session, track_uri: &str) -> Result<String> {
    let uri = SpotifyUri::from_uri(track_uri)?;
    let b = session.spclient().get_radio_for_track(&uri).await.map_err(|e| anyhow!("{e}"))?;
    let v: Value = serde_json::from_slice(&b)?;
    v["mediaItems"]
        .as_array()
        .and_then(|a| a.iter().find_map(|m| m["uri"].as_str()))
        .and_then(|u| u.strip_prefix("spotify:playlist:"))
        .map(String::from)
        .ok_or_else(|| anyhow!("Spotify bu şarkı için radyo vermedi"))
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
    let out = out
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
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
    if let Ok(a) = Artist::get(session, &uri).await {
        if let Some(b) = a.biographies.first() {
            out.bio = strip_html(&b.text);
        }
    }
    if let Ok(b) = session.spclient().get_apollo_station("stations", &uri_s, Some(1), vec![], false).await {
        let v: Value = serde_json::from_slice(&b).unwrap_or_default();
        if let Some(a) = v["related_artists"].as_array() {
            for r in a {
                let id = r["artistUri"].as_str().and_then(|u| u.strip_prefix("spotify:artist:")).unwrap_or("");
                let name = r["artistName"].as_str().unwrap_or("");
                if !id.is_empty() && id != artist_id && !name.is_empty() {
                    out.related.push((id.to_string(), name.to_string()));
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_links_and_entities() {
        assert_eq!(strip_html("A <a href=\"x\">B</a> &amp; C\n D"), "A B & C D");
    }
}
