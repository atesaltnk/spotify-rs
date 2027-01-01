#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod lang;
mod about;
mod api;
mod covers;
mod debug;
mod demo;
mod extras;
mod features;
mod home;
mod meta;
mod oauth;
mod pace;
mod player;
mod setupkit;
mod spot;
mod uninstall;
mod update;
mod util;
mod web;
mod winicon;

use anyhow::{Context, Result, anyhow};
use api::{Api, Card, Episode, Track};
use librespot_core::{SpotifyUri, authentication::Credentials, session::Session};
use librespot_playback::{
    mixer::Mixer,
    player::{PlayerEvent, PlayerEventChannel},
};
use slint::{Color, ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Notify, Semaphore};
use covers::{Cut, Picture};
use features::page_uri;
use home::Shelf;
use util::{fmt_ms, log, tr_lower};

slint::include_modules!();

const IMG_S: u32 = 64;
const IMG_L: u32 = 300;
/// The pictures of the "Now playing" panel, and the one of the "About the artist" dialog.
const IMG_M: u32 = 420;
const IMG_XL: u32 = 768;
/// How many upcoming tracks are sent to the browser player at once. Spotify plays them back to
/// back on its own; when the list nears its end, the app sends a new one.
const WEB_WINDOW: usize = 100;

/// Commands for playback in the browser player, sent through the Spotify Web API. (The SDK's own
/// pause/seek methods don't work here: they return success but Spotify keeps playing.)
#[derive(Clone, Copy, Debug)]
enum WebCmd {
    Pause,
    Resume,
    Seek(u32),
}
const LIKED: &str = "liked";
const PROFILE: &str = "user:me";
fn login_hint() -> &'static str {
    lang::t(
        "Kitaplığın, çalma listelerin ve müziğin için Spotify hesabınla giriş yap. Çalmak için Spotify Premium gerekir.",
        "Log in with your Spotify account for your library, playlists and music. Playing needs Spotify Premium.",
    )
}

fn wait_hint() -> &'static str {
    lang::t(
        "Tarayıcıda açılan Spotify sayfasında izin ver; uygulama kendiliğinden devam eder. \
         Tarayıcıda \"Invalid redirect URI\" görürsen Spotify geliştirici panelinde uygulamanın Redirect URIs \
         listesine http://127.0.0.1:8898/login adresini ekle. \"INVALID_CLIENT\" görürsen Client ID yanlış: \
         Vazgeç'e basıp Client ID'yi değiştir.",
        "Allow access on the Spotify page that opened in your browser; the app goes on by itself. \
         If the browser says \"Invalid redirect URI\", add http://127.0.0.1:8898/login to the Redirect URIs \
         of your app in the Spotify developer dashboard. If it says \"INVALID_CLIENT\", the Client ID is wrong: \
         press Cancel and change it.",
    )
}
const DASHBOARD_URL: &str = "https://developer.spotify.com/dashboard";

fn open_in_browser(url: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

fn liked_color() -> Color {
    Color::from_rgb_u8(80, 56, 160)
}

fn grey() -> Color {
    Color::from_rgb_u8(83, 83, 83)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn vol_u16(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0).round() as u16
}

#[derive(Debug)]
struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(lang::t("giriş iptal edildi", "the login was cancelled"))
    }
}

impl std::error::Error for Cancelled {}

/// Spotify couldn't be reached. That says nothing about the saved credential.
#[derive(Debug)]
struct Offline;

impl std::fmt::Display for Offline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(lang::t("Spotify'a ulaşılamıyor", "Spotify can't be reached"))
    }
}

impl std::error::Error for Offline {}

// ---------------------------------------------------------------- data

#[derive(Clone, Default)]
struct PageData {
    /// "liked" | "playlist:ID" | "album:ID" | "artist:ID"
    id: String,
    label: String,
    title: String,
    desc: String,
    owner: String,
    /// Small round picture of the owner (playlist) or the artist (album).
    owner_img: String,
    year: String,
    cover: String,
    round: bool,
    liked: bool,
    /// Below an album: release date and copyright lines.
    release: String,
    copy: String,
    tracks: Vec<Track>,
    sections: Vec<(String, Vec<Card>)>,
    has_dates: bool,
    has_album: bool,
    has_cover: bool,
    note: String,
    total: u32,
    /// The header and the first tracks have arrived.
    ready: bool,
    /// More tracks are still coming.
    busy: bool,
    /// The playlist's owner (to tell whether it is the user's own).
    owner_id: String,
    /// Whether the album / someone else's playlist / the artist is in the library (None if unknown).
    saved: Option<bool>,
    /// Artist biography.
    bio: String,
    /// Artist: discography by kind (popular releases, albums, singles, compilations).
    disco: Vec<(String, Vec<Card>)>,
    /// Podcast: the episodes that have arrived.
    episodes: Vec<Episode>,
    /// Genre page: the category colour.
    color: Option<(u8, u8, u8)>,
    /// Own playlist: visible to everyone or not.
    public: Option<bool>,
    /// "Recommended" below an own playlist: the ones shown and the ones that come after them.
    recs: Vec<Track>,
    rec_pool: Vec<Track>,
    /// "" | "loading" | "ready"
    rec_state: &'static str,
    /// When it was read (Unix seconds).
    at: i64,
    /// The list is being read again: what has arrived of the new version. The old songs stay until all
    /// of the new ones are there.
    next: Option<Box<PageData>>,
    /// Which reading it comes from. What an older one still brings is not for this page.
    seq: u64,
}

/// For how many seconds a page can be shown without asking for it again.
fn page_life(id: &str, empty: bool) -> i64 {
    let list = id.starts_with("playlist:") || id.starts_with("mix:");
    match id {
        _ if list && empty => 5,
        // Its popular songs couldn't be read.
        _ if id.starts_with("artist:") && empty => 60,
        _ if id.starts_with("playlist:37i9dQZ") => 1800,
        _ if list || id == LIKED => 2 * 3600,
        _ if id.starts_with("artist:") => 12 * 3600,
        _ => i64::MAX,
    }
}

impl PageData {
    /// A change to the list itself. It also goes for the version that is just being read, which may be
    /// from before it.
    fn edit(&mut self, f: impl Fn(&mut PageData)) {
        f(self);
        if let Some(new) = self.next.as_deref_mut() {
            f(new);
        }
    }

    fn meta(&self) -> String {
        if self.id.starts_with("artist:") || self.id.starts_with("genre:") {
            return String::new();
        }
        if self.id.starts_with("show:") {
            return if self.total > 0 { util::count(self.total as u64, "bölüm", "episode") } else { String::new() };
        }
        if self.id == PROFILE {
            // The page's own meta line (followers, followed artists) is kept in `year`.
            return self.year.clone();
        }
        let n = self.total.max(self.tracks.len() as u32);
        if n == 0 {
            return String::new();
        }
        let mut s = util::count(n as u64, "şarkı", "song");
        let dur: u64 = self.tracks.iter().map(|t| t.duration_ms as u64).sum();
        if !self.busy && dur > 0 {
            s.push_str(", ");
            s.push_str(&util::fmt_total(dur));
        }
        if !self.year.is_empty() {
            s = format!("{} • {s}", self.year);
        }
        s
    }
}

#[derive(Clone, PartialEq)]
enum Nav {
    Home,
    Page(String),
    Search(String),
    Grid(String, Vec<Card>),
    Lyrics,
    Settings,
    /// "news" | "recents"
    Feed(String),
}

#[derive(Default)]
struct State {
    user: api::User,
    playlists: Vec<Card>,
    albums: Vec<Card>,
    artists: Vec<Card>,
    shows: Vec<Card>,
    /// Items the user pinned to the top of the library.
    pins: Vec<String>,
    liked_total: u32,
    lib_loaded: bool,
    recents: HashMap<String, i64>,
    recent_tracks: Vec<(Track, String, i64)>,
    known: HashMap<String, Card>,
    /// Home sections for music and for podcasts, and what is on screen now (the chosen chip).
    home: Vec<Shelf>,
    home_pod: Vec<Shelf>,
    home_view: Vec<Shelf>,
    /// What the home page is built from (kept on disk) and when it was last brought up to date.
    hd: home::HomeData,
    home_checked: i64,
    /// The home page has changed, but not on the screen yet, because it is scrolled.
    home_late: bool,
    /// What the home page is made of is being collected.
    home_busy: bool,
    /// When the podcast rows were read.
    pod_at: i64,
    /// The user's top songs: of the last four weeks, and of the year without those.
    top_tracks: Vec<Track>,
    old_tracks: Vec<Track>,
    pod_loaded: bool,
    shortcuts: Vec<Card>,
    track_lists: HashMap<String, (String, Arc<Vec<Track>>)>,
    liked: HashSet<String>,
    not_liked: HashSet<String>,

    history: Vec<Nav>,
    hist_pos: usize,
    page_id: String,
    page_gen: u64,
    /// Numbers the readings of pages.
    page_seq: u64,
    pages: HashMap<String, PageData>,
    page_order: VecDeque<String>,
    loading: HashSet<String>,
    /// The open page's rows after search and sort: positions in the page's `tracks`.
    view: Vec<usize>,
    page_query: String,
    page_sort: String,
    page_desc: bool,
    /// Sort order chosen on each page (kept while the app is open).
    sorts: HashMap<String, (String, bool)>,
    /// Selected rows (positions in `view`) and the row Shift+click starts from.
    sel: BTreeSet<usize>,
    sel_anchor: usize,
    /// What the open menu and dialog act on.
    menu_tracks: Vec<Track>,
    menu_card: Option<Card>,
    menu_ep: Option<Episode>,
    dialog_id: String,
    /// Radio playlists already made: seed address → playlist id.
    radios: HashMap<String, String>,
    /// Episodes in the podcast rows of the home page.
    pod_episodes: Vec<Episode>,
    /// Browse tiles whose picture is still to be fetched.
    tile_queue: Vec<usize>,
    tile_busy: bool,
    /// "What's new" (newest first), when it was fetched, and the newest one the user has seen.
    news: Vec<extras::News>,
    news_at: i64,
    news_seen: i64,
    news_busy: bool,
    /// The rows of the open feed, in order.
    feed: Vec<extras::FeedRow>,
    recent_searches: Vec<Card>,
    /// Profile page: "short_term" | "medium_term" | "long_term"
    profile_range: String,
    search_q: String,
    search_gen: u64,
    search: api::SearchRes,

    queue: Vec<Track>,
    order: Vec<usize>,
    qpos: usize,
    ctx_id: String,
    ctx_name: String,
    cur: Option<Track>,
    req_id: u64,
    player_loaded: bool,
    playing: bool,
    pos_ms: u32,
    pos_at: Option<Instant>,
    shuffle: bool,
    repeat: i32,
    volume: f32,
    muted: bool,
    fails: u32,
    rng: util::Rng,
    pending_play: Option<bool>,
    /// At startup the last played song was put in the bottom bar, paused; on the first play its
    /// context (playlist/album) is loaded and playback continues from there.
    restored: bool,
    artist_info: HashMap<String, (String, String)>,
    /// For the cards of the "Now playing" panel.
    facts: about::Facts,
    toast_id: u64,

    /// The list last sent to the browser player: positions in `order`, in playback order.
    web_window: Vec<usize>,
    web_gen: u64,
    /// The track expected after a play command; until it arrives, states of the old track are ignored.
    web_expect: Option<(String, Instant)>,
    /// When the last track of the queue ends: if Spotify then plays a recommendation on its own, it is stopped.
    web_ended_at: Option<Instant>,
    /// When Spotify's shuffle/repeat setting was last corrected.
    web_fix_at: Option<Instant>,
    /// The last seen (track, paused), so that only changes are written to the log.
    web_seen: (String, bool),

    /// `queue[..ctx_len]` are the context's tracks; the rest are queued tracks and autoplay.
    ctx_len: usize,
    /// Goes up every time the context changes (stale autoplay responses are dropped).
    ctx_gen: u64,
    /// `order[qpos+1 ..= qpos+uq]`: the tracks the user added with "Add to queue".
    uq: usize,
    /// Autoplay (setting) and where the autoplay tracks start in `order`.
    autoplay: bool,
    auto_from: Option<usize>,
    auto_busy: bool,
    auto_next: String,
    /// The context has ended; playback resumes when the recommendations arrive.
    auto_resume: bool,
    auto_fail_at: Option<Instant>,
    /// The latest played tracks (seeds for autoplay, prevent repeats).
    played: VecDeque<Track>,
    /// "Recently played" shown in the queue panel (to play them again).
    recent_view: Vec<Track>,
    /// Open the "Now playing" view when playback starts (setting).
    np_on_play: bool,
    /// The last loaded lyrics: (track, lyrics or None) and the track whose lyrics are loading.
    lyrics: Option<(String, Option<spot::Lyrics>)>,
    lyrics_busy: String,
    /// Sleep timer.
    sleep_at: Option<Instant>,
    sleep_eot: bool,
    /// The name of the other Spotify Connect device, if playback is there.
    remote: String,
    remote_polling: bool,
}

impl State {
    fn position(&self) -> u32 {
        let dur = self.cur.as_ref().map(|t| t.duration_ms).unwrap_or(0);
        let mut p = self.pos_ms;
        if self.playing {
            if let Some(at) = self.pos_at {
                p = p.saturating_add(at.elapsed().as_millis() as u32);
            }
        }
        if dur > 0 { p.min(dur) } else { p }
    }

    fn is_liked(&self, uri: &str) -> bool {
        self.liked.contains(uri)
    }

    fn remember(&mut self, cards: &[Card]) {
        for c in cards {
            self.known.insert(c.id.clone(), c.clone());
        }
    }

    /// Whether a page that was read earlier can still be shown. Spotify changes its own lists all the
    /// time, and other playlists may have been changed elsewhere; one that came empty is asked for again.
    fn page_fresh(&self, id: &str) -> bool {
        let Some(p) = self.pages.get(id).filter(|p| p.ready) else { return false };
        let empty = p.tracks.is_empty();
        // The songs of the list that is playing are the queue, too.
        if p.busy || p.next.is_some() || (id == self.ctx_id && !empty) {
            return true;
        }
        util::now_secs() - p.at < page_life(id, empty)
    }

    /// Puts the new version of a list in the place of the one that was there. What is only known of the
    /// old one stays. True if the songs are others.
    fn renew_page(&mut self, mut p: PageData) -> bool {
        let mut other = true;
        if let Some(old) = self.pages.get_mut(&p.id) {
            other = !old.tracks.iter().map(|t| &t.uri).eq(p.tracks.iter().map(|t| &t.uri));
            if p.owner_img.is_empty() {
                p.owner_img = std::mem::take(&mut old.owner_img);
            }
            p.saved = p.saved.or(old.saved);
            p.recs = std::mem::take(&mut old.recs);
            p.rec_pool = std::mem::take(&mut old.rec_pool);
            // Other songs ask for other recommendations.
            if !other {
                p.rec_state = old.rec_state;
            }
        }
        self.put_page(p);
        other
    }

    /// Stores a page that was read. A list whose songs are known already keeps them until the new ones
    /// have all arrived (`page_done`). `None`: there was nothing before; else whether the shown songs are
    /// others now.
    fn store_page(&mut self, mut p: PageData) -> Option<bool> {
        self.page_seq += 1;
        p.seq = self.page_seq;
        match self.pages.get_mut(&p.id).filter(|old| old.ready && !old.tracks.is_empty() && !p.id.starts_with("artist:")) {
            Some(old) if p.busy => {
                old.next = Some(Box::new(p));
                Some(false)
            }
            Some(_) => Some(self.renew_page(p)),
            None => {
                self.put_page(p);
                None
            }
        }
    }

    /// The page, or the new version of it, that is being filled by this reading. None if the page is gone
    /// or was changed here meanwhile.
    fn being_read(&mut self, id: &str, seq: u64) -> Option<&mut PageData> {
        let p = self.pages.get_mut(id)?;
        if p.seq == seq {
            return Some(p);
        }
        p.next.as_deref_mut().filter(|n| n.seq == seq)
    }

    /// All of a page has been read that could be; `good` if nothing is missing. True if the shown songs are
    /// others now.
    fn finish_page(&mut self, id: &str, seq: u64, good: bool) -> bool {
        let playing = self.ctx_id == id;
        let Some(p) = self.pages.get_mut(id) else { return false };
        if p.seq == seq {
            p.busy = false;
            return false;
        }
        let Some(mut new) = p.next.take_if(|n| n.seq == seq) else { return false };
        if !good || new.tracks.is_empty() || playing {
            // The old songs are better than none, or than half of them. Another try in a minute.
            p.at = util::now_secs() - page_life(id, false).min(1 << 40) + 60;
            return false;
        }
        new.busy = false;
        self.renew_page(*new)
    }

    fn put_page(&mut self, mut p: PageData) {
        p.at = util::now_secs();
        let id = p.id.clone();
        self.pages.insert(id.clone(), p);
        self.page_order.retain(|x| x != &id);
        self.page_order.push_back(id);
        while self.page_order.len() > 60 {
            let Some(i) = self.page_order.iter().position(|x| x != &self.page_id && x != &self.ctx_id) else { break };
            if let Some(old) = self.page_order.remove(i) {
                self.pages.remove(&old);
            }
        }
    }

    fn search_sections(&self) -> Vec<(String, Vec<Card>)> {
        vec![
            (lang::t("Sanatçılar", "Artists").into(), self.search.artists.clone()),
            (lang::t("Albümler", "Albums").into(), self.search.albums.clone()),
            (lang::t("Çalma listeleri", "Playlists").into(), self.search.playlists.clone()),
            (lang::t("Podcast'ler ve Programlar", "Podcasts & Shows").into(), self.search.shows.clone()),
        ]
    }

    fn find_track(&self, uri: &str) -> Option<Track> {
        if let Some(t) = self.cur.as_ref().filter(|t| t.uri == uri) {
            return Some(t.clone());
        }
        self.queue
            .iter()
            .find(|t| t.uri == uri)
            .or_else(|| self.search.tracks.iter().find(|t| t.uri == uri))
            .or_else(|| self.pages.values().flat_map(|p| p.tracks.iter().chain(&p.recs)).find(|t| t.uri == uri))
            .or_else(|| self.track_lists.values().flat_map(|l| l.1.iter()).find(|t| t.uri == uri))
            .cloned()
    }
}

fn liked_card(total: u32) -> Card {
    Card {
        id: LIKED.into(),
        title: lang::t("Beğenilen Şarkılar", "Liked Songs").into(),
        subtitle: format!("{} • {}", lang::t("Çalma listesi", "Playlist"), util::count(total as u64, "şarkı", "song")),
        liked: true,
        ..Default::default()
    }
}

fn ctx_card_id(uri: &str) -> Option<String> {
    let parts: Vec<&str> = uri.split(':').collect();
    match parts.as_slice() {
        ["spotify", "playlist", id] => Some(format!("playlist:{id}")),
        ["spotify", "album", id] => Some(format!("album:{id}")),
        ["spotify", "artist", id] => Some(format!("artist:{id}")),
        ["spotify", "show", id] => Some(format!("show:{id}")),
        ["spotify", "collection", ..] | ["spotify", "user", _, "collection", ..] => Some(LIKED.into()),
        _ => None,
    }
}

/// Where the track Spotify is playing sits in the list sent to the browser player: (index in the
/// list, position in `order`). If the track is in the list twice, the one after the current one wins.
fn web_window_hit(st: &State, s: &web::SdkState) -> Option<(usize, usize)> {
    let hit = |p: usize| st.order.get(p).and_then(|&i| st.queue.get(i)).is_some_and(|t| s.is(&t.uri));
    let from = st.web_window.iter().position(|&p| p == st.qpos).map(|k| k + 1).unwrap_or(0);
    let w = &st.web_window;
    (from..w.len()).chain(0..from.min(w.len())).find(|&k| hit(w[k])).map(|k| (k, w[k]))
}

/// A track built from the track info Spotify reports (one that isn't in the app's lists).
fn web_track(s: &web::SdkState) -> Track {
    Track {
        uri: if s.linked.is_empty() { s.uri.clone() } else { s.linked.clone() },
        id: s.id.clone(),
        title: s.name.clone(),
        artists: s.artists.clone(),
        album: s.album.clone(),
        album_id: s.album_id.clone(),
        img_s: s.img_s.clone(),
        img_l: s.img_l.clone(),
        duration_ms: s.duration,
        ..Default::default()
    }
}

fn make_order(n: usize, start: usize, shuffle: bool, rng: &mut util::Rng) -> (Vec<usize>, usize) {
    if shuffle {
        let mut rest: Vec<usize> = (0..n).filter(|&i| i != start).collect();
        rng.shuffle(&mut rest);
        let mut order = Vec::with_capacity(n);
        order.push(start);
        order.extend(rest);
        (order, 0)
    } else {
        ((0..n).collect(), start)
    }
}

fn pick_top(r: &api::SearchRes, q: &str) -> Option<(Card, &'static str)> {
    let ql = tr_lower(q.trim());
    let artist = |a: &Card| Card { subtitle: String::new(), ..a.clone() };
    if let Some(a) = r.artists.iter().find(|a| tr_lower(&a.title) == ql) {
        return Some((artist(a), lang::t("Sanatçı", "Artist")));
    }
    if let Some(t) = r.tracks.first().filter(|t| tr_lower(&t.title).starts_with(&ql)) {
        return Some((api::track_card(t), lang::t("Şarkı", "Song")));
    }
    if let Some(a) = r.artists.first().filter(|a| tr_lower(&a.title).contains(&ql)) {
        return Some((artist(a), lang::t("Sanatçı", "Artist")));
    }
    if let Some(al) = r.albums.first().filter(|a| tr_lower(&a.title).starts_with(&ql)) {
        return Some((al.clone(), lang::t("Albüm", "Album")));
    }
    if let Some(t) = r.tracks.first() {
        return Some((api::track_card(t), lang::t("Şarkı", "Song")));
    }
    if let Some(a) = r.artists.first() {
        return Some((artist(a), lang::t("Sanatçı", "Artist")));
    }
    if let Some(al) = r.albums.first() {
        return Some((al.clone(), lang::t("Albüm", "Album")));
    }
    r.playlists.first().map(|p| (p.clone(), lang::t("Çalma listesi", "Playlist")))
}

// ---------------------------------------------------------------- models on the UI thread

struct CardList {
    model: Rc<VecModel<CardItem>>,
    cards: Vec<Card>,
    size: u32,
    cut: Cut,
}

impl CardList {
    fn new(size: u32, cut: Cut) -> Self {
        CardList { model: Rc::new(VecModel::default()), cards: Vec::new(), size, cut }
    }

    fn clear(&mut self) {
        self.model.set_vec(Vec::new());
        self.cards.clear();
    }

    fn refresh(&self, url: &str, size: u32, pic: &mut Picture, color: Option<Color>) {
        if size != self.size {
            return;
        }
        for (i, c) in self.cards.iter().enumerate() {
            if card_url(c, size) == url {
                if let Some(mut it) = self.model.row_data(i) {
                    it.cover = pic.get(card_cut(c, self.cut));
                    if let (Some(col), false) = (color, c.liked || c.bare) {
                        it.color = col;
                    }
                    self.model.set_row_data(i, it);
                }
            }
        }
    }
}

struct TrackList {
    model: Rc<VecModel<TrackItem>>,
    tracks: Vec<Track>,
    covers: bool,
    cut: Cut,
}

impl TrackList {
    fn new(cut: Cut) -> Self {
        TrackList { model: Rc::new(VecModel::default()), tracks: Vec::new(), covers: true, cut }
    }

    fn clear(&mut self) {
        self.model.set_vec(Vec::new());
        self.tracks.clear();
    }

    fn refresh(&self, url: &str, size: u32, pic: &mut Picture) {
        if size != IMG_S || !self.covers {
            return;
        }
        for (i, t) in self.tracks.iter().enumerate() {
            if t.img_s == url {
                if let Some(mut it) = self.model.row_data(i) {
                    it.cover = pic.get(self.cut);
                    self.model.set_row_data(i, it);
                }
            }
        }
    }

    fn refresh_liked(&self, liked: &HashSet<String>) {
        for (i, t) in self.tracks.iter().enumerate() {
            let want = liked.contains(&t.uri);
            if let Some(mut it) = self.model.row_data(i) {
                if it.liked != want {
                    it.liked = want;
                    self.model.set_row_data(i, it);
                }
            }
        }
    }
}

struct SectionList {
    model: Rc<VecModel<Section>>,
    lists: Vec<CardList>,
}

impl SectionList {
    fn new() -> Self {
        SectionList { model: Rc::new(VecModel::default()), lists: Vec::new() }
    }

    fn clear(&mut self) {
        self.model.set_vec(Vec::new());
        self.lists.clear();
    }
}

#[derive(Clone, Copy)]
enum Secs {
    Page,
    Search,
    Disco,
}

struct EpisodeList {
    model: Rc<VecModel<EpisodeItem>>,
    list: Vec<Episode>,
}

impl EpisodeList {
    fn new() -> Self {
        EpisodeList { model: Rc::new(VecModel::default()), list: Vec::new() }
    }

    fn clear(&mut self) {
        self.model.set_vec(Vec::new());
        self.list.clear();
    }

    fn refresh(&self, url: &str, pic: &mut Picture) {
        for (i, e) in self.list.iter().enumerate().filter(|(_, e)| e.img_l == url) {
            if let Some(mut it) = self.model.row_data(i) {
                it.cover = pic.get(Cut::Plain);
                self.model.set_row_data(i, it);
            }
            let _ = e;
        }
    }

    fn refresh_liked(&self, liked: &HashSet<String>) {
        for (i, e) in self.list.iter().enumerate() {
            let want = liked.contains(&e.uri);
            if let Some(mut it) = self.model.row_data(i).filter(|it| it.liked != want) {
                it.liked = want;
                self.model.set_row_data(i, it);
            }
        }
    }
}

struct UiState {
    app: Arc<App>,
    library: CardList,
    lib_visible: (usize, usize),
    shortcuts: CardList,
    sections: SectionList,
    /// The rows of the home page as they are in `sections`, and the pictures of the big card on it.
    home_rows: Vec<Shelf>,
    feature_cover: String,
    feature_pic: String,
    page_id: String,
    page_tracks: TrackList,
    page_visible: (usize, usize),
    page_sections: SectionList,
    search_tracks: TrackList,
    search_sections: SectionList,
    grid: CardList,
    queue: TrackList,
    recent: TrackList,
    disco: SectionList,
    recs: TrackList,
    page_eps: EpisodeList,
    search_eps: EpisodeList,
    recent_cards: CardList,
    feed: Rc<VecModel<FeedItem>>,
    feed_urls: Vec<String>,
    tiles: Rc<VecModel<TileItem>>,
    tile_urls: Vec<String>,
    /// Cover of the episode dialog.
    dialog_cover: String,
    top: Option<Card>,
    page_cover: String,
    page_owner_img: String,
    page_fixed: Option<Color>,
    np_cover: String,
    cards: about::Cards,
    avatar: String,
    images: HashMap<String, Picture>,
    image_order: VecDeque<String>,
    colors: HashMap<String, Color>,
    requested: HashSet<String>,
}

thread_local! {
    static UI: RefCell<Option<UiState>> = const { RefCell::new(None) };
}

fn with_ui<R>(f: impl FnOnce(&mut UiState) -> R) -> Option<R> {
    UI.with(|c| c.borrow_mut().as_mut().map(f))
}

fn img_key(url: &str, size: u32) -> String {
    format!("{size}|{url}")
}

fn card_url(c: &Card, size: u32) -> &str {
    if size <= IMG_S { &c.img_s } else { &c.img_l }
}

/// Artists are round, and an artist's radio shows the picture in a circle on its drawn cover.
fn card_cut(c: &Card, cut: Cut) -> Cut {
    if cut != Cut::Plain && (c.round || c.art == 1) { Cut::Round } else { cut }
}

impl UiState {
    fn request(&mut self, url: &str, size: u32) {
        if url.is_empty() {
            return;
        }
        let key = img_key(url, size);
        if self.images.contains_key(&key) || !self.requested.insert(key.clone()) {
            return;
        }
        self.app.fetch_image(url.to_string(), size, key);
    }

    fn image(&mut self, url: &str, size: u32, cut: Cut, request: bool) -> Image {
        if url.is_empty() {
            return Image::default();
        }
        if let Some(p) = self.images.get_mut(&img_key(url, size)) {
            return p.get(cut);
        }
        if request {
            self.request(url, size);
        }
        Image::default()
    }
}

fn card_items(u: &mut UiState, cards: &[Card], size: u32, cut: Cut, request_first: usize) -> Vec<CardItem> {
    cards
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let url = card_url(c, size);
            let cover = u.image(url, size, card_cut(c, cut), i < request_first);
            let color = if c.liked { liked_color() } else { u.colors.get(url).copied().unwrap_or_else(grey) };
            CardItem {
                id: c.id.as_str().into(),
                title: c.title.as_str().into(),
                subtitle: c.subtitle.as_str().into(),
                cover,
                round: c.round,
                liked: c.liked,
                color: if c.bare { extras::radio_color(&c.id) } else { color },
                pinned: false,
                art: c.art as i32,
                bare: c.bare,
            }
        })
        .collect()
}

fn track_items(
    u: &mut UiState,
    tracks: &[Track],
    flags: &[bool],
    covers: Option<Cut>,
    request: std::ops::Range<usize>,
    offset: usize,
) -> Vec<TrackItem> {
    let now = util::now_secs();
    tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let cover = covers.map(|cut| u.image(&t.img_s, IMG_S, cut, request.contains(&(offset + i)))).unwrap_or_default();
            TrackItem {
                uri: t.uri.as_str().into(),
                title: t.title.as_str().into(),
                artist: t.artist_line().into(),
                artist_id: t.artist_id().into(),
                album: t.album.as_str().into(),
                album_id: t.album_id.as_str().into(),
                added: util::fmt_added(t.added, now).into(),
                duration: fmt_ms(t.duration_ms as u64).into(),
                cover,
                explicit: t.explicit,
                liked: flags.get(i).copied().unwrap_or(false),
                sel: false,
            }
        })
        .collect()
}

fn set_sections(u: &mut UiState, which: Secs, secs: &[(String, Vec<Card>)]) {
    let (rows, lists): (Vec<Section>, Vec<CardList>) = home::plain(secs).iter().map(|s| home::section_row(u, s)).unzip();
    let target = match which {
        Secs::Page => &mut u.page_sections,
        Secs::Search => &mut u.search_sections,
        Secs::Disco => &mut u.disco,
    };
    target.model.set_vec(rows);
    target.lists = lists;
}

/// A downloaded picture on its way into the interface.
struct Arrived {
    key: String,
    url: String,
    size: u32,
    img: Option<api::Rgba>,
    color: Option<(u8, u8, u8)>,
}

thread_local! {
    static ARRIVED: std::cell::RefCell<VecDeque<Arrived>> = const { std::cell::RefCell::new(VecDeque::new()) };
}

/// Pictures tend to arrive in bunches, just when a page is scrolled to them. Putting a whole bunch on the
/// screen in one frame would make that frame late, so each frame takes as many as fit into `ms`.
/// Whether some are left.
fn take_pictures(ms: u64) -> bool {
    let start = Instant::now();
    loop {
        let Some(a) = ARRIVED.with_borrow_mut(|q| q.pop_front()) else { return false };
        apply_image(a.key, a.url, a.size, a.img, a.color);
        if start.elapsed() > Duration::from_millis(ms) {
            return ARRIVED.with_borrow(|q| !q.is_empty());
        }
    }
}

/// While nothing moves: a few at a time, so that the mouse and the keyboard get their turn.
fn take_pictures_at_rest() {
    if !pace::moving() && take_pictures(8) {
        slint::Timer::single_shot(Duration::from_millis(1), take_pictures_at_rest);
    }
}

/// When a downloaded image reaches the UI thread: cache it and update the rows waiting for it.
fn apply_image(key: String, url: String, size: u32, img: Option<api::Rgba>, color: Option<(u8, u8, u8)>) {
    if size == IMG_M || size == IMG_XL {
        about::large_arrived(key, &url, size, img);
        return;
    }
    let Some(rgba) = img else { return };
    let mut pic = Picture::new(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba.data, rgba.w, rgba.h));
    with_ui(|u| {
        if let Some((r, g, b)) = color {
            u.colors.insert(url.clone(), Color::from_rgb_u8(r, g, b));
        }
        u.image_order.push_back(key.clone());
        while u.image_order.len() > 800 {
            if let Some(old) = u.image_order.pop_front() {
                u.images.remove(&old);
                u.requested.remove(&old);
            }
        }
        let Some(ui) = u.app.ui.upgrade() else { return };
        let col = u.colors.get(&url).copied();
        let p = &mut pic;
        u.library.refresh(&url, size, p, col);
        u.shortcuts.refresh(&url, size, p, col);
        u.grid.refresh(&url, size, p, col);
        u.recent_cards.refresh(&url, size, p, col);
        for l in u.sections.lists.iter().chain(&u.page_sections.lists).chain(&u.search_sections.lists).chain(&u.disco.lists) {
            l.refresh(&url, size, p, col);
        }
        u.recs.refresh(&url, size, p);
        extras::refresh_feed_images(u, &url, size, p);
        home::refresh_pics(u, &ui.global::<AppState>(), &url, size, p);
        u.page_tracks.refresh(&url, size, p);
        u.search_tracks.refresh(&url, size, p);
        u.queue.refresh(&url, size, p);
        u.recent.refresh(&url, size, p);
        let g = ui.global::<AppState>();
        if size == IMG_L {
            u.page_eps.refresh(&url, p);
            u.search_eps.refresh(&url, p);
            if u.dialog_cover == url {
                let mut e = g.get_episode();
                e.cover = p.get(Cut::Plain);
                g.set_episode(e);
            }
            if u.top.as_ref().is_some_and(|t| t.img_l == url) {
                let mut it = g.get_top_result();
                it.cover = p.get(Cut::Plain);
                g.set_top_result(it);
            }
            if u.page_cover == url {
                g.set_page_cover(p.get(Cut::Plain));
                if u.page_fixed.is_none() {
                    if let Some(c) = col {
                        g.set_page_color(c);
                    }
                }
            }
            if u.np_cover == url {
                g.set_np_cover(p.get(Cut::Plain));
                g.set_np_color(col.unwrap_or_else(grey));
            }
            about::refresh_videos(u, &url, p);
        }
        if size == IMG_S && u.avatar == url {
            g.set_user_avatar(p.get(Cut::Plain));
        }
        if size == IMG_S && u.page_owner_img == url {
            g.set_page_owner_img(p.get(Cut::Plain));
        }
        u.images.insert(key, pic);
    });
}

// ---------------------------------------------------------------- app

struct App {
    rt: tokio::runtime::Handle,
    ui: slint::Weak<AppWindow>,
    http: reqwest::Client,
    /// The user's Spotify developer app; entered on the sign-in screen on first launch.
    client_id: Mutex<Option<String>>,
    api: Mutex<Option<Arc<Api>>>,
    /// librespot session: for track info (an artist's popular songs, other people's playlists).
    session: Mutex<Option<Session>>,
    /// Audio through librespot (only when the browser player isn't used).
    engine: Mutex<Option<Arc<player::Engine>>>,
    /// Spotify's official browser player (a hidden Edge window).
    web: Mutex<Option<Arc<web::WebPlayer>>>,
    /// Whether audio comes from the browser player (otherwise from librespot).
    use_web: AtomicBool,
    /// The playback engine chosen in Settings ("web" or "librespot"); a fallback doesn't change it.
    engine_pref: Mutex<String>,
    /// Play commands to the browser player go one at a time.
    web_cmd: tokio::sync::Mutex<()>,
    /// The browser player is being connected to Spotify again (`web_heal`), and when that last worked.
    healing: AtomicBool,
    healed_at: Mutex<Option<Instant>>,
    /// The volume waiting to be sent to Spotify and the last one sent (percent).
    vol_pending: Mutex<Option<u8>>,
    vol_sent: Mutex<Option<u8>>,
    vol_busy: AtomicBool,
    st: Mutex<State>,
    img_sem: Arc<Semaphore>,
    login_cancel: Notify,
    /// Sequence number of the browser sign-in; cancelling or a new sign-in bumps it (stale results are dropped).
    login_gen: AtomicU64,
    auth_url: Mutex<String>,
    player_starting: AtomicBool,
    /// When the playback session is worth another try (Unix seconds), after Spotify couldn't be reached.
    /// 0: not without the user.
    player_again: AtomicI64,
    debug: Option<PathBuf>,
    /// A newer version than this one, found on GitHub (update.rs).
    update: Mutex<Option<update::Release>>,
    /// The window's size, position and maximized state before it became the mini player.
    mini_from: Mutex<Option<extras::Geometry>>,
}

impl App {
    fn st(&self) -> MutexGuard<'_, State> {
        lock(&self.st)
    }

    fn api(&self) -> Option<Arc<Api>> {
        lock(&self.api).clone()
    }

    fn engine(&self) -> Option<Arc<player::Engine>> {
        lock(&self.engine).clone()
    }

    fn web(&self) -> Option<Arc<web::WebPlayer>> {
        lock(&self.web).clone()
    }

    fn web_mode(&self) -> bool {
        self.use_web.load(Ordering::Relaxed)
    }

    /// Device id of the browser player, once it is connected to Spotify.
    fn web_device(&self) -> Option<String> {
        self.web().and_then(|w| w.device())
    }

    fn web_send(&self, cmd: serde_json::Value) {
        if let Some(w) = self.web() {
            w.send(cmd);
        }
    }

    /// Pause / resume / seek: through the Spotify Web API, one at a time.
    fn web_control(self: &Arc<Self>, cmd: WebCmd) {
        let (Some(api), Some(dev)) = (self.api(), self.web_device()) else { return };
        if let (WebCmd::Resume, Some(w)) = (cmd, self.web()) {
            w.before_play();
        }
        let app = self.clone();
        self.rt.spawn(async move {
            let turn = app.web_cmd.lock().await;
            let r = match cmd {
                WebCmd::Pause => api.pause_on(&dev).await,
                WebCmd::Resume => api.resume_on(&dev).await,
                WebCmd::Seek(ms) => api.seek_on(&dev, ms).await,
            };
            drop(turn);
            if let Err(e) = r {
                log(format!("could not send the player command ({cmd:?}) to Spotify: {e:#}"));
                if matches!(cmd, WebCmd::Resume) && api::http_status(&e) == Some(404) {
                    // Nothing left to resume on the device: send it again from the current position.
                    let pos = {
                        let mut st = app.st();
                        st.player_loaded = false;
                        st.position()
                    };
                    app.web_play(pos);
                }
            }
        });
    }

    /// Volume: applied in the player right away and sent to Spotify too (at most four times a second
    /// while dragging), so Spotify doesn't set the device volume back from its own record.
    fn web_volume(self: &Arc<Self>, v: f32) {
        let v = v.clamp(0.0, 1.0);
        self.web_send(serde_json::json!({ "cmd": "volume", "v": v }));
        if !self.st().player_loaded {
            return; // sends web_play once playback starts
        }
        *lock(&self.vol_pending) = Some((v * 100.0).round() as u8);
        if self.vol_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let app = self.clone();
        self.rt.spawn(async move {
            loop {
                loop {
                    let next = lock(&app.vol_pending).take();
                    let Some(p) = next else { break };
                    let (Some(api), Some(dev)) = (app.api(), app.web_device()) else { break };
                    match api.volume_on(&dev, p).await {
                        Ok(()) => *lock(&app.vol_sent) = Some(p),
                        Err(e) => log(format!("could not send the volume to Spotify: {e:#}")),
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                app.vol_busy.store(false, Ordering::SeqCst);
                if lock(&app.vol_pending).is_none() || app.vol_busy.swap(true, Ordering::SeqCst) {
                    break;
                }
            }
        });
    }

    /// Runs the closure on the UI thread (can be called from any thread).
    fn ui_do(self: &Arc<Self>, f: impl FnOnce(&Arc<App>, &AppWindow) + Send + 'static) {
        let app = self.clone();
        let _ = self.ui.upgrade_in_event_loop(move |ui| f(&app, &ui));
    }

    fn toast(self: &Arc<Self>, ui: &AppWindow, msg: &str) {
        let id = {
            let mut st = self.st();
            st.toast_id += 1;
            st.toast_id
        };
        ui.global::<AppState>().set_toast(msg.into());
        let (app, w) = (self.clone(), ui.as_weak());
        slint::Timer::single_shot(Duration::from_millis(3200), move || {
            if app.st().toast_id != id {
                return;
            }
            if let Some(ui) = w.upgrade() {
                ui.global::<AppState>().set_toast(SharedString::new());
            }
        });
    }

    fn toast_any(self: &Arc<Self>, msg: impl Into<String>) {
        let msg = msg.into();
        self.ui_do(move |app, ui| app.toast(ui, &msg));
    }

    fn set_login(self: &Arc<Self>, state: &'static str, msg: impl Into<String>) {
        let msg = msg.into();
        self.ui_do(move |_, ui| {
            let g = ui.global::<AppState>();
            g.set_login_state(state.into());
            g.set_login_msg(msg.into());
        });
    }

    fn open_url(&self, url: &str) {
        if let Some(d) = &self.debug {
            let _ = std::fs::write(d.join("auth_url.txt"), url);
            log("sign-in link written to auth_url.txt");
            return;
        }
        open_in_browser(url);
    }

    /// Links other than sign-in (developer dashboard); in test mode they are only written to link.txt.
    fn open_link(&self, url: &str) {
        if let Some(d) = &self.debug {
            let _ = std::fs::write(d.join("link.txt"), url);
            return;
        }
        open_in_browser(url);
    }

    fn fetch_image(self: &Arc<Self>, url: String, size: u32, key: String) {
        let app = self.clone();
        self.rt.spawn(async move {
            let Ok(_permit) = app.img_sem.clone().acquire_owned().await else { return };
            let img = if url.starts_with("demo:") {
                demo::image(&url, size)
            } else {
                api::fetch_image(&app.http, &url, size).await
            };
            let color = img.as_ref().map(|i| util::dominant(&i.data));
            let _ = slint::invoke_from_event_loop(move || {
                ARRIVED.with_borrow_mut(|q| q.push_back(Arrived { key, url, size, img, color }));
                take_pictures_at_rest();
            });
        });
    }

    fn debug_state(&self) -> String {
        let engine = self.engine().is_some();
        let api = self.api().is_some();
        let web = match (self.web_mode(), self.web().is_some(), self.web_device().is_some()) {
            (false, ..) => "kapalı",
            (true, false, _) => "başlamadı",
            (true, true, false) => "bağlanıyor",
            (true, true, true) => "hazır",
        };
        let session = lock(&self.session).is_some();
        let creds = match player::cache().ok().and_then(|c| c.credentials()).map(|c| self.creds_owner(&c)) {
            None => "yok",
            Some(None) => "bilinmiyor",
            Some(Some(true)) => "bu hesap",
            Some(Some(false)) => "başka hesap",
        };
        let st = self.st();
        format!(
            "web={web} session={session} creds={creds} window={} engine={engine} api={api} queue={} qpos={} shuffle={} repeat={} ctx={:?} cur={:?} playing={} pos={} req={} loaded={} pages={} liked_known={} recents={} home={}\norder={} ctx_len={} uq={} auto_from={:?} autoplay={} auto_busy={} auto_resume={} played={} remote={:?} sleep_eot={} sleep={}\n",
            st.web_window.len(),
            st.queue.len(),
            st.qpos,
            st.shuffle,
            st.repeat,
            st.ctx_id,
            st.cur.as_ref().map(|t| t.title.as_str()),
            st.playing,
            st.position(),
            st.req_id,
            st.player_loaded,
            st.pages.len(),
            st.liked.len(),
            st.recents.len(),
            st.home.len(),
            st.order.len(),
            st.ctx_len,
            st.uq,
            st.auto_from,
            st.autoplay,
            st.auto_busy,
            st.auto_resume,
            st.played.len(),
            st.remote,
            st.sleep_eot,
            st.sleep_at.is_some()
        )
    }

    // ------------------------------------------------------------ sign-in

    fn client_id(&self) -> Option<String> {
        lock(&self.client_id).clone()
    }

    async fn boot(self: Arc<Self>) {
        let Some(cid) = self.client_id() else {
            self.ui_do(|_, ui| {
                let g = ui.global::<AppState>();
                g.set_has_client(false);
                g.set_client_id_input(SharedString::new());
                g.set_client_error(SharedString::new());
                g.set_login_msg(SharedString::new());
                g.set_login_state("need-client".into());
            });
            return;
        };
        match Api::from_saved(&cid, self.http.clone()).await {
            Ok(Some(api)) => self.after_login(api).await,
            Ok(None) => self.set_login("login", login_hint()),
            Err(e) => {
                log(format!("could not open the saved session: {e:#}"));
                self.set_login("login", tr!("Spotify'a bağlanılamadı: {e:#}", "Couldn't connect to Spotify: {e:#}"));
            }
        }
    }

    fn login_clicked(self: &Arc<Self>, ui: &AppWindow) {
        if ui.global::<AppState>().get_login_state() == "waiting" {
            // A sign-in is already running: only reopen the browser page, don't start a second flow.
            let url = lock(&self.auth_url).clone();
            if !url.is_empty() {
                self.open_url(&url);
            }
            return;
        }
        self.begin_login(ui);
    }

    /// Starts a single sign-in flow. The state becomes "waiting" right away (so a double click doesn't
    /// open a second flow); each flow gets a sequence number, and cancelling or a new flow invalidates
    /// the old one's result.
    fn begin_login(self: &Arc<Self>, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        g.set_login_state("waiting".into());
        g.set_login_msg(wait_hint().into());
        lock(&self.auth_url).clear();
        let seq = self.login_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let app = self.clone();
        self.rt.spawn(async move { app.start_login(seq).await });
    }

    /// Cancels the running sign-in: the waiting flow stops and any later result is ignored.
    fn cancel_login(&self) {
        self.login_gen.fetch_add(1, Ordering::SeqCst);
        self.login_cancel.notify_waiters();
        lock(&self.auth_url).clear();
    }

    fn login_current(&self, seq: u64) -> bool {
        self.login_gen.load(Ordering::SeqCst) == seq
    }

    /// The Client ID field on the sign-in screen: validate, save, start the sign-in.
    fn save_client_id(self: &Arc<Self>, ui: &AppWindow, text: &str) {
        let g = ui.global::<AppState>();
        if g.get_login_state() != "need-client" {
            return;
        }
        let id = match util::parse_client_id(text) {
            Ok(id) => id,
            Err(msg) => {
                g.set_client_error(msg.into());
                return;
            }
        };
        if let Err(e) = util::save_client_id(&id) {
            log(format!("could not save the Client ID: {e}"));
            g.set_client_error(tr!("Kaydedilemedi: {e}", "Couldn't save: {e}").into());
            return;
        }
        log("Client ID saved");
        *lock(&self.client_id) = Some(id.clone());
        g.set_client_id_input(id.into());
        g.set_client_error(SharedString::new());
        g.set_has_client(true);
        self.begin_login(ui);
    }

    fn change_client_id(&self, ui: &AppWindow) {
        self.cancel_login();
        let g = ui.global::<AppState>();
        g.set_client_id_input(self.client_id().unwrap_or_default().into());
        g.set_client_error(SharedString::new());
        g.set_has_client(self.client_id().is_some());
        g.set_login_state("need-client".into());
    }

    async fn start_login(self: Arc<Self>, seq: u64) {
        let Some(cid) = self.client_id() else { return };
        // If the previous flow is still waiting for the browser, it stops and frees port 8898.
        self.login_cancel.notify_waiters();
        tokio::time::sleep(Duration::from_millis(150)).await;
        if !self.login_current(seq) {
            return;
        }
        match self.oauth_flow(&cid, api::WEB_REDIRECT, api::SCOPES).await {
            // If "Cancel" was pressed or the Client ID changed while the code was being exchanged for a token,
            // the result is dropped.
            Ok(_) if !self.login_current(seq) => log("sign-in result ignored (cancelled)"),
            Ok(tok) => {
                let api = Api::new(cid, tok.clone(), self.http.clone());
                api.save(&tok);
                self.after_login_gen(api, Some(seq)).await;
            }
            Err(e) if e.is::<Cancelled>() => {}
            Err(e) => {
                log(format!("sign-in: {e:#}"));
                if self.login_current(seq) {
                    self.set_login("login", tr!("Giriş tamamlanamadı: {e:#}", "The login couldn't be completed: {e:#}"));
                }
            }
        }
    }

    async fn oauth_flow(&self, client_id: &str, redirect: &str, scopes: &[&str]) -> Result<oauth::Token> {
        let p = oauth::begin(client_id, redirect, scopes);
        let cancel = self.login_cancel.notified();
        tokio::pin!(cancel);
        let listener = oauth::listen(p.port).await?;
        *lock(&self.auth_url) = p.url.clone();
        self.open_url(&p.url);
        // No time limit: the user can take as long as they like in the browser and cancel with "Cancel".
        let code = tokio::select! {
            r = oauth::wait_code(&listener, &p) => r?,
            _ = &mut cancel => return Err(Cancelled.into()),
        };
        drop(listener);
        lock(&self.auth_url).clear();
        oauth::exchange(&self.http, &p, &code).await
    }

    async fn after_login(self: Arc<Self>, api: Arc<Api>) {
        self.after_login_gen(api, None).await;
    }

    /// `seq`: sequence number of the browser sign-in; if it was cancelled before the account info
    /// arrived, the sign-in is not completed.
    async fn after_login_gen(self: Arc<Self>, api: Arc<Api>, seq: Option<u64>) {
        *lock(&self.api) = Some(api.clone());
        let me = api.me().await;
        if seq.is_some_and(|g| !self.login_current(g)) {
            *lock(&self.api) = None;
            log("sign-in result ignored (cancelled)");
            return;
        }
        let user = match me {
            Ok(u) => u,
            Err(e) => {
                *lock(&self.api) = None;
                log(format!("account info: {e:#}"));
                let msg = match api::http_status(&e) {
                    Some(403) => lang::t(
                        "Spotify bu hesaba erişim vermedi (403). Geliştirici modunda uygulama sahibinin Premium üyeliği olmalı ve bu hesap uygulamanın User Management listesinde bulunmalı.",
                        "Spotify refused access for this account (403). In development mode the owner of the app needs Premium, and this account has to be in the User Management list of the app.",
                    ).to_string(),
                    _ => tr!("Hesap bilgisi alınamadı: {e:#}", "Couldn't get the account details: {e:#}"),
                };
                self.set_login("login", msg);
                return;
            }
        };
        log("signed in");
        {
            let mut st = self.st();
            st.user = user.clone();
            st.history = vec![Nav::Home];
            st.hist_pos = 0;
        }
        self.ui_do(move |app, ui| {
            let g = ui.global::<AppState>();
            g.set_user_name(user.name.as_str().into());
            let initial: String = user.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            g.set_user_initial(initial.into());
            if let Some(img) = with_ui(|u| {
                u.avatar = user.img.clone();
                u.image(&user.img, IMG_S, Cut::Plain, true)
            }) {
                g.set_user_avatar(img);
            }
            g.set_view("home".into());
            g.set_login_state("ready".into());
            app.update_nav(ui);
        });
        let me = self.clone();
        self.rt.spawn(async move { me.start_player().await });
        if self.web_mode() {
            let me = self.clone();
            self.rt.spawn(async move { me.start_web().await });
        }
        self.load_library().await;
        self.load_home().await;
    }

    fn logout(self: &Arc<Self>, ui: &AppWindow) {
        self.cancel_login();
        Api::forget();
        player::forget_credentials();
        self.player_again.store(0, Ordering::SeqCst);
        *lock(&self.api) = None;
        let old = lock(&self.engine).take();
        if let Some(e) = old {
            e.player.stop();
        }
        if let Some(s) = lock(&self.session).take() {
            s.shutdown();
        }
        if let Some(w) = lock(&self.web).take() {
            std::thread::spawn(move || w.shutdown());
        }
        {
            let mut st = self.st();
            let (v, s, r, ap, npp) = (st.volume, st.shuffle, st.repeat, st.autoplay, st.np_on_play);
            extras::forget_files();
            *st = State::default();
            st.volume = v;
            st.shuffle = s;
            st.repeat = r;
            st.autoplay = ap;
            st.np_on_play = npp;
        }
        with_ui(|u| {
            u.library.clear();
            u.shortcuts.clear();
            u.grid.clear();
            u.sections.clear();
            u.home_rows.clear();
            u.feature_cover.clear();
            u.feature_pic.clear();
            u.page_sections.clear();
            u.search_sections.clear();
            u.page_tracks.clear();
            u.search_tracks.clear();
            u.queue.clear();
            u.disco.clear();
            u.recs.clear();
            u.page_eps.clear();
            u.search_eps.clear();
            u.recent_cards.clear();
            u.feed.set_vec(Vec::new());
            u.top = None;
            u.page_id.clear();
            u.page_cover.clear();
            u.page_owner_img.clear();
            u.np_cover.clear();
            u.avatar.clear();
            u.cards = Default::default();
        });
        let g = ui.global::<AppState>();
        g.set_np_videos(Default::default());
        g.set_np_people(Default::default());
        g.set_login_state("login".into());
        g.set_login_msg(login_hint().into());
        g.set_user_name(SharedString::new());
        g.set_user_initial(SharedString::new());
        g.set_user_avatar(Image::default());
        g.set_view("home".into());
        g.set_np_has(false);
        g.set_playing(false);
        g.set_progress(0.0);
        g.set_pos_text("-:--".into());
        g.set_dur_text("-:--".into());
        g.set_np_context(SharedString::new());
        g.set_search_text(SharedString::new());
        g.set_has_top(false);
        g.set_page_id(SharedString::new());
        g.set_can_back(false);
        g.set_can_forward(false);
        g.set_has_playlists(false);
        g.set_has_albums(false);
        g.set_has_artists(false);
        log("signed out");
    }

    // ------------------------------------------------------------ playback connection

    async fn start_player(self: Arc<Self>) {
        if self.player_starting.swap(true, Ordering::SeqCst) {
            return;
        }
        let r = self.connect_player().await;
        let offline = r.as_ref().is_err_and(|e| e.is::<Offline>());
        self.player_again.store(if offline { util::now_secs() + 10 } else { 0 }, Ordering::SeqCst);
        self.player_starting.store(false, Ordering::SeqCst);
        let session = match r {
            Ok(s) => s,
            Err(e) => {
                log(format!("could not set up the librespot session: {e:#}"));
                if !e.is::<Cancelled>() && !self.web_mode() {
                    self.toast_any(tr!("Çalma bağlantısı kurulamadı: {e}", "Couldn't set up playback: {e}"));
                }
                return;
            }
        };
        *lock(&self.session) = Some(session.clone());
        if self.web_mode() {
            log("librespot session ready (for track info; audio comes from the browser player)");
            return;
        }
        self.build_lib_engine(session);
    }

    /// Starts audio through librespot (when the browser player isn't used or couldn't start).
    fn build_lib_engine(self: &Arc<Self>, session: Session) {
        if self.engine().is_some() {
            return;
        }
        let volume = {
            let st = self.st();
            if st.muted { 0.0 } else { st.volume }
        };
        let engine = match player::build(session, volume) {
            Ok(e) => Arc::new(e),
            Err(e) => {
                log(format!("audio output: {e:#}"));
                self.toast_any(tr!("Ses çıkışı açılamadı: {e}", "Couldn't open the audio output: {e}"));
                return;
            }
        };
        let rx = engine.player.get_player_event_channel();
        *lock(&self.engine) = Some(engine);
        log("playback connection ready");
        let me = self.clone();
        self.rt.spawn(async move { me.event_loop(rx).await });
        let pending = {
            let mut st = self.st();
            st.player_loaded = false;
            st.pending_play.take()
        };
        if let Some(play) = pending {
            self.reload_current(play);
        }
    }

    /// Does the saved librespot credential belong to the signed-in account? (The Spotify username is
    /// the user id in the Web API.) `None` if unknown.
    fn creds_owner(&self, c: &Credentials) -> Option<bool> {
        let me = self.st().user.id.clone();
        match c.username.as_deref() {
            Some(u) if !u.is_empty() && !me.is_empty() => Some(u.eq_ignore_ascii_case(&me)),
            _ => None,
        }
    }

    async fn connect_player(self: &Arc<Self>) -> Result<Session> {
        let cache = player::cache()?;
        let own = self.client_id();
        let mut cached = cache.credentials();
        if cached.as_ref().is_some_and(|c| self.creds_owner(c) == Some(false)) {
            // E.g. the Client ID changed and a different account signed in: the old account's credential isn't used.
            log("the saved playback credential belongs to another account; deleting it");
            player::forget_credentials();
            cached = None;
        }
        if let Some(creds) = cached {
            // The saved credential is tried with the id of the client that created it; if unknown, with both.
            let saved = player::saved_client_id().filter(|c| c != player::PLAYER_CLIENT_ID);
            let order: Vec<Option<String>> = match (saved, own.clone()) {
                (Some(s), _) => vec![Some(s), None],
                (None, Some(o)) => vec![None, Some(o)],
                (None, None) => vec![None],
            };
            for cid in order {
                let who = if cid.is_some() { "Web API client" } else { "librespot client" };
                match player::connect(creds.clone(), cid.as_deref()).await {
                    Ok(s) => {
                        log(format!("playback session: saved credential ({who})"));
                        return Ok(s);
                    }
                    Err(e) if !player::refused(&e) => {
                        // E.g. the computer woke up and the network isn't there yet.
                        log(format!("no playback session, the saved credential is kept ({who}): {e:#}"));
                        return Err(Offline.into());
                    }
                    Err(e) => log(format!("saved playback credential rejected ({who}): {e:#}")),
                }
            }
            player::forget_credentials();
        }
        if let (Some(api), Some(own)) = (self.api(), own.as_deref()) {
            if let Ok(tok) = api.access_token().await {
                match player::connect(Credentials::with_access_token(tok), Some(own)).await {
                    Ok(s) => {
                        log("playback session: Web API token");
                        return Ok(s);
                    }
                    Err(e) if !player::refused(&e) => {
                        log(format!("no playback session: {e:#}"));
                        return Err(Offline.into());
                    }
                    Err(e) => log(format!("playback connection with the Web API token failed: {e:#}")),
                }
            }
        }
        self.toast_any(lang::t(
            "Çalma için Spotify bir kez daha izin isteyecek",
            "Spotify will ask for permission once more, for playback",
        ));
        let tok = self.oauth_flow(player::PLAYER_CLIENT_ID, player::PLAYER_REDIRECT, &["streaming"]).await?;
        let s = player::connect(Credentials::with_access_token(tok.access), None).await?;
        log("playback session: librespot authorization");
        Ok(s)
    }

    /// Tries the playback session again if Spotify couldn't be reached the last time: when it is time for
    /// it, or at once if the user is waiting (`now`). Not after signing out, as that would ask for
    /// permission on the sign-in screen.
    fn retry_player(self: &Arc<Self>, now: bool) {
        if self.engine().is_some() || self.api().is_none() {
            return;
        }
        let at = self.player_again.load(Ordering::SeqCst);
        if at != 0 && (now || util::now_secs() >= at) && self.player_again.swap(0, Ordering::SeqCst) != 0 {
            let me = self.clone();
            self.rt.spawn(async move { me.start_player().await });
        }
    }

    async fn wait_session(self: &Arc<Self>, max: Duration) -> Option<Session> {
        let until = Instant::now() + max;
        loop {
            let s = lock(&self.session).clone();
            if let Some(s) = s {
                if !s.is_invalid() {
                    return Some(s);
                }
                // The session dropped: the first one to notice sets it up again.
                if lock(&self.session).take_if(|s| s.is_invalid()).is_some() {
                    log("librespot session dropped, reconnecting");
                    if self.engine().is_some() {
                        // The player hangs on the old session as well.
                        self.reconnect();
                    } else {
                        let me = self.clone();
                        self.rt.spawn(async move { me.start_player().await });
                    }
                }
            } else {
                self.retry_player(false);
            }
            if Instant::now() >= until {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    // ------------------------------------------------------------ browser player

    async fn start_web(self: Arc<Self>) {
        let Some(api) = self.api() else { return };
        let volume = {
            let st = self.st();
            if st.muted { 0.0 } else { st.volume }
        };
        match web::WebPlayer::start(api, volume, self.debug.is_some()).await {
            Ok((wp, rx)) => {
                if let Some(old) = lock(&self.web).replace(wp) {
                    std::thread::spawn(move || old.shutdown());
                }
                log("browser player started (Edge)");
                let me = self.clone();
                self.rt.spawn(async move { me.web_event_loop(rx).await });
            }
            Err(e) => {
                log(format!("could not start the browser player, falling back to librespot: {e:#}"));
                self.use_web.store(false, Ordering::Relaxed);
                let session = lock(&self.session).clone();
                if let Some(s) = session {
                    self.build_lib_engine(s);
                }
            }
        }
    }

    /// Connects the browser player to Spotify again, step by step, until the page reports "ready":
    /// a new connection in the page, then a reload of the page, then a new Edge. What was playing is
    /// sent again on "ready" (`pending_play`).
    fn web_heal(self: &Arc<Self>, why: &str) {
        if !self.web_mode() || self.healing.swap(true, Ordering::SeqCst) {
            return;
        }
        log(format!("browser player: {why}; connecting it to Spotify again"));
        let app = self.clone();
        self.rt.spawn(async move {
            for (step, wait) in [(0, 10), (1, 25), (2, 40)] {
                match step {
                    0 | 1 => {
                        let Some(w) = app.web() else { continue };
                        log(if step == 0 { "browser player: reconnecting" } else { "browser player: reloading the page" });
                        w.reconnect(step == 1);
                    }
                    _ => {
                        log("browser player: starting Edge again");
                        app.clone().start_web().await;
                    }
                }
                let until = Instant::now() + Duration::from_secs(wait);
                while Instant::now() < until {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    if app.web_device().is_some() {
                        log("browser player: connected again");
                        *lock(&app.healed_at) = Some(Instant::now());
                        app.healing.store(false, Ordering::SeqCst);
                        return;
                    }
                }
            }
            app.healing.store(false, Ordering::SeqCst);
            log("browser player: could not connect it to Spotify again");
            app.toast_any(lang::t(
                "Spotify çalıcısı yeniden bağlanamadı; uygulamayı kapatıp yeniden aç",
                "The Spotify player couldn't reconnect; close the app and open it again",
            ));
        });
    }

    /// While nothing plays, checks every few minutes that Spotify still lists the browser player's
    /// device: after a long time unused Spotify may drop it, and the next play would fail. Only a device
    /// that was once seen in the list counts as dropped (the list is not trusted otherwise).
    async fn web_watch(self: Arc<Self>) {
        let mut seen: Option<String> = None;
        loop {
            tokio::time::sleep(Duration::from_secs(300)).await;
            if !self.web_mode() || self.healing.load(Ordering::SeqCst) || self.st().playing {
                continue;
            }
            let (Some(api), Some(dev)) = (self.api(), self.web_device()) else { continue };
            let Ok(list) = api.devices().await else { continue };
            if list.iter().any(|d| d.id == dev) {
                seen = Some(dev);
            } else if seen.as_deref() == Some(dev.as_str()) && self.web_device().as_deref() == Some(dev.as_str()) {
                self.web_heal("its device is no longer in Spotify's device list");
            }
        }
    }

    async fn web_event_loop(self: Arc<Self>, mut rx: tokio::sync::mpsc::UnboundedReceiver<web::WebEvent>) {
        while let Some(ev) = rx.recv().await {
            self.on_web_event(ev);
        }
    }

    fn on_web_event(self: &Arc<Self>, ev: web::WebEvent) {
        use web::WebEvent as E;
        match ev {
            E::Ready => {
                log("browser player connected to Spotify");
                let pending = {
                    let mut st = self.st();
                    st.player_loaded = false;
                    st.web_window.clear();
                    st.web_expect = None;
                    st.pending_play.take()
                };
                if let Some(play) = pending {
                    self.reload_current(play);
                }
            }
            E::NotReady => {
                log("browser player lost its Spotify connection; reconnecting");
                {
                    let mut st = self.st();
                    if st.cur.is_some() && st.playing {
                        st.pending_play = Some(true);
                    }
                    st.pos_ms = st.position();
                    st.playing = false;
                    st.pos_at = None;
                    st.player_loaded = false;
                }
                self.ui_do(|app, ui| app.render_np(ui));
                // The player usually gets its connection back by itself; if not, it is connected again.
                let app = self.clone();
                self.rt.spawn(async move {
                    tokio::time::sleep(Duration::from_secs(15)).await;
                    if app.web_device().is_none() {
                        app.web_heal("it lost its connection and did not get it back");
                    }
                });
            }
            E::State(s) => self.on_web_state(s),
            E::Error { kind, message } => self.on_web_error(&kind, &message),
        }
    }

    fn on_web_error(self: &Arc<Self>, kind: &str, message: &str) {
        log(format!("browser player error ({kind}): {message}"));
        match kind {
            "playback_error" => {
                // Usually the player has no loaded list left: it is sent again once or twice.
                let retry = {
                    let mut st = self.st();
                    st.player_loaded = false;
                    if st.playing {
                        st.fails += 1;
                        if st.fails > 2 {
                            st.playing = false;
                            st.pos_at = None;
                        }
                        st.fails <= 2
                    } else {
                        false
                    }
                };
                if retry {
                    self.reload_current(true);
                } else if self.st().fails > 2 {
                    self.toast_any(lang::t("Bu parça şu anda çalınamıyor", "This track can't be played right now"));
                }
                self.ui_do(|app, ui| app.render_np(ui));
            }
            "account_error" => self.toast_any(tr!(
                "Spotify bu hesapta çalmaya izin vermedi: {message}",
                "Spotify didn't allow playback on this account: {message}"
            )),
            "authentication_error" => self.toast_any(tr!(
                "Spotify çalıcısı oturumu doğrulayamadı: {message}",
                "The Spotify player couldn't verify the login: {message}"
            )),
            "initialization_error" => {
                self.toast_any(tr!("Spotify çalıcısı başlatılamadı: {message}", "The Spotify player couldn't start: {message}"))
            }
            _ => {}
        }
    }

    /// Follows the state Spotify reports: as Spotify moves through the list, the queue position, the
    /// playback position and playing/paused are updated from here.
    fn on_web_state(self: &Arc<Self>, s: Option<web::SdkState>) {
        let Some(s) = s else {
            let changed = {
                let mut st = self.st();
                let was = st.playing || st.player_loaded;
                st.pos_ms = st.position();
                st.playing = false;
                st.pos_at = None;
                st.player_loaded = false;
                was
            };
            if changed {
                log("playback left this device (moved to another device or stopped)");
                self.ui_do(|app, ui| app.render_np(ui));
            }
            return;
        };
        if let Some(w) = self.web() {
            w.on_state(!s.paused, s.loading, s.position);
        }
        enum Act {
            Render,
            Advance(Track, bool),
            Ended,
            Stop(bool),
            External(Track),
        }
        let mut fix: Option<(bool, &'static str)> = None;
        let act = {
            let mut guard = self.st();
            let st = &mut *guard;
            if !s.tick && (st.web_seen.0 != s.uri || st.web_seen.1 != s.paused) {
                st.web_seen = (s.uri.clone(), s.paused);
                let what = if s.paused { "paused" } else { "playing" };
                log(format!("player: {what}: {} ({})", s.name, fmt_ms(s.position as u64)));
            }
            // After a play command, states of the old track are ignored until the requested track arrives.
            if let Some((exp, at)) = st.web_expect.clone() {
                if s.is(&exp) {
                    st.web_expect = None;
                } else if at.elapsed() < Duration::from_secs(8) {
                    return;
                } else {
                    st.web_expect = None;
                }
            }
            // The queue is kept in the app: in Spotify, shuffle must be off and repeat may only be "one song".
            let want = if st.repeat == 2 { 2 } else { 0 };
            if (s.shuffle || s.repeat != want) && st.web_fix_at.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
                st.web_fix_at = Some(Instant::now());
                fix = Some((s.shuffle, if want == 2 { "track" } else { "off" }));
            }
            let cur_uri = st.cur.as_ref().map(|t| t.uri.clone()).unwrap_or_default();
            let track_at = |st: &State, p: usize| st.order.get(p).and_then(|&i| st.queue.get(i)).cloned();
            if s.is(&cur_uri) {
                let dur = st.cur.as_ref().map(|t| t.duration_ms).unwrap_or(0).max(s.duration);
                let ended =
                    s.paused && s.position == 0 && st.playing && st.player_loaded && dur > 0 && st.position() + 4000 >= dur;
                if ended {
                    Act::Ended
                } else {
                    // While paused, Spotify sometimes reports position 0: the known position is kept.
                    let pos =
                        if s.paused && s.position == 0 && st.player_loaded && !s.loading { st.position() } else { s.position };
                    // A paused state doesn't count the list the app left behind as "loaded" again
                    // (e.g. shuffle changed while paused; on play it must be sent in the new order).
                    if !s.paused {
                        st.player_loaded = true;
                    }
                    st.playing = !s.paused;
                    st.pos_ms = pos;
                    // The position doesn't advance while a track is loading.
                    st.pos_at = if st.playing && !s.loading { Some(Instant::now()) } else { None };
                    if st.playing {
                        st.fails = 0;
                    }
                    Act::Render
                }
            } else if let Some((k, p)) = web_window_hit(st, &s) {
                // Spotify moved on in the list (or skipped forward/back from a phone).
                let kq = st.web_window.iter().position(|&x| x == st.qpos);
                let wrapped = kq.is_some_and(|kq| k > kq) && p <= st.qpos;
                match track_at(st, p) {
                    Some(t) if !(wrapped && st.repeat == 0) => {
                        if p > st.qpos {
                            st.uq = st.uq.saturating_sub(p - st.qpos);
                        }
                        st.qpos = p;
                        st.cur = Some(t.clone());
                        features::note_played(st, &t);
                        st.player_loaded = true;
                        st.playing = !s.paused;
                        st.pos_ms = s.position;
                        st.pos_at = if st.playing && !s.loading { Some(Instant::now()) } else { None };
                        let last = k + 1 == st.web_window.len();
                        let more = st.qpos + 1 < st.order.len() || st.repeat == 1;
                        Act::Advance(t, last && more)
                    }
                    // The list wrapped to the start with repeat off: the queue counts as finished.
                    _ => Act::Stop(true),
                }
            } else {
                let at_end = st.player_loaded && st.qpos + 1 >= st.order.len() && st.repeat == 0;
                // The last track of the sent list ended and the queue has more tracks (added later, or autoplay):
                // play the next one instead of Spotify's own recommendation.
                let window_end = st.player_loaded && st.web_window.last() == Some(&st.qpos) && st.qpos + 1 < st.order.len();
                let just_ended = st.web_ended_at.is_some_and(|t| t.elapsed() < Duration::from_secs(20));
                if at_end || window_end || (just_ended && !s.paused) {
                    // The recommendation Spotify plays on its own when the queue ends.
                    Act::Stop(at_end || window_end)
                } else if s.uri.is_empty() || s.paused {
                    // A paused track that isn't in the queue (e.g. the last track of a finished queue): nothing to do.
                    return;
                } else {
                    // A track picked for this device from elsewhere (e.g. from a phone).
                    let t = web_track(&s);
                    st.queue = vec![t.clone()];
                    st.order = vec![0];
                    st.qpos = 0;
                    st.ctx_len = 1;
                    st.ctx_gen += 1;
                    st.uq = 0;
                    st.auto_from = None;
                    st.auto_next.clear();
                    st.auto_resume = false;
                    features::note_played(st, &t);
                    st.ctx_id.clear();
                    st.ctx_name.clear();
                    st.cur = Some(t.clone());
                    st.restored = false;
                    st.web_window = vec![0];
                    st.player_loaded = true;
                    st.playing = !s.paused;
                    st.pos_ms = s.position;
                    st.pos_at = if st.playing && !s.loading { Some(Instant::now()) } else { None };
                    Act::External(t)
                }
            }
        };
        if let (Some((shuffle, repeat)), Some(api), Some(dev)) = (fix, self.api(), self.web_device()) {
            self.rt.spawn(async move {
                if shuffle {
                    let _ = api.set_shuffle(&dev, false).await;
                }
                let _ = api.set_repeat(&dev, repeat).await;
            });
        }
        match act {
            Act::Render => self.ui_do(|app, ui| app.render_np(ui)),
            Act::Advance(t, refill) => {
                self.ui_do(|app, ui| {
                    app.render_np(ui);
                    app.render_queue(ui);
                });
                self.track_extras(&t);
                self.after_track_change();
                if refill {
                    let pos = s.position;
                    self.web_play(pos);
                }
            }
            Act::Ended => {
                self.st().web_ended_at = Some(Instant::now());
                self.next(true);
            }
            Act::Stop(at_end) => {
                self.web_control(WebCmd::Pause);
                if at_end {
                    self.st().web_ended_at = Some(Instant::now());
                    self.next(true);
                } else {
                    self.ui_do(|app, ui| app.render_np(ui));
                }
            }
            Act::External(t) => {
                log(format!("playing a track picked for this device from elsewhere: {}", t.title));
                self.ui_do(|app, ui| {
                    app.render_np(ui);
                    app.render_queue(ui);
                });
                self.track_extras(&t);
                self.after_track_change();
            }
        }
    }

    /// Sends the upcoming tracks (in playback order) to the browser player; the first starts at `pos`.
    fn web_play(self: &Arc<Self>, pos: u32) {
        let (Some(api), Some(dev)) = (self.api(), self.web_device()) else {
            let mut st = self.st();
            st.pending_play = Some(true);
            st.player_loaded = false;
            return;
        };
        let (uris, seq) = {
            let mut guard = self.st();
            let st = &mut *guard;
            let n = st.order.len();
            if n == 0 || st.qpos >= n {
                return;
            }
            let mut win = Vec::new();
            for j in 0..WEB_WINDOW.min(n) {
                let p = st.qpos + j;
                if p < n {
                    win.push(p);
                } else if st.repeat == 1 {
                    win.push(p - n);
                } else {
                    break;
                }
            }
            let uris: Vec<String> =
                win.iter().filter_map(|&p| st.order.get(p).and_then(|&i| st.queue.get(i)).map(|t| t.uri.clone())).collect();
            let Some(first) = uris.first().cloned() else { return };
            st.web_expect = Some((first, Instant::now()));
            st.web_window = win;
            st.web_gen += 1;
            st.web_ended_at = None;
            st.player_loaded = true;
            st.playing = true;
            st.pos_ms = pos;
            st.pos_at = Some(Instant::now());
            (uris, st.web_gen)
        };
        if let Some(w) = self.web() {
            w.before_play();
        }
        let app = self.clone();
        self.rt.spawn(async move {
            let _turn = app.web_cmd.lock().await;
            if app.st().web_gen != seq {
                return; // a newer command came in behind it
            }
            let mut res = api.play_on(&dev, &uris, pos).await;
            // Right after the player says "ready", Spotify may not know the device for a second or two.
            for _ in 0..3 {
                match &res {
                    Err(e) if api::http_status(e) == Some(404) => {
                        tokio::time::sleep(Duration::from_millis(1200)).await;
                        if app.st().web_gen != seq {
                            return;
                        }
                        res = api.play_on(&dev, &uris, pos).await;
                    }
                    _ => break,
                }
            }
            if res.is_ok() {
                // Spotify takes the device volume from its own record: make it match the app's.
                let want = {
                    let st = app.st();
                    ((if st.muted { 0.0 } else { st.volume }) * 100.0).round() as u8
                };
                if *lock(&app.vol_sent) != Some(want) && api.volume_on(&dev, want).await.is_ok() {
                    *lock(&app.vol_sent) = Some(want);
                }
            }
            if let Err(e) = res {
                log(format!("could not play in the browser player: {e:#}"));
                let status = api::http_status(&e);
                // 404: Spotify no longer knows the device (after a long time unused it may drop it). It is
                // connected again and the track is sent once it is ready, unless that was just done.
                let heal = status == Some(404)
                    && lock(&app.healed_at).is_none_or(|t| t.elapsed() > Duration::from_secs(90));
                let current = {
                    let mut st = app.st();
                    let current = st.web_gen == seq;
                    if current {
                        st.playing = false;
                        st.pos_at = None;
                        st.player_loaded = false;
                        st.web_expect = None;
                        if heal {
                            st.pending_play = Some(true);
                            st.pos_ms = pos;
                        }
                    }
                    current
                };
                if heal && current {
                    app.toast_any(lang::t("Spotify çalıcısı yeniden bağlanıyor", "The Spotify player is reconnecting"));
                    app.web_heal("Spotify does not know its device (404)");
                } else {
                    app.toast_any(match status {
                        Some(404) => lang::t(
                            "Spotify çalıcıyı bulamadı; birazdan yeniden dene",
                            "Spotify couldn't find the player; try again in a moment",
                        )
                        .to_string(),
                        Some(403) => tr!("Spotify çalmaya izin vermedi: {e}", "Spotify didn't allow playback: {e}"),
                        _ => tr!("Çalınamadı: {e}", "Couldn't play: {e}"),
                    });
                }
                app.ui_do(|app, ui| app.render_np(ui));
            }
        });
    }

    async fn event_loop(self: Arc<Self>, mut rx: PlayerEventChannel) {
        while let Some(ev) = rx.recv().await {
            self.on_event(ev);
        }
        log("player event channel closed");
    }

    fn on_event(self: &Arc<Self>, ev: PlayerEvent) {
        match ev {
            PlayerEvent::PlayRequestIdChanged { play_request_id } => {
                self.st().req_id = play_request_id;
            }
            PlayerEvent::Playing { play_request_id, position_ms, .. } => {
                {
                    let mut st = self.st();
                    if st.req_id != play_request_id {
                        return;
                    }
                    st.playing = true;
                    st.pos_ms = position_ms;
                    st.pos_at = Some(Instant::now());
                    st.fails = 0;
                }
                self.ui_do(|app, ui| app.render_np(ui));
            }
            PlayerEvent::Paused { play_request_id, position_ms, .. } => {
                {
                    let mut st = self.st();
                    if st.req_id != play_request_id {
                        return;
                    }
                    st.playing = false;
                    st.pos_ms = position_ms;
                    st.pos_at = None;
                }
                self.ui_do(|app, ui| app.render_np(ui));
            }
            PlayerEvent::Stopped { play_request_id, .. } => {
                {
                    let mut st = self.st();
                    if st.req_id != play_request_id {
                        return;
                    }
                    st.pos_ms = st.position();
                    st.playing = false;
                    st.pos_at = None;
                }
                self.ui_do(|app, ui| app.render_np(ui));
            }
            PlayerEvent::Seeked { play_request_id, position_ms, .. }
            | PlayerEvent::PositionCorrection { play_request_id, position_ms, .. } => {
                let mut st = self.st();
                if st.req_id != play_request_id {
                    return;
                }
                st.pos_ms = position_ms;
                st.pos_at = if st.playing { Some(Instant::now()) } else { None };
            }
            PlayerEvent::EndOfTrack { play_request_id, .. } => {
                if self.st().req_id == play_request_id {
                    self.next(true);
                }
            }
            PlayerEvent::Unavailable { play_request_id, .. } => {
                // If Spotify didn't hand out the decryption key, the problem is the account, not the track:
                // skipping is pointless.
                let refused = util::KEY_REFUSALS.swap(0, Ordering::Relaxed) > 0;
                let skip = {
                    let mut st = self.st();
                    if st.req_id != play_request_id {
                        return;
                    }
                    st.fails += 1;
                    !refused && st.fails <= 5
                };
                if skip {
                    log("track can't be played, skipping to the next one");
                    self.next(true);
                } else {
                    self.st().playing = false;
                    if refused {
                        log("Spotify gave no track key (audio key); playback stopped");
                        self.toast_any(lang::t(
                            "Spotify bu hesaba şarkı şifre anahtarı vermiyor; şarkılar bu uygulamada çalınamıyor",
                            "Spotify doesn't give this account keys for songs; they can't be played in this app",
                        ));
                    } else {
                        self.toast_any(lang::t("Bu parçalar şu anda çalınamıyor", "These tracks can't be played right now"));
                    }
                    self.ui_do(|app, ui| app.render_np(ui));
                }
            }
            PlayerEvent::TimeToPreloadNextTrack { play_request_id, .. } => {
                let next = {
                    let st = self.st();
                    if st.req_id != play_request_id || st.repeat == 2 {
                        None
                    } else {
                        st.order.get(st.qpos + 1).and_then(|&i| st.queue.get(i)).map(|t| t.uri.clone())
                    }
                };
                if let (Some(uri), Some(e)) = (next, self.engine()) {
                    if let Ok(u) = SpotifyUri::from_uri(&uri) {
                        e.player.preload(u);
                    }
                }
            }
            PlayerEvent::SessionDisconnected { .. } => {
                log("playback session dropped, reconnecting");
                self.reconnect();
            }
            _ => {}
        }
    }

    fn reconnect(self: &Arc<Self>) {
        let old = lock(&self.engine).take();
        *lock(&self.session) = None;
        {
            let mut st = self.st();
            st.player_loaded = false;
            if st.cur.is_some() {
                st.pos_ms = st.position();
                st.pending_play = Some(false);
            }
            st.playing = false;
            st.pos_at = None;
        }
        let app = self.clone();
        self.rt.spawn(async move {
            if let Some(e) = old {
                e.player.stop();
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
            app.start_player().await;
        });
        self.ui_do(|app, ui| app.render_np(ui));
    }

    // ------------------------------------------------------------ library and home

    async fn load_library(self: &Arc<Self>) {
        let Some(api) = self.api() else { return };
        let (pl, al, ar, sh, lt, rp) = tokio::join!(
            api.my_playlists(),
            api.saved_albums(),
            api.followed_artists(),
            api.saved_shows(),
            api.liked_total(),
            api.recently_played()
        );
        let ok = |name: &str, r: Result<Vec<Card>>| {
            r.unwrap_or_else(|e| {
                log(format!("could not get {name}: {e:#}"));
                Vec::new()
            })
        };
        {
            let mut st = self.st();
            st.playlists = ok("playlists", pl);
            st.albums = ok("albums", al);
            st.artists = ok("followed artists", ar);
            st.shows = ok("followed podcasts", sh);
            st.liked_total = lt.unwrap_or_else(|e| {
                log(format!("could not get the liked songs count: {e:#}"));
                0
            });
            st.recent_tracks = rp.unwrap_or_else(|e| {
                log(format!("could not get recently played: {e:#}"));
                Vec::new()
            });
            let mut recents: HashMap<String, i64> = HashMap::new();
            for (t, ctx, at) in &st.recent_tracks {
                let id = ctx_card_id(ctx).unwrap_or_else(|| format!("album:{}", t.album_id));
                let e = recents.entry(id).or_insert(*at);
                if *at > *e {
                    *e = *at;
                }
            }
            st.recents = recents;
            let all: Vec<Card> = st.playlists.iter().chain(&st.albums).chain(&st.artists).chain(&st.shows).cloned().collect();
            st.remember(&all);
            let lc = liked_card(st.liked_total);
            st.remember(&[lc]);
            st.lib_loaded = true;
        }
        self.ui_do(|app, ui| app.render_library(ui));
        self.restore_last();
        self.spawn_playlist_dates();
    }

    /// As on Spotify: at startup the last played song waits in the bottom bar, paused.
    fn restore_last(self: &Arc<Self>) {
        let track = {
            let mut guard = self.st();
            let st = &mut *guard;
            if st.cur.is_some() || !st.queue.is_empty() {
                return;
            }
            let Some((t, ctx, _)) = st.recent_tracks.first().cloned() else { return };
            let cid = ctx_card_id(&ctx).unwrap_or_else(|| format!("album:{}", t.album_id));
            st.ctx_name = if cid == LIKED {
                lang::t("Beğenilen Şarkılar", "Liked Songs").into()
            } else {
                st.known.get(&cid).map(|c| c.title.clone()).unwrap_or_else(|| t.album.clone())
            };
            st.ctx_id = cid;
            st.queue = vec![t.clone()];
            st.ctx_len = 1;
            st.ctx_gen += 1;
            st.uq = 0;
            st.order = vec![0];
            st.qpos = 0;
            st.cur = Some(t.clone());
            st.pos_ms = 0;
            st.pos_at = None;
            st.playing = false;
            st.player_loaded = false;
            st.restored = true;
            t
        };
        self.ui_do(|app, ui| {
            app.render_np(ui);
            app.render_queue(ui);
        });
        self.track_extras(&track);
    }

    /// When the restored song is started for the first time, its context is loaded and played from there
    /// (`skip`: 0 this song, 1 the next, -1 the previous). If the context can't be fetched, only the song plays.
    fn resume_restored(self: &Arc<Self>, skip: i32) {
        let (ctx, name, t) = {
            let mut st = self.st();
            st.restored = false;
            let Some(t) = st.cur.clone() else { return };
            (st.ctx_id.clone(), st.ctx_name.clone(), t)
        };
        let app = self.clone();
        self.rt.spawn(async move {
            let mut tracks = Vec::new();
            if app.ensure_page(&ctx).await.is_ok() {
                for _ in 0..75 {
                    let snap = {
                        let st = app.st();
                        st.pages.get(&ctx).map(|p| (p.tracks.iter().any(|x| x.uri == t.uri), p.busy, p.tracks.clone()))
                    };
                    match snap {
                        Some((found, busy, list)) if found || !busy => {
                            tracks = list;
                            break;
                        }
                        Some(_) => tokio::time::sleep(Duration::from_millis(200)).await,
                        None => break,
                    }
                }
            }
            match tracks.iter().position(|x| x.uri == t.uri) {
                Some(i) => {
                    let j = (i as i64 + skip as i64).clamp(0, tracks.len() as i64 - 1) as usize;
                    app.play_context(ctx, name, tracks, j);
                }
                None => app.load_current(true),
            }
        });
    }

    fn render_library(self: &Arc<Self>, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        let filter = g.get_lib_filter().to_string();
        let q = tr_lower(g.get_lib_query().trim());
        let sort = g.get_lib_sort().to_string();
        let mode = if g.get_lib_collapsed() { 1 } else { g.get_lib_view() };
        let (mut cards, pins) = {
            let st = self.st();
            g.set_has_playlists(!st.playlists.is_empty() || st.liked_total > 0);
            g.set_has_albums(!st.albums.is_empty());
            g.set_has_artists(!st.artists.is_empty());
            g.set_has_shows(!st.shows.is_empty());
            (extras::library_cards(&st, &filter, &q, &sort), st.pins.clone())
        };
        if mode == 0 {
            // "title • kind": without covers only the kind is shown, as on Spotify.
            for c in &mut cards {
                if let Some((kind, _)) = c.subtitle.split_once(" • ") {
                    c.subtitle = kind.to_string();
                }
            }
        }
        with_ui(|u| {
            // The cells of the grid have no fixed size, so the interface clips their covers.
            (u.library.size, u.library.cut) = if mode >= 2 { (IMG_L, Cut::Plain) } else { (IMG_S, Cut::ROW) };
            let first = if mode == 0 { 0 } else { u.lib_visible.1.max(40) };
            let mut items = card_items(u, &cards, u.library.size, u.library.cut, first);
            for it in &mut items {
                it.pinned = it.liked || pins.iter().any(|p| p == it.id.as_str());
            }
            u.library.model.set_vec(items);
            u.library.cards = cards;
        });
    }

    fn rows_visible(self: &Arc<Self>, kind: &str, first: i32, count: i32) {
        let first = first.max(0) as usize;
        let lo = first.saturating_sub(10);
        let hi = first + count.max(0) as usize + 20;
        with_ui(|u| match kind {
            "page" => {
                u.page_visible = (lo, hi);
                if !u.page_tracks.covers {
                    return;
                }
                let urls: Vec<String> = u.page_tracks.tracks.iter().skip(lo).take(hi - lo).map(|t| t.img_s.clone()).collect();
                for url in urls {
                    u.request(&url, IMG_S);
                }
            }
            "library" => {
                u.lib_visible = (lo, hi);
                let size = u.library.size;
                let urls: Vec<String> =
                    u.library.cards.iter().skip(lo).take(hi - lo).map(|c| card_url(c, size).to_string()).collect();
                for url in urls {
                    u.request(&url, size);
                }
            }
            _ => {
                // "home:3": a row of the home page was moved sideways.
                if let Some(i) = kind.strip_prefix("home:").and_then(|i| i.parse::<usize>().ok()) {
                    let urls: Vec<String> =
                        u.sections.lists.get(i).map_or(Vec::new(), |l| l.cards.iter().take(hi).map(|c| c.img_l.clone()).collect());
                    for url in urls {
                        u.request(&url, IMG_L);
                    }
                }
            }
        });
        if kind == "tiles" {
            self.tiles_visible(first, count.max(0) as usize);
        }
    }

    // ------------------------------------------------------------ navigation

    fn update_nav(&self, ui: &AppWindow) {
        let (b, f) = {
            let st = self.st();
            (st.hist_pos > 0, st.hist_pos + 1 < st.history.len())
        };
        let g = ui.global::<AppState>();
        g.set_can_back(b);
        g.set_can_forward(f);
    }

    fn push_nav(&self, nav: Nav) {
        let mut st = self.st();
        if st.history.get(st.hist_pos) == Some(&nav) {
            return;
        }
        let keep = if st.history.is_empty() { 0 } else { st.hist_pos + 1 };
        st.history.truncate(keep);
        st.history.push(nav);
        if st.history.len() > 100 {
            st.history.remove(0);
        }
        st.hist_pos = st.history.len() - 1;
    }

    fn navigate(self: &Arc<Self>, ui: &AppWindow, nav: Nav) {
        self.push_nav(nav.clone());
        self.show_nav(ui, nav);
        self.update_nav(ui);
    }

    fn show_nav(self: &Arc<Self>, ui: &AppWindow, nav: Nav) {
        let g = ui.global::<AppState>();
        // As on Spotify: leaving search clears the box, coming back restores the query (and the results).
        if !matches!(nav, Nav::Search(_)) && !g.get_search_text().is_empty() {
            g.set_search_text(SharedString::new());
        }
        match nav {
            Nav::Home => {
                if g.get_view().as_str() != "home" {
                    g.set_home_seen(0);
                    self.home_top(ui);
                }
                g.set_view("home".into());
                self.home_opened(ui);
            }
            Nav::Lyrics => self.show_lyrics(ui),
            Nav::Settings => g.set_view("settings".into()),
            Nav::Feed(kind) => self.show_feed(ui, &kind),
            Nav::Page(id) => self.open_page(ui, id),
            Nav::Search(q) => {
                g.set_view("search".into());
                if g.get_search_text().as_str() != q {
                    g.set_search_text(q.as_str().into());
                }
                let cached = self.st().search_q == q;
                if !cached {
                    self.run_search(ui, q);
                }
            }
            Nav::Grid(title, cards) => {
                g.set_grid_title(title.as_str().into());
                with_ui(|u| {
                    let items = card_items(u, &cards, IMG_L, Cut::CARD, usize::MAX);
                    u.grid.model.set_vec(items);
                    u.grid.cards = cards;
                });
                g.set_view("grid".into());
            }
        }
    }

    fn nav_step(self: &Arc<Self>, ui: &AppWindow, delta: i32) {
        let nav = {
            let mut st = self.st();
            let np = st.hist_pos as i32 + delta;
            if np < 0 || np as usize >= st.history.len() {
                return;
            }
            st.hist_pos = np as usize;
            st.history[st.hist_pos].clone()
        };
        self.show_nav(ui, nav);
        self.update_nav(ui);
    }

    fn open_item(self: &Arc<Self>, ui: &AppWindow, id: &str) {
        if id.is_empty() {
            return;
        }
        if let Some(rest) = id.strip_prefix("track:") {
            if let Some(album) = rest.split(':').nth(1).filter(|a| !a.is_empty()) {
                self.navigate(ui, Nav::Page(format!("album:{album}")));
            }
            return;
        }
        if let Some(ep) = id.strip_prefix("episode:") {
            self.open_episode_id(ui, ep);
            return;
        }
        if let Some(seed) = id.strip_prefix("radio:") {
            self.open_radio(format!("spotify:{seed}"), id.to_string(), false);
            return;
        }
        self.navigate(ui, Nav::Page(id.to_string()));
    }

    fn show_all(self: &Arc<Self>, ui: &AppWindow, origin: &str, idx: usize) {
        let sec = {
            let st = self.st();
            match origin {
                "home" => st.home_view.get(idx).map(|s| (s.title.clone(), s.cards.clone())),
                "disco" => st.pages.get(&st.page_id).and_then(|p| p.disco.get(idx).cloned()),
                "page" => st.pages.get(&st.page_id).and_then(|p| p.sections.get(idx).cloned()),
                "search" => st.search_sections().into_iter().nth(idx),
                _ => None,
            }
        };
        if let Some((title, cards)) = sec {
            self.navigate(ui, Nav::Grid(title, cards));
        }
    }

    // ------------------------------------------------------------ search

    fn search_changed(self: &Arc<Self>, ui: &AppWindow, text: String) {
        let q = text.trim().to_string();
        let replaced = {
            let mut st = self.st();
            let pos = st.hist_pos;
            if matches!(st.history.get(pos), Some(Nav::Search(_))) {
                st.history[pos] = Nav::Search(q.clone());
                true
            } else {
                false
            }
        };
        if !replaced {
            self.push_nav(Nav::Search(q.clone()));
            self.update_nav(ui);
        }
        ui.global::<AppState>().set_view("search".into());
        self.run_search(ui, q);
    }

    fn run_search(self: &Arc<Self>, ui: &AppWindow, q: String) {
        let seq = {
            let mut st = self.st();
            st.search_gen += 1;
            st.search_q = q.clone();
            if q.is_empty() {
                st.search = api::SearchRes::default();
            }
            st.search_gen
        };
        let g = ui.global::<AppState>();
        if q.is_empty() {
            g.set_search_loading(false);
            self.render_search(ui, seq);
            self.render_browse(ui);
            return;
        }
        g.set_search_loading(true);
        let app = self.clone();
        self.rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            if app.st().search_gen != seq {
                return;
            }
            let r = match app.api() {
                Some(api) => api.search(&q).await,
                None => {
                    // Only in the test hook's demo mode: search the made-up library instead of the network.
                    let st = app.st();
                    if app.debug.is_none() || st.user.id != "demo" {
                        return;
                    }
                    Ok(demo::search(&st, &q))
                }
            };
            let err = {
                let mut st = app.st();
                if st.search_gen != seq {
                    return;
                }
                match r {
                    Ok(res) => {
                        let cards: Vec<Card> =
                            res.artists.iter().chain(&res.albums).chain(&res.playlists).chain(&res.shows).cloned().collect();
                        st.remember(&cards);
                        st.search = res;
                        None
                    }
                    Err(e) => Some(e),
                }
            };
            match err {
                None => app.ui_do(move |app, ui| app.render_search(ui, seq)),
                Some(e) => {
                    log(format!("search: {e:#}"));
                    app.ui_do(move |app, ui| {
                        ui.global::<AppState>().set_search_loading(false);
                        app.toast(ui, &tr!("Arama yapılamadı: {e}", "The search failed: {e}"));
                    });
                }
            }
        });
    }

    fn render_search(self: &Arc<Self>, ui: &AppWindow, seq: u64) {
        let g = ui.global::<AppState>();
        let (tracks, flags, secs, top, episodes) = {
            let st = self.st();
            if st.search_gen != seq {
                return;
            }
            let flags: Vec<bool> = st.search.tracks.iter().map(|t| st.is_liked(&t.uri)).collect();
            (st.search.tracks.clone(), flags, st.search_sections(), pick_top(&st.search, &st.search_q), st.search.episodes.clone())
        };
        g.set_search_loading(false);
        self.set_episodes(false, episodes);
        let uris: Vec<String> = tracks.iter().map(|t| t.uri.clone()).collect();
        with_ui(|u| {
            let items = track_items(u, &tracks, &flags, Some(Cut::TRACK), 0..usize::MAX, 0);
            u.search_tracks.model.set_vec(items);
            u.search_tracks.tracks = tracks;
            set_sections(u, Secs::Search, &secs);
            match top {
                Some((card, kind)) => {
                    let item = card_items(u, std::slice::from_ref(&card), IMG_L, Cut::Plain, 1).remove(0);
                    g.set_top_result(item);
                    g.set_top_kind(kind.into());
                    g.set_has_top(true);
                    u.top = Some(card);
                }
                None => {
                    g.set_has_top(false);
                    u.top = None;
                }
            }
        });
        if !uris.is_empty() {
            self.spawn_check_uris(uris);
        }
    }

    // ------------------------------------------------------------ pages

    fn skeleton(st: &State, id: &str) -> PageData {
        let card = st.known.get(id).cloned().unwrap_or_default();
        let kind = id.split(':').next().unwrap_or("");
        PageData {
            id: id.to_string(),
            label: match kind {
                "playlist" | "liked" => lang::t("Çalma listesi", "Playlist").into(),
                "mix" => lang::t("Senin için derlendi", "Made for you").into(),
                "album" => lang::t("Albüm", "Album").into(),
                "show" => "Podcast".into(),
                "user" => lang::t("Profil", "Profile").into(),
                _ => String::new(),
            },
            title: match kind {
                "liked" => lang::t("Beğenilen Şarkılar", "Liked Songs").into(),
                "user" => st.user.name.clone(),
                "genre" => extras::genre(id).map(|g| g.0.to_string()).unwrap_or_default(),
                _ => card.title.clone(),
            },
            color: extras::genre(id).map(|g| g.1),
            public: card.public,
            desc: card.desc.clone(),
            owner: card.owner_name.clone(),
            owner_id: card.owner_id.clone(),
            owner_img: if id == LIKED || (!card.owner_id.is_empty() && card.owner_id == st.user.id) {
                st.user.img.clone()
            } else {
                String::new()
            },
            cover: if kind == "user" { st.user.img_l.clone() } else { card.img_l.clone() },
            round: card.round || kind == "artist" || kind == "user",
            liked: id == LIKED,
            has_dates: kind == "playlist" || id == LIKED,
            has_album: matches!(kind, "playlist" | "mix") || id == LIKED,
            has_cover: kind != "album",
            busy: true,
            ..Default::default()
        }
    }

    fn open_page(self: &Arc<Self>, ui: &AppWindow, id: String) {
        let (page, ready, old, seq) = {
            let mut st = self.st();
            st.page_gen += 1;
            st.page_id = id.clone();
            let seq = st.page_gen;
            match st.pages.get(&id) {
                Some(p) if st.page_fresh(&id) => (p.clone(), true, false, seq),
                // A list that is known already is shown at once; the new songs take the place of the old ones.
                Some(p) if p.ready && !p.tracks.is_empty() && !id.starts_with("artist:") => (p.clone(), false, true, seq),
                _ => (Self::skeleton(&st, &id), false, false, seq),
            }
        };
        ui.global::<AppState>().set_view("page".into());
        self.show_page(ui, &page, true);
        if ready {
            return;
        }
        let app = self.clone();
        self.rt.spawn(async move {
            let r = app.load_page(&id, true).await;
            if old {
                return;
            }
            app.ui_do(move |app, ui| {
                let page = {
                    let st = app.st();
                    if st.page_gen != seq || st.page_id != id {
                        return;
                    }
                    st.pages.get(&id).cloned()
                };
                match (r, page) {
                    (Ok(()), Some(p)) => app.show_page(ui, &p, false),
                    (r, _) => {
                        let g = ui.global::<AppState>();
                        g.set_page_loading(false);
                        let msg = match r {
                            Err(e) => tr!("Bu sayfa açılamadı: {e}", "This page couldn't be opened: {e}"),
                            Ok(()) => lang::t("Bu sayfa açılamadı.", "This page couldn't be opened.").into(),
                        };
                        g.set_page_note(msg.into());
                    }
                }
            });
        });
    }

    fn show_page(self: &Arc<Self>, ui: &AppWindow, p: &PageData, reset: bool) {
        let g = ui.global::<AppState>();
        if reset {
            let (sort, desc) = {
                let mut st = self.st();
                let (sort, desc) = st.sorts.get(&p.id).cloned().unwrap_or_default();
                st.page_query.clear();
                st.page_sort = sort.clone();
                st.page_desc = desc;
                (sort, desc)
            };
            g.set_page_query("".into());
            g.set_page_sort(sort.as_str().into());
            g.set_page_desc_order(desc);
            g.set_disco_tab(0);
        }
        g.set_page_id(p.id.as_str().into());
        let kind = match p.id.split(':').next().unwrap_or("") {
            "user" => "profile",
            k => k,
        };
        g.set_page_kind(kind.into());
        g.set_page_can_sort(matches!(kind, "liked" | "playlist"));
        g.set_page_label(p.label.as_str().into());
        g.set_page_title(p.title.as_str().into());
        g.set_page_desc(p.desc.as_str().into());
        g.set_page_owner(p.owner.as_str().into());
        g.set_page_release(p.release.as_str().into());
        g.set_page_copy(p.copy.as_str().into());
        g.set_page_meta(self.st().page_meta(p).into());
        g.set_page_round(p.round);
        g.set_page_liked(p.liked);
        g.set_page_verified(false);
        g.set_page_loading(p.busy && p.tracks.is_empty() && p.episodes.is_empty());
        g.set_page_note(p.note.as_str().into());
        g.set_page_has_dates(p.has_dates);
        g.set_page_has_album(p.has_album);
        g.set_page_has_cover(p.has_cover);
        self.page_flags(ui, p);
        if p.ready && p.saved.is_none() && page_uri(&p.id).is_some() && !self.is_own(&self.st(), p) {
            self.spawn_check_saved(&p.id);
        }
        let fixed = if p.liked { Some(liked_color()) } else { p.color.map(|(r, g, b)| Color::from_rgb_u8(r, g, b)) };
        with_ui(|u| {
            if reset || u.page_id != p.id {
                u.page_visible = (0, 40);
            }
            u.page_id = p.id.clone();
            u.page_cover = p.cover.clone();
            u.page_owner_img = p.owner_img.clone();
            g.set_page_owner_img(u.image(&p.owner_img, IMG_S, Cut::Plain, true));
            u.page_fixed = fixed;
            let cover = u.image(&p.cover, IMG_L, Cut::Plain, true);
            g.set_page_cover(cover);
            g.set_page_color(fixed.or_else(|| u.colors.get(&p.cover).copied()).unwrap_or_else(grey));
            set_sections(u, Secs::Page, &p.sections);
            set_sections(u, Secs::Disco, &p.disco);
        });
        self.render_rows(ui, p);
        self.render_recs(ui, p);
        self.set_episodes(true, p.episodes.clone());
        g.set_page_episodes_more((p.episodes.len() as u32) < p.total && p.id.starts_with("show:"));
        if reset {
            g.set_page_key(g.get_page_key() + 1);
        }
        self.maybe_recommend(p);
    }

    /// Draws the page's rows in the chosen order (search and sort included); clears the selection.
    fn render_rows(self: &Arc<Self>, ui: &AppWindow, p: &PageData) {
        let (tracks, flags) = {
            let mut st = self.st();
            let view = extras::view_order(&p.tracks, &st.page_query, &st.page_sort, st.page_desc);
            let tracks: Vec<Track> = view.iter().map(|&i| p.tracks[i].clone()).collect();
            let flags: Vec<bool> = tracks.iter().map(|t| st.is_liked(&t.uri)).collect();
            st.view = view;
            st.sel.clear();
            (tracks, flags)
        };
        ui.global::<AppState>().set_page_sel_count(0);
        with_ui(|u| {
            let vis = u.page_visible;
            let items = track_items(u, &tracks, &flags, p.has_cover.then_some(Cut::TRACK), vis.0..vis.1, 0);
            u.page_tracks.model.set_vec(items);
            u.page_tracks.tracks = tracks;
            u.page_tracks.covers = p.has_cover;
        });
    }

    /// Redraws the open page's rows from the stored page (after a search, sort or removal).
    fn redraw_rows(self: &Arc<Self>, ui: &AppWindow) {
        let page = {
            let st = self.st();
            st.pages.get(&st.page_id).cloned()
        };
        if let Some(p) = page {
            self.render_rows(ui, &p);
        }
    }

    /// If this page is the one shown, adds its header info and newly arrived tracks to the UI.
    fn sync_page(self: &Arc<Self>, ui: &AppWindow, id: &str) {
        let Some(have) = with_ui(|u| (u.page_id == id).then(|| u.page_tracks.tracks.len())).flatten() else { return };
        let (p, meta, new, flags, redraw, total) = {
            let mut guard = self.st();
            let st = &mut *guard;
            let Some(p) = st.pages.get(id) else { return };
            // Rows only grow at the end unless the page is searched, sorted or lost a track.
            let plain = st.page_query.is_empty() && st.page_sort.is_empty();
            let redraw = if plain { p.tracks.len() < have } else { p.tracks.len() != st.view.len() || have == 0 };
            let new: Vec<Track> = if plain { p.tracks.get(have..).map(|s| s.to_vec()).unwrap_or_default() } else { Vec::new() };
            let flags: Vec<bool> = new.iter().map(|t| st.is_liked(&t.uri)).collect();
            if plain {
                st.view = (0..p.tracks.len()).collect();
            }
            (p.clone_head(), st.page_meta(p), new, flags, redraw, p.tracks.len())
        };
        let g = ui.global::<AppState>();
        g.set_page_title(p.title.as_str().into());
        g.set_page_desc(p.desc.as_str().into());
        g.set_page_owner(p.owner.as_str().into());
        g.set_page_release(p.release.as_str().into());
        g.set_page_copy(p.copy.as_str().into());
        g.set_page_meta(meta.into());
        self.page_flags(ui, &p);
        g.set_page_loading(p.busy && total == 0);
        if redraw {
            self.redraw_rows(ui);
        }
        g.set_page_note(p.note.as_str().into());
        with_ui(|u| {
            if u.page_owner_img != p.owner_img {
                u.page_owner_img = p.owner_img.clone();
                g.set_page_owner_img(u.image(&p.owner_img, IMG_S, Cut::Plain, true));
            }
        });
        if new.is_empty() {
            return;
        }
        with_ui(|u| {
            let vis = u.page_visible;
            let covers = u.page_tracks.covers;
            let items = track_items(u, &new, &flags, covers.then_some(Cut::TRACK), vis.0..vis.1, have);
            for it in items {
                u.page_tracks.model.push(it);
            }
            u.page_tracks.tracks.extend(new);
        });
    }

    fn page_update(self: &Arc<Self>, id: &str, f: impl FnOnce(&mut PageData)) {
        {
            let mut st = self.st();
            if let Some(p) = st.pages.get_mut(id) {
                f(p);
            }
        }
        let id = id.to_string();
        self.ui_do(move |app, ui| app.sync_page(ui, &id));
    }

    /// Stores a page that was read, and shows it if it takes the place of the one on the screen. The
    /// number is for the parts that come later.
    fn put_read(self: &Arc<Self>, p: PageData) -> u64 {
        let id = p.id.clone();
        let (other, seq) = {
            let mut st = self.st();
            let was = st.pages.contains_key(&id);
            (st.store_page(p).or(was.then_some(false)), st.page_seq)
        };
        if let Some(other) = other {
            self.page_renewed(&id, other);
        }
        seq
    }

    /// More of what is being read. False if it is no longer needed.
    fn page_part(self: &Arc<Self>, id: &str, seq: u64, f: impl FnOnce(&mut PageData)) -> bool {
        match self.st().being_read(id, seq) {
            Some(p) => f(p),
            None => return false,
        }
        let id = id.to_string();
        self.ui_do(move |app, ui| app.sync_page(ui, &id));
        true
    }

    /// More songs of a list that is being read. False if they are no longer needed.
    fn append_read(self: &Arc<Self>, id: &str, seq: u64, tracks: Vec<Track>) -> bool {
        {
            let mut st = self.st();
            match st.pages.get_mut(id) {
                Some(p) if p.seq == seq => {}
                _ => {
                    let Some(new) = st.being_read(id, seq) else { return false };
                    new.tracks.extend(tracks);
                    return true;
                }
            }
        }
        self.append_tracks(id, tracks);
        true
    }

    fn page_done(self: &Arc<Self>, id: &str, seq: u64, good: bool) {
        let other = self.st().finish_page(id, seq, good);
        self.page_renewed(id, other);
    }

    /// The rows on the screen stand for the stored songs by their place, so they are drawn again at once
    /// when those are others.
    fn page_renewed(self: &Arc<Self>, id: &str, other: bool) {
        let id = id.to_string();
        self.ui_do(move |app, ui| {
            let page = {
                let st = app.st();
                if other && st.page_id == id { st.pages.get(&id).cloned() } else { None }
            };
            match page {
                Some(p) => app.show_page(ui, &p, false),
                None => app.sync_page(ui, &id),
            }
        });
    }

    fn set_page_sections(self: &Arc<Self>, id: &str, secs: Vec<(String, Vec<Card>)>) {
        {
            let mut st = self.st();
            let cards: Vec<Card> = secs.iter().flat_map(|s| s.1.iter().cloned()).collect();
            st.remember(&cards);
            if let Some(p) = st.pages.get_mut(id) {
                p.sections = secs.clone();
            }
        }
        let id = id.to_string();
        self.ui_do(move |_, _| {
            with_ui(|u| {
                if u.page_id == id {
                    set_sections(u, Secs::Page, &secs);
                }
            });
        });
    }

    fn append_tracks(self: &Arc<Self>, id: &str, tracks: Vec<Track>) {
        {
            let mut guard = self.st();
            let st = &mut *guard;
            let Some(p) = st.pages.get_mut(id) else { return };
            p.tracks.extend(tracks.iter().cloned());
            if st.ctx_id == id {
                let base = st.queue.len();
                st.queue.extend(tracks);
                let mut idx: Vec<usize> = (base..st.queue.len()).collect();
                if st.shuffle {
                    st.rng.shuffle(&mut idx);
                }
                st.order.extend(idx);
            }
        }
        let id = id.to_string();
        self.ui_do(move |app, ui| {
            app.sync_page(ui, &id);
            if app.st().ctx_id == id {
                app.render_queue(ui);
            }
        });
    }

    /// Sees to it that the songs of a page are there, or on their way.
    async fn ensure_page(self: &Arc<Self>, id: &str) -> Result<()> {
        self.load_page(id, false).await
    }

    async fn load_page(self: &Arc<Self>, id: &str, opened: bool) -> Result<()> {
        loop {
            {
                let mut st = self.st();
                // An artist's page is only built again when it is opened; its songs hardly change.
                let known = !opened && id.starts_with("artist:") && st.pages.get(id).is_some_and(|p| p.ready && !p.tracks.is_empty());
                if known || st.page_fresh(id) {
                    return Ok(());
                }
                if !st.loading.contains(id) {
                    st.loading.insert(id.to_string());
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
            let (loading, ready) = {
                let st = self.st();
                (st.loading.contains(id), st.pages.get(id).is_some_and(|p| p.ready))
            };
            if !loading {
                return if ready { Ok(()) } else { Err(anyhow!(lang::t("sayfa yüklenemedi", "the page couldn't be loaded"))) };
            }
        }
        let r = self.fetch_page(id).await;
        let mut st = self.st();
        st.loading.remove(id);
        match r {
            // What was read before is better than nothing.
            Err(e) if st.pages.get(id).is_some_and(|p| p.ready && !p.tracks.is_empty()) => {
                log(format!("could not read {id} again: {e:#}"));
                Ok(())
            }
            r => r,
        }
    }

    async fn fetch_page(self: &Arc<Self>, id: &str) -> Result<()> {
        let api = self.api().context(lang::t("oturum kapalı", "not logged in"))?;
        if id == LIKED {
            return self.fetch_liked(&api).await;
        }
        if let Some(pid) = id.strip_prefix("playlist:") {
            return self.fetch_playlist(&api, id, pid).await;
        }
        if let Some(aid) = id.strip_prefix("album:") {
            return self.fetch_album(&api, id, aid).await;
        }
        if let Some(arid) = id.strip_prefix("artist:") {
            return self.fetch_artist(&api, id, arid).await;
        }
        if let Some(sid) = id.strip_prefix("show:") {
            return self.fetch_show(&api, id, sid).await;
        }
        if id.starts_with("genre:") {
            return self.fetch_genre(&api, id).await;
        }
        if id == PROFILE {
            return self.fetch_profile(&api).await;
        }
        if id.starts_with("mix:") {
            return self.fetch_made(&api, id).await;
        }
        Err(anyhow!(lang::t("bilinmeyen sayfa", "unknown page")))
    }

    async fn fetch_liked(self: &Arc<Self>, api: &Arc<Api>) -> Result<()> {
        let (tracks, total) = api.liked_page(0).await?;
        let p = {
            let mut st = self.st();
            for t in &tracks {
                st.liked.insert(t.uri.clone());
            }
            st.liked_total = total;
            let owner = st.user.name.clone();
            PageData {
                id: LIKED.into(),
                label: lang::t("Çalma listesi", "Playlist").into(),
                title: lang::t("Beğenilen Şarkılar", "Liked Songs").into(),
                owner,
                owner_img: st.user.img.clone(),
                liked: true,
                tracks,
                total,
                has_dates: true,
                has_album: true,
                has_cover: true,
                ready: true,
                busy: total > 50,
                ..Default::default()
            }
        };
        let seq = self.put_read(p);
        if total > 50 {
            let (app, api) = (self.clone(), api.clone());
            self.rt.spawn(async move {
                let mut offset = 50;
                while offset < total {
                    match api.liked_page(offset).await {
                        Ok((tracks, _)) => {
                            offset += 50;
                            app.st().liked.extend(tracks.iter().map(|t| t.uri.clone()));
                            if !app.append_read(LIKED, seq, tracks) {
                                return;
                            }
                        }
                        Err(e) => {
                            log(format!("could not get more liked songs: {e:#}"));
                            break;
                        }
                    }
                }
                app.page_done(LIKED, seq, offset >= total);
            });
        }
        Ok(())
    }

    async fn fetch_playlist(self: &Arc<Self>, api: &Arc<Api>, id: &str, pid: &str) -> Result<()> {
        match api.playlist(pid).await {
            Ok((card, tracks, total, raw)) => {
                let card = home::local_card(card);
                let (own_img, mine) = {
                    let st = self.st();
                    (st.user.img.clone(), !card.owner_id.is_empty() && card.owner_id == st.user.id)
                };
                // Of playlists that aren't the user's own the Web API may give the name only. It then says
                // that there are no songs, so "0" is believed only for the user's own lists.
                let fallback = raw == 0 && (total > 0 || !mine);
                let more = !fallback && raw < total;
                if !mine && !card.owner_id.is_empty() && card.owner_id != "spotify" {
                    let (app, api, id, owner) = (self.clone(), api.clone(), id.to_string(), card.owner_id.clone());
                    self.rt.spawn(async move {
                        if let Ok(url) = api.user_image(&owner).await {
                            if !url.is_empty() {
                                app.page_update(&id, |p| p.owner_img = url);
                            }
                        }
                    });
                }
                let p = PageData {
                    id: id.into(),
                    label: lang::t("Çalma listesi", "Playlist").into(),
                    title: card.title.clone(),
                    desc: card.desc.clone(),
                    owner: card.owner_name.clone(),
                    owner_id: card.owner_id.clone(),
                    owner_img: if mine { own_img } else { String::new() },
                    cover: card.img_l.clone(),
                    public: card.public,
                    tracks,
                    total,
                    has_dates: true,
                    has_album: true,
                    has_cover: true,
                    ready: true,
                    busy: fallback || more,
                    ..Default::default()
                };
                self.st().remember(&[card]);
                let seq = self.put_read(p);
                if fallback {
                    self.spawn_librespot_playlist(id, pid, seq);
                } else if more {
                    let (app, api, id, pid) = (self.clone(), api.clone(), id.to_string(), pid.to_string());
                    self.rt.spawn(async move {
                        let mut offset = raw;
                        while offset < total {
                            match api.playlist_items(&pid, offset).await {
                                Ok((tracks, _)) => {
                                    offset += 50;
                                    if !app.append_read(&id, seq, tracks) {
                                        return;
                                    }
                                }
                                Err(e) => {
                                    log(format!("could not get more playlist tracks: {e:#}"));
                                    break;
                                }
                            }
                        }
                        app.page_done(&id, seq, offset >= total);
                        app.spawn_check_liked(&id);
                        app.recommend_later(&id);
                    });
                } else {
                    self.spawn_check_liked(id);
                }
                Ok(())
            }
            Err(e) if matches!(api::http_status(&e), Some(403) | Some(404)) => {
                log(format!("could not open the playlist through the Web API ({e}); trying librespot"));
                let p = {
                    let st = self.st();
                    let mut p = Self::skeleton(&st, id);
                    p.ready = true;
                    p.busy = true;
                    p
                };
                let seq = self.put_read(p);
                self.spawn_librespot_playlist(id, pid, seq);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    fn spawn_librespot_playlist(self: &Arc<Self>, id: &str, pid: &str, seq: u64) {
        let (app, id, pid) = (self.clone(), id.to_string(), pid.to_string());
        self.rt.spawn(async move {
            let Some(session) = app.wait_session(Duration::from_secs(25)).await else {
                app.page_part(&id, seq, |p| {
                    p.note = lang::t(
                        "Bu listenin şarkıları çalma bağlantısı kurulunca görünür.",
                        "The songs of this playlist show up once playback is set up.",
                    )
                    .into()
                });
                app.page_done(&id, seq, false);
                return;
            };
            let mut r = meta::playlist(&session, &pid).await;
            if !r.as_ref().is_ok_and(|i| !i.items.is_empty()) {
                // A radio may still be being put together, and a connection that slept fails at first.
                tokio::time::sleep(Duration::from_millis(900)).await;
                r = meta::playlist(&session, &pid).await;
            }
            let failed = r.as_ref().err().map(|e| format!("{e:#}"));
            let mut items = Vec::new();
            if let Ok(info) = r {
                app.page_part(&id, seq, |p| {
                    if p.title.is_empty() {
                        p.title = info.name.clone();
                    }
                    if p.desc.is_empty() {
                        p.desc = home::localized(&info.desc);
                    }
                });
                items = info.items;
            }
            let seed = app.st().radio_seed(&pid);
            let mut how = "";
            if let (true, Some(seed)) = (items.is_empty(), seed) {
                // A radio is never empty: the songs that would follow its artist or song.
                match spot::autoplay(&session, &seed, &[]).await {
                    Ok((uris, _)) => items = uris.iter().filter_map(|u| Some((SpotifyUri::from_uri(u).ok()?, 0))).collect(),
                    Err(e) => log(format!("no similar songs for {seed}: {e:#}")),
                }
                how = " (similar songs, the radio itself was empty)";
            }
            let total = items.len() as u32;
            app.page_part(&id, seq, |p| p.total = total);
            let mut got = 0;
            for chunk in items.chunks(50) {
                let tracks = meta::tracks(&session, chunk.to_vec()).await;
                got += tracks.len();
                if !app.append_read(&id, seq, tracks) {
                    return;
                }
            }
            log(format!("{id}: {got} of {total} songs through librespot{how}"));
            if let Some(e) = &failed {
                log(format!("could not open the playlist with librespot either: {e}"));
            }
            app.page_part(&id, seq, |p| {
                if p.tracks.is_empty() {
                    p.note = if failed.is_none() && total == 0 {
                        lang::t("Bu çalma listesi boş.", "This playlist is empty.").into()
                    } else {
                        lang::t(
                            "Bu listenin içeriği alınamadı. Birazdan yeniden dene.",
                            "The songs of this playlist couldn't be loaded. Try again in a moment.",
                        )
                        .into()
                    };
                }
            });
            // A few songs of a list can always be missing, e.g. those that were withdrawn.
            app.page_done(&id, seq, got * 10 >= total as usize * 9);
            app.spawn_check_liked(&id);
        });
    }

    async fn fetch_album(self: &Arc<Self>, api: &Arc<Api>, id: &str, aid: &str) -> Result<()> {
        let info = api.album(aid).await?;
        let owner = info.artists.iter().map(|a| a.1.as_str()).collect::<Vec<_>>().join(", ");
        let total = info.tracks.len() as u32;
        let first_artist = info.artists.first().cloned();
        let owner_img = first_artist
            .as_ref()
            .and_then(|a| self.st().artist_info.get(&a.0).map(|i| i.1.clone()))
            .unwrap_or_default();
        let p = PageData {
            id: id.into(),
            label: info.kind.clone(),
            title: info.card.title.clone(),
            owner,
            owner_img,
            year: info.year.clone(),
            cover: info.card.img_l.clone(),
            release: info.release.clone(),
            copy: info.copyrights.join("\n"),
            tracks: info.tracks,
            total,
            has_dates: false,
            has_album: false,
            has_cover: false,
            ready: true,
            ..Default::default()
        };
        {
            let mut st = self.st();
            st.remember(&[info.card]);
            st.put_page(p);
        }
        self.spawn_check_liked(id);
        if let Some((arid, aname)) = first_artist.filter(|a| !a.0.is_empty()) {
            let (app, api, id, own) = (self.clone(), api.clone(), id.to_string(), id.to_string());
            self.rt.spawn(async move {
                let need_img = !app.st().artist_info.contains_key(&arid);
                let (albums, info) = tokio::join!(api.artist_albums(&arid, "album,single", 1), async {
                    if need_img { api.artist(&arid).await.ok() } else { None }
                });
                if let Some(info) = info {
                    app.st().artist_info.insert(arid.clone(), (info.name.clone(), info.img_l.clone()));
                    let url = info.img_s.clone();
                    app.page_update(&id, |p| {
                        if p.owner_img.is_empty() {
                            p.owner_img = url;
                        }
                    });
                }
                match albums {
                    Ok(list) => {
                        let list: Vec<Card> = list.into_iter().filter(|c| c.id != own).collect();
                        if !list.is_empty() {
                            app.set_page_sections(&id, vec![(tr!("{aname} tarafından daha fazlası", "More by {aname}"), list)]);
                        }
                    }
                    Err(e) => log(format!("could not get the artist's other albums: {e:#}")),
                }
            });
        }
        Ok(())
    }

    async fn fetch_artist(self: &Arc<Self>, api: &Arc<Api>, id: &str, arid: &str) -> Result<()> {
        let info = api.artist(arid).await?;
        let p = PageData {
            id: id.into(),
            title: info.name.clone(),
            cover: info.img_l.clone(),
            round: true,
            has_cover: true,
            ready: true,
            busy: true,
            ..Default::default()
        };
        {
            let mut st = self.st();
            st.artist_info.insert(arid.to_string(), (info.name.clone(), info.img_l.clone()));
            st.remember(&[Card {
                id: id.into(),
                title: info.name.clone(),
                subtitle: lang::t("Sanatçı", "Artist").into(),
                img_s: info.img_s.clone(),
                img_l: info.img_l.clone(),
                round: true,
                ..Default::default()
            }]);
            st.put_page(p);
        }
        {
            let (app, id, arid) = (self.clone(), id.to_string(), arid.to_string());
            self.rt.spawn(async move {
                let Some(session) = app.wait_session(Duration::from_secs(25)).await else {
                    app.page_update(&id, |p| {
                        p.busy = false;
                        p.note = lang::t(
                            "Popüler şarkılar çalma bağlantısı kurulunca görünür.",
                            "Popular songs show up once playback is set up.",
                        )
                        .into();
                    });
                    return;
                };
                match meta::artist_top(&session, &arid).await {
                    Ok(tracks) => {
                        let n = tracks.len() as u32;
                        app.append_tracks(&id, tracks);
                        app.page_update(&id, |p| {
                            p.busy = false;
                            p.total = n;
                        });
                        app.spawn_check_liked(&id);
                        app.popular_releases(&id);
                    }
                    Err(e) => {
                        log(format!("could not get popular songs: {e:#}"));
                        app.page_update(&id, |p| {
                            p.busy = false;
                            p.note = lang::t("Popüler şarkılar alınamadı.", "The popular songs couldn't be loaded.").into();
                        });
                    }
                }
            });
        }
        {
            let (app, api, id, arid) = (self.clone(), api.clone(), id.to_string(), arid.to_string());
            self.rt.spawn(async move {
                let (albums, singles, comps, appears) = tokio::join!(
                    api.artist_albums(&arid, "album", 3),
                    api.artist_albums(&arid, "single", 3),
                    api.artist_albums(&arid, "compilation", 1),
                    api.artist_albums(&arid, "appears_on", 1)
                );
                let list = |name: &str, r: Result<Vec<Card>>| {
                    r.unwrap_or_else(|e| {
                        log(format!("could not get the artist's {name}: {e:#}"));
                        Vec::new()
                    })
                };
                let disco: Vec<(String, Vec<Card>)> = [
                    (lang::t("Albümler", "Albums"), list("albums", albums)),
                    (lang::t("Single'lar ve EP'ler", "Singles and EPs"), list("singles", singles)),
                    (lang::t("Derlemeler", "Compilations"), list("compilations", comps)),
                ]
                .into_iter()
                .filter(|(_, c)| !c.is_empty())
                .map(|(t, c)| (t.to_string(), c))
                .collect();
                if !disco.is_empty() {
                    app.set_disco(&id, disco);
                    app.popular_releases(&id);
                }
                let appears = list("guest appearances", appears);
                if !appears.is_empty() {
                    app.set_page_sections(&id, vec![(lang::t("Yer aldığı albümler", "Appears On").to_string(), appears)]);
                }
                // After the sections: the biography and "Fans also like" (after the sections).
                app.spawn_artist_extras(&id, &arid);
            });
        }
        Ok(())
    }

    // ------------------------------------------------------------ likes

    fn spawn_check_liked(self: &Arc<Self>, id: &str) {
        if id == LIKED {
            return;
        }
        let uris: Vec<String> = {
            let st = self.st();
            st.pages.get(id).map(|p| p.tracks.iter().take(200).map(|t| t.uri.clone()).collect()).unwrap_or_default()
        };
        self.spawn_check_uris(uris);
    }

    fn spawn_check_uris(self: &Arc<Self>, uris: Vec<String>) {
        let app = self.clone();
        self.rt.spawn(async move { app.check_liked(uris).await });
    }

    async fn check_liked(self: Arc<Self>, uris: Vec<String>) {
        let unknown: Vec<String> = {
            let st = self.st();
            let mut seen = HashSet::new();
            uris.into_iter()
                .filter(|u| !st.liked.contains(u) && !st.not_liked.contains(u) && seen.insert(u.clone()))
                .take(200)
                .collect()
        };
        if unknown.is_empty() {
            return;
        }
        let Some(api) = self.api() else { return };
        match api.contains(&unknown).await {
            Ok(flags) => {
                let mut st = self.st();
                for (u, f) in unknown.into_iter().zip(flags) {
                    if f {
                        st.liked.insert(u);
                    } else {
                        st.not_liked.insert(u);
                    }
                }
            }
            Err(e) => {
                log(format!("could not get the liked state: {e:#}"));
                return;
            }
        }
        self.ui_do(|app, ui| app.refresh_liked(ui));
    }

    fn refresh_liked(self: &Arc<Self>, ui: &AppWindow) {
        let liked = {
            let st = self.st();
            with_ui(|u| {
                u.page_tracks.refresh_liked(&st.liked);
                u.search_tracks.refresh_liked(&st.liked);
                u.queue.refresh_liked(&st.liked);
                u.page_eps.refresh_liked(&st.liked);
                u.search_eps.refresh_liked(&st.liked);
            });
            st.cur.as_ref().is_some_and(|t| st.liked.contains(&t.uri))
        };
        ui.global::<AppState>().set_np_liked(liked);
    }

    fn like(self: &Arc<Self>, ui: &AppWindow, uri: String, v: bool) {
        self.like_many(ui, vec![uri], v);
    }

    /// Likes or unlikes songs (episodes go to "Your Episodes"): shown at once, undone if Spotify refuses.
    fn like_many(self: &Arc<Self>, ui: &AppWindow, uris: Vec<String>, v: bool) {
        let uris: Vec<String> = {
            let st = self.st();
            uris.into_iter().filter(|u| !u.is_empty() && st.liked.contains(u) != v).collect()
        };
        if uris.is_empty() {
            return;
        }
        let on_liked_page = {
            let mut guard = self.st();
            let st = &mut *guard;
            for uri in uris.iter().rev() {
                Self::like_state(st, uri, v);
            }
            st.page_id == LIKED
        };
        self.refresh_liked(ui);
        if on_liked_page {
            let page = self.st().pages.get(LIKED).cloned();
            if let Some(p) = page {
                self.show_page(ui, &p, false);
            }
        }
        self.render_library(ui);
        let episode = uris.iter().all(|u| u.starts_with("spotify:episode:"));
        let msg = match (episode, uris.len(), v) {
            (true, _, true) => lang::t("Bölümlerine kaydedildi", "Saved to Your Episodes").to_string(),
            (true, _, false) => lang::t("Bölümlerinden kaldırıldı", "Removed from Your Episodes").to_string(),
            (_, 1, true) => lang::t("Beğenilen Şarkılar'a eklendi", "Added to Liked Songs").to_string(),
            (_, 1, false) => lang::t("Beğenilen Şarkılar'dan kaldırıldı", "Removed from Liked Songs").to_string(),
            (_, n, true) => tr!("{n} şarkı Beğenilen Şarkılar'a eklendi", "{n} songs added to Liked Songs"),
            (_, n, false) => tr!("{n} şarkı Beğenilen Şarkılar'dan kaldırıldı", "{n} songs removed from Liked Songs"),
        };
        self.toast(ui, &msg);
        let app = self.clone();
        self.rt.spawn(async move {
            let Some(api) = app.api() else { return };
            if let Err(e) = api.set_saved_many(&uris, v).await {
                log(format!("could not save the like: {e:#}"));
                {
                    let mut st = app.st();
                    for uri in &uris {
                        if v {
                            st.liked.remove(uri);
                        } else {
                            st.liked.insert(uri.clone());
                        }
                    }
                }
                app.ui_do(move |app, ui| {
                    app.refresh_liked(ui);
                    app.toast(ui, lang::t("Spotify bu değişikliği kaydetmedi", "Spotify didn't save this change"));
                });
            }
        });
    }

    fn like_state(st: &mut State, uri: &str, v: bool) {
        if v {
            st.liked.insert(uri.to_string());
            st.not_liked.remove(uri);
        } else {
            st.liked.remove(uri);
            st.not_liked.insert(uri.to_string());
        }
        if !uri.starts_with("spotify:track:") {
            return;
        }
        st.liked_total = if v { st.liked_total + 1 } else { st.liked_total.saturating_sub(1) };
        let track = if v { st.find_track(uri) } else { None };
        let total = st.liked_total;
        let current = st.page_id == LIKED;
        let mut drop_page = false;
        if let Some(p) = st.pages.get_mut(LIKED) {
            if v {
                match track {
                    Some(mut t) => {
                        if !p.tracks.iter().any(|x| x.uri == uri) {
                            t.added = util::now_secs();
                            p.tracks.insert(0, t);
                        }
                    }
                    None => drop_page = !current,
                }
            } else {
                p.tracks.retain(|x| x.uri != uri);
            }
            p.total = total;
            // What is being read may be from before this.
            p.next = None;
        }
        if drop_page {
            st.pages.remove(LIKED);
        }
    }

    // ------------------------------------------------------------ playback

    fn play_context(self: &Arc<Self>, ctx_id: String, ctx_name: String, tracks: Vec<Track>, start: usize) {
        if tracks.is_empty() {
            return;
        }
        let (np_on_play, ctx) = {
            let mut guard = self.st();
            let st = &mut *guard;
            // As on Spotify: tracks added with "Add to queue" also play after the current track in a new context.
            let queued: Vec<Track> =
                st.order.iter().skip(st.qpos + 1).take(st.uq).filter_map(|&i| st.queue.get(i).cloned()).collect();
            let start = start.min(tracks.len() - 1);
            let (order, qpos) = make_order(tracks.len(), start, st.shuffle, &mut st.rng);
            st.ctx_len = tracks.len();
            st.queue = tracks;
            st.order = order;
            st.qpos = qpos;
            st.uq = queued.len();
            for (k, t) in queued.into_iter().enumerate() {
                let i = st.queue.len();
                st.queue.push(t);
                st.order.insert(qpos + 1 + k, i);
            }
            st.ctx_id = ctx_id;
            st.ctx_name = ctx_name;
            st.ctx_gen += 1;
            st.auto_from = None;
            st.auto_next.clear();
            st.auto_resume = false;
            st.auto_fail_at = None;
            st.fails = 0;
            st.restored = false;
            let ctx = st.ctx_id.clone();
            (st.np_on_play, ctx)
        };
        self.note_context(&ctx);
        if np_on_play {
            self.ui_do(|_, ui| ui.global::<AppState>().set_right_mode("np".into()));
        }
        self.load_current(true);
    }

    fn load_current(self: &Arc<Self>, play: bool) {
        if self.web_mode() {
            self.web_load_current(play);
            return;
        }
        let engine = self.engine();
        let track = {
            let mut st = self.st();
            let Some(t) = st.order.get(st.qpos).and_then(|&i| st.queue.get(i)).cloned() else { return };
            st.cur = Some(t.clone());
            features::note_played(&mut st, &t);
            st.pos_ms = 0;
            st.pos_at = None;
            st.playing = play;
            st.player_loaded = engine.is_some();
            if engine.is_none() {
                st.pending_play = Some(play);
            }
            t
        };
        match engine {
            Some(e) => match SpotifyUri::from_uri(&track.uri) {
                Ok(uri) => e.player.load(uri, play, 0),
                Err(err) => log(format!("invalid track address {}: {err:?}", track.uri)),
            },
            None => {
                self.retry_player(true);
                self.toast_any(lang::t(
                    "Çalma bağlantısı kuruluyor; hazır olunca başlayacak",
                    "Playback is being set up; it starts when it is ready",
                ));
            }
        }
        self.ui_do(|app, ui| {
            app.render_np(ui);
            app.render_queue(ui);
        });
        self.track_extras(&track);
        self.after_track_change();
    }

    fn web_load_current(self: &Arc<Self>, play: bool) {
        let ready = self.web_device().is_some();
        let (track, was_loaded) = {
            let mut st = self.st();
            let Some(t) = st.order.get(st.qpos).and_then(|&i| st.queue.get(i)).cloned() else { return };
            let was_loaded = st.player_loaded;
            st.cur = Some(t.clone());
            if play {
                features::note_played(&mut st, &t);
            }
            st.pos_ms = 0;
            st.pos_at = None;
            st.playing = play;
            // A paused load sends nothing to the player; on play it is sent from the position.
            st.player_loaded = false;
            if !play {
                // The old list in the player is no longer valid: states coming from it must not roll the queue back.
                st.web_window.clear();
            }
            if !ready {
                st.pending_play = Some(play);
            }
            (t, was_loaded)
        };
        if ready && play {
            self.web_play(0);
        } else if ready {
            if was_loaded {
                self.web_control(WebCmd::Pause);
            }
        } else if play {
            self.toast_any(lang::t(
                "Spotify çalıcısı hazırlanıyor; hazır olunca başlayacak",
                "The Spotify player is getting ready; it starts when it is",
            ));
        }
        self.ui_do(|app, ui| {
            app.render_np(ui);
            app.render_queue(ui);
        });
        self.track_extras(&track);
        self.after_track_change();
    }

    /// When the playing track changes: whether autoplay is needed, and what is shown about the new one.
    fn after_track_change(self: &Arc<Self>) {
        self.check_autoplay();
        self.ui_do(|app, ui| {
            if features::lyrics_shown(&ui.global::<AppState>()) {
                app.load_lyrics();
            }
            app.load_cards(ui);
        });
    }

    fn reload_current(self: &Arc<Self>, play: bool) {
        if self.web_mode() {
            let pos = {
                let mut st = self.st();
                if st.cur.is_none() {
                    return;
                }
                if !play {
                    st.player_loaded = false;
                    st.playing = false;
                    st.pos_at = None;
                }
                st.pos_ms
            };
            if play {
                self.web_play(pos);
            }
            self.ui_do(|app, ui| app.render_np(ui));
            return;
        }
        let Some(e) = self.engine() else { return };
        let (uri, pos) = {
            let mut st = self.st();
            let Some(t) = st.cur.clone() else { return };
            st.player_loaded = true;
            st.playing = play;
            st.pos_at = None;
            (t.uri, st.pos_ms)
        };
        if let Ok(u) = SpotifyUri::from_uri(&uri) {
            e.player.load(u, play, pos);
        }
        self.ui_do(|app, ui| app.render_np(ui));
    }

    fn track_extras(self: &Arc<Self>, t: &Track) {
        let arid = t.artist_id();
        // An episode's "artist" is its podcast (`show:ID`).
        let need_artist = !arid.is_empty() && !arid.contains(':') && !self.st().artist_info.contains_key(&arid);
        let uri = t.uri.clone();
        let app = self.clone();
        self.rt.spawn(async move {
            if need_artist {
                if let Some(api) = app.api() {
                    if let Ok(info) = api.artist(&arid).await {
                        app.st().artist_info.insert(arid.clone(), (info.name, info.img_l));
                        app.ui_do(|app, ui| app.render_np(ui));
                    }
                }
            }
            app.check_liked(vec![uri]).await;
        });
    }

    fn next(self: &Arc<Self>, auto: bool) {
        if !auto && self.remote_active() {
            self.remote_cmd("next");
            return;
        }
        if !auto && self.st().restored {
            self.resume_restored(1);
            return;
        }
        enum Step {
            Load(bool),
            WaitAutoplay,
        }
        let step = {
            let mut st = self.st();
            if st.order.is_empty() {
                return;
            }
            let step = if auto && st.repeat == 2 {
                Step::Load(true)
            } else if st.qpos + 1 < st.order.len() {
                st.qpos += 1;
                st.uq = st.uq.saturating_sub(1);
                Step::Load(true)
            } else if st.repeat == 1 {
                st.qpos = 0;
                st.uq = 0;
                Step::Load(true)
            } else if auto && st.autoplay && st.auto_fail_at.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
                // The context has ended: continue when similar songs arrive (if a request is already on its way, wait for it).
                st.auto_resume = true;
                st.pos_ms = st.cur.as_ref().map(|t| t.duration_ms).unwrap_or(0);
                st.playing = false;
                st.pos_at = None;
                st.player_loaded = false;
                Step::WaitAutoplay
            } else {
                st.qpos = 0;
                st.uq = 0;
                Step::Load(false)
            };
            // Sleep timer "at the end of the track": the next track is loaded but doesn't play.
            if auto && st.sleep_eot {
                st.sleep_eot = false;
                match step {
                    Step::Load(_) => Step::Load(false),
                    w => w,
                }
            } else {
                step
            }
        };
        match step {
            Step::Load(play) => self.load_current(play),
            Step::WaitAutoplay => {
                self.ui_do(|app, ui| app.render_np(ui));
                self.check_autoplay();
            }
        }
    }

    fn prev(self: &Arc<Self>) {
        if self.remote_active() {
            self.remote_cmd("previous");
            return;
        }
        if self.st().restored {
            self.resume_restored(-1);
            return;
        }
        let restart = {
            let mut st = self.st();
            if st.cur.is_none() {
                return;
            }
            if st.position() > 3000 || st.qpos == 0 {
                true
            } else {
                st.qpos -= 1;
                false
            }
        };
        if restart { self.seek_ms(0) } else { self.load_current(true) }
    }

    fn toggle_play(self: &Arc<Self>) {
        if self.remote_active() {
            let playing = self.st().playing;
            self.remote_cmd(if playing { "pause" } else { "play" });
            return;
        }
        if self.st().restored {
            self.resume_restored(0);
            return;
        }
        if self.web_mode() {
            if self.web_device().is_none() {
                let mut st = self.st();
                if st.cur.is_some() {
                    // Start once it is ready.
                    st.pending_play = Some(!st.playing);
                    drop(st);
                    self.toast_any(lang::t(
                        "Spotify çalıcısı hazırlanıyor; hazır olunca başlayacak",
                        "The Spotify player is getting ready; it starts when it is",
                    ));
                }
                return;
            }
            let action = {
                let mut st = self.st();
                if st.cur.is_none() {
                    return;
                }
                if !st.player_loaded {
                    0
                } else if st.playing {
                    st.pos_ms = st.position();
                    st.pos_at = None;
                    st.playing = false;
                    1
                } else {
                    st.playing = true;
                    st.pos_at = Some(Instant::now());
                    2
                }
            };
            match action {
                0 => self.reload_current(true),
                1 => self.web_control(WebCmd::Pause),
                _ => self.web_control(WebCmd::Resume),
            }
            self.ui_do(|app, ui| app.render_np(ui));
            return;
        }
        let Some(e) = self.engine() else {
            self.retry_player(true);
            if self.st().cur.is_some() {
                self.toast_any(lang::t("Çalma bağlantısı henüz hazır değil", "Playback isn't ready yet"));
            }
            return;
        };
        let action = {
            let mut st = self.st();
            if st.cur.is_none() {
                return;
            }
            if !st.player_loaded {
                0
            } else if st.playing {
                st.pos_ms = st.position();
                st.pos_at = None;
                st.playing = false;
                1
            } else {
                st.playing = true;
                st.pos_at = Some(Instant::now());
                2
            }
        };
        match action {
            0 => self.reload_current(true),
            1 => e.player.pause(),
            _ => e.player.play(),
        }
        self.ui_do(|app, ui| app.render_np(ui));
    }

    fn seek_frac(self: &Arc<Self>, frac: f32) {
        let dur = self.st().cur.as_ref().map(|t| t.duration_ms).unwrap_or(0);
        if dur == 0 {
            return;
        }
        self.seek_ms((frac.clamp(0.0, 1.0) * dur as f32) as u32);
    }

    fn seek_ms(self: &Arc<Self>, ms: u32) {
        let loaded = {
            let mut st = self.st();
            if st.cur.is_none() {
                return;
            }
            st.pos_ms = ms;
            st.pos_at = if st.playing { Some(Instant::now()) } else { None };
            st.player_loaded
        };
        if self.web_mode() {
            if loaded {
                self.web_control(WebCmd::Seek(ms));
            }
            return;
        }
        if let (Some(e), true) = (self.engine(), loaded) {
            e.player.seek(ms);
        }
    }

    fn set_volume(self: &Arc<Self>, ui: &AppWindow, v: f32) {
        let v = v.clamp(0.0, 1.0);
        {
            let mut st = self.st();
            st.volume = v;
            st.muted = false;
        }
        if let Some(e) = self.engine() {
            e.mixer.set_volume(vol_u16(v));
        }
        if self.web_mode() {
            self.web_volume(v);
        }
        let g = ui.global::<AppState>();
        g.set_volume(v);
        g.set_muted(false);
    }

    fn toggle_mute(self: &Arc<Self>, ui: &AppWindow) {
        let (m, v) = {
            let mut st = self.st();
            st.muted = !st.muted;
            (st.muted, st.volume)
        };
        if let Some(e) = self.engine() {
            e.mixer.set_volume(if m { 0 } else { vol_u16(v) });
        }
        if self.web_mode() {
            self.web_volume(if m { 0.0 } else { v });
        }
        ui.global::<AppState>().set_muted(m);
    }

    fn toggle_shuffle(self: &Arc<Self>) {
        let reordered = {
            let mut guard = self.st();
            let st = &mut *guard;
            st.shuffle = !st.shuffle;
            let n = st.ctx_len.min(st.queue.len());
            let cur = st.order.get(st.qpos).copied().unwrap_or(0);
            // While a queued or autoplay track is playing, the context isn't shuffled for now.
            if n == 0 || cur >= n {
                false
            } else {
                let queued: Vec<usize> = st.order.iter().skip(st.qpos + 1).take(st.uq).copied().collect();
                let (mut o, q) = if st.shuffle { make_order(n, cur, true, &mut st.rng) } else { ((0..n).collect(), cur) };
                for (k, i) in queued.iter().enumerate() {
                    o.insert(q + 1 + k, *i);
                }
                st.order = o;
                st.qpos = q;
                // Autoplay tracks are requested again based on the end of the new queue.
                st.auto_from = None;
                st.auto_next.clear();
                true
            }
        };
        // The list in the browser player is in the old order: send it again in the new order, from the current position.
        if reordered {
            self.resend_if_loaded();
        }
        self.check_autoplay();
        self.ui_do(|app, ui| {
            app.render_np(ui);
            app.render_queue(ui);
        });
    }

    fn cycle_repeat(self: &Arc<Self>) {
        let repeat = {
            let mut st = self.st();
            st.repeat = (st.repeat + 1) % 3;
            st.web_fix_at = Some(Instant::now());
            st.repeat
        };
        if let (true, Some(api), Some(dev)) = (self.web_mode(), self.api(), self.web_device()) {
            let state = if repeat == 2 { "track" } else { "off" };
            self.rt.spawn(async move {
                if let Err(e) = api.set_repeat(&dev, state).await {
                    log(format!("could not send the repeat setting to Spotify: {e:#}"));
                }
            });
        }
        if repeat == 0 {
            self.check_autoplay();
        }
        self.ui_do(|app, ui| app.render_np(ui));
    }

    fn play_queue(self: &Arc<Self>, i: usize) {
        {
            let mut st = self.st();
            if st.order.is_empty() {
                return;
            }
            st.uq = st.uq.saturating_sub(i + 1);
            st.qpos = (st.qpos + 1 + i).min(st.order.len() - 1);
        }
        self.load_current(true);
    }

    fn play_page(self: &Arc<Self>, idx: i32) {
        let (id, title, tracks, same, shuffle, idx) = {
            let st = self.st();
            let Some(p) = st.pages.get(&st.page_id) else { return };
            // The whole list plays in the chosen order; a search only narrows what is shown.
            let order = extras::view_order(&p.tracks, "", &st.page_sort, st.page_desc);
            let idx = if idx < 0 {
                -1
            } else {
                let Some(row) = st.view.get(idx as usize) else { return };
                order.iter().position(|i| i == row).unwrap_or(0) as i32
            };
            let tracks: Vec<Track> = order.iter().map(|&i| p.tracks[i].clone()).collect();
            (p.id.clone(), p.title.clone(), tracks, st.ctx_id == p.id, st.shuffle, idx)
        };
        if tracks.is_empty() {
            return;
        }
        if idx < 0 {
            if same {
                self.toggle_play();
                return;
            }
            let start = if shuffle { self.st().rng.below(tracks.len()) } else { 0 };
            self.play_context(id, title, tracks, start);
        } else {
            self.play_context(id, title, tracks, idx as usize);
        }
    }

    /// A song from the search results plays on its own, not followed by the other results: with nothing
    /// left in the context, autoplay goes on with songs similar to it.
    fn play_search(self: &Arc<Self>, idx: usize) {
        let track = self.st().search.tracks.get(idx).cloned();
        if let Some(t) = track {
            self.play_search_track(t);
        }
    }

    /// The top search result when it is a song (a `track:` card); false if `id` is not a song of the results.
    fn play_search_card(self: &Arc<Self>, id: &str) -> bool {
        let Some(tid) = id.strip_prefix("track:").and_then(|r| r.split(':').next()) else { return false };
        let track = self.st().search.tracks.iter().find(|t| t.id == tid).cloned();
        let Some(t) = track else { return false };
        if self.st().ctx_id == id {
            self.toggle_play();
        } else {
            self.play_search_track(t);
        }
        true
    }

    fn play_search_track(self: &Arc<Self>, t: Track) {
        let q = self.st().search_q.clone();
        self.play_context(format!("track:{}:{}", t.id, t.album_id), tr!("\"{q}\" araması", "Search for \"{q}\""), vec![t], 0);
    }

    fn play_item(self: &Arc<Self>, id: String) {
        if id.is_empty() {
            return;
        }
        if self.st().ctx_id == id {
            self.toggle_play();
            return;
        }
        if let Some(seed) = id.strip_prefix("radio:") {
            self.open_radio(format!("spotify:{seed}"), id.clone(), true);
            return;
        }
        if let Some(ep) = id.strip_prefix("episode:") {
            self.play_episode_id(ep.to_string());
            return;
        }
        if let Some(rest) = id.strip_prefix("track:") {
            let tid = rest.split(':').next().unwrap_or("").to_string();
            let found = {
                let st = self.st();
                st.track_lists
                    .get(&id)
                    .and_then(|(name, list)| list.iter().position(|t| t.id == tid).map(|i| (name.clone(), list.as_ref().clone(), i)))
                    // The top search result: only that song, as in `play_search`.
                    .or_else(|| {
                        st.search
                            .tracks
                            .iter()
                            .find(|t| t.id == tid)
                            .map(|t| (tr!("\"{}\" araması", "Search for \"{}\"", st.search_q), vec![t.clone()], 0))
                    })
            };
            match found {
                Some((name, list, i)) => self.play_context(id, name, list, i),
                // A song that is in none of the lists (e.g. in "Recent searches").
                None => self.play_track_id(id, tid),
            }
            return;
        }
        let app = self.clone();
        self.rt.spawn(async move {
            if let Err(e) = app.ensure_page(&id).await {
                app.toast_any(tr!("Çalınamadı: {e}", "Couldn't play: {e}"));
                return;
            }
            for n in 0..150 {
                let snapshot = {
                    let st = app.st();
                    st.pages.get(&id).map(|p| {
                        // A podcast starts with its newest episode.
                        let list = if p.episodes.is_empty() { p.tracks.clone() } else { p.episodes.iter().map(Episode::to_track).collect() };
                        // The newest version is worth a few seconds.
                        let wait = p.next.is_some() && n < 25;
                        (list, p.title.clone(), p.busy || wait, wait, st.shuffle && p.episodes.is_empty())
                    })
                };
                let Some((tracks, title, busy, wait, shuffle)) = snapshot else { return };
                if !tracks.is_empty() && !wait {
                    let start = if shuffle { app.st().rng.below(tracks.len()) } else { 0 };
                    app.play_context(id.clone(), title, tracks, start);
                    return;
                }
                if !busy {
                    app.toast_any(lang::t("Burada çalınacak bir şey yok", "There is nothing to play here"));
                    return;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        });
    }

    // ------------------------------------------------------------ "now playing" and the queue

    fn render_np(self: &Arc<Self>, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        let (cur, ctx_id, ctx_name, liked, playing, shuffle, repeat, artist) = {
            let st = self.st();
            let artist = st.cur.as_ref().map(|t| {
                let (name, picture) = st.artist_face(&t.artist_id());
                let name = if name.is_empty() { t.artists.first().map(|a| a.1.clone()).unwrap_or_default() } else { name };
                (name, picture)
            });
            (
                st.cur.clone(),
                st.ctx_id.clone(),
                st.ctx_name.clone(),
                st.cur.as_ref().is_some_and(|t| st.is_liked(&t.uri)),
                st.playing,
                st.shuffle,
                st.repeat,
                artist,
            )
        };
        g.set_np_has(cur.is_some());
        g.set_playing(playing);
        g.set_shuffle(shuffle);
        g.set_repeat_mode(repeat);
        g.set_np_context(ctx_id.as_str().into());
        g.set_np_context_name(ctx_name.as_str().into());
        g.set_np_liked(liked);
        let Some(t) = cur else { return };
        g.set_np_uri(t.uri.as_str().into());
        g.set_np_episode(if t.uri.starts_with("spotify:episode:") { t.uri.as_str().into() } else { "".into() });
        g.set_np_title(t.title.as_str().into());
        g.set_np_artist(t.artist_line().into());
        g.set_np_artist_id(t.artist_id().into());
        g.set_np_album_id(t.album_id.as_str().into());
        g.set_dur_text(fmt_ms(t.duration_ms as u64).into());
        let (aname, aimg) = artist.unwrap_or_default();
        g.set_np_artist_name(aname.as_str().into());
        with_ui(|u| {
            u.np_cover = t.img_l.clone();
            let c = u.image(&t.img_l, IMG_L, Cut::Plain, true);
            g.set_np_cover(c);
            g.set_np_color(u.colors.get(&t.img_l).copied().unwrap_or_else(grey));
            g.set_np_cover_l(u.np_large(&t.img_l));
            g.set_np_artist_img(u.np_artist(&aimg));
        });
    }

    fn render_queue(self: &Arc<Self>, ui: &AppWindow) {
        let (tracks, flags, uq, auto, busy, recent, rflags) = {
            let mut st = self.st();
            let next: Vec<Track> =
                st.order.iter().skip(st.qpos + 1).take(50).filter_map(|&i| st.queue.get(i).cloned()).collect();
            let flags: Vec<bool> = next.iter().map(|t| st.is_liked(&t.uri)).collect();
            let auto = match st.auto_from {
                Some(a) => a.saturating_sub(st.qpos + 1) as i32,
                None => -1,
            };
            let recent = Self::recent_list(&st);
            let rflags: Vec<bool> = recent.iter().map(|t| st.is_liked(&t.uri)).collect();
            st.recent_view = recent.clone();
            (next, flags, st.uq.min(50) as i32, auto, st.auto_busy || st.auto_resume, recent, rflags)
        };
        let g = ui.global::<AppState>();
        g.set_queue_uq(uq);
        g.set_queue_auto(auto);
        g.set_auto_loading(busy);
        let want_recent = g.get_queue_tab().as_str() == "recent";
        with_ui(|u| {
            let items = track_items(u, &tracks, &flags, Some(Cut::ROW), 0..usize::MAX, 0);
            u.queue.model.set_vec(items);
            u.queue.tracks = tracks;
            // Covers are requested only while the tab is open; switching to the tab redraws them.
            let ritems = track_items(u, &recent, &rflags, Some(Cut::ROW), if want_recent { 0..usize::MAX } else { 0..0 }, 0);
            u.recent.model.set_vec(ritems);
            u.recent.tracks = recent;
        });
    }

    fn tick(&self, ui: &AppWindow) {
        let (has, playing, pos, dur) = {
            let st = self.st();
            match &st.cur {
                Some(t) => (true, st.playing, st.position(), t.duration_ms),
                None => (false, false, 0, 0),
            }
        };
        let g = ui.global::<AppState>();
        if has {
            g.set_progress(if dur > 0 { (pos as f32 / dur as f32).clamp(0.0, 1.0) } else { 0.0 });
            g.set_pos_text(fmt_ms(pos as u64).into());
            g.set_dur_text(fmt_ms(dur as u64).into());
        }
        if playing {
            g.set_eq((g.get_eq() + 1) % 6000);
        }
    }
}

impl PageData {
    /// A copy without tracks and sections (when the UI only needs the header info).
    fn clone_head(&self) -> PageData {
        PageData {
            at: self.at,
            next: None,
            seq: self.seq,
            id: self.id.clone(),
            label: self.label.clone(),
            title: self.title.clone(),
            desc: self.desc.clone(),
            owner: self.owner.clone(),
            owner_img: self.owner_img.clone(),
            year: self.year.clone(),
            cover: self.cover.clone(),
            round: self.round,
            liked: self.liked,
            release: self.release.clone(),
            copy: self.copy.clone(),
            tracks: Vec::new(),
            sections: Vec::new(),
            disco: Vec::new(),
            episodes: Vec::new(),
            recs: Vec::new(),
            rec_pool: Vec::new(),
            rec_state: self.rec_state,
            color: self.color,
            public: self.public,
            has_dates: self.has_dates,
            has_album: self.has_album,
            has_cover: self.has_cover,
            note: self.note.clone(),
            total: self.total,
            ready: self.ready,
            busy: self.busy,
            owner_id: self.owner_id.clone(),
            saved: self.saved,
            bio: self.bio.clone(),
        }
    }
}

// ---------------------------------------------------------------- settings

fn settings_path() -> PathBuf {
    util::config_dir().join("settings.json")
}

impl App {
    /// The language of the interface. Once signed in many texts are kept with what they belong to, so
    /// the choice waits for a restart; on the sign-in screen there is little to say again.
    fn choose_lang(self: &Arc<Self>, ui: &AppWindow, code: &str) {
        let g = ui.global::<AppState>();
        g.set_lang(code.into());
        let state = g.get_login_state();
        if state != "login" && state != "need-client" {
            return;
        }
        lang::set(code == "en");
        lang::show();
        g.set_lang_now(code.into());
        g.set_client_error(SharedString::new());
        if state == "login" {
            g.set_login_msg(login_hint().into());
        }
        with_ui(|u| {
            let covers: Vec<Image> = u.tiles.iter().map(|t| t.cover).collect();
            let tiles = extras::tile_items().into_iter().zip(covers);
            u.tiles.set_vec(tiles.map(|(t, cover)| TileItem { cover, ..t }).collect::<Vec<_>>());
        });
        self.load_extras();
    }
}

fn apply_settings(app: &App, ui: &AppWindow) {
    let v: serde_json::Value = std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let g = ui.global::<AppState>();
    let volume = v["volume"].as_f64().map(|x| x as f32).unwrap_or(0.6).clamp(0.0, 1.0);
    let shuffle = v["shuffle"].as_bool().unwrap_or(false);
    let repeat = v["repeat"].as_i64().unwrap_or(0).clamp(0, 2) as i32;
    let autoplay = v["autoplay"].as_bool().unwrap_or(true);
    let np_on_play = v["np_on_play"].as_bool().unwrap_or(false);
    // Playback engine: "web" (Spotify's official browser player, the default on Windows) or "librespot".
    let pref = match v["engine"].as_str() {
        Some("librespot") => "librespot",
        _ => "web",
    };
    *lock(&app.engine_pref) = pref.to_string();
    app.use_web.store(cfg!(windows) && pref == "web", Ordering::Relaxed);
    {
        let mut st = lock(&app.st);
        st.volume = volume;
        st.shuffle = shuffle;
        st.repeat = repeat;
        st.autoplay = autoplay;
        st.np_on_play = np_on_play;
    }
    g.set_lang(lang::code().into());
    g.set_lang_now(lang::code().into());
    g.set_autoplay(autoplay);
    g.set_np_on_play(np_on_play);
    g.set_volume(volume);
    g.set_shuffle(shuffle);
    g.set_repeat_mode(repeat);
    if let Some(m) = v["right_mode"].as_str() {
        g.set_right_mode(m.into());
    }
    if let Some(c) = v["lib_collapsed"].as_bool() {
        g.set_lib_collapsed(c);
    }
    let sort = match (v["lib_sort"].as_str(), v["lib_alpha"].as_bool()) {
        (Some(s @ ("recent" | "added" | "alpha" | "creator")), _) => s,
        (None, Some(true)) => "alpha", // setting of versions before the sort menu
        _ => "recent",
    };
    g.set_lib_sort(sort.into());
    g.set_lib_view(v["lib_view"].as_i64().unwrap_or(1).clamp(0, 3) as i32);
    g.set_page_compact(v["page_compact"].as_bool().unwrap_or(false));
    lock(&app.st).pins =
        v["pins"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).collect();
    // In test mode the user's own registry is left alone.
    g.set_start_win(app.debug.is_none() && setupkit::autostart());
    if let Some(w) = v["lib_width"].as_f64() {
        ui.set_lib_width(w as f32);
    }
    if let Some(w) = v["right_width"].as_f64() {
        ui.set_right_width(w as f32);
    }
}

fn settings_json(app: &App, ui: &AppWindow) -> String {
    let g = ui.global::<AppState>();
    let (volume, shuffle, repeat, autoplay, np_on_play, pins) = {
        let st = lock(&app.st);
        (st.volume, st.shuffle, st.repeat, st.autoplay, st.np_on_play, st.pins.clone())
    };
    let engine = lock(&app.engine_pref).clone();
    serde_json::json!({
        "engine": engine,
        "lang": g.get_lang().as_str(),
        "volume": volume,
        "shuffle": shuffle,
        "repeat": repeat,
        "autoplay": autoplay,
        "np_on_play": np_on_play,
        "right_mode": g.get_right_mode().as_str(),
        "lib_collapsed": g.get_lib_collapsed(),
        "lib_sort": g.get_lib_sort().as_str(),
        "lib_view": g.get_lib_view(),
        "page_compact": g.get_page_compact(),
        "pins": pins,
        "lib_width": ui.get_lib_width(),
        "right_width": ui.get_right_width(),
    })
    .to_string()
}

// ---------------------------------------------------------------- install

fn init_ui(ui: &AppWindow, app: Arc<App>) {
    let u = UiState {
        app,
        library: CardList::new(IMG_S, Cut::ROW),
        lib_visible: (0, 40),
        shortcuts: CardList::new(IMG_S, Cut::Plain),
        sections: SectionList::new(),
        home_rows: Vec::new(),
        feature_cover: String::new(),
        feature_pic: String::new(),
        page_id: String::new(),
        page_tracks: TrackList::new(Cut::TRACK),
        page_visible: (0, 40),
        page_sections: SectionList::new(),
        search_tracks: TrackList::new(Cut::TRACK),
        search_sections: SectionList::new(),
        grid: CardList::new(IMG_L, Cut::CARD),
        queue: TrackList::new(Cut::ROW),
        recent: TrackList::new(Cut::ROW),
        disco: SectionList::new(),
        recs: TrackList::new(Cut::TRACK),
        page_eps: EpisodeList::new(),
        search_eps: EpisodeList::new(),
        recent_cards: CardList::new(IMG_L, Cut::CARD),
        feed: Rc::new(VecModel::default()),
        feed_urls: Vec::new(),
        tiles: Rc::new(VecModel::from(extras::tile_items())),
        tile_urls: extras::load_tile_urls(),
        dialog_cover: String::new(),
        top: None,
        page_cover: String::new(),
        page_owner_img: String::new(),
        page_fixed: None,
        np_cover: String::new(),
        cards: Default::default(),
        avatar: String::new(),
        images: HashMap::new(),
        image_order: VecDeque::new(),
        colors: HashMap::new(),
        requested: HashSet::new(),
    };
    let g = ui.global::<AppState>();
    g.set_library(ModelRc::from(u.library.model.clone()));
    g.set_shortcuts(ModelRc::from(u.shortcuts.model.clone()));
    g.set_sections(ModelRc::from(u.sections.model.clone()));
    g.set_page_tracks(ModelRc::from(u.page_tracks.model.clone()));
    g.set_page_sections(ModelRc::from(u.page_sections.model.clone()));
    g.set_search_tracks(ModelRc::from(u.search_tracks.model.clone()));
    g.set_search_sections(ModelRc::from(u.search_sections.model.clone()));
    g.set_grid_items(ModelRc::from(u.grid.model.clone()));
    g.set_queue_next(ModelRc::from(u.queue.model.clone()));
    g.set_recent_tracks(ModelRc::from(u.recent.model.clone()));
    g.set_page_disco(ModelRc::from(u.disco.model.clone()));
    g.set_page_recs(ModelRc::from(u.recs.model.clone()));
    g.set_page_episodes(ModelRc::from(u.page_eps.model.clone()));
    g.set_search_episodes(ModelRc::from(u.search_eps.model.clone()));
    g.set_recent_searches(ModelRc::from(u.recent_cards.model.clone()));
    g.set_feed_items(ModelRc::from(u.feed.clone()));
    g.set_browse_tiles(ModelRc::from(u.tiles.clone()));
    UI.with(|c| *c.borrow_mut() = Some(u));
}

fn wire(ui: &AppWindow, app: &Arc<App>) {
    let g = ui.global::<AppState>();
    macro_rules! on {
        ($method:ident, |$ui:ident, $app:ident $(, $arg:ident)*| $body:block) => {{
            let a = app.clone();
            let w = ui.as_weak();
            g.$method(move |$($arg),*| {
                if let Some(win) = w.upgrade() {
                    let $app = &a;
                    let $ui = &win;
                    $body
                }
            });
        }};
    }
    on!(on_login, |ui, app| { app.login_clicked(ui) });
    on!(on_login_cancel, |ui, app| {
        app.cancel_login();
        let g = ui.global::<AppState>();
        g.set_login_state("login".into());
        g.set_login_msg(login_hint().into());
    });
    on!(on_save_client_id, |ui, app, text| { app.save_client_id(ui, &text) });
    on!(on_change_client_id, |ui, app| { app.change_client_id(ui) });
    on!(on_client_back, |ui, app| {
        let _ = app;
        let g = ui.global::<AppState>();
        g.set_client_error(SharedString::new());
        g.set_login_state("login".into());
        g.set_login_msg(login_hint().into());
    });
    on!(on_open_dashboard, |ui, app| {
        let _ = ui;
        app.open_link(DASHBOARD_URL);
    });
    on!(on_set_lang, |ui, app, code| { app.choose_lang(ui, &code) });
    on!(on_restart, |ui, app| {
        let _ = (ui, app);
        RESTART.store(true, Ordering::Relaxed);
        let _ = slint::quit_event_loop();
    });
    on!(on_logout, |ui, app| { app.logout(ui) });
    on!(on_nav_home, |ui, app| { app.navigate(ui, Nav::Home) });
    on!(on_nav_back, |ui, app| { app.nav_step(ui, -1) });
    on!(on_nav_forward, |ui, app| { app.nav_step(ui, 1) });
    on!(on_open_item, |ui, app, item| {
        app.note_search(ui, item.id.as_str());
        app.open_item(ui, item.id.as_str())
    });
    on!(on_play_item, |ui, app, item| {
        let id = item.id.to_string();
        app.note_search(ui, &id);
        // On the search page a song card is the top result: it plays on its own, like the songs listed
        // below it, even if the same song is also in a list on the home page.
        if !(ui.global::<AppState>().get_view().as_str() == "search" && app.play_search_card(&id)) {
            app.play_item(id)
        }
    });
    on!(on_open_artist, |ui, app, id| {
        if id.contains(':') {
            // `show:ID`: the podcast of an episode.
            app.navigate(ui, Nav::Page(id.to_string()));
        } else if !id.is_empty() {
            app.navigate(ui, Nav::Page(format!("artist:{id}")));
        }
    });
    on!(on_open_album, |ui, app, id| {
        if !id.is_empty() {
            app.navigate(ui, Nav::Page(format!("album:{id}")));
        }
    });
    on!(on_lib_changed, |ui, app| { app.render_library(ui) });
    on!(on_search_changed, |ui, app, text| { app.search_changed(ui, text.to_string()) });
    on!(on_show_all, |ui, app, origin, idx| { app.show_all(ui, origin.as_str(), idx.max(0) as usize) });
    on!(on_play_page, |ui, app, idx| {
        let _ = ui;
        app.play_page(idx)
    });
    on!(on_play_search, |ui, app, idx| {
        app.note_search_track(ui, idx.max(0) as usize);
        app.play_search(idx.max(0) as usize)
    });
    on!(on_play_queue, |ui, app, idx| {
        let _ = ui;
        app.play_queue(idx.max(0) as usize)
    });
    on!(on_toggle_play, |ui, app| {
        let _ = ui;
        app.toggle_play()
    });
    on!(on_next, |ui, app| {
        let _ = ui;
        app.next(false)
    });
    on!(on_prev, |ui, app| {
        let _ = ui;
        app.prev()
    });
    on!(on_seek, |ui, app, v| {
        let _ = ui;
        app.seek_frac(v)
    });
    on!(on_set_volume, |ui, app, v| { app.set_volume(ui, v) });
    on!(on_toggle_mute, |ui, app| { app.toggle_mute(ui) });
    on!(on_toggle_shuffle, |ui, app| {
        let _ = ui;
        app.toggle_shuffle()
    });
    on!(on_cycle_repeat, |ui, app| {
        let _ = ui;
        app.cycle_repeat()
    });
    on!(on_like, |ui, app, uri, v| { app.like(ui, uri.to_string(), v) });
    on!(on_set_autoplay, |ui, app, v| {
        let _ = ui;
        app.set_autoplay(v)
    });
    on!(on_set_np_on_play, |ui, app, v| {
        app.st().np_on_play = v;
        ui.global::<AppState>().set_np_on_play(v);
    });
    on!(on_clear_queue, |ui, app| {
        let _ = ui;
        app.clear_queue()
    });
    on!(on_queue_tab_changed, |ui, app| { app.render_queue(ui) });
    on!(on_play_recent, |ui, app, i| {
        let _ = ui;
        app.play_recent(i.max(0) as usize)
    });
    on!(on_track_menu, |ui, app, item, origin, index| { app.open_track_menu(ui, item, &origin, index) });
    on!(on_page_menu, |ui, app| { app.open_page_menu(ui) });
    on!(on_menu_action, |ui, app, action| { app.menu_action(ui, &action) });
    on!(on_page_save, |ui, app| { app.page_save(ui) });
    on!(on_new_playlist, |ui, app| {
        let _ = ui;
        app.create_playlist(None, Vec::new())
    });
    on!(on_dialog_ok, |ui, app| { app.dialog_ok(ui) });
    on!(on_toggle_lyrics, |ui, app| { app.toggle_lyrics(ui) });
    on!(on_scrolled, |ui, app| {
        let _ = app;
        refresh_hover(ui)
    });
    on!(on_np_opened, |ui, app| {
        app.render_np(ui);
        app.load_cards(ui)
    });
    on!(on_np_menu, |ui, app| { app.np_menu(ui) });
    on!(on_np_copy, |ui, app| { app.np_copy(ui) });
    on!(on_show_credits, |ui, app| {
        let t = app.st().cur.clone();
        if let Some(t) = t {
            app.open_credits(ui, t);
        }
    });
    on!(on_follow_artist, |ui, app, id, want| { app.save_item(ui, format!("artist:{id}"), want) });
    on!(on_open_video, |ui, app, i| { app.open_video(ui, i.max(0) as usize) });
    on!(on_video_menu, |ui, app, i| { app.video_menu(ui, i.max(0) as usize) });
    on!(on_open_about, |ui, app, id| { app.open_about(ui, &id) });
    on!(on_about_step, |ui, app, d| { app.about_step(ui, d) });
    on!(on_about_link, |ui, app, link| { app.about_link(ui, &link) });
    on!(on_lyrics_seek, |ui, app, ms| {
        let _ = ui;
        app.lyrics_seek(ms)
    });
    on!(on_open_devices, |ui, app| { app.open_devices(ui) });
    on!(on_pick_device, |ui, app, id, name| { app.pick_device(ui, &id, &name) });
    on!(on_open_settings, |ui, app| { app.navigate(ui, Nav::Settings) });
    on!(on_key_action, |ui, app, action| { app.key_action(ui, &action) });
    on!(on_rows_visible, |ui, app, kind, first, count| {
        let _ = ui;
        app.rows_visible(kind.as_str(), first, count)
    });
    on!(on_update_clicked, |ui, app| { app.update_clicked(ui) });

    // extras.rs
    on!(on_card_menu, |ui, app, item| { app.open_card_menu(ui, item.id.as_str()) });
    on!(on_home_chip_changed, |ui, app| { app.home_chip_changed(ui) });
    on!(on_home_top, |ui, app| { app.home_top(ui) });
    on!(on_feature_save, |ui, app| { app.feature_save(ui) });
    on!(on_page_select, |ui, app, row, ctrl, shift| { app.page_select(ui, row, ctrl, shift) });
    on!(on_page_view_changed, |ui, app| { app.page_query_changed(ui) });
    on!(on_page_sort_by, |ui, app, key| { app.page_sort_by(ui, &key) });
    on!(on_rec_add, |ui, app, i| {
        let _ = ui;
        app.rec_add(i.max(0) as usize)
    });
    on!(on_rec_play, |ui, app, i| {
        let _ = ui;
        app.rec_play(i.max(0) as usize)
    });
    on!(on_rec_refresh, |ui, app| {
        let _ = ui;
        app.rec_refresh()
    });
    on!(on_play_episode, |ui, app, origin, i| { app.play_episode(ui, &origin, i.max(0) as usize) });
    on!(on_open_episode, |ui, app, origin, i| { app.open_episode(ui, &origin, i.max(0) as usize) });
    on!(on_episode_menu, |ui, app, origin, i| { app.episode_menu(ui, &origin, i.max(0) as usize) });
    on!(on_more_episodes, |ui, app| {
        let _ = ui;
        app.more_episodes()
    });
    on!(on_set_profile_range, |ui, app, range| { app.set_profile_range(ui, &range) });
    on!(on_open_profile, |ui, app| { app.navigate(ui, Nav::Page(PROFILE.into())) });
    on!(on_open_browse, |ui, app| { app.open_browse(ui) });
    on!(on_open_tile, |ui, app, i| { app.open_tile(ui, i.max(0) as usize) });
    on!(on_clear_recent_searches, |ui, app| { app.remove_recent_search(ui, None) });
    on!(on_remove_recent_search, |ui, app, i| { app.remove_recent_search(ui, Some(i.max(0) as usize)) });
    on!(on_open_feed, |ui, app, kind| { app.navigate(ui, Nav::Feed(kind.to_string())) });
    on!(on_feed_changed, |ui, app| { app.render_feed(ui) });
    on!(on_feed_open, |ui, app, i| { app.feed_open(ui, i.max(0) as usize) });
    on!(on_feed_play, |ui, app, i| {
        let _ = ui;
        app.feed_play(i.max(0) as usize)
    });
    on!(on_feed_menu, |ui, app, i| { app.feed_menu(ui, i.max(0) as usize) });
    on!(on_set_fullscreen, |ui, app, on| { app.set_fullscreen(ui, on) });
    on!(on_set_mini, |ui, app, on| { app.set_mini(ui, on) });
    on!(on_fs_lyrics_toggled, |ui, app| {
        if ui.global::<AppState>().get_fs_lyrics() {
            app.load_lyrics();
        }
    });
    on!(on_set_start_win, |ui, app, on| { app.set_start_win(ui, on) });
}

/// Tells the text fields where the mouse was pressed, before the press itself is handled: a field with the
/// focus gives it up when that was outside its box (FocusKeeper in parts.slint).
fn note_press(ui: &AppWindow, x: f32, y: f32) {
    let g = ui.global::<AppState>();
    g.set_press_x(x);
    g.set_press_y(y);
    g.set_press_tick(g.get_press_tick().wrapping_add(1));
}

thread_local! {
    /// Where the mouse is, as long as it is in the window.
    static POINTER: std::cell::Cell<Option<slint::LogicalPosition>> = const { std::cell::Cell::new(None) };
}

/// A page has come to rest: what is under the mouse now lights up, without waiting for it to move.
fn refresh_hover(ui: &AppWindow) {
    let weak = ui.as_weak();
    // Later: this is called while the interface handles something else.
    slint::Timer::single_shot(Duration::ZERO, move || {
        if let (Some(ui), Some(position)) = (weak.upgrade(), POINTER.get()) {
            ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
        }
    });
}

/// Mouse presses are seen by the window before they reach the element under the pointer. Slint gives
/// the focus only to what was clicked; an empty area takes the click without taking the focus.
/// Redraws pass through here too: while something moves, they keep step with the screen (pace.rs).
fn watch_window(ui: &AppWindow) {
    use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |w, e| {
        use winit::event::WindowEvent::{KeyboardInput, MouseInput, MouseWheel};
        if matches!(e, KeyboardInput { .. } | MouseInput { .. } | MouseWheel { .. }) {
            home::TOUCHED.store(util::now_secs(), std::sync::atomic::Ordering::Relaxed);
        }
        match e {
            winit::event::WindowEvent::CursorMoved { position, .. } => {
                let k = w.scale_factor();
                POINTER.set(Some(slint::LogicalPosition::new(position.x as f32 / k, position.y as f32 / k)));
            }
            winit::event::WindowEvent::CursorLeft { .. } => POINTER.set(None),
            winit::event::WindowEvent::MouseInput { state: winit::event::ElementState::Pressed, .. } => {
                if let (Some(ui), Some(p)) = (weak.upgrade(), POINTER.get()) {
                    note_press(&ui, p.x, p.y);
                }
            }
            winit::event::WindowEvent::RedrawRequested if !pace::draw_now(w) => return EventResult::PreventDefault,
            _ => {}
        }
        EventResult::Propagate
    });
}

/// Set by the Restart button: the app opens again once it has closed.
static RESTART: AtomicBool = AtomicBool::new(false);

fn main() -> Result<()> {
    lang::set(lang::wanted(std::fs::read_to_string(settings_path()).ok().as_deref()));
    // Settings > Apps > Uninstall (the uninstall entry calls this; setupkit.rs).
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--uninstall") {
        uninstall::run(args.iter().any(|a| a == "--silent"));
        return Ok(());
    }
    util::log_init();
    util::lib_log_init();
    log(format!("spotify-rs {} starting", update::VERSION));
    update::cleanup();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("spotify-rs")
        .build()?;
    let ui = AppWindow::new()?;
    lang::show();
    pace::start(&ui);
    watch_window(&ui);
    let app = Arc::new(App {
        rt: rt.handle().clone(),
        ui: ui.as_weak(),
        http: api::http_client(),
        client_id: Mutex::new(util::load_client_id()),
        api: Mutex::new(None),
        session: Mutex::new(None),
        engine: Mutex::new(None),
        web: Mutex::new(None),
        use_web: AtomicBool::new(cfg!(windows)),
        engine_pref: Mutex::new("web".into()),
        web_cmd: tokio::sync::Mutex::new(()),
        healing: AtomicBool::new(false),
        healed_at: Mutex::new(None),
        vol_pending: Mutex::new(None),
        vol_sent: Mutex::new(None),
        vol_busy: AtomicBool::new(false),
        st: Mutex::new(State::default()),
        img_sem: Arc::new(Semaphore::new(6)),
        login_cancel: Notify::new(),
        login_gen: AtomicU64::new(0),
        auth_url: Mutex::new(String::new()),
        player_starting: AtomicBool::new(false),
        player_again: AtomicI64::new(0),
        debug: debug::dir(),
        update: Mutex::new(None),
        mini_from: Mutex::new(None),
    });
    init_ui(&ui, app.clone());
    app.load_extras();
    ui.global::<AppState>().set_app_version(update::VERSION.into());
    apply_settings(&app, &ui);
    wire(&ui, &app);

    let tick = slint::Timer::default();
    {
        let (a, w) = (app.clone(), ui.as_weak());
        let mut n = 0u32;
        let mut saved = String::new();
        tick.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || {
            let Some(ui) = w.upgrade() else { return };
            a.tick(&ui);
            a.sleep_tick(&ui);
            a.lyrics_tick(&ui);
            n = n.wrapping_add(1);
            if n % 8 == 0 {
                let s = settings_json(&a, &ui);
                if s != saved {
                    let _ = std::fs::write(settings_path(), &s);
                    saved = s;
                }
            }
        });
    }
    let _debug_timer = app.debug.clone().map(|d| {
        let (a, b) = (app.clone(), app.clone());
        let cmd: debug::AppCmd = Rc::new(move |ui: &AppWindow, c: &str| match c {
            "demo" => b.demo(ui),
            // The next page of the home view, as after a while.
            "home-turn" => {
                b.next_page(ui);
                "ok".into()
            }
            // What is playing according to Spotify's own record (the result is written to the log).
            "player" => match b.api() {
                Some(api) => {
                    b.rt.spawn(async move {
                        match api.player_summary().await {
                            Ok(s) => log(s),
                            Err(e) => log(format!("could not get Spotify's playback state: {e:#}")),
                        }
                    });
                    "istek gönderildi; sonuç günlükte".into()
                }
                None => "giriş yok".into(),
            },
            _ => format!("bilinmeyen uygulama komutu: {c}"),
        });
        debug::start(&ui, d, Rc::new(move || a.debug_state()), cmd)
    });
    {
        let a = app.clone();
        rt.spawn(async move { a.boot().await });
    }
    rt.spawn(app.clone().update_loop());
    rt.spawn(app.clone().web_watch());
    // Window icon: the window exists once the window event loop starts; retried until found (at most 5 s).
    let icon_timer = Rc::new(slint::Timer::default());
    {
        let me = Rc::downgrade(&icon_timer);
        let mut tries = 0u32;
        icon_timer.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
            tries += 1;
            if winicon::apply() || tries >= 50 {
                if let Some(t) = me.upgrade() {
                    t.stop();
                }
            }
        });
    }

    ui.run()?;

    log("shutting down");
    let _ = std::fs::write(settings_path(), settings_json(&app, &ui));
    let engine = lock(&app.engine).take();
    if let Some(e) = engine {
        e.player.stop();
    }
    let web = lock(&app.web).take();
    if let Some(w) = web {
        w.shutdown();
    }
    drop(tick);
    rt.shutdown_timeout(Duration::from_millis(500));
    if RESTART.load(Ordering::Relaxed) {
        if let Err(e) = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn()) {
            log(format!("could not open the app again: {e}"));
        }
    }
    Ok(())
}
