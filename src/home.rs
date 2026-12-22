//! The home page, with the rows of Spotify's own: the newest release beside recommended stations,
//! mixes, recently played, popular radios, "for fans of", "made for" and "This Is" lists.
//!
//! The Web API gives apps none of these, so they are put together here: the mixes are Spotify's own
//! playlists (one address for everyone, the songs chosen for whoever is signed in), radios are asked
//! for when they are opened, and popular radios come from the country's Top 50. Lists that Spotify
//! makes for one account are shown when they are found in the library or among what was played;
//! otherwise the app makes its own from the user's top songs and artists.

use super::*;
use crate::extras::{News, read_json, write_json};
use librespot_core::SpotifyId;
use serde::{Deserialize, Serialize};
use util::fold;

/// How long the fetched rows are used before they are fetched again.
const REFRESH: i64 = 6 * 3600;
/// Raised when what is kept in `home.json` changes its meaning; older files are fetched again.
const VERSION: u32 = 2;
/// Covers with the name drawn on them, as Spotify shows for radios, mixes and "This Is".
const COVERS: &str = "https://pickasso.spotifycdn.com/image/ab67c0de0000deef/dt/v1/img";
const DAYLIST: &str = "37i9dQZF1EP6YuccBxUcC1";

/// Mixes: playlist, name, cover.
#[rustfmt::skip]
const MIXES: [(&str, &str, &str); 36] = [
    ("37i9dQZF1EQnqst5TRi17F", "Hip Hop Mix", "hip_hop"),
    ("37i9dQZF1EQncLwOalG3K7", "Pop Mix", "pop"),
    ("37i9dQZF1EQnsJ0xmvpihE", "2020'ler Mix", "twenty_twenties"),
    ("37i9dQZF1EQf8jR7EqSXV3", "Türkçe Pop Mix", "turkish_pop"),
    ("37i9dQZF1EQpj7X7UK8OOF", "Rock Mix", "rock"),
    ("37i9dQZF1EQmmtmV04TRee", "Trap Mix", "trap"),
    ("37i9dQZF1EVHGWrwldPRtj", "Sakin Mix", "chill"),
    ("37i9dQZF1EQqedj0y9Uwvu", "2010'lar Mix", "twenty_tens"),
    ("37i9dQZF1EVvSIodzFd4uc", "Hype Mix", "hype"),
    ("37i9dQZF1EVKuMoAJjoTIw", "Hüzünlü Mix", "moody"),
    ("37i9dQZF1EVJSvZp5AOML2", "Mutlu Mix", "happy"),
    ("37i9dQZF1EQqkOPvHGajmW", "Indie Mix", "indie"),
    ("37i9dQZF1EQoqCH7BwIYb7", "R&B Mix", "r_and_b"),
    ("37i9dQZF1EQp9BVPsNVof1", "Dans ve Elektronik Mix", "dance_electronic"),
    ("37i9dQZF1EQn4jwNIohw50", "2000'ler Mix", "two_thousands"),
    ("37i9dQZF1EQn2GRFTFMl2A", "90'lar Mix", "nineties"),
    ("37i9dQZF1EVGJJ3r00UGAt", "Aşk Mix", "romantic"),
    ("37i9dQZF1EQpVk0LPJ2K4p", "Alternative Rock Mix", "alternative_rock"),
    ("37i9dQZF1EQktZkFAk3RH0", "Indie Pop Mix", "indie_pop"),
    ("37i9dQZF1EVJHK7Q1TBABQ", "Hareketli Mix", "upbeat"),
    ("37i9dQZF1EVCqfmnWEJPpr", "Ayrılık Mix'i", "heartbreak"),
    ("37i9dQZF1EVKn0sT4lGi4r", "Nostalji Mix", "nostalgia"),
    ("37i9dQZF1EQqZlCxLOykhS", "80'ler Mix", "eighties"),
    ("37i9dQZF1EQqFPe2ux3rbj", "Afrobeats Mix", "afrobeats"),
    ("37i9dQZF1EQpgT26jgbgRI", "Metal Mix", "metal"),
    ("37i9dQZF1EQsy6LHe81bnY", "Synthpop Mix", "synthpop"),
    ("37i9dQZF1EVCu9jtlIEnHS", "Öfkeli Mix", "angry"),
    ("37i9dQZF1EQqA6klNdJvwx", "Caz Mix", "jazz"),
    ("37i9dQZF1EQhdJKq8utHvQ", "Şarkıcı-Besteci Mix", "singer_songwriter"),
    ("37i9dQZF1EVHSXhJvOIrqV", "Odaklanma Mix'i", "focus"),
    ("37i9dQZF1EQn1VBR3CMMWb", "Klasik Mix", "classical"),
    ("37i9dQZF1EQpesGsmIyqcW", "K-Pop Mix", "k_pop"),
    ("37i9dQZF1EQmPV0vrce2QZ", "Country Mix", "country"),
    ("37i9dQZF1EQpVaHRDcozEz", "70'ler Mix", "seventies"),
    ("37i9dQZF1EQoHemmkbENDL", "60'lar Mix", "sixties"),
    ("37i9dQZF1EQqMLgxRRiCOd", "50'ler Mix", "fifties"),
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

/// What the home page is built from. Kept in `home.json`, so the page is there at once on the next start.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct HomeData {
    pub version: u32,
    /// Whose page it is, and when the rows were last fetched.
    pub user: String,
    pub at: i64,
    /// The user's top artists of the last four weeks.
    pub top: Vec<Card>,
    pub stations: Vec<Card>,
    pub mixes: Vec<Card>,
    pub radios: Vec<Card>,
    pub fans: Vec<Shelf>,
    pub best: Vec<Card>,
    pub blends: Vec<Blend>,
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

// ---------------------------------------------------------------- pure helpers

fn cover(path: &str) -> String {
    format!("{COVERS}/{path}/tr")
}

/// "A, B, C ve daha fazlası ile", as under Spotify's radios and mixes.
fn with_artists<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.into_iter().filter(|n| !n.is_empty()).take(3).collect();
    if names.is_empty() { String::new() } else { format!("{} ve daha fazlası ile", names.join(", ")) }
}

/// The artists in a description of Spotify's ("With A, B, C and more", "A, B, C and more").
fn named(desc: &str) -> Option<&str> {
    let d = desc.trim().trim_end_matches('.').strip_suffix("and more")?.trim_end();
    Some(d.strip_prefix("With ").unwrap_or(d)).filter(|d| !d.is_empty())
}

/// The descriptions of the lists Spotify makes arrive in English.
pub(crate) fn localized(desc: &str) -> String {
    if let Some(names) = named(desc) {
        return format!("{names} ve daha fazlası ile");
    }
    let d = desc.trim();
    if d.starts_with("Your shortcut to hidden gems") {
        return "Gizli kalmış şarkılara ve gelecekteki favorilerine kısayol. Her pazartesi yenilenir.".into();
    }
    match d {
        "The songs you played most this year." => "Bu yıl en çok dinlediğin şarkılar.".into(),
        "Spotify presents: your most-played, now playing." => "Bütün zamanlarda en çok dinlediğin şarkılar.".into(),
        _ => d.to_string(),
    }
}

/// Lists made for one account also have English names.
fn local_title(id: &str, title: &str) -> String {
    if !id.starts_with("37i9dQZ") {
        return title.to_string();
    }
    if let Some(year) = title.strip_prefix("Your Top Songs ") {
        return format!("En Çok Dinlediğin Şarkılar {year}");
    }
    match title {
        "Discover Weekly" => "Haftalık Keşif".into(),
        "Release Radar" => "Yeni Müzik Radarı".into(),
        "On Repeat" => "Tekrar Tekrar".into(),
        "Repeat Rewind" => "Çalmaya Doyamadıkların".into(),
        "Your All-Time Top Songs" => "Tüm Zamanların Favorileri".into(),
        _ => match title.strip_suffix(" Radio") {
            Some(t) if id.starts_with("37i9dQZF1E") => format!("{t} Radyosu"),
            _ => title.to_string(),
        },
    }
}

/// Covers arrive in English and, for phones, without the text on them.
fn local_cover(url: &str) -> String {
    let Some(path) = url.strip_prefix(COVERS) else { return url.to_string() };
    let path = path.replace("/radio-mobile/", "/radio/").replace("/dw/mobile/", "/dw/cover/").replace("/yts-mobile/", "/yts/");
    let path = path.strip_suffix("/en").or_else(|| path.strip_suffix("/${lang}")).map(|p| format!("{p}/tr")).unwrap_or(path);
    format!("{COVERS}{path}")
}

/// Spotify also has the liked songs as a playlist of its own.
fn is_liked_copy(id: &str) -> bool {
    id.starts_with("playlist:37i9dQZF1F5")
}

fn bare_id<'a>(id: &'a str, kind: &str) -> &'a str {
    id.strip_prefix(kind).and_then(|r| r.strip_prefix(':')).unwrap_or(id)
}

/// What the home page needs to know about a radio: the line below its card, and the artists in it
/// (only for the user's top artists).
#[derive(Clone, Debug, Default)]
struct Radio {
    line: String,
    near: Vec<Name>,
}
/// By seed: "artist:ID" or "track:ID".
type Radios = HashMap<String, Radio>;

/// The radio of an artist. Its name is on the cover; in demo mode the cover is drawn from the picture.
pub(crate) fn artist_radio(a: &Card, line: &str) -> Card {
    let id = bare_id(&a.id, "artist");
    let drawn = a.img_l.starts_with("demo:");
    let img = if drawn { a.img_l.clone() } else { cover(&format!("radio/artist/{id}")) };
    Card {
        id: format!("radio:artist:{id}"),
        title: if drawn { a.title.clone() } else { format!("{} Radyosu", a.title) },
        subtitle: if line.is_empty() { format!("{} ve benzer sanatçılar", a.title) } else { line.into() },
        img_s: img.clone(),
        img_l: img,
        art: drawn as u8,
        bare: true,
        ..Default::default()
    }
}

fn track_radio(t: &Track, line: &str) -> Card {
    let img = cover(&format!("radio/track/{}", t.id));
    Card {
        id: format!("radio:track:{}", t.id),
        title: format!("{} Radyosu", t.title),
        subtitle: if line.is_empty() { with_artists(t.artists.iter().map(|a| a.1.as_str())) } else { line.into() },
        img_s: img.clone(),
        img_l: img,
        bare: true,
        ..Default::default()
    }
}

/// "Recommended stations": radios of the top artists, with those of a few top songs in between.
fn stations(top: &[Card], songs: &[Track], radios: &Radios) -> Vec<Card> {
    let line = |seed: String| radios.get(&seed).map(|r| r.line.as_str()).unwrap_or("");
    let mut songs = songs.iter().filter(|t| !t.id.is_empty()).step_by(3);
    let mut out = Vec::new();
    for (i, a) in top.iter().take(9).enumerate() {
        out.push(artist_radio(a, line(a.id.clone())));
        if i % 2 == 0 {
            if let Some(t) = songs.next() {
                out.push(track_radio(t, line(format!("track:{}", t.id))));
            }
        }
    }
    out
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
        subtitle: "En önemli parçaların hepsi tek çalma listesinde.".into(),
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
        return year.parse::<u32>().ok().map(|y| (3000 - y.min(2999), card(&format!("En Çok Dinlediğin Şarkılar {y}"), None)));
    }
    Some(match name.as_str() {
        "discover weekly" | "haftalik kesif" => (1, card("Haftalık Keşif", Some("dw/cover"))),
        "release radar" | "yeni muzik radari" => (30, card("Yeni Müzik Radarı", None)),
        "on repeat" | "tekrar tekrar" => (31, card("Tekrar Tekrar", Some("repeat/or"))),
        "repeat rewind" | "calmaya doyamadiklarin" => (32, card("Çalmaya Doyamadıkların", Some("repeat/rr"))),
        _ => return None,
    })
}

/// Up to six groups of the top artists that go together, for the app's daily mixes.
fn blends(top: &[Card], radios: &Radios) -> Vec<Blend> {
    let mut used: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    for a in top {
        let id = bare_id(&a.id, "artist");
        if out.len() == 6 {
            break;
        }
        if !used.insert(id) {
            continue;
        }
        let near = radios.get(&a.id).map(|r| r.near.as_slice()).unwrap_or_default();
        let mut artists = vec![(id.to_string(), a.title.clone())];
        // First the related ones the user also plays a lot, then the others.
        for b in top {
            let bid = bare_id(&b.id, "artist");
            if artists.len() < 3 && near.iter().any(|r| r.0 == bid) && used.insert(bid) {
                artists.push((bid.to_string(), b.title.clone()));
            }
        }
        for r in near {
            if artists.len() < 4 && !artists.iter().any(|x| x.0 == r.0) && !top.iter().any(|t| bare_id(&t.id, "artist") == r.0) {
                artists.push(r.clone());
            }
        }
        out.push(Blend { artists, img: a.img_l.clone() });
    }
    out
}

/// The best mixes for the user: those with most of the songs they already play.
fn rank_mixes(lists: &[(usize, Vec<String>)], known: &HashSet<String>) -> Vec<usize> {
    let mut v: Vec<(usize, usize)> =
        lists.iter().filter(|l| l.1.len() >= 10).map(|(i, ids)| (ids.iter().filter(|t| known.contains(*t)).count(), *i)).collect();
    v.sort_by_key(|&(hits, i)| (std::cmp::Reverse(hits), i));
    v.into_iter().map(|x| x.1).take(12).collect()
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

/// Radios of the seeds, each with the artists of its first songs (0: only its description).
async fn radios_of(session: &Session, seeds: Vec<(String, usize)>) -> Radios {
    let want = seeds.len();
    let list = each(seeds, 6, |(seed, songs)| {
        let session = session.clone();
        async move {
            let r = radio(&session, &seed, songs).await;
            (seed, r)
        }
    })
    .await;
    let mut out = Radios::new();
    for (seed, r) in list {
        match r {
            Ok(r) => {
                out.insert(seed, r);
            }
            Err(e) => log(format!("home: radio of {seed}: {e:#}")),
        }
    }
    let lines = out.values().filter(|r| !r.line.is_empty()).count();
    log(format!("home: {} of {want} radios, {lines} with a description", out.len()));
    out
}

async fn radio(session: &Session, seed: &str, songs: usize) -> Result<Radio> {
    let pid = spot::radio_playlist(session, &format!("spotify:{seed}")).await?;
    let info = meta::playlist(session, &pid).await?;
    let about = named(&info.desc).unwrap_or("").to_string();
    let own = bare_id(seed, "artist");
    let mut near: Vec<(Name, usize)> = Vec::new();
    if songs > 0 {
        for t in meta::tracks(session, info.items.into_iter().take(songs).collect()).await {
            for a in t.artists.iter().filter(|a| a.0 != own) {
                match near.iter_mut().find(|n| n.0.0 == a.0) {
                    Some(n) => n.1 += 1,
                    None => near.push((a.clone(), 1)),
                }
            }
        }
        // Those in the description first, then those with the most songs.
        near.sort_by_key(|(a, n)| (about.find(&a.1).unwrap_or(usize::MAX), std::cmp::Reverse(*n)));
    }
    let near: Vec<Name> = near.into_iter().map(|n| n.0).collect();
    let line = if about.is_empty() { with_artists(near.iter().map(|a| a.1.as_str())) } else { localized(&info.desc) };
    Ok(Radio { line, near })
}

async fn playlist_card(session: &Session, pid: &str) -> Result<Card> {
    let info = meta::playlist(session, pid).await?;
    let mut img = local_cover(&info.cover);
    if img.is_empty() {
        let first: Vec<_> = info.items.iter().take(1).cloned().collect();
        img = meta::tracks(session, first).await.first().map(|t| t.img_l.clone()).unwrap_or_default();
    }
    let spotify = pid.starts_with("37i9dQZ");
    Ok(Card {
        id: format!("playlist:{pid}"),
        title: local_title(pid, &info.name),
        subtitle: if spotify { "Çalma listesi • Spotify".into() } else { "Çalma listesi".into() },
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

    /// The newest album or single for the big card beside the first row.
    fn feature(&self) -> Option<&News> {
        self.news.iter().find(|n| n.episode.is_none() && !n.artist.is_empty())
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
            if daily && own.iter().any(|x| (10..=29).contains(&x.0) && x.1.subtitle.starts_with(&name)) {
                continue;
            }
            let title = if daily { format!("{name} Mix") } else { format!("Günlük Mix {}", i + 1) };
            let line = match b.artists.len() {
                1 => format!("{name} ve benzer sanatçılar"),
                _ => with_artists(b.artists.iter().map(|a| a.1.as_str())),
            };
            out.push(made_card(&format!("daily:{i}"), &title, line, &b.img));
        }
        if !has(31..=31) && !hd.top_img.is_empty() {
            out.push(made_card("top", "Bu Aralar En Çok", "Son dört haftada en çok dinlediğin şarkılar.".into(), &hd.top_img));
        }
        if !has(30..=30) {
            if let Some(n) = self.feature() {
                out.push(made_card("new", "Yeni Çıkanlar", "Sevdiğin sanatçıların son üç ayda çıkardıkları.".into(), &n.img_l));
            }
        }
        if !has(32..=32) && !hd.old_img.is_empty() {
            out.push(made_card("old", "Eski Favoriler", "Bir zamanlar çok dinleyip ara verdiğin şarkılar.".into(), &hd.old_img));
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
        let top = if hd.top.is_empty() { &self.artists } else { &hd.top };
        let fresh: Vec<Card> = self
            .news
            .iter()
            .filter(|n| n.episode.is_none())
            .skip(1)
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
        let stations = if hd.stations.is_empty() {
            top.iter().take(10).map(|a| artist_radio(a, "")).collect()
        } else {
            hd.stations.clone()
        };
        let mut home = vec![
            Shelf::new("stations", "Tavsiye Edilen İstasyonlar", stations)
                .eyebrow("Favori şarkı ve sanatçılarına dayanan kesintisiz müzik."),
            Shelf::new("mixes", "En çok dinlediğin mix'ler", hd.mixes.clone()),
            Shelf::new("recent", "Son çalınanlar", recent),
            Shelf::new("radios", "Popüler radyolar", hd.radios.clone()),
            Shelf::new("new", "Sana özel yeni çıkanlar", if fresh.len() < 3 { Vec::new() } else { fresh }),
        ];
        home.extend(hd.fans.iter().cloned());
        let who = if self.user.name.is_empty() { "Senin" } else { &self.user.name };
        home.push(Shelf::new("made", format!("{who} İçin Derlendi"), self.made_for()));
        home.push(
            Shelf::new("best", "Sanatçıların en iyileri", hd.best.clone())
                .eyebrow("Sanatçının en çok dinlenen şarkıları bir arada."),
        );
        home.push(Shelf::new("artists", "En sevdiğin sanatçılar", hd.top.clone()));
        home.retain(|s| !s.cards.is_empty());
        if home.len() < 4 {
            // A new account, or no connection for the rest: what is in the library.
            for (kind, title, cards) in [
                ("playlists", "Çalma listelerin", &self.playlists),
                ("albums", "Kaydettiğin albümler", &self.albums),
                ("followed", "Takip ettiğin sanatçılar", &self.artists),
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
    let items = card_items(u, &s.cards, IMG_L, 10);
    let model = Rc::new(VecModel::from(items));
    let row = Section {
        title: s.title.as_str().into(),
        items: ModelRc::from(model.clone()),
        eyebrow: s.eyebrow.as_str().into(),
        pic: u.image(&s.pic, IMG_S, true),
        has_pic: !s.pic.is_empty(),
        pic_round: true,
    };
    (row, CardList { model, cards: s.cards.clone(), size: IMG_L })
}

/// When a picture arrives for the title of a row or for the "New releases" card.
pub(crate) fn refresh_pics(u: &UiState, g: &AppState, url: &str, size: u32, image: &Image) {
    if size == IMG_S {
        for (i, _) in u.home_rows.iter().enumerate().filter(|(_, s)| s.pic == url) {
            if let Some(mut row) = u.sections.model.row_data(i) {
                row.pic = image.clone();
                u.sections.model.set_row_data(i, row);
            }
        }
        if u.feature_pic == url {
            g.set_feature_pic(image.clone());
        }
    } else if u.feature_cover == url {
        let mut c = g.get_feature();
        c.cover = image.clone();
        g.set_feature(c);
    }
}

impl App {
    pub(crate) fn render_home(self: &Arc<Self>, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        let chip = g.get_home_chip().to_string();
        let (shortcuts, rows, feature, saved) = {
            let mut st = self.st();
            st.home_view = st.home_rows(&chip);
            let feature = st.feature().cloned();
            let saved = feature.as_ref().is_some_and(|n| st.albums.iter().any(|a| a.id == n.id));
            (st.shortcuts.clone(), st.home_view.clone(), feature, saved)
        };
        with_ui(|u| {
            let items = card_items(u, &shortcuts, IMG_S, usize::MAX);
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
            g.set_feature(card_items(u, std::slice::from_ref(&card), IMG_L, 1).remove(0));
            g.set_feature_artist(n.artist.as_str().into());
            g.set_feature_artist_id(n.artist_id.as_str().into());
            g.set_feature_pic(u.image(&n.artist_img, IMG_S, true));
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
        self.ui_do(|app, ui| app.render_home(ui));
    }

    /// After "What's new" has been fetched.
    pub(crate) fn news_on_home(self: &Arc<Self>) {
        self.update_home();
    }

    pub(crate) async fn load_home(self: &Arc<Self>) {
        let Some(api) = self.api() else { return };
        {
            let saved: HomeData = read_json("home.json");
            let mut st = self.st();
            if !saved.user.is_empty() && saved.user == st.user.id && saved.version == VERSION {
                st.hd = saved;
            }
            st.hd.version = VERSION;
            st.hd.user = st.user.id.clone();
        }
        self.update_home();
        let (ta, tt, tl) =
            tokio::join!(api.top_artists("short_term"), api.top_tracks("short_term", 50), api.top_tracks("long_term", 50));
        {
            let mut guard = self.st();
            let st = &mut *guard;
            match ta {
                Ok(v) => st.hd.top = v,
                Err(e) => log(format!("could not get top artists: {e:#}")),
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
        self.update_home();
        let app = self.clone();
        self.rt.spawn(async move {
            tokio::join!(app.fill_home(), async {
                app.load_podcast_home().await;
                app.load_news().await;
            });
            app.st().home_checked = util::now_secs();
        });
    }

    /// When the home page is opened again: what was played meanwhile, and new rows once they are old.
    pub(crate) fn home_opened(self: &Arc<Self>) {
        let now = util::now_secs();
        {
            let mut st = self.st();
            // 0: the page is still being loaded for the first time.
            if st.home_checked == 0 || now - st.home_checked < 120 {
                return;
            }
            st.home_checked = now;
        }
        let Some(api) = self.api() else { return };
        let app = self.clone();
        self.rt.spawn(async move {
            match api.recently_played().await {
                Ok(v) => app.st().recent_tracks = v,
                Err(e) => log(format!("could not get recently played: {e:#}")),
            }
            app.fill_home().await;
            app.load_news().await;
        });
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
            if st.hd.user.is_empty() {
                return;
            }
        }
        self.save_home();
        self.ui_do(|app, ui| {
            app.st().rebuild_home();
            app.render_home(ui);
            app.render_library(ui);
        });
    }

    fn save_home(&self) {
        let hd = self.st().hd.clone();
        write_json("home.json", &hd);
    }

    /// The rows that need the Spotify session; each one appears as soon as it is there.
    async fn fill_home(self: &Arc<Self>) {
        let Some(session) = self.wait_session(Duration::from_secs(60)).await else {
            log("home: no session, only the basic rows are shown");
            return;
        };
        self.find_played(&session).await;
        self.save_home();
        let (top, at, full) = {
            let st = self.st();
            let top = if st.hd.top.is_empty() { st.artists.clone() } else { st.hd.top.clone() };
            (top, st.hd.at, !st.hd.mixes.is_empty() && !st.hd.radios.is_empty() && !st.hd.stations.is_empty())
        };
        if full && util::now_secs() - at < REFRESH {
            return;
        }
        // The songs of a radio are only needed for the first artists (rows for their fans, daily mixes).
        let songs = self.st().top_tracks.clone();
        let mut seeds: Vec<(String, usize)> = top.iter().take(8).map(|a| (a.id.clone(), 14)).collect();
        for c in stations(&top, &songs, &Radios::new()) {
            let seed = c.id.trim_start_matches("radio:");
            if !seeds.iter().any(|s| s.0 == seed) {
                seeds.push((seed.to_string(), 0));
            }
        }
        let radios = radios_of(&session, seeds).await;
        {
            let mut st = self.st();
            st.hd.stations = stations(&top, &songs, &radios);
            st.hd.blends = blends(&top, &radios);
        }
        self.update_home();
        let ok = tokio::join!(
            self.find_mixes(&session),
            self.find_radios(&session, &top),
            self.find_artist_rows(&session, &top, &radios)
        );
        if ok.0 && ok.1 {
            self.st().hd.at = util::now_secs();
        }
        self.save_home();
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

    /// Spotify's mixes, those that fit the user best first.
    async fn find_mixes(self: &Arc<Self>, session: &Session) -> bool {
        let lists = each((0..MIXES.len()).collect(), 6, |i| {
            let session = session.clone();
            async move { (i, meta::playlist(&session, MIXES[i].0).await) }
        })
        .await;
        let mut items = HashMap::new();
        let mut ids = Vec::new();
        for (i, r) in lists {
            match r {
                Ok(p) => {
                    ids.push((i, p.items.iter().filter_map(|t| t.0.to_id().ok()).collect::<Vec<_>>()));
                    items.insert(i, (p.desc, p.items));
                }
                Err(e) => log(format!("home: {}: {e:#}", MIXES[i].1)),
            }
        }
        let known: HashSet<String> = {
            let st = self.st();
            let recent = st.recent_tracks.iter().map(|r| &r.0);
            let liked = st.liked.iter().filter_map(|u| u.strip_prefix("spotify:track:").map(String::from));
            st.top_tracks.iter().chain(&st.old_tracks).chain(recent).map(|t| t.id.clone()).chain(liked).collect()
        };
        let best = rank_mixes(&ids, &known);
        log(format!("home: {} of {} mixes, first {:?}", ids.len(), MIXES.len(), best.first().map(|&i| MIXES[i].1)));
        let heads: Vec<_> = best
            .iter()
            .filter_map(|i| items.remove(i).map(|(desc, list)| (*i, desc, list.into_iter().take(12).collect::<Vec<_>>())))
            .collect();
        let heads = each(heads, 3, |(i, desc, head)| {
            let session = session.clone();
            async move { (i, desc, meta::tracks(&session, head).await) }
        })
        .await;
        let top: Vec<Name> = {
            let st = self.st();
            st.hd.top.iter().map(|a| (bare_id(&a.id, "artist").to_string(), a.title.clone())).collect()
        };
        let mut leads = HashSet::new();
        let mut cards = Vec::new();
        for (i, desc, tracks) in heads {
            let mut seen = HashSet::new();
            let mut artists: Vec<Name> = tracks.iter().flat_map(|t| &t.artists).filter(|a| seen.insert(a.0.clone())).cloned().collect();
            // Spotify's description names the artists the mix is about.
            let about = named(&desc).unwrap_or("").to_string();
            if !about.is_empty() {
                artists.extend(top.iter().filter(|a| seen.insert(a.0.clone())).cloned());
                artists.sort_by_key(|a| about.find(&a.1).unwrap_or(usize::MAX));
                let n = artists.iter().filter(|a| about.contains(&a.1)).count();
                artists.truncate(n.max(1));
            }
            // Another face on each cover, as far as possible.
            let Some(lead) = artists.iter().take(4).find(|a| !leads.contains(&a.0)).or(artists.first()).cloned() else { continue };
            leads.insert(lead.0.clone());
            let (pid, name, slug) = MIXES[i];
            let img = cover(&format!("topic/{slug}/{}", lead.0));
            let line = if about.is_empty() {
                with_artists(std::iter::once(&lead).chain(artists.iter().filter(|a| a.0 != lead.0)).map(|a| a.1.as_str()))
            } else {
                localized(&desc)
            };
            cards.push(Card {
                id: format!("playlist:{pid}"),
                title: name.into(),
                subtitle: line.clone(),
                desc: line,
                img_s: img.clone(),
                img_l: img,
                owner_id: "spotify".into(),
                owner_name: "Spotify".into(),
                bare: true,
                ..Default::default()
            });
        }
        if cards.is_empty() {
            return false;
        }
        self.st().hd.mixes = cards;
        self.update_home();
        true
    }

    /// Radios of the artists in the country's Top 50.
    async fn find_radios(self: &Arc<Self>, session: &Session, top: &[Card]) -> bool {
        let country = session.country();
        let chart = CHARTS.iter().find(|c| c.0 == country).unwrap_or(&CHARTS[0]).1;
        let items = match meta::playlist(session, chart).await {
            Ok(p) => p.items,
            Err(e) => {
                log(format!("home: could not get the Top 50 ({country}): {e:#}"));
                return false;
            }
        };
        let songs = meta::tracks(session, items.into_iter().take(40).collect()).await;
        // The first ones are already under "recommended stations".
        let mut seen: HashSet<String> = top.iter().take(9).map(|a| bare_id(&a.id, "artist").to_string()).collect();
        let artists: Vec<Name> =
            songs.iter().filter_map(|t| t.artists.first().cloned()).filter(|a| seen.insert(a.0.clone())).take(12).collect();
        let radios = radios_of(session, artists.iter().map(|a| (format!("artist:{}", a.0), 0)).collect()).await;
        let cards: Vec<Card> = artists
            .iter()
            .map(|(id, name)| {
                let a = Card { id: format!("artist:{id}"), title: name.clone(), ..Default::default() };
                artist_radio(&a, radios.get(&a.id).map_or("", |r| r.line.as_str()))
            })
            .collect();
        log(format!("home: {} popular radios ({country})", cards.len()));
        if cards.is_empty() {
            return false;
        }
        self.st().hd.radios = cards;
        self.update_home();
        true
    }

    /// "For fans of", "popular with listeners of" and the "This Is" lists.
    async fn find_artist_rows(self: &Arc<Self>, session: &Session, top: &[Card], radios: &Radios) {
        let near = |a: &Card| radios.get(&a.id).map(|r| r.near.as_slice()).unwrap_or_default();
        let known: Vec<&Card> = top.iter().filter(|a| near(a).len() >= 3).collect();
        let mut names: Vec<Name> = top.iter().take(12).map(|a| (bare_id(&a.id, "artist").to_string(), a.title.clone())).collect();
        for a in known.iter().take(3) {
            names.extend(near(a).iter().take(4).cloned());
        }
        let mut seen = HashSet::new();
        names.retain(|n| seen.insert(n.0.clone()));
        let lists: HashMap<String, Card> = each(names, 6, |(id, name)| {
            let session = session.clone();
            async move {
                for pid in this_is_ids(&id) {
                    if let Ok(p) = meta::playlist(&session, &pid).await {
                        if fold(&p.name) == fold(&format!("this is {name}")) {
                            return Some((id.clone(), this_is_card(&id, &name, &pid)));
                        }
                    }
                }
                None
            }
        })
        .await
        .into_iter()
        .flatten()
        .collect();
        let mut seeds = HashSet::new();
        for a in known.iter().take(3) {
            seeds.extend(near(a).iter().take(6).map(|r| format!("artist:{}", r.0)).filter(|s| !radios.contains_key(s)));
        }
        let more = radios_of(session, seeds.into_iter().map(|s| (s, 0)).collect()).await;
        let line = |seed: &str| radios.get(seed).or_else(|| more.get(seed)).map_or("", |r| r.line.as_str());
        let mut fans = Vec::new();
        for a in known.iter().take(3) {
            let mut cards: Vec<Card> = lists.get(bare_id(&a.id, "artist")).cloned().into_iter().collect();
            cards.push(artist_radio(a, line(&a.id)));
            for r in near(a).iter().take(6) {
                let c = Card { id: format!("artist:{}", r.0), title: r.1.clone(), ..Default::default() };
                cards.push(artist_radio(&c, line(&c.id)));
                cards.extend(lists.get(&r.0).cloned());
            }
            fans.push(Shelf::new("fans", format!("{} hayranları için", a.title), cards).pic(&a.img_s));
        }
        if let Some(a) = known.get(3) {
            let ids: Vec<String> = near(a).iter().take(12).map(|r| r.0.clone()).collect();
            let artists: Vec<Card> = each(ids, 6, |id| {
                let session = session.clone();
                async move { meta::artist_card(&session, &id).await.ok() }
            })
            .await
            .into_iter()
            .flatten()
            .collect();
            if !artists.is_empty() {
                fans.push(Shelf::new("listeners", a.title.clone(), artists).eyebrow("Dinleyicileri arasında popüler:").pic(&a.img_s));
            }
        }
        let best: Vec<Card> = top.iter().filter_map(|a| lists.get(bare_id(&a.id, "artist")).cloned()).collect();
        log(format!("home: {} rows for fans, {} This Is lists", fans.len(), best.len()));
        {
            let mut st = self.st();
            if !fans.is_empty() {
                st.hd.fans = fans;
            }
            if !best.is_empty() {
                st.hd.best = best;
            }
        }
        self.update_home();
    }

    // ------------------------------------------------------------ the app's own lists

    /// The songs of a list the app makes (`mix:top`, `mix:old`, `mix:new`, `mix:daily:<n>`).
    pub(crate) async fn fetch_made(self: &Arc<Self>, api: &Arc<Api>, id: &str) -> Result<()> {
        let card = {
            let st = self.st();
            st.made_for().into_iter().find(|c| c.id == id).or_else(|| st.known.get(id).cloned()).context("liste bulunamadı")?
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
                let n: usize = daily.strip_prefix("daily:").and_then(|n| n.parse().ok()).context("bilinmeyen liste")?;
                let blend = self.st().hd.blends.get(n).cloned().context("liste bulunamadı")?;
                self.blend_songs(&blend, n).await?
            }
        };
        self.st().put_page(made_page(&card, tracks));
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
    async fn blend_songs(self: &Arc<Self>, b: &Blend, n: usize) -> Result<Vec<Track>> {
        let session = self.wait_session(Duration::from_secs(25)).await.context("Spotify oturumu hazır değil")?;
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
        let day = (util::now_secs() + util::local_offset()).div_euclid(86_400) as u64;
        let mut rng = util::Rng::seeded(day.wrapping_mul(31).wrapping_add(n as u64 + 1));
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
        let mut tracks = meta::tracks(&session, pool).await;
        for t in &mut tracks {
            t.added = 0;
        }
        tracks.extend(mine);
        if tracks.is_empty() {
            return Err(anyhow!("bu karışım için şarkı bulunamadı"));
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
        label: "Senin için derlendi".into(),
        title: card.title.clone(),
        desc: format!("{} Bu listeyi spotify-rs dinlediklerinden hazırladı.", sentence(&card.subtitle)),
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

    #[test]
    fn mixes_with_known_songs_come_first() {
        let list = |ids: &[&str]| ids.iter().map(|s| s.to_string()).chain((0..10).map(|n| format!("x{n}"))).collect::<Vec<_>>();
        let known: HashSet<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        let lists = vec![(0, list(&["z"])), (1, list(&["a"])), (2, list(&["a", "b"])), (3, vec!["a".into()])];
        // The one with too few songs is left out.
        assert_eq!(rank_mixes(&lists, &known), vec![2, 1, 0]);
    }

    #[test]
    fn blends_group_related_artists() {
        let top = vec![artist("1", "A"), artist("2", "B"), artist("3", "C")];
        let mut radios = Radios::new();
        let near = vec![("3".into(), "C".into()), ("9".into(), "X".into())];
        radios.insert("artist:1".into(), Radio { near, ..Default::default() });
        let b = blends(&top, &radios);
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
