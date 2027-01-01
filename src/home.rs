//! The home page, with the rows of Spotify's own: a new release beside recommended stations,
//! mixes, recently played, popular radios, "for fans of", "made for" and "This Is" lists.
//!
//! The Web API gives apps none of these, so they are put together here: the mixes are Spotify's own
//! playlists (one address for everyone, the songs chosen for whoever is signed in), radios are the
//! playlists Spotify makes for an artist or a song, and popular radios come from the country's
//! Top 50. Lists that Spotify makes for one account are shown when they are found in the library or
//! among what was played; otherwise the app makes its own from the user's top songs and artists.
//!
//! As on Spotify the page is never the same for long. Asking and choosing are separate: `gather`
//! collects in the background what the rows can be made of, `arrange` puts the page together from it
//! at once, following what was played lately and holding back what was just shown.

use super::*;
use crate::extras::{News, read_json, write_json};
use crate::lang;
use librespot_core::SpotifyId;
use serde::{Deserialize, Serialize};
use meta::Trouble;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use util::fold;

/// A page this old is put together again when it is opened, or when the app starts.
const OPEN_GAP: i64 = 10 * 60;
/// The same while the app just stays open.
const IDLE_GAP: i64 = 45 * 60;
/// How long what was asked for is used: radios, mixes and the Top 50, the user's top lists.
const RADIO_TTL: i64 = 3 * 86_400;
const MIX_TTL: i64 = 12 * 3600;
const TOP_TTL: i64 = 3 * 3600;
/// Raised when what is kept in `home.json` changes its meaning; older files are fetched again.
const VERSION: u32 = 4;
/// Covers with the name drawn on them, as Spotify shows for radios, mixes and "This Is".
const COVERS: &str = "https://pickasso.spotifycdn.com/image/ab67c0de0000deef/dt/v1/img";
const DAYLIST: &str = "37i9dQZF1EP6YuccBxUcC1";

/// Mixes: playlist, Turkish and English name, cover.
#[rustfmt::skip]
const MIXES: [(&str, &str, &str, &str); 36] = [
    ("37i9dQZF1EQnqst5TRi17F", "Hip Hop Mix", "Hip Hop Mix", "hip_hop"),
    ("37i9dQZF1EQncLwOalG3K7", "Pop Mix", "Pop Mix", "pop"),
    ("37i9dQZF1EQnsJ0xmvpihE", "2020'ler Mix", "2020s Mix", "twenty_twenties"),
    ("37i9dQZF1EQf8jR7EqSXV3", "Türkçe Pop Mix", "Turkish Pop Mix", "turkish_pop"),
    ("37i9dQZF1EQpj7X7UK8OOF", "Rock Mix", "Rock Mix", "rock"),
    ("37i9dQZF1EQmmtmV04TRee", "Trap Mix", "Trap Mix", "trap"),
    ("37i9dQZF1EVHGWrwldPRtj", "Sakin Mix", "Chill Mix", "chill"),
    ("37i9dQZF1EQqedj0y9Uwvu", "2010'lar Mix", "2010s Mix", "twenty_tens"),
    ("37i9dQZF1EVvSIodzFd4uc", "Hype Mix", "Hype Mix", "hype"),
    ("37i9dQZF1EVKuMoAJjoTIw", "Hüzünlü Mix", "Moody Mix", "moody"),
    ("37i9dQZF1EVJSvZp5AOML2", "Mutlu Mix", "Happy Mix", "happy"),
    ("37i9dQZF1EQqkOPvHGajmW", "Indie Mix", "Indie Mix", "indie"),
    ("37i9dQZF1EQoqCH7BwIYb7", "R&B Mix", "R&B Mix", "r_and_b"),
    ("37i9dQZF1EQp9BVPsNVof1", "Dans ve Elektronik Mix", "Dance/Electronic Mix", "dance_electronic"),
    ("37i9dQZF1EQn4jwNIohw50", "2000'ler Mix", "2000s Mix", "two_thousands"),
    ("37i9dQZF1EQn2GRFTFMl2A", "90'lar Mix", "90s Mix", "nineties"),
    ("37i9dQZF1EVGJJ3r00UGAt", "Aşk Mix", "Romantic Mix", "romantic"),
    ("37i9dQZF1EQpVk0LPJ2K4p", "Alternative Rock Mix", "Alternative Rock Mix", "alternative_rock"),
    ("37i9dQZF1EQktZkFAk3RH0", "Indie Pop Mix", "Indie Pop Mix", "indie_pop"),
    ("37i9dQZF1EVJHK7Q1TBABQ", "Hareketli Mix", "Upbeat Mix", "upbeat"),
    ("37i9dQZF1EVCqfmnWEJPpr", "Ayrılık Mix'i", "Heartbreak Mix", "heartbreak"),
    ("37i9dQZF1EVKn0sT4lGi4r", "Nostalji Mix", "Nostalgia Mix", "nostalgia"),
    ("37i9dQZF1EQqZlCxLOykhS", "80'ler Mix", "80s Mix", "eighties"),
    ("37i9dQZF1EQqFPe2ux3rbj", "Afrobeats Mix", "Afrobeats Mix", "afrobeats"),
    ("37i9dQZF1EQpgT26jgbgRI", "Metal Mix", "Metal Mix", "metal"),
    ("37i9dQZF1EQsy6LHe81bnY", "Synthpop Mix", "Synthpop Mix", "synthpop"),
    ("37i9dQZF1EVCu9jtlIEnHS", "Öfkeli Mix", "Angry Mix", "angry"),
    ("37i9dQZF1EQqA6klNdJvwx", "Caz Mix", "Jazz Mix", "jazz"),
    ("37i9dQZF1EQhdJKq8utHvQ", "Şarkıcı-Besteci Mix", "Singer-Songwriter Mix", "singer_songwriter"),
    ("37i9dQZF1EVHSXhJvOIrqV", "Odaklanma Mix'i", "Focus Mix", "focus"),
    ("37i9dQZF1EQn1VBR3CMMWb", "Klasik Mix", "Classical Mix", "classical"),
    ("37i9dQZF1EQpesGsmIyqcW", "K-Pop Mix", "K-Pop Mix", "k_pop"),
    ("37i9dQZF1EQmPV0vrce2QZ", "Country Mix", "Country Mix", "country"),
    ("37i9dQZF1EQpVaHRDcozEz", "70'ler Mix", "70s Mix", "seventies"),
    ("37i9dQZF1EQoHemmkbENDL", "60'lar Mix", "60s Mix", "sixties"),
    ("37i9dQZF1EQqMLgxRRiCOd", "50'ler Mix", "50s Mix", "fifties"),
];

/// Top 50 of a country; the first one is the global list, for countries that aren't here.
#[rustfmt::skip]
const CHARTS: [(&str, &str); 26] = [
    ("", "37i9dQZEVXbMDoHDwVN2tF"),
    ("TR", "37i9dQZEVXbIVYVBNw9D5K"), ("US", "37i9dQZEVXbLRQDuF5jeBp"), ("GB", "37i9dQZEVXbLnolsZ8PSNw"),
    ("DE", "37i9dQZEVXbJiZcmkrIHGU"), ("FR", "37i9dQZEVXbIPWwFssbupI"), ("ES", "37i9dQZEVXbNFJfN1Vw8d9"),
    ("IT", "37i9dQZEVXbIQnj7RRhdSX"), ("NL", "37i9dQZEVXbKCF6dqVpDkS"), ("BR", "37i9dQZEVXbMXbN3EUUhlg"),
    ("MX", "37i9dQZEVXbO3qyFxbkOE1"), ("CA", "37i9dQZEVXbKj23U1GF4IR"), ("AU", "37i9dQZEVXbJPcfkRz0wJ0"),
    ("NO", "37i9dQZEVXbJvfa0Yxg7E7"), ("PL", "37i9dQZEVXbN6itCcaL3Tt"), ("AT", "37i9dQZEVXbKNHh6NIXu36"),
    ("BE", "37i9dQZEVXbJNSeeHswcKB"), ("CH", "37i9dQZEVXbJiyhoAPEfMK"), ("GR", "37i9dQZEVXbJqdarpmTJDL"),
    ("IN", "37i9dQZEVXbLZ52XmnySJg"), ("JP", "37i9dQZEVXbKXQ4mDTEBXq"), ("AR", "37i9dQZEVXbMMy2roB9myp"),
    ("CO", "37i9dQZEVXbOa2lmxNORXQ"), ("IE", "37i9dQZEVXbKM896FDX8L1"), ("DK", "37i9dQZEVXbL3J0k32lWnN"),
    ("PT", "37i9dQZEVXbKyJS56d1pgi"),
];

/// Artist id and name.
type Name = (String, String);

/// A row of the home page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Shelf {
    /// Which row it is ("mixes", "radios", …), so that it can be found whatever its title says.
    pub kind: String,
    pub title: String,
    /// The small line above the title, and the picture before it.
    pub eyebrow: String,
    pub pic: String,
    pub cards: Vec<Card>,
}

impl Shelf {
    pub fn new(kind: &str, title: impl Into<String>, cards: Vec<Card>) -> Self {
        Shelf { kind: kind.into(), title: title.into(), cards, ..Default::default() }
    }
    fn eyebrow(mut self, s: &str) -> Self {
        self.eyebrow = s.into();
        self
    }
    fn pic(mut self, url: &str) -> Self {
        self.pic = url.into();
        self
    }
}

/// Rows without the extras of the home page (artist, genre and search pages).
pub(crate) fn plain(secs: &[(String, Vec<Card>)]) -> Vec<Shelf> {
    secs.iter().map(|(t, c)| Shelf::new("", t.clone(), c.clone())).collect()
}

/// A daily mix of the app: the artists it is made around, the first one on its cover.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Blend {
    pub artists: Vec<Name>,
    pub img: String,
}

/// What is known about a radio.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Radio {
    /// Of the artist or the song it is started from; for a song also who sings it.
    pub name: String,
    pub by: String,
    /// The playlist Spotify makes for it, and how many songs that has. An empty one is never shown.
    pub pid: String,
    pub songs: u32,
    /// The line below its card.
    pub line: String,
    /// Whether its first songs were looked at, which gives the artists and albums in it.
    pub deep: bool,
    pub near: Vec<Name>,
    pub albums: Vec<Card>,
    /// Picture its cover is drawn from (demo mode).
    pub img: String,
    pub at: i64,
}
/// What a radio can be asked for with: "artist:ID" or "track:ID", the names, and whether to look into it.
type Seed = (String, Name, bool);
/// By seed: "artist:ID" or "track:ID".
pub(crate) type Radios = HashMap<String, Radio>;

/// One of Spotify's mixes, as it is for this user.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Mix {
    /// Its place in `MIXES`.
    pub n: usize,
    pub line: String,
    /// Artists for its cover, and the ids of its songs.
    pub artists: Vec<Name>,
    pub songs: Vec<String>,
    pub img: String,
}

/// The rows as they were last put together.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Rows {
    pub stations: Vec<Card>,
    pub mixes: Vec<Card>,
    pub radios: Vec<Card>,
    pub fans: Vec<Shelf>,
    pub based: Vec<Card>,
    pub best: Vec<Card>,
    pub artists: Vec<Card>,
    /// The release on the big card.
    pub feature: String,
}

/// What the home page is built from. Kept in `home.json`, so the page is there at once on the next start.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct HomeData {
    pub version: u32,
    /// The language its texts and covers are in ("" in files from before there was a choice: Turkish).
    pub lang: String,
    /// Whose page it is, and when the rows were last put together.
    pub user: String,
    pub at: i64,
    pub rows: Rows,
    /// Counts the pages; what is on one follows from this number. With it, when a card was last shown.
    pub turn: u64,
    pub shown: HashMap<String, u64>,
    /// The user's top artists of the last four weeks and of six months.
    pub top: Vec<Card>,
    pub mid: Vec<Card>,
    pub top_at: i64,
    /// What rows can be made of: radios, mixes, the artists of the Top 50, "This Is" lists by artist
    /// ("" if there is none) and artists with their pictures.
    pub radio: Radios,
    pub mix: Vec<Mix>,
    pub mix_at: i64,
    pub chart: Vec<Name>,
    pub chart_at: i64,
    pub this_is: HashMap<String, String>,
    pub faces: HashMap<String, Card>,
    /// The app's daily mixes, and the day they are for.
    pub blends: Vec<Blend>,
    pub blend_day: i64,
    /// Lists Spotify made for this account that have been found.
    pub own: Vec<Card>,
    /// What was played lately, and what is known about the items that aren't in the library.
    pub played: Vec<(String, i64)>,
    /// The same for what was played in this app: Spotify doesn't learn the playlist from it.
    pub here: Vec<(String, i64)>,
    pub others: Vec<Card>,
    /// Pictures of the lists the app makes from the top songs: these weeks', the year's.
    pub top_img: String,
    pub old_img: String,
}

impl HomeData {
    /// A file of an earlier version keeps what was played and what was found; the rest is asked for again.
    /// The pages are counted on, or the first ones would all come back after an update.
    /// The same for a file in the other language, whose texts are made again.
    fn current(self) -> HomeData {
        let same = self.lang == lang::code() || self.lang.is_empty() && !lang::en();
        if self.version == VERSION && same {
            return self;
        }
        let (mut here, mut radio, mut this_is) = (self.here, self.radio, self.this_is);
        if self.version < 3 {
            // These had a number for an address then.
            here.retain(|h| !h.0.starts_with("mix:daily:"));
        }
        // Version 3 took requests that weren't answered for "there is none".
        radio.retain(|_, r| r.songs > 0);
        for r in radio.values_mut() {
            r.deep &= r.near.len() >= 5;
        }
        this_is.retain(|_, pid| !pid.is_empty());
        let (mut own, mut others) = (self.own, self.others);
        if !same {
            for r in radio.values_mut() {
                r.line = with_artists(r.near.iter().map(|a| a.1.as_str()));
            }
            // What Spotify made for the account is found again; the others only have the kind in words.
            own.clear();
            others.retain(|c| !c.id.starts_with("playlist:37i9dQZ"));
            others.iter_mut().for_each(relabel);
        }
        let (turn, shown) = (self.turn, self.shown);
        HomeData { here, radio, this_is, turn, shown, played: self.played, own, others, ..Default::default() }
    }
}

fn mix_name(m: &(&str, &'static str, &'static str, &str)) -> &'static str {
    lang::t(m.1, m.2)
}

/// The name on a cover is in the language of the interface.
fn cover(path: &str) -> String {
    format!("{COVERS}/{path}/{}", lang::code())
}

/// "A, B, C ve daha fazlası ile" ("With A, B, C and more"), as under Spotify's radios and mixes.
fn with_artists<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.into_iter().filter(|n| !n.is_empty()).take(3).collect();
    if names.is_empty() { String::new() } else { tr!("{} ve daha fazlası ile", "With {} and more", names.join(", ")) }
}

/// The artists in a description of Spotify's ("With A, B, C and more", "A, B, C and more").
fn named(desc: &str) -> Option<&str> {
    let d = desc.trim().trim_end_matches('.').strip_suffix("and more")?.trim_end();
    Some(d.strip_prefix("With ").unwrap_or(d)).filter(|d| !d.is_empty())
}

/// A card that was kept in a file starts with its kind, "Albüm • …"; the language may have changed since.
pub(crate) fn relabel(c: &mut Card) {
    c.subtitle = relabeled(&c.subtitle);
}

pub(crate) fn relabeled(text: &str) -> String {
    const KINDS: [(&str, &str); 6] = [
        ("Çalma listesi", "Playlist"),
        ("Albüm", "Album"),
        ("Sanatçı", "Artist"),
        ("Derleme", "Compilation"),
        ("Şarkı", "Song"),
        ("Bölüm", "Episode"),
    ];
    let (kind, rest) = text.split_once(" • ").map_or((text, None), |(k, r)| (k, Some(r)));
    let kind = KINDS.iter().find(|k| k.0 == kind || k.1 == kind).map_or(kind, |k| lang::t(k.0, k.1));
    rest.map_or(kind.to_string(), |r| format!("{kind} • {r}"))
}

/// The descriptions of the lists Spotify makes arrive in English.
pub(crate) fn localized(desc: &str) -> String {
    if lang::en() {
        return desc.trim().to_string();
    }
    if let Some(names) = named(desc) {
        return tr!("{names} ve daha fazlası ile", "With {names} and more");
    }
    let d = desc.trim();
    if d.starts_with("Your shortcut to hidden gems") {
        return lang::t(
            "Gizli kalmış şarkılara ve gelecekteki favorilerine kısayol. Her pazartesi yenilenir.",
            "Your shortcut to hidden gems, deep cuts, and future faves, updated every Monday.",
        )
        .into();
    }
    match d {
        "The songs you played most this year." => {
            lang::t("Bu yıl en çok dinlediğin şarkılar.", "The songs you played most this year.").into()
        }
        "Spotify presents: your most-played, now playing." => {
            lang::t("Bütün zamanlarda en çok dinlediğin şarkılar.", "The songs you have played most of all time.").into()
        }
        _ => d.to_string(),
    }
}

/// Lists made for one account also have English names.
fn local_title(id: &str, title: &str) -> String {
    if lang::en() || !id.starts_with("37i9dQZ") {
        return title.to_string();
    }
    if let Some(year) = title.strip_prefix("Your Top Songs ") {
        return tr!("En Çok Dinlediğin Şarkılar {year}", "Your Top Songs {year}");
    }
    match title {
        "Discover Weekly" => lang::t("Haftalık Keşif", "Discover Weekly").into(),
        "Release Radar" => lang::t("Yeni Müzik Radarı", "Release Radar").into(),
        "On Repeat" => lang::t("Tekrar Tekrar", "On Repeat").into(),
        "Repeat Rewind" => lang::t("Çalmaya Doyamadıkların", "Repeat Rewind").into(),
        "Your All-Time Top Songs" => lang::t("Tüm Zamanların Favorileri", "Your All-Time Top Songs").into(),
        _ => match title.strip_suffix(" Radio") {
            Some(t) if id.starts_with("37i9dQZF1E") => tr!("{t} Radyosu", "{t} Radio"),
            _ => title.to_string(),
        },
    }
}

/// Covers arrive in English and, for phones, without the text on them.
fn local_cover(url: &str) -> String {
    let Some(path) = url.strip_prefix(COVERS) else { return url.to_string() };
    let path = path.replace("/radio-mobile/", "/radio/").replace("/dw/mobile/", "/dw/cover/").replace("/yts-mobile/", "/yts/");
    let path = path
        .strip_suffix("/en")
        .or_else(|| path.strip_suffix("/${lang}"))
        .map(|p| format!("{p}/{}", lang::code()))
        .unwrap_or(path);
    format!("{COVERS}{path}")
}

/// A playlist as the Web API gives it. Spotify's own lists get their names and covers in the
/// language of the interface.
pub(crate) fn local_card(mut c: Card) -> Card {
    let Some(pid) = c.id.strip_prefix("playlist:").filter(|p| p.starts_with("37i9dQZ")) else { return c };
    let title = MIXES.iter().find(|m| m.0 == pid).map(|m| mix_name(m).to_string()).unwrap_or_else(|| local_title(pid, &c.title));
    c.title = title;
    c.desc = localized(&c.desc);
    c.img_s = local_cover(&c.img_s);
    c.img_l = local_cover(&c.img_l);
    c
}

/// Spotify also has the liked songs as a playlist of its own.
fn is_liked_copy(id: &str) -> bool {
    id.starts_with("playlist:37i9dQZF1F5")
}

fn bare_id<'a>(id: &'a str, kind: &str) -> &'a str {
    id.strip_prefix(kind).and_then(|r| r.strip_prefix(':')).unwrap_or(id)
}

/// The radio of an artist. Its name is on the cover; in demo mode the cover is drawn from the picture.
pub(crate) fn artist_radio(a: &Card, line: &str) -> Card {
    let id = bare_id(&a.id, "artist");
    let drawn = a.img_l.starts_with("demo:");
    let img = if drawn { a.img_l.clone() } else { cover(&format!("radio/artist/{id}")) };
    Card {
        id: format!("radio:artist:{id}"),
        title: if drawn { a.title.clone() } else { tr!("{} Radyosu", "{} Radio", a.title) },
        subtitle: if line.is_empty() { tr!("{} ve benzer sanatçılar", "{} and similar artists", a.title) } else { line.into() },
        img_s: img.clone(),
        img_l: img,
        art: drawn as u8,
        bare: true,
        ..Default::default()
    }
}

/// The card of a radio that is known; `seed` is "artist:ID" or "track:ID".
fn radio_card(seed: &str, r: &Radio) -> Card {
    if let Some(tid) = seed.strip_prefix("track:") {
        let drawn = !r.img.is_empty();
        let img = if drawn { r.img.clone() } else { cover(&format!("radio/track/{tid}")) };
        return Card {
            id: format!("radio:{seed}"),
            title: if drawn { r.name.clone() } else { tr!("{} Radyosu", "{} Radio", r.name) },
            subtitle: if r.line.is_empty() { with_artists([r.by.as_str()]) } else { r.line.clone() },
            img_s: img.clone(),
            img_l: img,
            art: drawn as u8,
            bare: true,
            ..Default::default()
        };
    }
    artist_radio(&Card { id: seed.into(), title: r.name.clone(), img_l: r.img.clone(), ..Default::default() }, &r.line)
}

/// The addresses Spotify may use for "This Is <artist>": they contain the first two bytes of the
/// artist's id, with a number after them because those can be the same for several artists.
fn this_is_ids(artist: &str) -> Vec<String> {
    let Ok(a) = SpotifyId::from_base62(artist) else { return Vec::new() };
    let a = a.to_raw();
    (0..4u8)
        .filter_map(|n| {
            let mut raw = *b"format\xF1\x08\0\0\0\0\0\0\0\0";
            raw[12] = a[0];
            raw[13] = a[1];
            raw[15] = n;
            SpotifyId::from_raw(&raw).ok()?.to_base62().ok()
        })
        .collect()
}

fn this_is_card(artist: &str, name: &str, pid: &str) -> Card {
    let img = cover(&format!("thisisv3/{artist}"));
    Card {
        id: format!("playlist:{pid}"),
        title: format!("This Is {name}"),
        subtitle: lang::t("En önemli parçaların hepsi tek çalma listesinde.", "The essential tracks, all in one playlist.")
            .into(),
        img_s: img.clone(),
        img_l: img,
        owner_id: "spotify".into(),
        owner_name: "Spotify".into(),
        bare: true,
        ..Default::default()
    }
}

/// Lists Spotify makes for one account, with their place in the row.
fn personal(c: &Card) -> Option<(u32, Card)> {
    let id = c.id.strip_prefix("playlist:").filter(|i| i.starts_with("37i9dQZ"))?;
    let subtitle = if c.desc.is_empty() { c.subtitle.clone() } else { localized(&c.desc) };
    let card = |title: &str, img: Option<&str>| {
        let mut card = Card { title: title.into(), subtitle: subtitle.clone(), bare: true, art: 0, ..c.clone() };
        if let Some(p) = img {
            card.img_l = cover(p);
            card.img_s = card.img_l.clone();
        }
        card
    };
    if id == DAYLIST {
        // Its real name says what it is right now ("chill indie monday morning"); the picture has no text.
        return Some((0, Card { subtitle: c.title.clone(), art: 2, ..card("daylist", None) }));
    }
    let name = fold(&c.title);
    if id.starts_with("37i9dQZF1E3") || name.starts_with("daily mix") {
        let n: u32 = name.rsplit(' ').next().and_then(|n| n.parse().ok()).unwrap_or(9);
        return Some((10 + n, card(&c.title, None)));
    }
    if let Some(year) = name.strip_prefix("your top songs ").or_else(|| name.strip_prefix("en cok dinledigin sarkilar ")) {
        return year
            .parse::<u32>()
            .ok()
            .map(|y| (3000 - y.min(2999), card(&tr!("En Çok Dinlediğin Şarkılar {y}", "Your Top Songs {y}"), None)));
    }
    Some(match name.as_str() {
        "discover weekly" | "haftalik kesif" => (1, card(lang::t("Haftalık Keşif", "Discover Weekly"), Some("dw/cover"))),
        "release radar" | "yeni muzik radari" => (30, card(lang::t("Yeni Müzik Radarı", "Release Radar"), None)),
        "on repeat" | "tekrar tekrar" => (31, card(lang::t("Tekrar Tekrar", "On Repeat"), Some("repeat/or"))),
        "repeat rewind" | "calmaya doyamadiklarin" => {
            (32, card(lang::t("Çalmaya Doyamadıkların", "Repeat Rewind"), Some("repeat/rr")))
        }
        _ => return None,
    })
}

/// Groups of artists that go together, for the app's daily mixes: each of the `leads` with those near
/// it, first the ones the user also plays.
fn blends(leads: &[(Name, String)], played: &HashSet<&str>, radios: &Radios) -> Vec<Blend> {
    let mut used: HashSet<&str> = HashSet::new();
    let mut out: Vec<Blend> = Vec::new();
    for (lead, img) in leads {
        if out.len() == 6 {
            break;
        }
        if !used.insert(&lead.0) {
            continue;
        }
        let near = radios.get(&format!("artist:{}", lead.0)).map(|r| r.near.as_slice()).unwrap_or_default();
        let mut artists = vec![lead.clone()];
        for a in near.iter().filter(|a| played.contains(a.0.as_str())) {
            if artists.len() < 3 && used.insert(&a.0) {
                artists.push(a.clone());
            }
        }
        for a in near.iter().filter(|a| !played.contains(a.0.as_str())) {
            if artists.len() < 4 {
                artists.push(a.clone());
            }
        }
        out.push(Blend { artists, img: img.clone() });
    }
    out
}

/// Which mixes go with the time of day.
fn suits(slug: &str, hour: i64) -> f64 {
    let fits: &[&str] = match hour {
        5..=10 => &["happy", "upbeat", "chill", "pop", "jazz"],
        11..=16 => &["focus", "hype", "pop", "indie", "dance_electronic", "hip_hop"],
        17..=22 => &["hype", "hip_hop", "trap", "dance_electronic", "upbeat", "romantic"],
        _ => &["chill", "moody", "nostalgia", "focus", "jazz", "heartbreak"],
    };
    if fits.contains(&slug) { 1.7 } else { 1.0 }
}

fn mix_card(m: &Mix, lead: Option<&Name>) -> Option<Card> {
    let mix = MIXES.get(m.n)?;
    let (pid, slug) = (mix.0, mix.3);
    let drawn = !m.img.is_empty();
    let img = if drawn { m.img.clone() } else { cover(&format!("topic/{slug}/{}", lead?.0)) };
    Some(Card {
        id: format!("playlist:{pid}"),
        title: mix_name(mix).into(),
        subtitle: m.line.clone(),
        desc: m.line.clone(),
        img_s: img.clone(),
        img_l: img,
        art: if drawn { 2 } else { 0 },
        owner_id: "spotify".into(),
        owner_name: "Spotify".into(),
        bare: true,
        ..Default::default()
    })
}

/// The seed of a page's choices, for each row; the same page as long as the turn is the same.
fn dice(user: &str, turn: u64, row: u64) -> u64 {
    mark(user).wrapping_add(turn.wrapping_mul(1_000_003)).wrapping_mul(31).wrapping_add(row)
}

fn mark(s: &str) -> u64 {
    s.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01B3))
}

/// Chooses `n` of the items by chance, those with more weight more often and further ahead. What was
/// on the last pages steps back, so that the next one shows something else. The chance of an item
/// depends on nothing but its id and the seed: when more items become known, the others stay.
fn draw<T>(items: Vec<(String, f64, T)>, n: usize, seed: u64, shown: &HashMap<String, u64>, turn: u64) -> Vec<T> {
    let mut v: Vec<(f64, T)> = items
        .into_iter()
        .map(|(id, weight, item)| {
            let again = match shown.get(&id).map(|t| turn.saturating_sub(*t)) {
                Some(0 | 1) => 0.12,
                Some(2) => 0.35,
                Some(3) => 0.65,
                _ => 1.0,
            };
            let mut rng = util::Rng::seeded(seed ^ mark(&id));
            let chance = (rng.below(1_000_000) as f64 + 1.0) / 1_000_001.0;
            (chance.ln() / (weight * again).max(1e-9), item)
        })
        .collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    v.into_iter().take(n).map(|x| x.1).collect()
}

/// When the mouse or the keyboard was last used in the window (Unix seconds).
pub(crate) static TOUCHED: AtomicI64 = AtomicI64::new(0);

fn local_day(now: i64) -> i64 {
    (now + util::local_offset()).div_euclid(86_400)
}

/// Lists the app makes itself; the cover is drawn from a picture.
fn made_card(id: &str, title: &str, subtitle: String, img: &str) -> Card {
    Card {
        id: format!("mix:{id}"),
        title: title.into(),
        subtitle,
        img_s: img.into(),
        img_l: img.into(),
        art: 2,
        bare: true,
        ..Default::default()
    }
}

/// Runs `f` for every item, `limit` at a time, and keeps the order.
async fn each<T, R, F, Fut>(items: Vec<T>, limit: usize, f: F) -> Vec<R>
where
    F: Fn(T) -> Fut,
    Fut: Future<Output = R> + Send + 'static,
    R: Send + 'static,
{
    let sem = Arc::new(Semaphore::new(limit));
    let mut set = tokio::task::JoinSet::new();
    for (i, it) in items.into_iter().enumerate() {
        let (sem, fut) = (sem.clone(), f(it));
        set.spawn(async move {
            let _permit = sem.acquire_owned().await;
            (i, fut.await)
        });
    }
    let mut out = Vec::new();
    while let Some(r) = set.join_next().await {
        out.extend(r.ok());
    }
    out.sort_by_key(|x: &(usize, R)| x.0);
    out.into_iter().map(|x| x.1).collect()
}

/// Requests for the home page leave room for what the user opens: some at once, then 8 a second.
/// librespot itself stops at 300 in 30 seconds, for everything together.
struct Pace {
    room: f64,
    at: Option<Instant>,
}

impl Pace {
    const AT_ONCE: f64 = 120.0;
    const A_SECOND: f64 = 8.0;

    const fn new() -> Pace {
        Pace { room: Self::AT_ONCE, at: None }
    }

    /// Takes a place in the line; how long until it is its turn.
    fn take(&mut self, now: Instant) -> Duration {
        let since = self.at.map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f64());
        self.at = Some(now);
        self.room = (self.room + since * Self::A_SECOND).min(Self::AT_ONCE) - 1.0;
        Duration::from_secs_f64((-self.room / Self::A_SECOND).max(0.0))
    }
}

async fn pace() {
    static PACE: Mutex<Pace> = Mutex::new(Pace::new());
    let wait = lock(&PACE).take(Instant::now());
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
}

/// Asks for the radio of an artist or a song. `deep`: also what is in it.
async fn ask_radio(session: &Session, seed: &str, name: Name, deep: bool) -> Result<Radio> {
    pace().await;
    let pid = spot::radio_playlist(session, &format!("spotify:{seed}")).await?;
    pace().await;
    let info = meta::playlist(session, &pid).await?;
    let about = named(&info.desc).unwrap_or("").to_string();
    let own = bare_id(seed, "artist");
    let songs = info.items.len() as u32;
    let mut near: Vec<(Name, usize)> = Vec::new();
    let mut albums: Vec<Card> = Vec::new();
    if deep {
        pace().await;
        for t in meta::tracks(session, info.items.into_iter().take(16).collect()).await {
            for a in t.artists.iter().filter(|a| a.0 != own) {
                match near.iter_mut().find(|n| n.0.0 == a.0) {
                    Some(n) => n.1 += 1,
                    None => near.push((a.clone(), 1)),
                }
            }
            let id = format!("album:{}", t.album_id);
            let new = t.artists.iter().all(|a| a.0 != own) && !albums.iter().any(|a| a.id == id);
            if new && albums.len() < 6 && !t.album_id.is_empty() {
                albums.push(Card {
                    id,
                    title: t.album.clone(),
                    subtitle: t.artist_line(),
                    img_s: t.img_s.clone(),
                    img_l: t.img_l.clone(),
                    ..Default::default()
                });
            }
        }
        // Those in the description first, then those with the most songs.
        near.sort_by_key(|(a, n)| (about.find(&a.1).unwrap_or(usize::MAX), std::cmp::Reverse(*n)));
        near.truncate(14);
    }
    let near: Vec<Name> = near.into_iter().map(|n| n.0).collect();
    let line = if about.is_empty() { with_artists(near.iter().map(|a| a.1.as_str())) } else { localized(&info.desc) };
    Ok(Radio { name: name.0, by: name.1, pid, songs, line, deep: deep && !near.is_empty(), near, albums, img: String::new(), at: util::now_secs() })
}

async fn playlist_card(session: &Session, pid: &str) -> Result<Card> {
    let info = meta::playlist(session, pid).await?;
    if pid.starts_with("37i9dQZ") && info.items.is_empty() {
        return Err(anyhow!("the list is empty"));
    }
    let mut img = local_cover(&info.cover);
    if img.is_empty() {
        let first: Vec<_> = info.items.iter().take(1).cloned().collect();
        img = meta::tracks(session, first).await.first().map(|t| t.img_l.clone()).unwrap_or_default();
    }
    let spotify = pid.starts_with("37i9dQZ");
    Ok(Card {
        id: format!("playlist:{pid}"),
        title: MIXES.iter().find(|m| m.0 == pid).map(|m| mix_name(m).to_string()).unwrap_or_else(|| local_title(pid, &info.name)),
        subtitle: format!("{}{}", lang::t("Çalma listesi", "Playlist"), if spotify { " • Spotify" } else { "" }),
        desc: localized(&info.desc),
        owner_id: if spotify { "spotify".into() } else { String::new() },
        owner_name: if spotify { "Spotify".into() } else { String::new() },
        img_s: img.clone(),
        img_l: img,
        ..Default::default()
    })
}

// ---------------------------------------------------------------- the page

impl State {
    /// What was played lately, newest first, each item once.
    fn recent_cards(&self) -> Vec<Card> {
        let mut seen: HashMap<String, (i64, Option<&Track>)> = HashMap::new();
        for (t, ctx, at) in &self.recent_tracks {
            // Songs played in this app arrive without the playlist they were played from.
            let here = || self.hd.here.iter().find(|h| h.1 <= at + 60 && at - h.1 < 6 * 3600).map(|h| h.0.clone());
            let id = ctx_card_id(ctx).or_else(here).unwrap_or_default();
            let id = if is_liked_copy(&id) { LIKED.to_string() } else { id };
            let known = id == LIKED || self.known.contains_key(&id);
            let id = if known || t.album_id.is_empty() { id } else { format!("album:{}", t.album_id) };
            let e = seen.entry(id).or_insert((*at, Some(t)));
            e.0 = e.0.max(*at);
        }
        for (id, at) in self.hd.played.iter().chain(&self.hd.here) {
            let id = if is_liked_copy(id) { LIKED.to_string() } else { id.clone() };
            let e = seen.entry(id).or_insert((*at, None));
            e.0 = e.0.max(*at);
        }
        let mut list: Vec<(String, (i64, Option<&Track>))> = seen.into_iter().collect();
        list.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
        list.into_iter()
            .filter_map(|(id, (_, t))| {
                if id == LIKED {
                    return (self.liked_total > 0).then(|| liked_card(self.liked_total));
                }
                self.known.get(&id).cloned().or_else(|| {
                    let t = t.filter(|_| id.starts_with("album:"))?;
                    Some(Card {
                        title: t.album.clone(),
                        subtitle: t.artist_line(),
                        img_s: t.img_s.clone(),
                        img_l: t.img_l.clone(),
                        id,
                        ..Default::default()
                    })
                })
            })
            .take(20)
            .collect()
    }

    /// The playlist behind a radio, once it is known.
    pub(crate) fn radio_pid(&self, uri: &str) -> Option<String> {
        let known = self.hd.radio.get(uri.strip_prefix("spotify:").unwrap_or(uri)).map(|r| r.pid.clone());
        self.radios.get(uri).cloned().or(known).filter(|p| !p.is_empty())
    }

    /// The artist or song that the radio behind a playlist was started from.
    pub(crate) fn radio_seed(&self, pid: &str) -> Option<String> {
        let opened = self.radios.iter().find(|r| r.1 == pid).map(|r| r.0.clone());
        opened.or_else(|| self.hd.radio.iter().find(|r| r.1.pid == pid).map(|r| format!("spotify:{}", r.0)))
    }

    /// The album or single on the big card beside the first row.
    fn feature(&self) -> Option<&News> {
        let ok = |n: &&News| n.episode.is_none() && !n.artist.is_empty();
        self.news.iter().filter(ok).find(|n| n.id == self.hd.rows.feature).or_else(|| self.news.iter().find(ok))
    }

    /// Who the user listens to, most first. The last days count most, so the page follows what is being
    /// played; then the top artists of four weeks and of six months, and a little who is followed.
    fn taste(&self, now: i64) -> Vec<(Name, f64)> {
        let mut lately: HashMap<&str, (&str, f64)> = HashMap::new();
        let known: HashSet<&str> = self.recent_tracks.iter().map(|r| r.0.uri.as_str()).collect();
        let here = self.played.iter().filter(|t| !known.contains(t.uri.as_str())).map(|t| (t, now));
        for (t, at) in self.recent_tracks.iter().map(|r| (&r.0, r.2)).chain(here) {
            let hours = (now - at).max(0) as f64 / 3600.0;
            let w = 2.0 * 0.5f64.powf(hours / 48.0);
            for (k, a) in t.artists.iter().take(3).enumerate().filter(|(_, a)| !a.0.is_empty()) {
                lately.entry(&a.0).or_insert((&a.1, 0.0)).1 += if k == 0 { w } else { w * 0.4 };
            }
        }
        let mut all: HashMap<&str, (&str, f64)> = HashMap::new();
        // Can weigh more than a place at the top of both lists below, but not without limit.
        for (id, (name, w)) in lately {
            all.insert(id, (name, w.min(13.0)));
        }
        for (list, most) in [(&self.hd.top, 7.0), (&self.hd.mid, 4.0)] {
            for (i, c) in list.iter().enumerate().take(24) {
                all.entry(bare_id(&c.id, "artist")).or_insert((&c.title, 0.0)).1 += most * (1.0 - i as f64 / 25.0);
            }
        }
        for c in self.artists.iter().take(50) {
            all.entry(bare_id(&c.id, "artist")).or_insert((&c.title, 0.0)).1 += 0.8;
        }
        let mut v: Vec<(Name, f64)> = all.into_iter().map(|(id, (name, w))| ((id.to_string(), name.to_string()), w)).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }

    /// Songs to start radios from: those played lately and the top ones.
    fn radio_songs(&self, now: i64) -> Vec<(&Track, f64)> {
        let mut seen = HashSet::new();
        let lately = self.recent_tracks.iter().map(|r| (&r.0, 4.0 * 0.5f64.powf((now - r.2).max(0) as f64 / 86_400.0) + 1.0));
        let top = self.top_tracks.iter().enumerate().map(|(i, t)| (t, 4.0 * (1.0 - i as f64 / 51.0)));
        lately.take(16).chain(top.take(20)).filter(|(t, _)| !t.id.is_empty() && seen.insert(t.id.as_str())).collect()
    }

    /// Artists that go with the first `leads` ones the user listens to, `each` of them.
    fn near_taste(&self, now: i64, leads: usize, each: usize) -> Vec<Name> {
        let radios = self.taste(now).into_iter().take(leads).filter_map(|(a, _)| self.hd.radio.get(&format!("artist:{}", a.0)));
        radios.flat_map(|r| r.near.iter().take(each).cloned()).collect()
    }

    fn face(&self, artist: &str) -> Option<&Card> {
        let id = |c: &&Card| bare_id(&c.id, "artist") == artist && !c.img_l.is_empty();
        self.hd.top.iter().chain(&self.hd.mid).chain(&self.artists).find(id).or_else(|| self.hd.faces.get(artist))
    }

    fn this_is(&self, artist: &str, name: &str) -> Option<Card> {
        let pid = self.hd.this_is.get(artist).filter(|p| !p.is_empty())?;
        let mut c = this_is_card(artist, name, pid);
        if let Some(img) = self.hd.radio.get(&format!("artist:{artist}")).map(|r| &r.img).filter(|i| !i.is_empty()) {
            (c.img_s, c.img_l) = (img.clone(), img.clone());
        }
        Some(c)
    }

    /// Puts the page together again from what is known. It asks for nothing, so it is done at once. A
    /// row stays as it was when there isn't enough for a new one.
    pub(crate) fn arrange(&mut self, now: i64) {
        let turn = self.hd.turn + 1;
        let user = self.user.id.clone();
        let taste = self.taste(now);
        let hour = (now + util::local_offset()).rem_euclid(86_400) / 3600;
        let shown = &self.hd.shown;
        let radio = |seed: &str| self.hd.radio.get(seed).filter(|r| r.songs > 0).map(|r| radio_card(seed, r));
        let artist_card = |id: &str| radio(&format!("artist:{id}"));

        // Stations: two artists, then a song.
        let seed = dice(&user, turn, 1);
        let pool = taste.iter().take(40).filter_map(|(a, w)| artist_card(&a.0).map(|c| (c.id.clone(), *w, c))).collect();
        let mut artists = draw(pool, 9, seed, shown, turn).into_iter();
        let lately = self.radio_songs(now);
        let others = self.hd.radio.keys().filter_map(|k| k.strip_prefix("track:"));
        let others = others.filter(|id| !lately.iter().any(|(t, _)| t.id == *id)).map(|id| (id, 1.0));
        let pool = lately.iter().map(|(t, w)| (t.id.as_str(), *w)).chain(others);
        let pool = pool.filter_map(|(id, w)| radio(&format!("track:{id}")).map(|c| (c.id.clone(), w, c))).collect();
        let mut songs = draw(pool, 5, seed, shown, turn).into_iter();
        let mut stations: Vec<Card> = Vec::new();
        for k in 0..14 {
            let next = if k % 3 == 1 { songs.next().or_else(|| artists.next()) } else { artists.next().or_else(|| songs.next()) };
            stations.extend(next);
        }

        // Mixes: those with what the user plays, and with the time of day.
        let seed = dice(&user, turn, 2);
        let mut rng = util::Rng::seeded(seed);
        let known: HashSet<&str> = {
            let lists = self.top_tracks.iter().chain(&self.old_tracks).chain(self.recent_tracks.iter().map(|r| &r.0));
            lists.map(|t| t.id.as_str()).chain(self.liked.iter().filter_map(|u| u.strip_prefix("spotify:track:"))).collect()
        };
        let liked_artists: HashSet<&str> = taste.iter().take(30).map(|a| a.0.0.as_str()).collect();
        let mut pool: Vec<(usize, &Mix)> = self
            .hd
            .mix
            .iter()
            .map(|m| {
                let hits = m.songs.iter().filter(|s| known.contains(s.as_str())).count();
                (hits + 3 * m.artists.iter().take(4).filter(|a| liked_artists.contains(a.0.as_str())).count(), m)
            })
            .collect();
        pool.sort_by_key(|(hits, m)| (std::cmp::Reverse(*hits), m.n));
        let some = pool.iter().filter(|p| p.0 > 0).count().clamp(12, 20);
        let pool = pool.into_iter().take(some).filter_map(|(hits, m)| {
            let &(pid, _, _, slug) = MIXES.get(m.n)?;
            Some((format!("playlist:{pid}"), (hits as f64 + 1.0).powf(0.7) * suits(slug, hour), m))
        });
        let mut leads: HashSet<&str> = HashSet::new();
        let mut mixes = Vec::new();
        for m in draw(pool.collect(), 12, seed, shown, turn) {
            // Another face on each cover as far as possible, and not the same one every time.
            let mut faces: Vec<&Name> = m.artists.iter().take(5).collect();
            rng.shuffle(&mut faces);
            let lead = faces.iter().copied().find(|a| !leads.contains(a.0.as_str())).or(faces.first().copied());
            leads.extend(lead.map(|l| l.0.as_str()));
            mixes.extend(mix_card(m, lead));
        }

        // Popular radios: the country's Top 50, without those that are already above if enough are left.
        let chart = self.hd.chart.iter().enumerate().filter_map(|(i, a)| {
            let c = artist_card(&a.0)?;
            Some((c.id.clone(), 3.0 - 2.0 * i as f64 / self.hd.chart.len() as f64, c))
        });
        let mut chart: Vec<(String, f64, Card)> = chart.collect();
        let above = |id: &str| stations.iter().any(|s| s.id == id);
        if chart.iter().filter(|c| !above(&c.0)).count() >= 8 {
            chart.retain(|c| !above(&c.0));
        }
        let radios = draw(chart, 12, dice(&user, turn, 3), shown, turn);

        // For fans of three artists, and who the listeners of a fourth one play.
        let seed = dice(&user, turn, 4);
        let mut rng = util::Rng::seeded(seed);
        let near = |id: &str| self.hd.radio.get(&format!("artist:{id}")).map(|r| r.near.as_slice()).unwrap_or_default();
        let mut pool: Vec<(String, f64, &Name)> = taste
            .iter()
            .take(24)
            .filter(|(a, _)| near(&a.0).iter().filter(|n| artist_card(&n.0).is_some()).count() >= 3)
            .map(|(a, w)| (format!("fans:{}", a.0), *w, a))
            .collect();
        // Their names are in the titles, so the same ones twice in a row would be noticed at once.
        let last = |id: &str| shown.get(id).is_some_and(|t| *t + 1 == turn);
        if pool.iter().filter(|p| !last(&p.0)).count() >= 4 {
            pool.retain(|p| !last(&p.0));
        }
        let leads = draw(pool, 4, seed, shown, turn);
        let pic = |id: &str| self.face(id).map(|c| c.img_s.clone()).unwrap_or_default();
        let mut fans: Vec<Shelf> = Vec::new();
        let mut fan_ids = Vec::new();
        for (k, a) in leads.into_iter().enumerate() {
            fan_ids.push(format!("fans:{}", a.0));
            let faces: Vec<Card> = near(&a.0).iter().filter_map(|n| self.face(&n.0).cloned()).take(12).collect();
            if k == 1 && faces.len() >= 6 {
                fans.push(
                    Shelf::new("listeners", a.1.clone(), faces)
                        .eyebrow(lang::t("Dinleyicileri arasında popüler:", "Popular with listeners of"))
                        .pic(&pic(&a.0)),
                );
                continue;
            }
            let mut around: Vec<&Name> = near(&a.0).iter().collect();
            rng.shuffle(&mut around);
            let mut cards: Vec<Card> = self.this_is(&a.0, &a.1).into_iter().chain(artist_card(&a.0)).collect();
            for n in around.into_iter().take(8) {
                cards.extend(artist_card(&n.0));
                cards.extend(self.this_is(&n.0, &n.1));
            }
            cards.truncate(14);
            let title = if k == 2 {
                tr!("{} ile benzer diğer müzikler", "More like {}", a.1)
            } else {
                tr!("{} hayranları için", "For fans of {}", a.1)
            };
            fans.push(Shelf::new("fans", title, cards).pic(&pic(&a.0)));
        }

        // Albums from the radios of who is played lately.
        let mut seen: HashSet<&str> = self.albums.iter().map(|a| a.id.as_str()).collect();
        let mut pool = Vec::new();
        for (a, w) in taste.iter().take(16) {
            for c in self.hd.radio.get(&format!("artist:{}", a.0)).map(|r| r.albums.as_slice()).unwrap_or_default() {
                if seen.insert(&c.id) {
                    pool.push((c.id.clone(), *w, c.clone()));
                }
            }
        }
        let based = draw(pool, 14, dice(&user, turn, 5), shown, turn);

        let seed = dice(&user, turn, 6);
        let pool = taste.iter().take(40).filter_map(|(a, w)| self.this_is(&a.0, &a.1).map(|c| (format!("best:{}", c.id), *w, c)));
        let best = draw(pool.collect(), 12, seed, shown, turn);
        let pool = taste.iter().take(24).filter_map(|(a, w)| self.face(&a.0).map(|c| (a.0.clone(), w * w, c.clone())));
        let favourites = draw(pool.collect(), 16, seed, shown, turn);

        // The big card: something new by an artist the user plays, another one each time.
        let weight = |id: &str| taste.iter().find(|a| a.0.0 == id).map_or(0.5, |a| a.1 + 1.0);
        let pool = self.news.iter().filter(|n| n.episode.is_none() && !n.artist.is_empty()).take(24).map(|n| {
            let days = (now - n.at).max(0) as f64 / 86_400.0;
            (format!("feature:{}", n.id), weight(&n.artist_id) * 0.5f64.powf(days / 30.0), n.id.clone())
        });
        let two = draw(pool.collect(), 2, dice(&user, turn, 7), shown, turn);
        let last = shown.iter().find(|s| *s.1 + 1 == turn && s.0.starts_with("feature:")).map(|s| &s.0[8..]);
        let feature = two.iter().find(|id| Some(id.as_str()) != last).or(two.first()).cloned().unwrap_or_default();

        // The app's daily mixes stay for the day.
        let day = local_day(now);
        let blends = (self.hd.blend_day != day || self.hd.blends.is_empty()).then(|| {
            let seed = dice(&user, day as u64, 8);
            let pool = taste.iter().take(16).filter(|(a, _)| !near(&a.0).is_empty());
            let pool = pool.filter_map(|(a, w)| Some((a.0.clone(), *w, (a.clone(), self.face(&a.0)?.img_l.clone()))));
            blends(&draw(pool.collect(), 9, seed, shown, turn), &liked_artists, &self.hd.radio)
        });

        let hd = &mut self.hd;
        let rows = &mut hd.rows;
        for (old, new, least) in [
            (&mut rows.stations, stations, 4),
            (&mut rows.mixes, mixes, 4),
            (&mut rows.radios, radios, 4),
            (&mut rows.based, based, 5),
            (&mut rows.best, best, 3),
            (&mut rows.artists, favourites, 4),
        ] {
            if new.len() >= least {
                *old = new;
            }
        }
        if fans.len() >= rows.fans.len().min(2) {
            rows.fans = fans;
        }
        if !feature.is_empty() {
            rows.feature = feature;
        }
        if let Some(b) = blends.filter(|b| !b.is_empty()) {
            hd.blends = b;
            hd.blend_day = day;
        }
        let cards = [&rows.stations, &rows.mixes, &rows.radios, &rows.based].into_iter().flatten().map(|c| c.id.clone());
        let best = rows.best.iter().map(|c| format!("best:{}", c.id));
        for id in cards.chain(best).chain(fan_ids).chain([format!("feature:{}", rows.feature)]) {
            hd.shown.insert(id, turn);
        }
        hd.shown.retain(|_, t| turn - *t < 4);
        hd.turn = turn;
        hd.at = now;
    }

    /// The same page once more, when there is more to fill it with.
    fn arrange_again(&mut self, now: i64) {
        let hd = &mut self.hd;
        let (turn, at) = (hd.turn, hd.at);
        hd.shown.retain(|_, t| *t != turn);
        hd.turn = turn.saturating_sub(1);
        self.arrange(now);
        // It is as old as before, so that the next one isn't put off.
        self.hd.at = at;
    }

    /// "Made for you": the lists Spotify made for the account, as far as they are known, and the app's own.
    fn made_for(&self) -> Vec<Card> {
        let hd = &self.hd;
        let mut own: Vec<(u32, Card)> = hd.own.iter().filter_map(personal).collect();
        for c in self.playlists.iter().chain(&hd.others).filter_map(personal) {
            if !own.iter().any(|x| x.1.id == c.1.id) {
                own.push(c);
            }
        }
        own.sort_by_key(|x| x.0);
        let has = |r: std::ops::RangeInclusive<u32>| own.iter().any(|x| r.contains(&x.0));
        let mut out: Vec<Card> = Vec::new();
        // Next to Spotify's own daily mixes the app's are named after their artist, and one is left out
        // when that artist already has a mix.
        let daily = has(10..=29);
        let lead = |b: &Blend| b.artists.first().map(|a| a.1.clone()).unwrap_or_default();
        for (i, b) in hd.blends.iter().enumerate() {
            let name = lead(b);
            let id = b.artists.first().map(|a| a.0.as_str()).unwrap_or_default();
            if daily && own.iter().any(|x| (10..=29).contains(&x.0) && x.1.subtitle.starts_with(&name)) {
                continue;
            }
            let title = if daily { format!("{name} Mix") } else { tr!("Günlük Mix {}", "Daily Mix {}", i + 1) };
            let line = match b.artists.len() {
                1 => tr!("{name} ve benzer sanatçılar", "{name} and similar artists"),
                _ => with_artists(b.artists.iter().map(|a| a.1.as_str())),
            };
            out.push(made_card(&format!("daily:{id}"), &title, line, &b.img));
        }
        if !has(31..=31) && !hd.top_img.is_empty() {
            out.push(made_card(
                "top",
                lang::t("Bu Aralar En Çok", "Most Played Lately"),
                lang::t("Son dört haftada en çok dinlediğin şarkılar.", "The songs you played most in the last four weeks.")
                    .into(),
                &hd.top_img,
            ));
        }
        if !has(30..=30) {
            if let Some(n) = self.feature() {
                out.push(made_card(
                    "new",
                    lang::t("Yeni Çıkanlar", "New Releases"),
                    lang::t(
                        "Sevdiğin sanatçıların son üç ayda çıkardıkları.",
                        "What artists you love released in the last three months.",
                    )
                    .into(),
                    &n.img_l,
                ));
            }
        }
        if !has(32..=32) && !hd.old_img.is_empty() {
            out.push(made_card(
                "old",
                lang::t("Eski Favoriler", "Old Favorites"),
                lang::t(
                    "Bir zamanlar çok dinleyip ara verdiğin şarkılar.",
                    "Songs you used to play a lot and haven't for a while.",
                )
                .into(),
                &hd.old_img,
            ));
        }
        own.into_iter().map(|x| x.1).chain(out).collect()
    }

    pub(crate) fn rebuild_home(&mut self) {
        let others = std::mem::take(&mut self.hd.others);
        for c in &others {
            self.known.entry(c.id.clone()).or_insert_with(|| c.clone());
        }
        self.hd.others = others;
        let recent = self.recent_cards();
        let mut shortcuts: Vec<Card> = Vec::new();
        if self.liked_total > 0 {
            shortcuts.push(liked_card(self.liked_total));
        }
        for c in recent.iter().chain(&self.playlists).chain(&self.albums) {
            if shortcuts.len() >= 8 {
                break;
            }
            if !shortcuts.iter().any(|s| s.id == c.id) {
                shortcuts.push(c.clone());
            }
        }
        let hd = &self.hd;
        let rows = &hd.rows;
        let top = if hd.top.is_empty() { &self.artists } else { &hd.top };
        let feature = self.feature().map(|n| n.id.clone()).unwrap_or_default();
        let mut fresh: Vec<Card> = self
            .news
            .iter()
            .filter(|n| n.episode.is_none() && n.id != feature)
            .take(20)
            .map(|n| Card {
                id: n.id.clone(),
                title: n.title.clone(),
                subtitle: format!("{} • {}", n.kind, n.sub),
                img_s: n.img_s.clone(),
                img_l: n.img_l.clone(),
                ..Default::default()
            })
            .collect();
        if fresh.len() < 3 {
            fresh.clear();
        }
        let or = |row: &[Card], other: &dyn Fn() -> Vec<Card>| if row.is_empty() { other() } else { row.to_vec() };
        let stations = or(&rows.stations, &|| top.iter().take(10).map(|a| artist_radio(a, "")).collect());
        let artists = or(&rows.artists, &|| hd.top.clone());
        let who = if self.user.name.is_empty() { lang::t("Senin", "You") } else { &self.user.name };
        // The first two rows have their place; the others change it from page to page, as on Spotify.
        let mut home = vec![
            Shelf::new("stations", lang::t("Tavsiye Edilen İstasyonlar", "Recommended Stations"), stations).eyebrow(lang::t(
                "Favori şarkı ve sanatçılarına dayanan kesintisiz müzik.",
                "Non-stop music based on your favorite songs and artists.",
            )),
            Shelf::new("recent", lang::t("Son çalınanlar", "Recently played"), recent),
        ];
        let mut rng = util::Rng::seeded(dice(&self.user.id, hd.turn, 9));
        let mut group = vec![
            Shelf::new("mixes", lang::t("En çok dinlediğin mix'ler", "Your top mixes"), rows.mixes.clone()),
            Shelf::new("radios", lang::t("Popüler radyolar", "Popular radio"), rows.radios.clone()),
            Shelf::new("made", tr!("{who} İçin Derlendi", "Made For {who}"), self.made_for()),
        ];
        rng.shuffle(&mut group);
        home.append(&mut group);
        group.extend(rows.fans.iter().cloned());
        group.push(Shelf::new("new", lang::t("Sana özel yeni çıkanlar", "New releases for you"), fresh));
        group.push(Shelf::new(
            "based",
            lang::t("Son dinlediklerine dayanarak", "Based on your recent listening"),
            rows.based.clone(),
        ));
        rng.shuffle(&mut group);
        home.append(&mut group);
        group.push(Shelf::new("best", lang::t("Sanatçıların en iyileri", "Best of artists"), rows.best.clone()).eyebrow(
            lang::t("Sanatçının en çok dinlenen şarkıları bir arada.", "Bringing together the top songs from an artist."),
        ));
        group.push(Shelf::new("artists", lang::t("En sevdiğin sanatçılar", "Your favorite artists"), artists));
        rng.shuffle(&mut group);
        home.append(&mut group);
        home.retain(|s| !s.cards.is_empty());
        if home.len() < 4 {
            // A new account, or no connection for the rest: what is in the library.
            for (kind, title, cards) in [
                ("playlists", lang::t("Çalma listelerin", "Your playlists"), &self.playlists),
                ("albums", lang::t("Kaydettiğin albümler", "Your saved albums"), &self.albums),
                ("followed", lang::t("Takip ettiğin sanatçılar", "Artists you follow"), &self.artists),
            ] {
                if !cards.is_empty() {
                    home.push(Shelf::new(kind, title, cards.clone()));
                }
            }
        }
        for s in &home {
            for c in &s.cards {
                // What the library says about an item is more complete; lists made for the user are
                // shown under their Turkish names.
                if s.kind == "made" || !self.known.contains_key(&c.id) {
                    self.known.insert(c.id.clone(), c.clone());
                }
            }
        }
        self.home = home;
        self.shortcuts = shortcuts;
    }

    /// The rows of the chosen chip.
    pub(crate) fn home_rows(&self, chip: &str) -> Vec<Shelf> {
        match chip {
            "podcast" => self.home_pod.clone(),
            "music" => self.home.clone(),
            _ => {
                let mut rows = self.home.clone();
                if let Some(p) = self.home_pod.first() {
                    let at = rows.iter().position(|s| s.kind == "radios").map_or(rows.len(), |i| i + 1);
                    rows.insert(at, p.clone());
                }
                rows
            }
        }
    }
}

/// Puts new rows on the page. Rows that didn't change are left alone, so one that the user has moved
/// sideways stays where it is.
/// Whether the first `seen` rows, the ones that have been on the screen, stay as they are.
fn same_start(old: &[Shelf], new: &[Shelf], seen: usize) -> bool {
    let seen = seen.min(old.len());
    new.len() >= seen && old[..seen] == new[..seen]
}

fn set_rows(u: &mut UiState, rows: Vec<Shelf>) {
    for (i, s) in rows.iter().enumerate() {
        if u.home_rows.get(i) == Some(s) {
            continue;
        }
        // The same row further down: what is in between is gone.
        while u.home_rows[i.min(u.home_rows.len())..].iter().any(|o| o == s) && u.home_rows[i] != *s {
            u.home_rows.remove(i);
            u.sections.model.remove(i);
            u.sections.lists.remove(i);
        }
        if u.home_rows.get(i) == Some(s) {
            continue;
        }
        let (row, list) = section_row(u, s);
        if u.home_rows.get(i).is_some_and(|o| o.kind == s.kind && o.title == s.title) {
            u.sections.model.set_row_data(i, row);
            u.sections.lists[i] = list;
            u.home_rows[i] = s.clone();
        } else {
            u.sections.model.insert(i, row);
            u.sections.lists.insert(i, list);
            u.home_rows.insert(i, s.clone());
        }
    }
    while u.home_rows.len() > rows.len() {
        u.home_rows.remove(rows.len());
        u.sections.model.remove(rows.len());
        u.sections.lists.remove(rows.len());
    }
}

/// The model row of a shelf and the list that keeps its covers up to date.
pub(crate) fn section_row(u: &mut UiState, s: &Shelf) -> (Section, CardList) {
    let items = card_items(u, &s.cards, IMG_L, Cut::CARD, 10);
    let model = Rc::new(VecModel::from(items));
    let row = Section {
        title: s.title.as_str().into(),
        items: ModelRc::from(model.clone()),
        eyebrow: s.eyebrow.as_str().into(),
        pic: u.image(&s.pic, IMG_S, Cut::Round, true),
        has_pic: !s.pic.is_empty(),
        pic_round: true,
    };
    (row, CardList { model, cards: s.cards.clone(), size: IMG_L, cut: Cut::CARD })
}

/// When a picture arrives for the title of a row or for the "New releases" card.
pub(crate) fn refresh_pics(u: &UiState, g: &AppState, url: &str, size: u32, pic: &mut Picture) {
    if size == IMG_S {
        for (i, _) in u.home_rows.iter().enumerate().filter(|(_, s)| s.pic == url) {
            if let Some(mut row) = u.sections.model.row_data(i) {
                row.pic = pic.get(Cut::Round);
                u.sections.model.set_row_data(i, row);
            }
        }
        if u.feature_pic == url {
            g.set_feature_pic(pic.get(Cut::Round));
        }
    } else if u.feature_cover == url {
        let mut c = g.get_feature();
        c.cover = pic.get(Cut::Plain);
        g.set_feature(c);
    }
}

impl App {
    /// Shows what came in the background. While the page is scrolled, a new row above would push away what is
    /// being looked at: then only rows further down are added, and the rest waits until the page is back at
    /// the top or opened again.
    fn refresh_home(self: &Arc<Self>, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        let seen = if g.get_view().as_str() == "home" { g.get_home_seen().max(0) as usize } else { 0 };
        if seen > 0 {
            let chip = g.get_home_chip().to_string();
            let (shortcuts, rows, feature) = {
                let st = self.st();
                (st.shortcuts.len(), st.home_rows(&chip), st.feature().is_some())
            };
            let same = with_ui(|u| {
                u.shortcuts.cards.len() == shortcuts
                    && g.get_feature_on() == feature
                    && same_start(&u.home_rows, &rows, seen)
            });
            if same == Some(false) {
                self.st().home_late = true;
                return;
            }
        }
        self.render_home(ui);
    }

    /// The home page is at its top again.
    pub(crate) fn home_top(self: &Arc<Self>, ui: &AppWindow) {
        let late = self.st().home_late;
        if late {
            self.render_home(ui);
        }
    }

    pub(crate) fn render_home(self: &Arc<Self>, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        let chip = g.get_home_chip().to_string();
        let (shortcuts, rows, feature, saved) = {
            let mut st = self.st();
            st.home_late = false;
            st.home_view = st.home_rows(&chip);
            let feature = st.feature().cloned();
            let saved = feature.as_ref().is_some_and(|n| st.albums.iter().any(|a| a.id == n.id));
            (st.shortcuts.clone(), st.home_view.clone(), feature, saved)
        };
        with_ui(|u| {
            let items = card_items(u, &shortcuts, IMG_S, Cut::Plain, usize::MAX);
            u.shortcuts.model.set_vec(items);
            u.shortcuts.cards = shortcuts;
            set_rows(u, rows);
            g.set_feature_on(feature.is_some());
            let Some(n) = feature else { return };
            let card = Card {
                id: n.id,
                title: n.title,
                subtitle: format!("{} • {}", n.kind, n.sub),
                img_s: n.img_s,
                img_l: n.img_l,
                ..Default::default()
            };
            g.set_feature(card_items(u, std::slice::from_ref(&card), IMG_L, Cut::Plain, 1).remove(0));
            g.set_feature_artist(n.artist.as_str().into());
            g.set_feature_artist_id(n.artist_id.as_str().into());
            g.set_feature_pic(u.image(&n.artist_img, IMG_S, Cut::Round, true));
            g.set_feature_saved(saved);
            u.feature_cover = card.img_l;
            u.feature_pic = n.artist_img;
        });
    }

    pub(crate) fn feature_save(self: &Arc<Self>, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        let want = !g.get_feature_saved();
        g.set_feature_saved(want);
        self.save_item(ui, g.get_feature().id.to_string(), want);
    }

    /// Rebuilds the page from what is known now and shows it.
    fn update_home(self: &Arc<Self>) {
        self.st().rebuild_home();
        self.ui_do(|app, ui| app.refresh_home(ui));
    }

    /// After "What's new" has been fetched.
    pub(crate) fn news_on_home(self: &Arc<Self>) {
        self.update_home();
    }

    pub(crate) async fn load_home(self: &Arc<Self>) {
        let Some(api) = self.api() else { return };
        let now = util::now_secs();
        {
            let saved: HomeData = read_json("home.json");
            let mut st = self.st();
            if !saved.user.is_empty() && saved.user == st.user.id {
                st.hd = saved.current();
            }
            st.hd.version = VERSION;
            st.hd.lang = lang::code().into();
            st.hd.user = st.user.id.clone();
            // The app starts with a new page, made from what was collected the last time.
            if st.hd.turn > 0 && now - st.hd.at >= OPEN_GAP {
                st.arrange(now);
            }
        }
        self.update_home();
        {
            let st = self.st();
            log(format!("home: page {}, {} radios known", st.hd.turn, st.hd.radio.len()));
        }
        self.load_tops(&api).await;
        self.update_home();
        let app = self.clone();
        self.rt.spawn(async move {
            tokio::join!(app.fill_home(), async {
                app.load_podcast_home().await;
                app.load_news().await;
            });
            app.st().home_checked = util::now_secs();
            app.watch_home().await;
        });
    }

    /// The user's top artists and songs.
    async fn load_tops(self: &Arc<Self>, api: &Arc<Api>) {
        let (ta, tm, tt, tl) = tokio::join!(
            api.top_artists("short_term"),
            api.top_artists("medium_term"),
            api.top_tracks("short_term", 50),
            api.top_tracks("long_term", 50)
        );
        let mut guard = self.st();
        let st = &mut *guard;
        if ta.is_ok() && tt.is_ok() {
            st.hd.top_at = util::now_secs();
        }
        match ta {
            Ok(v) => st.hd.top = v,
            Err(e) => log(format!("could not get top artists: {e:#}")),
        }
        match tm {
            Ok(v) => st.hd.mid = v,
            Err(e) => log(format!("could not get the top artists of six months: {e:#}")),
        }
        match tt {
            Ok(v) => st.top_tracks = v,
            Err(e) => log(format!("could not get top tracks: {e:#}")),
        }
        match tl {
            Ok(v) => {
                let now: HashSet<&str> = st.top_tracks.iter().map(|t| t.id.as_str()).collect();
                st.old_tracks = v.into_iter().filter(|t| !now.contains(t.id.as_str())).collect();
            }
            Err(e) => log(format!("could not get the year's top tracks: {e:#}")),
        }
        let first = |v: &[Track], n: usize| if v.len() < n { String::new() } else { v[0].img_l.clone() };
        st.hd.top_img = first(&st.top_tracks, 5);
        st.hd.old_img = first(&st.old_tracks, 5);
    }

    /// When the home page is opened: a new page if the last one is no longer new, then what was played
    /// meanwhile and more to choose from the next time.
    pub(crate) fn home_opened(self: &Arc<Self>, ui: &AppWindow) {
        let now = util::now_secs();
        if self.api().is_none() {
            return;
        }
        let (new, look) = {
            let mut st = self.st();
            // 0: the page is still being loaded for the first time.
            if st.home_checked == 0 {
                return;
            }
            let new = st.hd.turn > 0 && now - st.hd.at >= OPEN_GAP;
            if new {
                st.arrange(now);
                st.rebuild_home();
            }
            let look = now - st.home_checked >= 120;
            if look {
                st.home_checked = now;
            }
            (new, look)
        };
        if new {
            log(format!("home: page {}", self.st().hd.turn));
            self.render_home(ui);
        }
        if look {
            let app = self.clone();
            self.rt.spawn(async move {
                app.read_recent().await;
                app.look_around().await;
            });
        }
    }

    /// For the debug hook: the next page now, whatever the age of this one.
    pub(crate) fn next_page(self: &Arc<Self>, ui: &AppWindow) {
        {
            let mut st = self.st();
            st.arrange(util::now_secs());
            st.rebuild_home();
        }
        self.refresh_home(ui);
    }

    async fn read_recent(self: &Arc<Self>) {
        let Some(api) = self.api() else { return };
        match api.recently_played().await {
            Ok(v) => self.st().recent_tracks = v,
            Err(e) => log(format!("could not get recently played: {e:#}")),
        }
    }

    async fn look_around(self: &Arc<Self>) {
        self.fill_home().await;
        self.load_news().await;
        let old = {
            let mut st = self.st();
            let old = !st.pod_loaded || util::now_secs() - st.pod_at >= TOP_TTL;
            st.pod_loaded &= !old;
            old
        };
        if old {
            self.load_podcast_home().await;
        }
    }

    /// While the app stays open the page is renewed as well, but not under the user's hands.
    async fn watch_home(self: &Arc<Self>) {
        static RUN: AtomicU64 = AtomicU64::new(0);
        let run = RUN.fetch_add(1, Ordering::Relaxed) + 1;
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            // Signed out, or signed in again: that has its own watch.
            if RUN.load(Ordering::Relaxed) != run || self.api().is_none() {
                return;
            }
            let now = util::now_secs();
            let (old, seen) = {
                let st = self.st();
                (now - st.hd.at >= IDLE_GAP, matches!(st.history.get(st.hist_pos), Some(Nav::Home)))
            };
            if !old || (seen && now - TOUCHED.load(Ordering::Relaxed) < 60) {
                continue;
            }
            self.read_recent().await;
            {
                let mut st = self.st();
                st.home_checked = now;
                st.arrange(now);
                log(format!("home: page {} (the app was left open)", st.hd.turn));
            }
            self.update_home();
            self.look_around().await;
        }
    }

    /// Remembers what is started here, for "Recently played" and the order of the library.
    pub(crate) fn note_context(self: &Arc<Self>, id: &str) {
        if !["playlist:", "album:", "artist:", "show:", "mix:"].iter().any(|k| id.starts_with(k)) && id != LIKED {
            return;
        }
        let now = util::now_secs();
        {
            let mut st = self.st();
            st.recents.insert(id.to_string(), now);
            st.hd.here.retain(|h| h.0 != id);
            st.hd.here.insert(0, (id.to_string(), now));
            st.hd.here.truncate(40);
            // The next pages may show other lists, and "Recently played" must still know this one.
            let library = [&st.playlists, &st.albums, &st.artists, &st.shows].into_iter().flatten().any(|c| c.id == id);
            let card = st.known.get(id).filter(|c| !library && !c.title.is_empty()).cloned();
            if let Some(card) = card {
                st.hd.others.retain(|o| o.id != id);
                st.hd.others.insert(0, card);
                st.hd.others.truncate(80);
            }
            if st.hd.user.is_empty() {
                return;
            }
        }
        self.save_home();
        self.ui_do(|app, ui| {
            app.st().rebuild_home();
            app.refresh_home(ui);
            app.render_library(ui);
        });
    }

    fn save_home(&self) {
        let hd = self.st().hd.clone();
        write_json("home.json", &hd);
    }

    /// What needs the Spotify session.
    async fn fill_home(self: &Arc<Self>) {
        let Some(session) = self.wait_session(Duration::from_secs(60)).await else {
            log("home: no session, only the basic rows are shown");
            return;
        };
        self.find_played(&session).await;
        self.save_home();
        if std::mem::replace(&mut self.st().home_busy, true) {
            return;
        }
        self.gather(&session).await;
        self.st().home_busy = false;
        self.save_home();
    }

    /// Collects what the next pages can be made of. A page that is still missing rows is filled up while
    /// this runs; after that it stays as it is until it is opened again.
    async fn gather(self: &Arc<Self>, session: &Session) {
        let now = util::now_secs();
        let (bare, old) = {
            let st = self.st();
            let r = &st.hd.rows;
            let bare = st.hd.turn == 0 || [&r.stations, &r.mixes, &r.radios].iter().any(|r| r.is_empty()) || r.fans.is_empty();
            (bare, now - st.hd.top_at >= TOP_TTL)
        };
        if let (true, Some(api)) = (old, self.api()) {
            self.load_tops(&api).await;
        }
        let page = || {
            if bare {
                let mut st = self.st();
                if st.hd.turn == 0 { st.arrange(now) } else { st.arrange_again(now) }
                drop(st);
                self.update_home();
            }
        };
        let (first, rest) = {
            let st = self.st();
            let artists = st.taste(now).into_iter().take(36).enumerate();
            let mut artists: Vec<Seed> = artists.map(|(i, (a, _))| (format!("artist:{}", a.0), (a.1, String::new()), i < 16)).collect();
            let songs = st.radio_songs(now).into_iter().take(24);
            let mut songs: Vec<Seed> =
                songs.map(|(t, _)| (format!("track:{}", t.id), (t.title.clone(), t.artist_line()), false)).collect();
            let more_songs = songs.split_off(songs.len().min(10));
            let mut rest = artists.split_off(artists.len().min(20));
            rest.extend(more_songs);
            artists.append(&mut songs);
            (artists, rest)
        };
        // The rows at the top first.
        self.ask_radios(session, first, 30).await;
        page();
        self.ask_mixes(session).await;
        page();
        self.ask_chart(session).await;
        page();
        tokio::join!(self.ask_radios(session, rest, 30), self.ask_faces(session), self.ask_lists(session));
        page();
        // Those near the artists, for the rows of their fans.
        let seeds: Vec<Seed> = {
            let st = self.st();
            let near = st.near_taste(now, 14, 8).into_iter();
            near.map(|a| (format!("artist:{}", a.0), (a.1, String::new()), false)).collect()
        };
        self.ask_radios(session, seeds, 60).await;
        self.ask_faces(session).await;
        page();
        let st = self.st();
        let radios = st.hd.radio.values().filter(|r| r.songs > 0).count();
        let lists = st.hd.this_is.values().filter(|p| !p.is_empty()).count();
        log(format!(
            "home: {radios} radios, {} mixes, {} artists in the Top 50, {lists} This Is lists to choose from ({} s)",
            st.hd.mix.len(),
            st.hd.chart.len(),
            util::now_secs() - now
        ));
    }

    /// Playlists, albums and artists played lately, on any device, and the lists Spotify made for the account.
    async fn find_played(self: &Arc<Self>, session: &Session) {
        match spot::played_contexts(session).await {
            Ok(v) => {
                let v: Vec<(String, i64)> = v.into_iter().filter_map(|(u, at)| Some((ctx_card_id(&u)?, at))).collect();
                log(format!("home: {} recently played items", v.len()));
                let mut st = self.st();
                for (id, at) in &v {
                    let e = st.recents.entry(id.clone()).or_insert(*at);
                    *e = (*e).max(*at);
                }
                st.hd.played = v;
            }
            Err(e) => log(format!("home: could not get the recently played items: {e:#}")),
        }
        let mut library = spot::library_uris(session).await.unwrap_or_else(|e| {
            log(format!("home: could not get the library list: {e:#}"));
            Vec::new()
        });
        library.retain(|u| u.starts_with("spotify:playlist:37i9dQZF1E") || u.starts_with("spotify:playlist:37i9dQZEVX"));
        let want: Vec<String> = {
            let st = self.st();
            let mut seen = HashSet::new();
            let songs = st.recent_tracks.iter().filter_map(|r| ctx_card_id(&r.1));
            let ids = st.hd.played.iter().take(30).map(|p| p.0.clone()).chain(songs).chain(library.iter().filter_map(|u| ctx_card_id(u)));
            ids.filter(|id| ["playlist:", "album:", "artist:"].iter().any(|k| id.starts_with(k)) && !is_liked_copy(id))
                .filter(|id| !st.known.contains_key(id) && seen.insert(id.clone())).take(30).collect()
        };
        let found = each(want, 6, |id| {
            let session = session.clone();
            async move {
                let r = match id.split_once(':') {
                    Some(("playlist", pid)) => playlist_card(&session, pid).await,
                    Some(("album", a)) => meta::album_card(&session, a).await,
                    Some(("artist", a)) => meta::artist_card(&session, a).await,
                    _ => Err(anyhow!("not shown on the home page")),
                };
                (id, r)
            }
        })
        .await;
        let mut cards = Vec::new();
        for (id, r) in found {
            match r {
                Ok(c) if !c.title.is_empty() => cards.push(c),
                Ok(_) => {}
                Err(e) => log(format!("home: {id}: {e:#}")),
            }
        }
        // The daylist has one address for everyone, too; its name changes through the day.
        match playlist_card(session, DAYLIST).await {
            Ok(c) if !c.title.is_empty() => cards.push(c),
            Ok(_) => {}
            Err(e) => log(format!("home: no daylist: {e:#}")),
        }
        {
            let mut st = self.st();
            for c in &cards {
                // Kept as it came; `personal` gives it its place and name when the row is built.
                if personal(c).is_some() {
                    st.hd.own.retain(|o| o.id != c.id);
                    st.hd.own.push(c.clone());
                }
            }
            st.hd.others.retain(|o| !cards.iter().any(|c| c.id == o.id));
            st.hd.others.splice(0..0, cards);
            st.hd.others.truncate(80);
        }
        self.update_home();
        self.ui_do(|app, ui| app.render_library(ui));
    }

    /// Asks for the radios that aren't known yet, `most` at a time. The ones without songs are kept as
    /// such, so that they aren't shown.
    async fn ask_radios(self: &Arc<Self>, session: &Session, seeds: Vec<Seed>, most: usize) {
        let now = util::now_secs();
        let want: Vec<Seed> = {
            let st = self.st();
            let mut seen = HashSet::new();
            let old = |s: &Seed| match st.hd.radio.get(&s.0) {
                Some(r) => now - r.at >= RADIO_TTL || (s.2 && !r.deep && r.songs > 0),
                None => true,
            };
            seeds.into_iter().filter(|s| old(s) && seen.insert(s.0.clone())).take(most).collect()
        };
        if want.is_empty() {
            return;
        }
        let total = want.len();
        let list = each(want, 6, |(seed, name, deep)| {
            let session = session.clone();
            async move {
                let r = ask_radio(&session, &seed, name.clone(), deep).await;
                (seed, name, r)
            }
        })
        .await;
        let good = list.iter().filter(|x| x.2.is_ok()).count();
        let mut st = self.st();
        let (mut empty, mut error) = (0, String::new());
        for (seed, name, r) in list {
            match r {
                Ok(r) => {
                    empty += (r.songs == 0) as usize;
                    st.hd.radio.insert(seed, r);
                }
                Err(e) => {
                    error = format!(", the last error: {e:#}");
                    // Asked for again in half a day if Spotify has none for it, in half an hour if something
                    // went wrong. With no answer at all it was the connection.
                    let again = match meta::trouble(&e) {
                        Trouble::None => Some(43_200),
                        Trouble::Later if good > 0 => Some(1_800),
                        _ => None,
                    };
                    if let Some(again) = again {
                        let at = now - RADIO_TTL + again;
                        let none = Radio { name: name.0, by: name.1, at, ..Default::default() };
                        st.hd.radio.entry(seed).and_modify(|r| r.at = at).or_insert(none);
                    }
                }
            }
        }
        log(format!("home: {good} of {total} new radios, {empty} of them empty{error}"));
        if st.hd.radio.len() > 400 {
            let mut ages: Vec<i64> = st.hd.radio.values().map(|r| r.at).collect();
            ages.sort_unstable();
            let limit = ages[ages.len() - 300];
            st.hd.radio.retain(|_, r| r.at >= limit);
        }
    }

    /// Spotify's mixes: what is in them for this user.
    async fn ask_mixes(self: &Arc<Self>, session: &Session) {
        let now = util::now_secs();
        {
            let st = self.st();
            if !st.hd.mix.is_empty() && now - st.hd.mix_at < MIX_TTL {
                return;
            }
        }
        let lists = each((0..MIXES.len()).collect(), 6, |i| {
            let session = session.clone();
            async move {
                pace().await;
                (i, meta::playlist(&session, MIXES[i].0).await)
            }
        })
        .await;
        let known: HashSet<String> = {
            let st = self.st();
            let recent = st.recent_tracks.iter().map(|r| &r.0);
            let liked = st.liked.iter().filter_map(|u| u.strip_prefix("spotify:track:").map(String::from));
            st.top_tracks.iter().chain(&st.old_tracks).chain(recent).map(|t| t.id.clone()).chain(liked).collect()
        };
        let mut found = Vec::new();
        let (mut failed, mut error) = (0, String::new());
        for (i, r) in lists {
            match r {
                Ok(p) if p.items.len() >= 10 => {
                    let ids: Vec<String> = p.items.iter().filter_map(|t| t.0.to_id().ok()).collect();
                    let hits = ids.iter().filter(|t| known.contains(*t)).count();
                    found.push((hits, i, p.desc, p.items, ids));
                }
                Ok(_) => {}
                Err(e) => {
                    failed += 1;
                    error = format!(", {failed} failed, the last one ({}): {e:#}", MIXES[i].2);
                }
            }
        }
        found.sort_by_key(|f| (std::cmp::Reverse(f.0), f.1));
        log(format!("home: {} of {} mixes, first {:?}{error}", found.len(), MIXES.len(), found.first().map(|f| MIXES[f.1].2)));
        found.truncate(20);
        let top: Vec<Name> = {
            let st = self.st();
            st.hd.top.iter().map(|a| (bare_id(&a.id, "artist").to_string(), a.title.clone())).collect()
        };
        let mixes: Vec<Mix> = each(found, 3, |(_, n, desc, items, songs)| {
            let (session, top) = (session.clone(), top.clone());
            async move {
                pace().await;
                let tracks = meta::tracks(&session, items.into_iter().take(10).collect()).await;
                let mut seen = HashSet::new();
                let mut artists: Vec<Name> = tracks.iter().flat_map(|t| &t.artists).filter(|a| seen.insert(a.0.clone())).cloned().collect();
                // Spotify's description names the artists the mix is about.
                let about = named(&desc).unwrap_or("").to_string();
                let mut line = with_artists(artists.iter().map(|a| a.1.as_str()));
                if !about.is_empty() {
                    artists.extend(top.into_iter().filter(|a| seen.insert(a.0.clone())));
                    artists.sort_by_key(|a| about.find(&a.1).unwrap_or(usize::MAX));
                    line = localized(&desc);
                }
                artists.truncate(8);
                Mix { n, line, artists, songs, img: String::new() }
            }
        })
        .await;
        let mixes: Vec<Mix> = mixes.into_iter().filter(|m| !m.artists.is_empty()).collect();
        if !mixes.is_empty() {
            let mut st = self.st();
            // With many missing they are asked for again soon, and the ones that were known stay till then.
            let many = failed > MIXES.len() / 4;
            st.hd.mix_at = if many { now - MIX_TTL + 900 } else { now };
            if !many || mixes.len() >= st.hd.mix.len() {
                st.hd.mix = mixes;
            }
        }
    }

    /// The artists of the country's Top 50 and their radios.
    async fn ask_chart(self: &Arc<Self>, session: &Session) {
        let now = util::now_secs();
        let country = session.country();
        let old = {
            let st = self.st();
            st.hd.chart.is_empty() || now - st.hd.chart_at >= MIX_TTL
        };
        if old {
            let chart = CHARTS.iter().find(|c| c.0 == country).unwrap_or(&CHARTS[0]).1;
            pace().await;
            match meta::playlist(session, chart).await {
                Ok(p) => {
                    let total = p.items.len();
                    let songs = meta::tracks(session, p.items).await;
                    let mut seen = HashSet::new();
                    let firsts = songs.iter().filter_map(|t| t.artists.first().cloned());
                    let artists: Vec<Name> = firsts.filter(|a| seen.insert(a.0.clone())).collect();
                    log(format!("home: {} artists in the Top 50 ({country}), {} of {total} songs", artists.len(), songs.len()));
                    // Only a whole one is kept; half of it would be used for half a day.
                    if !artists.is_empty() && songs.len() * 10 >= total * 8 {
                        let mut st = self.st();
                        st.hd.chart = artists;
                        st.hd.chart_at = now;
                    }
                }
                Err(e) => log(format!("home: could not get the Top 50 ({country}): {e:#}")),
            }
        }
        let chart = self.st().hd.chart.clone();
        let seeds = chart.into_iter().map(|a| (format!("artist:{}", a.0), (a.1, String::new()), false)).collect();
        self.ask_radios(session, seeds, 60).await;
    }

    /// Which of the artists have a "This Is" list.
    async fn ask_lists(self: &Arc<Self>, session: &Session) {
        let now = util::now_secs();
        let want: Vec<Name> = {
            let st = self.st();
            let artists = st.taste(now).into_iter().take(30).map(|a| a.0).chain(st.near_taste(now, 10, 6));
            let mut seen = HashSet::new();
            artists.filter(|a| !st.hd.this_is.contains_key(&a.0) && seen.insert(a.0.clone())).take(50).collect()
        };
        let found = each(want, 6, |(id, name)| {
            let session = session.clone();
            async move {
                let mut sure = true;
                for pid in this_is_ids(&id) {
                    pace().await;
                    match meta::playlist(&session, &pid).await {
                        Ok(p) if !p.items.is_empty() && fold(&p.name) == fold(&format!("this is {name}")) => return Some((id, pid)),
                        Ok(_) => {}
                        Err(e) => sure &= meta::trouble(&e) == Trouble::None,
                    }
                }
                // "" is kept as "has none"; an answer that didn't come isn't one.
                sure.then(|| (id, String::new()))
            }
        })
        .await;
        self.st().hd.this_is.extend(found.into_iter().flatten());
    }

    /// Pictures of the artists that aren't among the user's top ones.
    async fn ask_faces(self: &Arc<Self>, session: &Session) {
        let now = util::now_secs();
        let want: Vec<String> = {
            let st = self.st();
            let artists = st.taste(now).into_iter().take(24).map(|a| a.0).chain(st.near_taste(now, 10, 12));
            let mut seen = HashSet::new();
            artists.filter(|a| st.face(&a.0).is_none() && seen.insert(a.0.clone())).take(80).map(|a| a.0).collect()
        };
        if want.is_empty() {
            return;
        }
        let found = meta::artist_cards(session, &want).await;
        let mut st = self.st();
        if st.hd.faces.len() > 300 {
            st.hd.faces.clear();
        }
        st.hd.faces.extend(found.into_iter().filter(|c| !c.1.img_l.is_empty()));
    }

    // ------------------------------------------------------------ the app's own lists

    /// The songs of a list the app makes (`mix:top`, `mix:old`, `mix:new`, `mix:daily:<artist>`).
    pub(crate) async fn fetch_made(self: &Arc<Self>, api: &Arc<Api>, id: &str) -> Result<()> {
        let card = {
            let st = self.st();
            st.made_for()
                .into_iter()
                .find(|c| c.id == id)
                .or_else(|| st.known.get(id).cloned())
                .context(lang::t("liste bulunamadı", "the playlist wasn't found"))?
        };
        let tracks = match id.strip_prefix("mix:").unwrap_or("") {
            "top" => {
                let list = self.st().top_tracks.clone();
                if list.is_empty() { api.top_tracks("short_term", 50).await? } else { list }
            }
            "old" => {
                let list = self.st().old_tracks.clone();
                if list.is_empty() { api.top_tracks("long_term", 50).await? } else { list }
            }
            "new" => self.new_songs(api).await,
            daily => {
                let lead = daily.strip_prefix("daily:").context(lang::t("bilinmeyen liste", "unknown playlist"))?;
                let blend = self.st().hd.blends.iter().find(|b| b.artists.first().is_some_and(|a| a.0 == lead)).cloned();
                // One of an earlier day.
                let blend = blend.unwrap_or_else(|| Blend { artists: vec![(lead.to_string(), String::new())], img: card.img_l.clone() });
                self.blend_songs(&blend).await?
            }
        };
        if tracks.is_empty() {
            return Err(anyhow!(lang::t("bu liste için şarkı bulunamadı", "no songs were found for this playlist")));
        }
        self.put_read(made_page(&card, tracks));
        self.spawn_check_liked(id);
        Ok(())
    }

    /// One or two songs from each new release, newest first.
    async fn new_songs(self: &Arc<Self>, api: &Arc<Api>) -> Vec<Track> {
        let albums: Vec<String> = {
            let st = self.st();
            let news = st.news.iter().filter(|n| n.episode.is_none());
            news.filter_map(|n| n.id.strip_prefix("album:").map(String::from)).take(25).collect()
        };
        each(albums, 4, |a| {
            let api = api.clone();
            async move {
                match api.album(&a).await {
                    Ok(info) => info.tracks.into_iter().take(2).collect::<Vec<_>>(),
                    Err(e) => {
                        log(format!("could not get a new release: {e:#}"));
                        Vec::new()
                    }
                }
            }
        })
        .await
        .concat()
    }

    /// A daily mix: songs from the radios of its artists and the user's own favourites by them, in an
    /// order that changes once a day.
    async fn blend_songs(self: &Arc<Self>, b: &Blend) -> Result<Vec<Track>> {
        let session = self
            .wait_session(Duration::from_secs(25))
            .await
            .context(lang::t("Spotify oturumu hazır değil", "the Spotify session isn't ready"))?;
        let ids: HashSet<&str> = b.artists.iter().map(|a| a.0.as_str()).collect();
        let mine: Vec<Track> = {
            let st = self.st();
            let mut seen = HashSet::new();
            let recent = st.recent_tracks.iter().map(|r| &r.0);
            let all = st.top_tracks.iter().chain(&st.old_tracks).chain(recent);
            all.filter(|t| t.artists.iter().any(|a| ids.contains(a.0.as_str())) && seen.insert(t.uri.clone())).take(12).cloned().collect()
        };
        let radios = each(b.artists.iter().take(3).map(|a| a.0.clone()).collect(), 3, |a| {
            let session = session.clone();
            async move {
                let pid = spot::radio_playlist(&session, &format!("spotify:artist:{a}")).await?;
                Ok::<_, anyhow::Error>(meta::playlist(&session, &pid).await?.items)
            }
        })
        .await;
        let lead = b.artists.first().map(|a| a.0.clone()).unwrap_or_default();
        let mut rng = util::Rng::seeded(dice(&lead, local_day(util::now_secs()) as u64, 10));
        let mut seen: HashSet<String> = mine.iter().map(|t| t.uri.clone()).collect();
        let mut pool = Vec::new();
        for r in radios {
            match r {
                Ok(mut items) => {
                    rng.shuffle(&mut items);
                    items.retain(|i| i.0.to_uri().is_ok_and(|u| seen.insert(u)));
                    pool.extend(items.into_iter().take(16));
                }
                Err(e) => log(format!("daily mix: no radio: {e:#}")),
            }
        }
        if pool.is_empty() {
            let (uris, _) = spot::autoplay(&session, &format!("spotify:artist:{lead}"), &[]).await?;
            pool = uris.iter().filter_map(|u| Some((SpotifyUri::from_uri(u).ok()?, 0))).collect();
        }
        let mut tracks = meta::tracks(&session, pool).await;
        for t in &mut tracks {
            t.added = 0;
        }
        tracks.extend(mine);
        if tracks.is_empty() {
            return Err(anyhow!(lang::t("bu karışım için şarkı bulunamadı", "no songs were found for this mix")));
        }
        rng.shuffle(&mut tracks);
        tracks.truncate(50);
        Ok(tracks)
    }
}

/// The page of a list the app makes; it says so, because it isn't one of Spotify's.
pub(crate) fn made_page(card: &Card, tracks: Vec<Track>) -> PageData {
    PageData {
        id: card.id.clone(),
        label: lang::t("Senin için derlendi", "Made for you").into(),
        title: card.title.clone(),
        desc: tr!(
            "{} Bu listeyi spotify-rs dinlediklerinden hazırladı.",
            "{} spotify-rs made this playlist from what you listen to.",
            sentence(&card.subtitle)
        ),
        cover: card.img_l.clone(),
        total: tracks.len() as u32,
        tracks,
        has_album: true,
        has_cover: true,
        ready: true,
        ..Default::default()
    }
}

fn sentence(s: &str) -> String {
    if s.is_empty() || s.ends_with('.') { s.to_string() } else { format!("{s}.") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn artist(id: &str, name: &str) -> Card {
        Card { id: format!("artist:{id}"), title: name.into(), ..Default::default() }
    }

    #[test]
    fn what_is_on_the_screen_stays() {
        let row = |t: &str| Shelf::new("mixes", t, vec![artist("1", t)]);
        let old = [row("a"), row("b"), row("c")];
        // More below is fine, something new above or in between is not.
        assert!(same_start(&old, &[row("a"), row("b"), row("c"), row("d")], 9));
        assert!(same_start(&old, &[row("a"), row("b"), row("x")], 2));
        assert!(!same_start(&old, &[row("x"), row("a"), row("b"), row("c")], 1));
        assert!(!same_start(&old, &[row("a")], 2));
        assert!(same_start(&[], &[row("a")], 3));
    }

    #[test]
    fn in_english() {
        lang::set(true);
        assert_eq!(localized("With Bryson Tiller, DJ Khaled and more"), "With Bryson Tiller, DJ Khaled and more");
        assert_eq!(with_artists(["A", "B"]), "With A, B and more");
        assert_eq!(local_title("37i9dQZF1E4abc", "Drake Radio"), "Drake Radio");
        assert!(cover("repeat/or").ends_with("/repeat/or/en"));
        let weekly =
            Card { id: "playlist:37i9dQZEVXcxxxxxxxxxxx".into(), title: "Haftalık Keşif".into(), ..Default::default() };
        assert_eq!(personal(&weekly).unwrap().1.title, "Discover Weekly");
        let mut c = Card { subtitle: "Albüm • Drake".into(), ..Default::default() };
        relabel(&mut c);
        assert_eq!(c.subtitle, "Album • Drake");
        lang::set(false);
        relabel(&mut c);
        assert_eq!(c.subtitle, "Albüm • Drake");
        assert_eq!(relabeled("Drake • 2024"), "Drake • 2024");
    }

    #[test]
    fn a_page_in_the_other_language_is_made_again() {
        let radio = Radio {
            songs: 50,
            near: vec![("1".into(), "A".into()), ("2".into(), "B".into())],
            line: "A, B ve daha fazlası ile".into(),
            ..Default::default()
        };
        let hd = HomeData {
            version: VERSION,
            turn: 9,
            own: vec![Card::default()],
            radio: [("artist:x".into(), radio)].into(),
            ..Default::default()
        };
        // A file from before there was a choice is Turkish.
        assert_eq!(hd.clone().current().own.len(), 1);
        lang::set(true);
        let new = hd.current();
        assert_eq!((new.turn, new.own.len()), (9, 0));
        assert_eq!(new.radio["artist:x"].line, "With A, B and more");
    }

    #[test]
    fn this_is_addresses() {
        assert_eq!(this_is_ids("3TVXtAsR1Inumwj472S9r4")[0], "37i9dQZF1DZ06evO2h63Cw"); // Drake
        assert_eq!(this_is_ids("1dfeR4HaWDbWqFHLkxsg1d")[0], "37i9dQZF1DZ06evO0ENBD2"); // Queen
        assert_eq!(this_is_ids("4tZwfgrHOc3mvqYlEYSvVi")[0], "37i9dQZF1DZ06evO2CNgSk"); // Daft Punk
        assert!(this_is_ids("bad").is_empty());
    }

    #[test]
    fn descriptions() {
        assert_eq!(localized("Drake, Travis Scott, 21 Savage and more"), "Drake, Travis Scott, 21 Savage ve daha fazlası ile");
        assert_eq!(localized("Your weekly mixtape."), "Your weekly mixtape.");
        assert_eq!(localized("With Bryson Tiller, DJ Khaled and more"), "Bryson Tiller, DJ Khaled ve daha fazlası ile");
        assert_eq!(with_artists(["A", "", "B", "C", "D"]), "A, B, C ve daha fazlası ile");
    }

    #[test]
    fn lists_made_by_spotify_are_turned_into_turkish() {
        assert_eq!(local_title("37i9dQZF1E4abc", "Drake Radio"), "Drake Radyosu");
        assert_eq!(local_title("5abc", "Drake Radio"), "Drake Radio");
        let en = format!("{COVERS}/radio-mobile/artist/3TVXtAsR1Inumwj472S9r4/en");
        assert_eq!(local_cover(&en), cover("radio/artist/3TVXtAsR1Inumwj472S9r4"));
        assert_eq!(local_cover(&format!("{COVERS}/wrapped26-x/yts-mobile/${{lang}}")), cover("wrapped26-x/yts"));
        assert_eq!(local_cover("https://i.scdn.co/image/ab67/en"), "https://i.scdn.co/image/ab67/en");
    }

    /// An account that knows plenty: 40 artists with their radios, every third song radio empty.
    fn account() -> State {
        let now = util::now_secs();
        let mut st = State::default();
        st.user.id = "u".into();
        let face = |i: usize| Card { img_s: "s".into(), img_l: "l".into(), ..artist(&format!("a{i}"), &format!("A{i}")) };
        st.hd.top = (0..20).map(face).collect();
        st.hd.mid = (10..30).map(face).collect();
        let name = |i: usize| (format!("a{}", i % 60), format!("A{}", i % 60));
        for i in 0..60 {
            let albums = (0..4).map(|k| Card { id: format!("album:{i}-{k}"), ..Default::default() }).collect();
            let near = (1..9).map(|k| name(i + k)).collect();
            let r = Radio { name: name(i).1, pid: format!("p{i}"), songs: 50, deep: true, near, albums, ..Default::default() };
            st.hd.radio.insert(format!("artist:a{i}"), r);
            st.hd.this_is.insert(format!("a{i}"), if i % 2 == 0 { format!("t{i}") } else { String::new() });
        }
        for i in 0..30u32 {
            let t = Track { id: format!("s{i}"), uri: format!("spotify:track:s{i}"), title: format!("S{i}"), ..Default::default() };
            let songs = if i % 3 == 0 { 0 } else { 50 };
            st.hd.radio.insert(format!("track:s{i}"), Radio { name: t.title.clone(), pid: format!("q{i}"), songs, ..Default::default() });
            st.top_tracks.push(t);
        }
        st.hd.mix = (0..20).map(|n| Mix { n, artists: (n..n + 5).map(name).collect(), songs: vec![format!("s{n}")], ..Default::default() }).collect();
        st.hd.chart = (30..60).map(name).collect();
        st.news = (0..12)
            .map(|k| News { id: format!("album:n{k}"), artist: name(k).1, artist_id: name(k).0, at: now - k as i64 * 86_400, ..Default::default() })
            .collect();
        st
    }

    fn ids(cards: &[Card]) -> HashSet<String> {
        cards.iter().map(|c| c.id.clone()).collect()
    }

    #[test]
    fn every_page_is_another_one() {
        let mut st = account();
        let now = util::now_secs();
        let mut pages: Vec<Rows> = Vec::new();
        let mut orders = HashSet::new();
        for k in 0..8 {
            st.arrange(now + k * OPEN_GAP);
            st.rebuild_home();
            assert_eq!(st.home[0].kind, "stations");
            orders.insert(st.home.iter().map(|s| s.kind.clone()).collect::<Vec<_>>());
            pages.push(st.hd.rows.clone());
        }
        for p in pages.windows(2) {
            // There are only 20 mixes for a row of 12, so more of them stay.
            for (row, most, a, b) in [
                ("stations", 60, &p[0].stations, &p[1].stations),
                ("mixes", 85, &p[0].mixes, &p[1].mixes),
                ("radios", 60, &p[0].radios, &p[1].radios),
                ("based", 60, &p[0].based, &p[1].based),
            ] {
                let same = ids(a).intersection(&ids(b)).count();
                assert!(same * 100 <= a.len() * most, "{row}: {same} of {} stayed", a.len());
                assert_eq!(ids(b).len(), b.len(), "{row}: a card is there twice");
            }
            assert_ne!(p[0].feature, p[1].feature);
            let titles = |p: &Rows| p.fans.iter().map(|s| s.title.clone()).collect::<HashSet<_>>();
            assert_eq!(p[0].fans.len(), 4);
            assert!(titles(&p[0]).is_disjoint(&titles(&p[1])));
        }
        assert!(orders.len() >= 4, "the rows keep their order");
        assert_eq!(st.hd.turn, 8);
    }

    #[test]
    fn a_page_stays_the_same_until_the_next_one() {
        let mut st = account();
        let now = util::now_secs();
        st.arrange(now);
        let first = st.hd.rows.clone();
        st.arrange_again(now);
        assert_eq!((&st.hd.rows, st.hd.turn), (&first, 1));
        // More to choose from moves only a few cards.
        for i in 60..64 {
            let r = Radio { name: format!("A{i}"), songs: 50, ..Default::default() };
            st.hd.radio.insert(format!("artist:a{i}"), r);
            st.hd.chart.push((format!("a{i}"), format!("A{i}")));
        }
        st.arrange_again(now);
        assert!(ids(&first.radios).intersection(&ids(&st.hd.rows.radios)).count() >= 8);
    }

    #[test]
    fn radios_without_songs_are_never_shown() {
        let mut st = account();
        let now = util::now_secs();
        for k in 0..20 {
            st.arrange(now + k);
            let fans = st.hd.rows.fans.iter().flat_map(|s| &s.cards);
            for c in st.hd.rows.stations.iter().chain(&st.hd.rows.radios).chain(fans) {
                if let Some(seed) = c.id.strip_prefix("radio:") {
                    assert!(st.hd.radio[seed].songs > 0, "{seed} is empty");
                }
            }
        }
        assert_eq!(st.radio_pid("spotify:artist:a1").as_deref(), Some("p1"));
        assert_eq!(st.radio_seed("p1").as_deref(), Some("spotify:artist:a1"));
    }

    #[test]
    fn popular_radios_stay_when_they_are_stations_too() {
        let mut st = account();
        // The user listens to the same few artists as the country.
        st.hd.radio.retain(|k, _| ["artist:a0", "artist:a1", "artist:a2", "artist:a3", "artist:a4"].contains(&k.as_str()));
        st.hd.chart = (0..5).map(|i| (format!("a{i}"), format!("A{i}"))).collect();
        st.arrange(util::now_secs());
        assert_eq!((st.hd.rows.stations.len(), st.hd.rows.radios.len()), (5, 5));
    }

    #[test]
    fn the_page_follows_what_is_played() {
        let mut st = account();
        let now = util::now_secs();
        // First the one that leads both lists of the top artists together.
        assert_eq!(st.taste(now)[0].0.0, "a10");
        for k in 0..12 {
            let t = Track { uri: format!("spotify:track:n{k}"), artists: vec![("a45".into(), "A45".into())], ..Default::default() };
            st.recent_tracks.push((t, String::new(), now - k * 240));
        }
        assert_eq!(st.taste(now)[0].0.0, "a45");
        // A week later it no longer leads.
        assert_ne!(st.taste(now + 7 * 86_400)[0].0.0, "a45");
    }

    #[test]
    fn old_pages_are_read_again() {
        let mut st = State::default();
        let page = |id: &str, n: usize| PageData { id: id.into(), ready: true, tracks: vec![Track::default(); n], ..Default::default() };
        for (id, n, age, fresh) in [
            ("playlist:37i9dQZF1E4x", 50, 60, true),
            ("playlist:37i9dQZF1E4x", 50, 3600, false),
            ("playlist:37i9dQZF1E4x", 0, 60, false),
            ("playlist:5abc", 50, 3600, true),
            ("album:5abc", 10, 86_400, true),
            ("artist:5abc", 10, 3600, true),
            ("artist:5abc", 0, 3600, false),
        ] {
            st.put_page(page(id, n));
            st.pages.get_mut(id).unwrap().at -= age;
            assert_eq!(st.page_fresh(id), fresh, "{id} with {n} songs after {age} s");
        }
        // The list that is playing is also the queue, unless it came empty.
        let id = "playlist:37i9dQZF1E4x";
        st.ctx_id = id.into();
        for (n, fresh) in [(50, true), (0, false)] {
            st.put_page(page(id, n));
            st.pages.get_mut(id).unwrap().at -= 3600;
            assert_eq!(st.page_fresh(id), fresh);
        }
    }

    /// A list, still being read if `busy`, with the songs of these numbers.
    fn list(songs: std::ops::Range<usize>, busy: bool) -> PageData {
        let tracks = songs.map(|i| Track { uri: format!("spotify:track:{i}"), ..Default::default() }).collect();
        PageData { id: "playlist:p".into(), ready: true, busy, tracks, ..Default::default() }
    }

    #[test]
    fn old_songs_stay_until_the_new_ones_are_there() {
        let id = "playlist:p";
        let mut st = State::default();
        let first = |st: &State| (st.pages[id].tracks.len(), st.pages[id].tracks[0].uri.clone());
        assert_eq!(st.store_page(list(0..50, false)), None);
        st.pages.get_mut(id).unwrap().recs = vec![Track::default()];
        st.pages.get_mut(id).unwrap().at -= 9000;
        assert!(!st.page_fresh(id));

        // Read again, in parts: nothing changes on the screen until the last one.
        assert_eq!(st.store_page(list(0..0, true)), Some(false));
        let seq = st.page_seq;
        assert!(st.page_fresh(id), "asked for twice at the same time");
        st.being_read(id, seq).unwrap().tracks = list(100..130, false).tracks;
        assert_eq!(first(&st), (50, "spotify:track:0".into()));
        assert!(st.finish_page(id, seq, true));
        assert_eq!(first(&st), (30, "spotify:track:100".into()));
        assert_eq!((st.pages[id].recs.len(), st.pages[id].busy), (1, false));

        // Nothing came, or not all of it: the old songs stay, and it is tried again in a minute.
        for (n, good) in [(0, true), (10, false)] {
            st.store_page(list(0..n, true));
            let seq = st.page_seq;
            assert!(!st.finish_page(id, seq, good));
            assert_eq!(first(&st), (30, "spotify:track:100".into()));
            assert!(st.page_fresh(id));
            st.pages.get_mut(id).unwrap().at -= 61;
            assert!(!st.page_fresh(id));
        }

        // The same songs again are no reason to draw the rows again.
        assert_eq!(st.store_page(list(100..130, false)), Some(false));
        assert_eq!(st.store_page(list(100..131, false)), Some(true));
    }

    #[test]
    fn a_new_name_outlasts_the_reading_from_before_it() {
        let id = "playlist:p";
        let mut st = State::default();
        st.store_page(list(0..50, false));
        st.store_page(PageData { title: "Old".into(), public: Some(true), ..list(20..60, true) });
        let seq = st.page_seq;
        st.pages.get_mut(id).unwrap().edit(|p| {
            p.title = "New".into();
            p.public = Some(false);
        });
        assert!(st.finish_page(id, seq, true));
        let p = &st.pages[id];
        assert_eq!((p.title.as_str(), p.public, p.tracks.len()), ("New", Some(false), 40));
    }

    #[test]
    fn a_reading_from_before_a_change_is_dropped() {
        let id = "playlist:p";
        let mut st = State::default();
        st.store_page(list(0..50, false));
        st.store_page(list(0..0, true));
        let seq = st.page_seq;
        // A song is removed here meanwhile.
        let p = st.pages.get_mut(id).unwrap();
        p.tracks.remove(0);
        p.next = None;
        assert!(st.being_read(id, seq).is_none());
        assert!(!st.finish_page(id, seq, true));
        assert_eq!(st.pages[id].tracks.len(), 49);
        // The page was thrown away and is read anew; the older reading has nothing to add to it.
        st.pages.remove(id);
        st.store_page(list(0..0, true));
        assert!(st.being_read(id, seq).is_none());
        assert!(st.being_read(id, st.page_seq).is_some());
        // Started while it was being read: its songs are the queue now.
        let seq = st.page_seq;
        st.being_read(id, seq).unwrap().tracks = list(0..5, false).tracks;
        st.finish_page(id, seq, true);
        st.store_page(list(20..30, true));
        st.ctx_id = id.into();
        let seq = st.page_seq;
        assert!(!st.finish_page(id, seq, true));
        assert_eq!(st.pages[id].tracks.len(), 5);
    }

    #[test]
    fn what_was_played_is_still_known_on_other_pages() {
        let mut st = account();
        let now = util::now_secs();
        let id = "playlist:37i9dQZF1EQmix";
        let t = Track { uri: "spotify:track:n".into(), album_id: "x".into(), ..Default::default() };
        st.recent_tracks.push((t, String::new(), now));
        st.hd.here.push((id.into(), now - 60));
        // As `note_context` keeps it.
        st.hd.others.push(Card { id: id.into(), title: "Rock Mix".into(), ..Default::default() });
        st.arrange(now);
        st.rebuild_home();
        assert_eq!(st.recent_cards().first().map(|c| c.title.as_str()), Some("Rock Mix"));
    }

    #[test]
    fn an_older_file_keeps_what_was_played() {
        let old = HomeData {
            version: 2,
            here: vec![("mix:daily:2".into(), 5), ("album:1".into(), 4)],
            top: vec![artist("a1", "A1")],
            turn: 9,
            at: 7,
            shown: HashMap::from([("radio:artist:1".into(), 9)]),
            ..Default::default()
        };
        let new = old.current();
        // The next page is number 10, not the first one again, and it is due at once.
        assert_eq!((new.turn, new.at, new.shown.len()), (9, 0, 1));
        assert_eq!((new.here, new.top.len()), (vec![("album:1".to_string(), 4)], 0));
        let same = HomeData { version: VERSION, turn: 9, ..Default::default() }.current();
        assert_eq!(same.turn, 9);
    }

    #[test]
    fn answers_that_never_came_are_asked_for_again() {
        let mut v3 = HomeData { version: 3, here: vec![("mix:daily:a1".into(), 5)], ..Default::default() };
        let near = |n: usize| (0..n).map(|i| (format!("n{i}"), String::new())).collect();
        for (seed, songs, n) in [("artist:1", 50, 8), ("artist:2", 0, 0), ("artist:3", 50, 2)] {
            v3.radio.insert(seed.into(), Radio { songs, deep: true, near: near(n), ..Default::default() });
        }
        v3.this_is = HashMap::from([("1".into(), "p1".into()), ("2".into(), String::new())]);
        v3.chart = vec![("1".into(), "A".into())];
        let new = v3.current();
        assert_eq!(new.here.len(), 1);
        assert_eq!((new.radio.len(), new.radio["artist:1"].deep, new.radio["artist:3"].deep), (2, true, false));
        assert_eq!((new.this_is.len(), new.chart.len()), (1, 0));
    }

    /// librespot refuses everything above 300 requests in 30 seconds. What the home page asks for must
    /// stay well below that, so that a list opened meanwhile gets its songs.
    #[test]
    fn collecting_leaves_room_for_the_user() {
        let (mut pace, start) = (Pace::new(), Instant::now());
        // 1000 requests, 6 of them at a time, each answered after 50 ms.
        let mut lanes = [Duration::ZERO; 6];
        let mut sent: Vec<f64> = Vec::new();
        for _ in 0..1000 {
            lanes.sort_unstable();
            let at = lanes[0] + pace.take(start + lanes[0]);
            sent.push(at.as_secs_f64());
            lanes[0] = at + Duration::from_millis(50);
        }
        let (mut room, mut last, mut least): (f64, f64, f64) = (300.0, 0.0, 300.0);
        for at in &sent {
            room = (room + (at - last) * 10.0).min(300.0) - 1.0;
            (last, least) = (*at, least.min(room));
        }
        assert!(least >= 150.0, "only {least} requests were left");
        assert!(last < 130.0, "1000 requests took {last} s");
    }

    #[test]
    fn blends_group_related_artists() {
        let name = |id: &str, n: &str| (id.to_string(), n.to_string());
        let leads: Vec<(Name, String)> = [("1", "A"), ("2", "B"), ("3", "C")].map(|(i, n)| (name(i, n), String::new())).into();
        let mut radios = Radios::new();
        radios.insert("artist:1".into(), Radio { near: vec![name("9", "X"), name("3", "C")], ..Default::default() });
        let b = blends(&leads, &HashSet::from(["1", "2", "3"]), &radios);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].artists.iter().map(|a| a.1.as_str()).collect::<Vec<_>>(), ["A", "C", "X"]);
        assert_eq!(b[1].artists[0].1, "B");
    }

    #[test]
    fn personal_lists_are_recognized() {
        let list = |id: &str, title: &str| Card { id: format!("playlist:{id}"), title: title.into(), ..Default::default() };
        assert_eq!(personal(&list("37i9dQZF1E3xxxxxxxxxxx", "Daily Mix 2")).unwrap().0, 12);
        assert_eq!(personal(&list("37i9dQZEVXcxxxxxxxxxxx", "Discover Weekly")).unwrap().1.title, "Haftalık Keşif");
        assert!(personal(&list("37i9dQZEVXbIVYVBNw9D5K", "Top 50 - Turkey")).is_none());
        assert!(personal(&list("5abcdefghijklmnopqrstu", "Daily Mix 1")).is_none());
    }
}
