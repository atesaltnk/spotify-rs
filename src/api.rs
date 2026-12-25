//! Spotify Web API client (with the user's own Client ID) and data conversions.
//! 2026 developer mode rules: no batch endpoints, search returns at most 10 results,
//! the library goes through /me/library, playlist items only for playlists the user owns.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{sync::Arc, time::Duration};

use crate::{
    lang,
    oauth::{self, Token},
    util::{self, enc, log, now_secs},
};

pub const WEB_REDIRECT: &str = "http://127.0.0.1:8898/login";
pub const SCOPES: &[&str] = &[
    "streaming",
    "user-read-private",
    "user-read-email",
    "user-read-playback-state",
    "user-modify-playback-state",
    "user-library-read",
    "user-library-modify",
    "playlist-read-private",
    "playlist-read-collaborative",
    "user-read-recently-played",
    "user-top-read",
    "user-follow-read",
    "playlist-modify-public",
    "playlist-modify-private",
    "user-follow-modify",
];

/// Scopes a saved session must have to count as valid. The playlist editing and follow scopes
/// were added later: if those are missing the session stays signed in, and they are requested
/// once on first use.
pub const BASE_SCOPES: &[&str] = &[
    "streaming",
    "user-read-private",
    "user-read-email",
    "user-read-playback-state",
    "user-modify-playback-state",
    "user-library-read",
    "user-library-modify",
    "playlist-read-private",
    "playlist-read-collaborative",
    "user-read-recently-played",
    "user-top-read",
    "user-follow-read",
];

/// Scopes needed to create/edit playlists and to follow artists.
pub const MODIFY_SCOPES: &[&str] = &["playlist-modify-public", "playlist-modify-private", "user-follow-modify"];

#[derive(Clone, Debug, Default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub active: bool,
}

#[derive(Debug)]
pub struct HttpError {
    pub status: u16,
    pub msg: String,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&tr!("Spotify {} yanıtı verdi: {}", "Spotify answered {}: {}", self.status, self.msg))
    }
}

impl std::error::Error for HttpError {}

pub fn http_status(e: &anyhow::Error) -> Option<u16> {
    e.downcast_ref::<HttpError>().map(|h| h.status)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub uri: String,
    pub id: String,
    pub title: String,
    pub artists: Vec<(String, String)>,
    pub album: String,
    pub album_id: String,
    pub img_s: String,
    pub img_l: String,
    pub duration_ms: u32,
    pub explicit: bool,
    pub added: i64,
    pub number: u32,
}

impl Track {
    pub fn artist_line(&self) -> String {
        self.artists.iter().map(|a| a.1.as_str()).collect::<Vec<_>>().join(", ")
    }
    pub fn artist_id(&self) -> String {
        self.artists.first().map(|a| a.0.clone()).unwrap_or_default()
    }
}

/// A podcast episode.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Episode {
    pub uri: String,
    pub id: String,
    pub title: String,
    pub show_id: String,
    pub show: String,
    pub desc: String,
    /// Release time (Unix seconds, midnight UTC).
    pub at: i64,
    pub duration_ms: u32,
    pub img_s: String,
    pub img_l: String,
    pub explicit: bool,
}

impl Episode {
    /// In the queue an episode is a track whose "artist" is the podcast (`show:ID`).
    pub fn to_track(&self) -> Track {
        Track {
            uri: self.uri.clone(),
            id: self.id.clone(),
            title: self.title.clone(),
            artists: vec![(format!("show:{}", self.show_id), self.show.clone())],
            img_s: self.img_s.clone(),
            img_l: self.img_l.clone(),
            duration_ms: self.duration_ms,
            explicit: self.explicit,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    /// "liked" | "playlist:ID" | "album:ID" | "artist:ID" | "show:ID" | "track:ID:ALBUMID" |
    /// "episode:ID" | "radio:artist:ID" | "radio:track:ID" | "mix:NAME" (a list the app makes)
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub img_s: String,
    pub img_l: String,
    pub round: bool,
    pub liked: bool,
    pub owner_id: String,
    pub owner_name: String,
    pub desc: String,
    pub total: u32,
    /// Cover drawn from the picture: 1 artist radio, 2 mix.
    pub art: u8,
    /// The name is on the cover (radio, mix, This Is), so a card doesn't write it again.
    pub bare: bool,
    /// When it was added to the library (0 if Spotify doesn't tell).
    pub added: i64,
    /// Own playlists: visible to everyone or not.
    pub public: Option<bool>,
    /// Release time of an album (artist pages and "What's new").
    pub released: i64,
}

#[derive(Clone, Debug, Default)]
pub struct User {
    pub id: String,
    pub name: String,
    pub img: String,
    pub img_l: String,
    pub followers: u32,
}

pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

pub struct AlbumInfo {
    pub card: Card,
    pub artists: Vec<(String, String)>,
    pub year: String,
    pub kind: String,
    pub tracks: Vec<Track>,
    /// e.g. "6 Ağustos 2021" (Turkish month names, like the rest of the UI)
    pub release: String,
    /// "© 2021 …", "℗ 2021 …"
    pub copyrights: Vec<String>,
}

pub struct ArtistInfo {
    pub name: String,
    pub img_s: String,
    pub img_l: String,
    pub genres: Vec<String>,
}

#[derive(Default)]
pub struct SearchRes {
    pub tracks: Vec<Track>,
    pub artists: Vec<Card>,
    pub albums: Vec<Card>,
    pub playlists: Vec<Card>,
    pub shows: Vec<Card>,
    pub episodes: Vec<Episode>,
}

static EMPTY: Vec<Value> = Vec::new();

fn arr(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap_or(&EMPTY)
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_string()
}

/// The album copyright line starts with "©" (C) or "℗" (P), as on Spotify.
fn copyright_line(c: &Value) -> Option<String> {
    let text = c["text"].as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    let sym = if c["type"].as_str() == Some("P") { "℗" } else { "©" };
    for (prefix, mark) in [("(P)", "℗"), ("(p)", "℗"), ("(C)", "©"), ("(c)", "©")] {
        if let Some(rest) = text.strip_prefix(prefix) {
            return Some(format!("{mark} {}", rest.trim_start()));
        }
    }
    if text.starts_with('©') || text.starts_with('℗') {
        return Some(text.to_string());
    }
    Some(format!("{sym} {text}"))
}

pub fn pick_img(images: &Value, target: u32) -> String {
    let mut best: Option<(u32, &str)> = None;
    let mut largest: Option<(u32, &str)> = None;
    let mut any: Option<&str> = None;
    for im in arr(images) {
        let Some(url) = im["url"].as_str() else { continue };
        any.get_or_insert(url);
        let w = im["width"].as_u64().unwrap_or(0) as u32;
        if w == 0 {
            continue;
        }
        if w >= target && best.is_none_or(|(bw, _)| w < bw) {
            best = Some((w, url));
        }
        if largest.is_none_or(|(lw, _)| w > lw) {
            largest = Some((w, url));
        }
    }
    best.or(largest).map(|(_, u)| u).or(any).unwrap_or("").to_string()
}

pub fn parse_track(v: &Value) -> Option<Track> {
    let uri = v["uri"].as_str()?;
    if !uri.starts_with("spotify:track:") {
        return None;
    }
    let artists = arr(&v["artists"]).iter().map(|a| (s(a, "id"), s(a, "name"))).collect();
    let album = &v["album"];
    Some(Track {
        uri: uri.to_string(),
        id: v["id"].as_str().unwrap_or(&uri[14..]).to_string(),
        title: s(v, "name"),
        artists,
        album: s(album, "name"),
        album_id: s(album, "id"),
        img_s: pick_img(&album["images"], 64),
        img_l: pick_img(&album["images"], 300),
        duration_ms: v["duration_ms"].as_u64().unwrap_or(0) as u32,
        explicit: v["explicit"].as_bool().unwrap_or(false),
        added: 0,
        number: v["track_number"].as_u64().unwrap_or(0) as u32,
    })
}

/// `show`: the podcast, when the episode itself doesn't carry it (`/shows/{id}/episodes`).
pub fn parse_episode(v: &Value, show: Option<(&str, &str)>) -> Option<Episode> {
    let id = v["id"].as_str()?;
    let (show_id, show_name) = match show {
        Some((i, n)) => (i.to_string(), n.to_string()),
        None => (s(&v["show"], "id"), s(&v["show"], "name")),
    };
    let images = if arr(&v["images"]).is_empty() { &v["show"]["images"] } else { &v["images"] };
    Some(Episode {
        uri: format!("spotify:episode:{id}"),
        id: id.to_string(),
        title: s(v, "name"),
        show_id,
        show: show_name,
        desc: util::clean_desc(v["description"].as_str().unwrap_or("")),
        at: release_ts(v),
        duration_ms: v["duration_ms"].as_u64().unwrap_or(0) as u32,
        img_s: pick_img(images, 64),
        img_l: pick_img(images, 300),
        explicit: v["explicit"].as_bool().unwrap_or(false),
    })
}

/// `release_date` ("2026-12-04", "2026-12" or "2026") as Unix seconds.
fn release_ts(v: &Value) -> i64 {
    let d = v["release_date"].as_str().unwrap_or("");
    let full = match d.len() {
        4 => format!("{d}-01-01"),
        7 => format!("{d}-01"),
        _ => d.to_string(),
    };
    util::parse_iso(&format!("{full}T00:00:00Z")).unwrap_or(0)
}

pub fn show_card(v: &Value) -> Option<Card> {
    let id = v["id"].as_str()?;
    let publisher = s(v, "publisher");
    Some(Card {
        id: format!("show:{id}"),
        title: s(v, "name"),
        subtitle: if publisher.is_empty() { "Podcast".into() } else { publisher.clone() },
        img_s: pick_img(&v["images"], 64),
        img_l: pick_img(&v["images"], 300),
        owner_name: publisher,
        desc: util::clean_desc(v["description"].as_str().unwrap_or("")),
        total: v["total_episodes"].as_u64().unwrap_or(0) as u32,
        ..Default::default()
    })
}

pub fn episode_card(e: &Episode) -> Card {
    Card {
        id: format!("episode:{}", e.id),
        title: e.title.clone(),
        subtitle: e.show.clone(),
        img_s: e.img_s.clone(),
        img_l: e.img_l.clone(),
        released: e.at,
        ..Default::default()
    }
}

pub fn playlist_card(p: &Value) -> Option<Card> {
    let id = p["id"].as_str()?;
    let owner = p["owner"]["display_name"].as_str().or(p["owner"]["id"].as_str()).unwrap_or("").to_string();
    let total = p["items"]["total"].as_u64().or(p["tracks"]["total"].as_u64()).unwrap_or(0) as u32;
    Some(Card {
        id: format!("playlist:{id}"),
        title: s(p, "name"),
        subtitle: tr!("Çalma listesi • {owner}", "Playlist • {owner}"),
        img_s: pick_img(&p["images"], 64),
        img_l: pick_img(&p["images"], 300),
        owner_id: s(&p["owner"], "id"),
        owner_name: owner,
        desc: util::clean_desc(p["description"].as_str().unwrap_or("")),
        total,
        public: p["public"].as_bool(),
        ..Default::default()
    })
}

pub fn album_kind(a: &Value) -> &'static str {
    match a["album_type"].as_str().unwrap_or("") {
        "single" => {
            if a["total_tracks"].as_u64().unwrap_or(1) > 3 { "EP" } else { "Single" }
        }
        "compilation" => lang::t("Derleme", "Compilation"),
        _ => lang::t("Albüm", "Album"),
    }
}

pub fn artists_of(v: &Value) -> Vec<(String, String)> {
    arr(&v["artists"]).iter().map(|a| (s(a, "id"), s(a, "name"))).collect()
}

fn names(list: &[(String, String)]) -> String {
    list.iter().map(|a| a.1.as_str()).collect::<Vec<_>>().join(", ")
}

pub fn album_card(a: &Value, subtitle: String) -> Option<Card> {
    let id = a["id"].as_str()?;
    Some(Card {
        id: format!("album:{id}"),
        title: s(a, "name"),
        subtitle,
        img_s: pick_img(&a["images"], 64),
        img_l: pick_img(&a["images"], 300),
        total: a["total_tracks"].as_u64().unwrap_or(0) as u32,
        released: release_ts(a),
        ..Default::default()
    })
}

pub fn artist_card(a: &Value) -> Option<Card> {
    let id = a["id"].as_str()?;
    Some(Card {
        id: format!("artist:{id}"),
        title: s(a, "name"),
        subtitle: lang::t("Sanatçı", "Artist").into(),
        img_s: pick_img(&a["images"], 64),
        img_l: pick_img(&a["images"], 300),
        round: true,
        ..Default::default()
    })
}

pub fn track_card(t: &Track) -> Card {
    Card {
        id: format!("track:{}:{}", t.id, t.album_id),
        title: t.title.clone(),
        subtitle: t.artist_line(),
        img_s: t.img_s.clone(),
        img_l: t.img_l.clone(),
        ..Default::default()
    }
}

fn parse_entries(page: &Value) -> Vec<Track> {
    let mut out = Vec::new();
    for e in arr(&page["items"]) {
        let t = if e["item"].is_object() { &e["item"] } else { &e["track"] };
        if let Some(mut tr) = parse_track(t) {
            tr.added = e["added_at"].as_str().and_then(util::parse_iso).unwrap_or(0);
            out.push(tr);
        }
    }
    out
}

fn auth_path() -> std::path::PathBuf {
    util::config_dir().join("auth.json")
}

pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("spotify-rs/0.2")
        .timeout(Duration::from_secs(25))
        .build()
        .unwrap_or_default()
}

/// Downloads the image and scales it down to the requested size (only if needed).
pub async fn fetch_image(http: &reqwest::Client, url: &str, size: u32) -> Option<Rgba> {
    if url.is_empty() {
        return None;
    }
    let bytes = http.get(url).send().await.ok()?.error_for_status().ok()?.bytes().await.ok()?;
    tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&bytes).ok()?;
        let img = if img.width() > size + size / 4 || img.height() > size + size / 4 { img.thumbnail(size, size) } else { img };
        let rgba = img.to_rgba8();
        Some(Rgba { w: rgba.width(), h: rgba.height(), data: rgba.into_raw() })
    })
    .await
    .ok()?
}

pub struct Api {
    http: reqwest::Client,
    pub client_id: String,
    token: tokio::sync::Mutex<Token>,
}

impl Api {
    pub fn new(client_id: String, token: Token, http: reqwest::Client) -> Arc<Self> {
        Arc::new(Api { http, client_id, token: tokio::sync::Mutex::new(token) })
    }

    /// Opens the session with the saved refresh token. None if nothing is saved or scopes are missing.
    pub async fn from_saved(client_id: &str, http: reqwest::Client) -> Result<Option<Arc<Self>>> {
        let Ok(txt) = std::fs::read_to_string(auth_path()) else { return Ok(None) };
        let v: Value = serde_json::from_str(&txt).unwrap_or(Value::Null);
        let rt = v["refresh_token"].as_str().unwrap_or("");
        if rt.is_empty() || v["client_id"].as_str() != Some(client_id) {
            return Ok(None);
        }
        let saved: Vec<&str> = v["scopes"].as_str().unwrap_or("").split_whitespace().collect();
        if !BASE_SCOPES.iter().all(|s| saved.contains(s)) {
            log("the saved session lacks some required scopes; signing in again is needed");
            return Ok(None);
        }
        let mut tok = match oauth::refresh(&http, client_id, rt).await {
            Ok(t) => t,
            Err(e) => {
                if let Some(te) = e.downcast_ref::<oauth::TokenError>() {
                    if te.status == 400 || te.status == 401 {
                        log(format!("saved session is invalid: {te}"));
                        return Ok(None);
                    }
                }
                return Err(e);
            }
        };
        if tok.scopes.is_empty() {
            tok.scopes = saved.iter().map(|s| s.to_string()).collect();
        }
        let api = Api::new(client_id.to_string(), tok.clone(), http);
        api.save(&tok);
        Ok(Some(api))
    }

    pub fn save(&self, t: &Token) {
        let v = serde_json::json!({
            "client_id": self.client_id,
            "refresh_token": t.refresh,
            "scopes": t.scopes.join(" "),
        });
        let _ = std::fs::create_dir_all(util::config_dir());
        let _ = std::fs::write(auth_path(), v.to_string());
    }

    pub fn forget() {
        let _ = std::fs::remove_file(auth_path());
    }

    pub async fn has_scopes(&self, need: &[&str]) -> bool {
        let t = self.token.lock().await;
        need.iter().all(|n| t.scopes.iter().any(|s| s == n))
    }

    /// Switches to the new token obtained with extra scopes (without signing out).
    pub async fn set_token(&self, t: Token) {
        let mut cur = self.token.lock().await;
        *cur = t;
        self.save(&cur);
    }

    pub async fn access_token(&self) -> Result<String> {
        let mut t = self.token.lock().await;
        if t.expires_at - 60 <= now_secs() {
            let new = oauth::refresh(&self.http, &self.client_id, &t.refresh).await?;
            let changed = new.refresh != t.refresh;
            let scopes = if new.scopes.is_empty() { t.scopes.clone() } else { new.scopes.clone() };
            *t = Token { scopes, ..new };
            if changed {
                self.save(&t);
            }
        }
        Ok(t.access.clone())
    }

    async fn force_refresh(&self) -> Result<()> {
        let mut t = self.token.lock().await;
        let new = oauth::refresh(&self.http, &self.client_id, &t.refresh).await?;
        let scopes = if new.scopes.is_empty() { t.scopes.clone() } else { new.scopes.clone() };
        *t = Token { scopes, ..new };
        self.save(&t);
        Ok(())
    }

    async fn request(&self, method: reqwest::Method, path: &str) -> Result<Value> {
        self.request_with(method, path, None).await
    }

    async fn request_with(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<Value> {
        let url = format!("https://api.spotify.com/v1{path}");
        let mut refreshed = false;
        for attempt in 0..4 {
            let token = self.access_token().await?;
            let mut req = self.http.request(method.clone(), &url).bearer_auth(&token);
            if let Some(b) = body {
                req = req.json(b);
            } else if method != reqwest::Method::GET {
                req = req.header("content-length", "0");
            }
            let resp = req.send().await.context(lang::t("Spotify'a bağlanılamadı", "couldn't connect to Spotify"))?;
            let status = resp.status().as_u16();
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
            if status == 429 && attempt < 3 {
                let wait = retry_after.unwrap_or(2).clamp(1, 15);
                log(format!("429 (too many requests), waiting {wait} s: {path}"));
                tokio::time::sleep(Duration::from_secs(wait)).await;
                continue;
            }
            if status == 401 && !refreshed {
                refreshed = true;
                self.force_refresh().await?;
                continue;
            }
            let text = resp.text().await.unwrap_or_default();
            if !(200..300).contains(&status) {
                let msg = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|v| v["error"]["message"].as_str().map(String::from))
                    .unwrap_or_else(|| text.chars().take(200).collect());
                log(format!("{method} {path} -> {status}: {msg}"));
                return Err(HttpError { status, msg }.into());
            }
            if text.trim().is_empty() {
                return Ok(Value::Null);
            }
            // Player commands (pause, resume, seek) can return a non-JSON body on success; commands don't
            // use the body, success is judged by the status code.
            if method != reqwest::Method::GET {
                return Ok(serde_json::from_str(&text).unwrap_or(Value::Null));
            }
            return serde_json::from_str(&text).context(lang::t("Spotify yanıtı okunamadı", "Spotify's answer couldn't be read"));
        }
        bail!(lang::t(
            "Spotify şu anda çok fazla istek nedeniyle yanıt vermiyor",
            "Spotify isn't answering right now because of too many requests",
        ))
    }

    pub async fn get(&self, path: &str) -> Result<Value> {
        self.request(reqwest::Method::GET, path).await
    }

    // ------------------------------------------------------------ Spotify Connect

    /// Plays the track list on the given device from the start, at `position_ms` in the first track.
    /// Spotify's player service occasionally returns 502/503; it is retried once.
    pub async fn play_on(&self, device: &str, uris: &[String], position_ms: u32) -> Result<()> {
        // Explicit starting point: the first track is this one even if shuffle was left on in the account.
        let body = serde_json::json!({ "uris": uris, "offset": { "position": 0 }, "position_ms": position_ms });
        let path = format!("/me/player/play?device_id={}", enc(device));
        match self.request_with(reqwest::Method::PUT, &path, Some(&body)).await {
            Err(e) if matches!(http_status(&e), Some(502 | 503)) => {
                tokio::time::sleep(Duration::from_millis(400)).await;
                self.request_with(reqwest::Method::PUT, &path, Some(&body)).await.map(|_| ())
            }
            r => r.map(|_| ()),
        }
    }

    pub async fn pause_on(&self, device: &str) -> Result<()> {
        self.request(reqwest::Method::PUT, &format!("/me/player/pause?device_id={}", enc(device))).await.map(|_| ())
    }

    /// "play" without a body: resumes the paused playback on the device.
    pub async fn resume_on(&self, device: &str) -> Result<()> {
        self.request(reqwest::Method::PUT, &format!("/me/player/play?device_id={}", enc(device))).await.map(|_| ())
    }

    pub async fn seek_on(&self, device: &str, ms: u32) -> Result<()> {
        self.request(reqwest::Method::PUT, &format!("/me/player/seek?position_ms={ms}&device_id={}", enc(device))).await.map(|_| ())
    }

    pub async fn volume_on(&self, device: &str, percent: u8) -> Result<()> {
        let path = format!("/me/player/volume?volume_percent={}&device_id={}", percent.min(100), enc(device));
        self.request(reqwest::Method::PUT, &path).await.map(|_| ())
    }

    /// The current playback state according to Spotify (a summary for tests).
    pub async fn player_summary(&self) -> Result<String> {
        let v = self.get("/me/player").await?;
        if v.is_null() {
            return Ok("Spotify: nothing is active".into());
        }
        Ok(format!(
            "Spotify: device={:?} active={} volume={}% playing={} position={} track={:?} shuffle={} repeat={}",
            v["device"]["name"].as_str().unwrap_or(""),
            v["device"]["is_active"].as_bool().unwrap_or(false),
            v["device"]["volume_percent"].as_u64().unwrap_or(0),
            v["is_playing"].as_bool().unwrap_or(false),
            util::fmt_ms(v["progress_ms"].as_u64().unwrap_or(0)),
            v["item"]["name"].as_str().unwrap_or(""),
            v["shuffle_state"].as_bool().unwrap_or(false),
            v["repeat_state"].as_str().unwrap_or("")
        ))
    }

    /// "track" (repeat one song), "context" or "off".
    pub async fn set_repeat(&self, device: &str, state: &str) -> Result<()> {
        self.request(reqwest::Method::PUT, &format!("/me/player/repeat?state={state}&device_id={}", enc(device))).await.map(|_| ())
    }

    pub async fn set_shuffle(&self, device: &str, on: bool) -> Result<()> {
        self.request(reqwest::Method::PUT, &format!("/me/player/shuffle?state={on}&device_id={}", enc(device))).await.map(|_| ())
    }

    pub async fn me(&self) -> Result<User> {
        let v = self.get("/me").await?;
        let id = s(&v, "id");
        Ok(User {
            name: v["display_name"].as_str().filter(|n| !n.is_empty()).map(String::from).unwrap_or_else(|| id.clone()),
            img: pick_img(&v["images"], 64),
            img_l: pick_img(&v["images"], 300),
            followers: v["followers"]["total"].as_u64().unwrap_or(0) as u32,
            id,
        })
    }

    /// Another user's profile picture (shown next to the playlist owner).
    pub async fn user_image(&self, id: &str) -> Result<String> {
        let v = self.get(&format!("/users/{}", enc(id))).await?;
        Ok(pick_img(&v["images"], 64))
    }

    pub async fn my_playlists(&self) -> Result<Vec<Card>> {
        let mut out = Vec::new();
        let mut offset = 0;
        loop {
            let v = self.get(&format!("/me/playlists?limit=50&offset={offset}")).await?;
            let items = arr(&v["items"]);
            out.extend(items.iter().filter_map(playlist_card));
            offset += 50;
            if v["next"].is_null() || items.is_empty() || offset >= 1000 {
                break;
            }
        }
        Ok(out)
    }

    pub async fn saved_albums(&self) -> Result<Vec<Card>> {
        let mut out = Vec::new();
        let mut offset = 0;
        loop {
            let v = self.get(&format!("/me/albums?limit=50&offset={offset}")).await?;
            let items = arr(&v["items"]);
            for it in items {
                let a = &it["album"];
                let sub = tr!("Albüm • {}", "Album • {}", names(&artists_of(a)));
                if let Some(mut c) = album_card(a, sub) {
                    c.added = it["added_at"].as_str().and_then(util::parse_iso).unwrap_or(0);
                    c.owner_name = names(&artists_of(a));
                    out.push(c);
                }
            }
            offset += 50;
            if v["next"].is_null() || items.is_empty() || offset >= 500 {
                break;
            }
        }
        Ok(out)
    }

    pub async fn followed_artists(&self) -> Result<Vec<Card>> {
        let mut out = Vec::new();
        let mut after: Option<String> = None;
        for _ in 0..10 {
            let path = match &after {
                Some(a) => format!("/me/following?type=artist&limit=50&after={}", enc(a)),
                None => "/me/following?type=artist&limit=50".to_string(),
            };
            let v = self.get(&path).await?;
            let page = &v["artists"];
            let items = arr(&page["items"]);
            out.extend(items.iter().filter_map(artist_card));
            after = page["cursors"]["after"].as_str().map(String::from);
            if after.is_none() || items.is_empty() {
                break;
            }
        }
        Ok(out)
    }

    /// Podcasts the user follows.
    pub async fn saved_shows(&self) -> Result<Vec<Card>> {
        let mut out = Vec::new();
        let mut offset = 0;
        loop {
            let v = self.get(&format!("/me/shows?limit=50&offset={offset}")).await?;
            let items = arr(&v["items"]);
            for it in items {
                if let Some(mut c) = show_card(&it["show"]) {
                    c.subtitle = if c.owner_name.is_empty() { "Podcast".into() } else { format!("Podcast • {}", c.owner_name) };
                    c.added = it["added_at"].as_str().and_then(util::parse_iso).unwrap_or(0);
                    out.push(c);
                }
            }
            offset += 50;
            if v["next"].is_null() || items.is_empty() || offset >= 500 {
                break;
            }
        }
        Ok(out)
    }

    pub async fn show(&self, id: &str) -> Result<Card> {
        let v = self.get(&format!("/shows/{}", enc(id))).await?;
        show_card(&v).context(lang::t("podcast okunamadı", "the podcast couldn't be read"))
    }

    /// Episodes (newest first) and the total count.
    pub async fn show_episodes(&self, id: &str, name: &str, offset: u32, limit: u32) -> Result<(Vec<Episode>, u32)> {
        let v = self.get(&format!("/shows/{}/episodes?limit={limit}&offset={offset}", enc(id))).await?;
        let list = arr(&v["items"]).iter().filter_map(|e| parse_episode(e, Some((id, name)))).collect();
        Ok((list, v["total"].as_u64().unwrap_or(0) as u32))
    }

    pub async fn episode(&self, id: &str) -> Result<Episode> {
        let v = self.get(&format!("/episodes/{}", enc(id))).await?;
        parse_episode(&v, None).context(lang::t("bölüm okunamadı", "the episode couldn't be read"))
    }

    pub async fn track(&self, id: &str) -> Result<Track> {
        let v = self.get(&format!("/tracks/{}", enc(id))).await?;
        parse_track(&v).context(lang::t("şarkı okunamadı", "the song couldn't be read"))
    }

    pub async fn liked_total(&self) -> Result<u32> {
        let v = self.get("/me/tracks?limit=1").await?;
        Ok(v["total"].as_u64().unwrap_or(0) as u32)
    }

    pub async fn liked_page(&self, offset: u32) -> Result<(Vec<Track>, u32)> {
        let v = self.get(&format!("/me/tracks?limit=50&offset={offset}")).await?;
        Ok((parse_entries(&v), v["total"].as_u64().unwrap_or(0) as u32))
    }

    /// (track, context URI, played at)
    pub async fn recently_played(&self) -> Result<Vec<(Track, String, i64)>> {
        let v = self.get("/me/player/recently-played?limit=50").await?;
        Ok(arr(&v["items"])
            .iter()
            .filter_map(|it| {
                let t = parse_track(&it["track"])?;
                let ctx = it["context"]["uri"].as_str().unwrap_or("").to_string();
                let at = it["played_at"].as_str().and_then(util::parse_iso).unwrap_or(0);
                Some((t, ctx, at))
            })
            .collect())
    }

    /// `range`: "short_term" (4 weeks), "medium_term" (6 months) or "long_term" (a year).
    pub async fn top_artists(&self, range: &str) -> Result<Vec<Card>> {
        let v = self.get(&format!("/me/top/artists?limit=20&time_range={range}")).await?;
        Ok(arr(&v["items"]).iter().filter_map(artist_card).collect())
    }

    pub async fn top_tracks(&self, range: &str, limit: u32) -> Result<Vec<Track>> {
        let v = self.get(&format!("/me/top/tracks?limit={limit}&time_range={range}")).await?;
        Ok(arr(&v["items"]).iter().filter_map(parse_track).collect())
    }

    /// Playlist info, the first page of tracks (if accessible), the total track count and the raw
    /// item count of the first page (where the next page starts; 0 means no content was given).
    pub async fn playlist(&self, id: &str) -> Result<(Card, Vec<Track>, u32, u32)> {
        let v = self.get(&format!("/playlists/{id}")).await?;
        let card = playlist_card(&v).context(lang::t("liste bilgisi okunamadı", "the playlist couldn't be read"))?;
        let page = if v["items"].is_object() { &v["items"] } else { &v["tracks"] };
        let total = page["total"].as_u64().unwrap_or(card.total as u64) as u32;
        let raw = arr(&page["items"]).len() as u32;
        Ok((card, parse_entries(page), total, raw))
    }

    pub async fn playlist_items(&self, id: &str, offset: u32) -> Result<(Vec<Track>, u32)> {
        let v = self.get(&format!("/playlists/{id}/items?limit=50&offset={offset}")).await?;
        Ok((parse_entries(&v), v["total"].as_u64().unwrap_or(0) as u32))
    }

    pub async fn album(&self, id: &str) -> Result<AlbumInfo> {
        let v = self.get(&format!("/albums/{id}")).await?;
        let artists = artists_of(&v);
        let year = util::year_of(v["release_date"].as_str().unwrap_or(""));
        let kind = album_kind(&v).to_string();
        let card = album_card(&v, names(&artists)).context(lang::t("albüm okunamadı", "the album couldn't be read"))?;
        let mut tracks = Vec::new();
        let mut page = v["tracks"].clone();
        let mut offset = 0u32;
        loop {
            for t in arr(&page["items"]) {
                // Tracks inside an album carry no album info; fill it in from the album.
                let mut tv = t.clone();
                tv["album"] = serde_json::json!({ "id": id, "name": v["name"], "images": v["images"] });
                if let Some(tr) = parse_track(&tv) {
                    tracks.push(tr);
                }
            }
            offset += 50;
            if page["next"].is_null() || offset >= 500 {
                break;
            }
            page = self.get(&format!("/albums/{id}/tracks?limit=50&offset={offset}")).await?;
        }
        let release = util::fmt_release(
            v["release_date"].as_str().unwrap_or(""),
            v["release_date_precision"].as_str().unwrap_or("day"),
        );
        let copyrights = arr(&v["copyrights"]).iter().filter_map(copyright_line).collect();
        Ok(AlbumInfo { card, artists, year, kind, tracks, release, copyrights })
    }

    pub async fn artist(&self, id: &str) -> Result<ArtistInfo> {
        let v = self.get(&format!("/artists/{id}")).await?;
        Ok(ArtistInfo {
            name: s(&v, "name"),
            img_s: pick_img(&v["images"], 64),
            img_l: pick_img(&v["images"], 300),
            genres: arr(&v["genres"]).iter().filter_map(|g| g.as_str().map(String::from)).collect(),
        })
    }

    pub async fn artist_albums(&self, id: &str, group: &str, pages: u32) -> Result<Vec<Card>> {
        // In 2026 developer mode this endpoint returns at most 10 results; a larger limit returns 400.
        let mut out = Vec::new();
        for page in 0..pages {
            let path = format!("/artists/{id}/albums?include_groups={group}&limit=10&offset={}", page * 10);
            let v = match self.get(&path).await {
                Ok(v) => v,
                Err(_) if page > 0 => break, // what has arrived is enough
                Err(e) => return Err(e),
            };
            out.extend(arr(&v["items"]).iter().filter_map(|a| {
                let year = util::year_of(a["release_date"].as_str().unwrap_or(""));
                album_card(a, format!("{year} • {}", album_kind(a)))
            }));
            if v["next"].is_null() {
                break;
            }
        }
        Ok(out)
    }

    /// Newest first; `subtitle` is the artist line (for "What's new").
    pub async fn new_releases(&self, id: &str, group: &str) -> Result<Vec<Card>> {
        let v = self.get(&format!("/artists/{id}/albums?include_groups={group}&limit=5")).await?;
        Ok(arr(&v["items"])
            .iter()
            .filter_map(|a| {
                let mut c = album_card(a, names(&artists_of(a)))?;
                c.desc = album_kind(a).to_string();
                Some(c)
            })
            .collect())
    }

    pub async fn search(&self, q: &str) -> Result<SearchRes> {
        match self.search_types(q, "track,artist,album,playlist,show,episode").await {
            // Podcasts aren't available in every country.
            Err(e) if http_status(&e) == Some(400) => self.search_types(q, "track,artist,album,playlist").await,
            r => r,
        }
    }

    /// Search limited to some result types ("playlist", "artist,track", …).
    pub async fn search_types(&self, q: &str, types: &str) -> Result<SearchRes> {
        let v = self.get(&format!("/search?q={}&type={types}&limit=10", enc(q))).await?;
        Ok(SearchRes {
            shows: arr(&v["shows"]["items"]).iter().filter_map(show_card).collect(),
            episodes: arr(&v["episodes"]["items"]).iter().filter_map(|e| parse_episode(e, None)).collect(),
            tracks: arr(&v["tracks"]["items"]).iter().filter_map(parse_track).collect(),
            artists: arr(&v["artists"]["items"]).iter().filter_map(artist_card).collect(),
            albums: arr(&v["albums"]["items"])
                .iter()
                .filter_map(|a| {
                    let year = util::year_of(a["release_date"].as_str().unwrap_or(""));
                    album_card(a, format!("{year} • {}", names(&artists_of(a))))
                })
                .collect(),
            playlists: arr(&v["playlists"]["items"])
                .iter()
                .filter_map(|p| {
                    let mut c = playlist_card(p)?;
                    c.subtitle = tr!("Hazırlayan: {}", "By {}", c.owner_name);
                    Some(c)
                })
                .collect(),
        })
    }

    /// Whether the tracks are in "Liked Songs" (in groups of 40).
    pub async fn contains(&self, uris: &[String]) -> Result<Vec<bool>> {
        let mut out = Vec::with_capacity(uris.len());
        for chunk in uris.chunks(40) {
            let list = chunk.iter().map(|u| enc(u)).collect::<Vec<_>>().join(",");
            let v = match self.get(&format!("/me/library/contains?uris={list}")).await {
                Ok(v) => v,
                Err(e) if matches!(http_status(&e), Some(404) | Some(403) | Some(400)) => {
                    let ids = chunk.iter().map(|u| u.rsplit(':').next().unwrap_or("")).collect::<Vec<_>>().join(",");
                    self.get(&format!("/me/tracks/contains?ids={ids}")).await?
                }
                Err(e) => return Err(e),
            };
            let bools: Vec<bool> = arr(&v).iter().map(|b| b.as_bool().unwrap_or(false)).collect();
            if bools.len() != chunk.len() {
                bail!(lang::t("beklenmeyen yanıt", "unexpected answer"));
            }
            out.extend(bools);
        }
        Ok(out)
    }

    /// Likes or unlikes several songs at once.
    pub async fn set_saved_many(&self, uris: &[String], saved: bool) -> Result<()> {
        if let [one] = uris {
            return self.set_saved(one, saved).await;
        }
        let method = if saved { reqwest::Method::PUT } else { reqwest::Method::DELETE };
        for chunk in uris.chunks(40) {
            let list = chunk.iter().map(|u| enc(u)).collect::<Vec<_>>().join(",");
            match self.request(method.clone(), &format!("/me/library?uris={list}")).await {
                Ok(_) => {}
                Err(e) if matches!(http_status(&e), Some(404) | Some(405)) => {
                    for u in chunk {
                        self.set_saved(u, saved).await?;
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    pub async fn set_saved(&self, uri: &str, saved: bool) -> Result<()> {
        let method = if saved { reqwest::Method::PUT } else { reqwest::Method::DELETE };
        match self.request(method.clone(), &format!("/me/library?uris={}", enc(uri))).await {
            Ok(_) => Ok(()),
            Err(e) if matches!(http_status(&e), Some(404) | Some(405)) => {
                let id = uri.rsplit(':').next().unwrap_or("");
                let path = match uri.split(':').nth(1).unwrap_or("") {
                    "album" => format!("/me/albums?ids={id}"),
                    "artist" => format!("/me/following?type=artist&ids={id}"),
                    "playlist" => format!("/playlists/{id}/followers"),
                    "show" => format!("/me/shows?ids={id}"),
                    "episode" => format!("/me/episodes?ids={id}"),
                    _ => format!("/me/tracks?ids={id}"),
                };
                self.request(method, &path).await.map(|_| ())
            }
            Err(e) => Err(e),
        }
    }

    // ------------------------------------------------------------ playlist editing

    /// New (private) playlist; returns its card.
    pub async fn create_playlist(&self, name: &str) -> Result<Card> {
        let body = serde_json::json!({ "name": name, "public": false, "description": "" });
        let v = self.request_with(reqwest::Method::POST, "/me/playlists", Some(&body)).await?;
        let mut c = playlist_card(&v).context(lang::t("yeni liste okunamadı", "the new playlist couldn't be read"))?;
        if c.title.is_empty() {
            c.title = name.to_string();
        }
        Ok(c)
    }

    pub async fn add_to_playlist(&self, pid: &str, uris: &[String]) -> Result<()> {
        for chunk in uris.chunks(100) {
            let body = serde_json::json!({ "uris": chunk });
            match self.request_with(reqwest::Method::POST, &format!("/playlists/{pid}/items"), Some(&body)).await {
                Ok(_) => {}
                Err(e) if matches!(http_status(&e), Some(404) | Some(405)) => {
                    self.request_with(reqwest::Method::POST, &format!("/playlists/{pid}/tracks"), Some(&body)).await?;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    pub async fn remove_from_playlist(&self, pid: &str, uris: &[String]) -> Result<()> {
        for chunk in uris.chunks(100) {
            let list: Vec<Value> = chunk.iter().map(|u| serde_json::json!({ "uri": u })).collect();
            let body = serde_json::json!({ "items": list });
            match self.request_with(reqwest::Method::DELETE, &format!("/playlists/{pid}/items"), Some(&body)).await {
                Ok(_) => {}
                Err(e) if matches!(http_status(&e), Some(400) | Some(404) | Some(405)) => {
                    let body = serde_json::json!({ "tracks": list });
                    self.request_with(reqwest::Method::DELETE, &format!("/playlists/{pid}/tracks"), Some(&body)).await?;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    pub async fn set_public(&self, pid: &str, public: bool) -> Result<()> {
        let body = serde_json::json!({ "public": public });
        self.request_with(reqwest::Method::PUT, &format!("/playlists/{pid}"), Some(&body)).await.map(|_| ())
    }

    pub async fn edit_playlist(&self, pid: &str, name: &str, desc: &str) -> Result<()> {
        let body = serde_json::json!({ "name": name, "description": desc });
        self.request_with(reqwest::Method::PUT, &format!("/playlists/{pid}"), Some(&body)).await.map(|_| ())
    }

    // ------------------------------------------------------------ devices

    pub async fn devices(&self) -> Result<Vec<Device>> {
        let v = self.get("/me/player/devices").await?;
        Ok(arr(&v["devices"])
            .iter()
            .filter_map(|d| {
                let id = d["id"].as_str()?.to_string();
                Some(Device {
                    id,
                    name: s(d, "name"),
                    kind: s(d, "type"),
                    active: d["is_active"].as_bool().unwrap_or(false),
                })
            })
            .collect())
    }

    /// Moves playback to the given device.
    pub async fn transfer(&self, device: &str, play: bool) -> Result<()> {
        let body = serde_json::json!({ "device_ids": [device], "play": play });
        self.request_with(reqwest::Method::PUT, "/me/player", Some(&body)).await.map(|_| ())
    }

    /// Playback on the active device (for remote control while playing on another device). Null if
    /// nothing is playing.
    pub async fn playback(&self) -> Result<Value> {
        self.get("/me/player").await
    }

    /// Command to the active device: "pause", "play", "next", "previous".
    pub async fn remote(&self, cmd: &str) -> Result<()> {
        let method = if cmd == "next" || cmd == "previous" { reqwest::Method::POST } else { reqwest::Method::PUT };
        self.request(method, &format!("/me/player/{cmd}")).await.map(|_| ())
    }
}
