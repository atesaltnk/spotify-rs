//! App side of the screens around the basic ones: library order and pins, search and sort inside
//! playlists, recommendations, discography, artist radio, Browse and genre pages, podcasts, the
//! profile page, "What's new" and "Recently played", song credits, full screen and the mini player.

use super::*;
use serde::{Deserialize, Serialize};
use util::fold;

/// How long the "What's new" list is used before it is fetched again.
const NEWS_TTL: i64 = 6 * 3600;
const RECS_SHOWN: usize = 10;

// ---------------------------------------------------------------- pure helpers

/// A release or podcast episode in "What's new".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct News {
    pub id: String,
    pub title: String,
    pub sub: String,
    /// "Albüm" ("Album"), "Single", "EP" or "Podcast"
    pub kind: String,
    pub img_s: String,
    pub img_l: String,
    pub at: i64,
    pub episode: Option<Episode>,
    /// The followed artist it was found under, for the big card on the home page.
    pub artist: String,
    pub artist_id: String,
    pub artist_img: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct NewsFile {
    fetched: i64,
    seen: i64,
    items: Vec<News>,
}

/// What a row of "What's new" or "Recently played" opens and plays.
#[derive(Clone, Debug, Default)]
pub(crate) struct FeedRow {
    pub id: String,
    pub track: Option<Track>,
    pub episode: Option<Episode>,
}

pub(crate) struct Geometry {
    size: slint::PhysicalSize,
    pos: slint::PhysicalPosition,
    maximized: bool,
}

pub(crate) fn radio_color(id: &str) -> Color {
    const PAL: [(u8, u8, u8); 8] = [
        (240, 171, 178),
        (185, 220, 164),
        (255, 205, 112),
        (170, 206, 240),
        (206, 178, 232),
        (244, 180, 132),
        (150, 219, 206),
        (232, 208, 160),
    ];
    let h = id.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    let (r, g, b) = PAL[(h % PAL.len() as u32) as usize];
    Color::from_rgb_u8(r, g, b)
}

/// A radio for each of the artists.
pub(crate) fn stations(artists: &[Card]) -> Vec<Card> {
    artists.iter().take(20).map(|a| home::artist_radio(a, "")).collect()
}

/// The library in the chosen order: liked songs, pinned items, then the rest.
pub(crate) fn library_cards(st: &State, filter: &str, query: &str, sort: &str) -> Vec<Card> {
    let q = fold(query);
    let hit = |c: &Card| q.is_empty() || fold(&c.title).contains(&q) || fold(&c.subtitle).contains(&q);
    let mut rest: Vec<Card> = st
        .playlists
        .iter()
        .chain(&st.albums)
        .chain(&st.artists)
        .chain(&st.shows)
        .filter(|c| filter.is_empty() || c.id.split(':').next() == Some(filter))
        .filter(|c| hit(c))
        .cloned()
        .collect();
    match sort {
        "added" => rest.sort_by_key(|c| std::cmp::Reverse(c.added)),
        "alpha" => rest.sort_by_cached_key(|c| util::tr_key(&c.title)),
        "creator" => rest.sort_by_cached_key(|c| {
            let who = if c.owner_name.is_empty() { &c.title } else { &c.owner_name };
            (util::tr_key(who), util::tr_key(&c.title))
        }),
        _ => rest.sort_by_key(|c| std::cmp::Reverse(st.recents.get(&c.id).copied().unwrap_or(0).max(c.added))),
    }
    let mut out = Vec::with_capacity(rest.len() + 1);
    let lc = liked_card(st.liked_total);
    if st.lib_loaded && (filter.is_empty() || filter == "playlist") && hit(&lc) {
        out.push(lc);
    }
    for p in &st.pins {
        if let Some(i) = rest.iter().position(|c| c.id == *p) {
            out.push(rest.remove(i));
        }
    }
    out.extend(rest);
    out
}

/// Positions of the tracks to show, in order: searched by title, artist and album, then sorted.
pub(crate) fn view_order(tracks: &[Track], query: &str, sort: &str, desc: bool) -> Vec<usize> {
    let q = fold(query.trim());
    let mut v: Vec<usize> = tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            q.is_empty() || fold(&t.title).contains(&q) || fold(&t.artist_line()).contains(&q) || fold(&t.album).contains(&q)
        })
        .map(|(i, _)| i)
        .collect();
    fn by<K: Ord>(v: &mut [usize], desc: bool, key: impl Fn(usize) -> K) {
        // Equal rows keep their order in both directions.
        if desc {
            v.sort_by_cached_key(|&i| std::cmp::Reverse(key(i)));
        } else {
            v.sort_by_cached_key(|&i| key(i));
        }
    }
    match sort {
        "title" => by(&mut v, desc, |i| util::tr_key(&tracks[i].title)),
        "artist" => by(&mut v, desc, |i| {
            (util::tr_key(&tracks[i].artist_line()), util::tr_key(&tracks[i].album), tracks[i].number)
        }),
        "album" => by(&mut v, desc, |i| (util::tr_key(&tracks[i].album), tracks[i].number)),
        "added" => by(&mut v, desc, |i| tracks[i].added),
        "duration" => by(&mut v, desc, |i| tracks[i].duration_ms),
        _ => {}
    }
    v
}

/// A category of the Browse page: Turkish and English name, colour, what is searched for playlists in
/// each language, Spotify's genre name (for the artists; "" if it isn't a genre).
type Category = (&'static str, &'static str, (u8, u8, u8), &'static str, &'static str, &'static str);

/// The first ones aren't genres and have pages of their own.
const PODCASTS: usize = 0;
const MADE_FOR_YOU: usize = 1;
const NEW: usize = 2;

const CATEGORIES: [Category; 52] = [
    ("Podcast'ler", "Podcasts", (0, 100, 80), "podcast", "podcast", ""),
    ("Senin için Hazırlandı", "Made For You", (30, 50, 100), "", "", ""),
    ("Yeni Çıkanlar", "New Releases", (96, 129, 8), "yeni müzik", "new music", ""),
    ("Türkçe", "Turkish", (230, 30, 50), "türkçe", "türkçe", "turkish pop"),
    ("Listeler", "Charts", (141, 103, 171), "top 50", "top 50", ""),
    ("Pop", "Pop", (140, 25, 50), "pop", "pop", "pop"),
    ("Hip Hop", "Hip-Hop", (45, 70, 185), "hip hop", "hip hop", "hip hop"),
    ("Türkçe Rap", "Turkish Rap", (233, 20, 41), "türkçe rap", "türkçe rap", "turkish hip hop"),
    ("Rock", "Rock", (0, 100, 80), "rock", "rock", "rock"),
    ("Dans ve Elektronik", "Dance/Electronic", (220, 20, 140), "dance electronic", "dance electronic", "edm"),
    ("Ruh Hali", "Mood", (225, 17, 140), "ruh hali", "mood", ""),
    ("Indie", "Indie", (233, 20, 41), "indie", "indie", "indie"),
    ("Fitness Müzikleri", "Workout", (119, 119, 119), "spor", "workout", ""),
    ("RnB", "R&B", (186, 93, 7), "r&b", "r&b", "r&b"),
    ("Chill", "Chill", (176, 98, 57), "chill", "chill", ""),
    ("Uyku", "Sleep", (30, 50, 100), "uyku", "sleep", ""),
    ("Parti", "Party", (141, 103, 171), "parti", "party", ""),
    ("Dönem müzikleri", "Decades", (165, 103, 82), "90lar", "90s", ""),
    ("Aşk", "Love", (220, 20, 140), "aşk", "love songs", ""),
    ("K-pop", "K-pop", (230, 30, 50), "k-pop", "k-pop", "k-pop"),
    ("Metal", "Metal", (233, 20, 41), "metal", "metal", "metal"),
    ("Caz", "Jazz", (141, 103, 171), "jazz", "jazz", "jazz"),
    ("Odaklan", "Focus", (13, 115, 236), "odaklan", "focus", ""),
    ("Klasik", "Classical", (125, 75, 50), "klasik müzik", "classical music", "classical"),
    ("Latin", "Latin", (13, 115, 236), "latin", "latin", "latin"),
    ("Arabesk", "Arabesque", (71, 125, 149), "arabesk", "arabesk", "arabesk"),
    ("Türk Halk Müziği", "Turkish Folk", (39, 133, 106), "türkü", "türkü", "turkish folk"),
    ("Folk ve Akustik", "Folk & Acoustic", (140, 25, 50), "akustik", "acoustic", "folk"),
    ("Country", "Country", (216, 64, 0), "country", "country", "country"),
    ("Soul", "Soul", (220, 20, 140), "soul", "soul", "soul"),
    ("Alternatif", "Alternative", (71, 125, 149), "alternatif", "alternative", "alternative"),
    ("Enstrümantal", "Instrumental", (83, 122, 161), "enstrümantal", "instrumental", ""),
    ("Oyunlar", "Gaming", (232, 17, 91), "gaming", "gaming", ""),
    ("Anime", "Anime", (13, 115, 236), "anime", "anime", "anime"),
    ("TV ve Filmler", "TV & Movies", (175, 40, 150), "film müzikleri", "soundtracks", "soundtrack"),
    ("Yemek Yaparken ve Yerken", "Cooking & Dining", (39, 133, 106), "yemek", "dinner", ""),
    ("Seyahat", "Travel", (13, 114, 237), "yol şarkıları", "road trip", ""),
    ("Evde", "At Home", (81, 121, 161), "evde", "at home", ""),
    ("Çocuklar ve Aile", "Kids & Family", (13, 115, 236), "çocuk şarkıları", "kids songs", ""),
    ("Punk", "Punk", (230, 30, 50), "punk", "punk", "punk"),
    ("Ambient", "Ambient", (20, 138, 8), "ambient", "ambient", "ambient"),
    ("Blues", "Blues", (13, 115, 236), "blues", "blues", "blues"),
    ("Funk", "Funk", (175, 40, 150), "funk", "funk", "funk"),
    ("Reggae", "Reggae", (0, 100, 80), "reggae", "reggae", "reggae"),
    ("Afro", "Afro", (140, 25, 50), "afrobeats", "afrobeats", "afrobeats"),
    ("Doğa ve Gürültü", "Nature & Noise", (71, 125, 149), "doğa sesleri", "nature sounds", ""),
    ("Sağlık", "Wellness", (20, 138, 8), "meditasyon", "meditation", ""),
    ("Flamenko", "Flamenco", (233, 20, 41), "flamenco", "flamenco", "flamenco"),
    ("Salsa", "Salsa", (225, 51, 0), "salsa", "salsa", "salsa"),
    ("Samba ve Pagode", "Samba & Pagode", (96, 129, 8), "samba", "samba", "samba"),
    ("Karaoke", "Karaoke", (30, 50, 100), "karaoke", "karaoke", ""),
    ("Mutlu Tatiller", "Happy Holidays", (140, 25, 50), "yılbaşı", "christmas", ""),
];

/// Name and colour of the genre page `genre:<n>`.
pub(crate) fn genre(id: &str) -> Option<(&'static str, (u8, u8, u8))> {
    let i: usize = id.strip_prefix("genre:")?.parse().ok()?;
    CATEGORIES.get(i).map(|c| (lang::t(c.0, c.1), c.2))
}

pub(crate) fn tile_items() -> Vec<TileItem> {
    CATEGORIES
        .iter()
        .map(|&(tr, en, (r, g, b), ..)| TileItem {
            name: lang::t(tr, en).into(),
            color: Color::from_rgb_u8(r, g, b),
            cover: Image::default(),
        })
        .collect()
}

/// Everything a playlist's "Recommended" should not repeat is in `have`.
fn next_recs(pool: &mut Vec<Track>, have: &HashSet<String>) -> Vec<Track> {
    pool.retain(|t| !have.contains(&t.uri));
    let n = pool.len().min(RECS_SHOWN);
    pool.drain(..n).collect()
}

// ---------------------------------------------------------------- small files in the config folder

fn file(name: &str) -> PathBuf {
    util::config_dir().join(name)
}

pub(crate) fn read_json<T: serde::de::DeserializeOwned + Default>(name: &str) -> T {
    std::fs::read_to_string(file(name)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub(crate) fn write_json<T: Serialize>(name: &str, v: &T) {
    if let Ok(t) = serde_json::to_string(v) {
        if let Err(e) = std::fs::write(file(name), t) {
            log(format!("could not write {name}: {e}"));
        }
    }
}

pub(crate) fn load_tile_urls() -> Vec<String> {
    let map: HashMap<String, String> = read_json("tiles.json");
    CATEGORIES.iter().map(|c| map.get(c.0).cloned().unwrap_or_default()).collect()
}

/// On sign-out: what belongs to the account.
pub(crate) fn forget_files() {
    for f in ["news.json", "searches.json", "home.json"] {
        let _ = std::fs::remove_file(file(f));
    }
}

/// When a cover arrives for a row of the open feed or for a Browse tile.
pub(crate) fn refresh_feed_images(u: &UiState, url: &str, size: u32, pic: &mut Picture) {
    if size == IMG_S {
        for (i, _) in u.feed_urls.iter().enumerate().filter(|(_, x)| *x == url) {
            if let Some(mut it) = u.feed.row_data(i) {
                it.cover = pic.get(Cut::Plain);
                u.feed.set_row_data(i, it);
            }
        }
    } else {
        for (i, _) in u.tile_urls.iter().enumerate().filter(|(_, x)| *x == url) {
            if let Some(mut it) = u.tiles.row_data(i) {
                it.cover = pic.get(Cut::Plain);
                u.tiles.set_row_data(i, it);
            }
        }
    }
}

fn episode_item(u: &mut UiState, e: &Episode, liked: bool, now: i64) -> EpisodeItem {
    EpisodeItem {
        uri: e.uri.as_str().into(),
        title: e.title.as_str().into(),
        show: e.show.as_str().into(),
        show_id: e.show_id.as_str().into(),
        desc: e.desc.as_str().into(),
        date: util::fmt_day(e.at, now).into(),
        duration: util::fmt_len(e.duration_ms as u64).into(),
        cover: u.image(&e.img_l, IMG_L, Cut::Plain, true),
        explicit: e.explicit,
        liked,
    }
}

impl App {
    /// At startup: what earlier sessions left in the config folder.
    pub(crate) fn load_extras(&self) {
        let mut news: NewsFile = read_json("news.json");
        news.items.iter_mut().for_each(|n| n.kind = crate::home::relabeled(&n.kind));
        let mut searches: Vec<Card> = read_json("searches.json");
        searches.iter_mut().for_each(crate::home::relabel);
        let mut st = self.st();
        st.news = news.items;
        st.news_at = news.fetched;
        st.news_seen = news.seen;
        st.recent_searches = searches;
    }

    // ------------------------------------------------------------ library

    /// "Recently added" needs the dates playlists were added, which only the account's root list has.
    pub(crate) fn spawn_playlist_dates(self: &Arc<Self>) {
        let app = self.clone();
        self.rt.spawn(async move {
            let Some(session) = app.wait_session(Duration::from_secs(60)).await else { return };
            match spot::playlist_dates(&session).await {
                Ok(dates) => {
                    {
                        let mut st = app.st();
                        for c in &mut st.playlists {
                            if let Some(ts) = c.id.strip_prefix("playlist:").and_then(|p| dates.get(&format!("spotify:playlist:{p}"))) {
                                c.added = *ts;
                            }
                        }
                    }
                    app.ui_do(|app, ui| app.render_library(ui));
                }
                Err(e) => log(format!("could not get the dates of the playlists: {e:#}")),
            }
        });
    }

    // ------------------------------------------------------------ rows of a page: select, search, sort

    /// Click selects a row, Ctrl+click adds or removes one, Shift+click selects the rows in between;
    /// a negative row clears the selection.
    pub(crate) fn page_select(self: &Arc<Self>, ui: &AppWindow, row: i32, ctrl: bool, shift: bool) {
        let (sel, n) = {
            let mut guard = self.st();
            let st = &mut *guard;
            if row < 0 {
                st.sel.clear();
            } else {
                let row = row as usize;
                if row >= st.view.len() {
                    return;
                }
                if shift && !st.sel.is_empty() {
                    let (a, b) = (st.sel_anchor.min(row), st.sel_anchor.max(row));
                    if !ctrl {
                        st.sel.clear();
                    }
                    st.sel.extend(a..=b);
                } else {
                    if !ctrl {
                        st.sel.clear();
                        st.sel.insert(row);
                    } else if !st.sel.remove(&row) {
                        st.sel.insert(row);
                    }
                    st.sel_anchor = row;
                }
            }
            (st.sel.clone(), st.sel.len())
        };
        ui.global::<AppState>().set_page_sel_count(n as i32);
        with_ui(|u| {
            let m = &u.page_tracks.model;
            for i in 0..m.row_count() {
                let want = sel.contains(&i);
                if let Some(mut it) = m.row_data(i).filter(|it| it.sel != want) {
                    it.sel = want;
                    m.set_row_data(i, it);
                }
            }
        });
    }

    /// The selected rows' tracks, in the order shown.
    pub(crate) fn selected_tracks(&self) -> Vec<Track> {
        let st = self.st();
        let Some(p) = st.pages.get(&st.page_id) else { return Vec::new() };
        st.sel.iter().filter_map(|&r| st.view.get(r)).filter_map(|&i| p.tracks.get(i).cloned()).collect()
    }

    pub(crate) fn page_query_changed(self: &Arc<Self>, ui: &AppWindow) {
        self.st().page_query = ui.global::<AppState>().get_page_query().to_string();
        self.redraw_rows(ui);
    }

    /// Sorts by a column: ascending, on the second click descending, on the third back to the list's own order.
    pub(crate) fn page_sort_by(self: &Arc<Self>, ui: &AppWindow, key: &str) {
        let (sort, desc) = {
            let mut st = self.st();
            let (sort, desc) = match (key, st.page_sort == key, st.page_desc) {
                ("", _, _) | (_, true, true) => (String::new(), false),
                (_, true, false) => (key.to_string(), true),
                _ => (key.to_string(), false),
            };
            st.page_sort = sort.clone();
            st.page_desc = desc;
            let id = st.page_id.clone();
            st.sorts.insert(id, (sort.clone(), desc));
            (sort, desc)
        };
        let g = ui.global::<AppState>();
        g.set_page_sort(sort.as_str().into());
        g.set_page_desc_order(desc);
        self.redraw_rows(ui);
    }

    // ------------------------------------------------------------ "Recommended" below one's own playlists

    pub(crate) fn maybe_recommend(self: &Arc<Self>, p: &PageData) {
        let own = self.is_own(&self.st(), p);
        if own && p.ready && !p.busy && p.rec_state.is_empty() && !p.tracks.is_empty() {
            self.recommend_later(&p.id);
        }
    }

    /// Fetches songs that fit the playlist (Spotify's own suggestions for what comes after it).
    pub(crate) fn recommend_later(self: &Arc<Self>, id: &str) {
        let (app, id) = (self.clone(), id.to_string());
        {
            let mut st = self.st();
            let own = st.pages.get(&id).is_some_and(|p| self.is_own(&st, p));
            let Some(p) = st.pages.get_mut(&id).filter(|p| own && p.rec_state != "loading") else { return };
            if self.debug.is_some() && p.id.starts_with("playlist:dP") {
                return; // demo data
            }
            p.rec_state = "loading";
        }
        self.show_recs(&id);
        self.rt.spawn(async move {
            let recent: Vec<String> = {
                let st = app.st();
                let Some(p) = st.pages.get(&id) else { return };
                p.recs.iter().chain(p.tracks.iter().rev()).take(20).map(|t| t.uri.clone()).collect()
            };
            let res: Result<Vec<Track>> = async {
                let session = app
                    .wait_session(Duration::from_secs(30))
                    .await
                    .context(lang::t("oturum hazır değil", "the session isn't ready"))?;
                let ctx = page_uri(&id).context(lang::t("liste yok", "there is no playlist"))?;
                let (mut uris, _) = spot::autoplay(&session, &ctx, &recent).await?;
                uris.truncate(40);
                let list = uris.iter().filter_map(|u| SpotifyUri::from_uri(u).ok().map(|x| (x, 0))).collect();
                Ok(meta::tracks(&session, list).await)
            }
            .await;
            let mut uris = Vec::new();
            {
                let mut st = app.st();
                if let Some(p) = st.pages.get_mut(&id) {
                    match res {
                        Ok(pool) => {
                            let mut have: HashSet<String> = p.tracks.iter().map(|t| t.uri.clone()).collect();
                            have.extend(recent);
                            p.rec_pool = pool;
                            let next = next_recs(&mut p.rec_pool, &have);
                            if !next.is_empty() {
                                p.recs = next;
                            }
                            uris = p.recs.iter().map(|t| t.uri.clone()).collect();
                        }
                        Err(e) => log(format!("could not get recommendations: {e:#}")),
                    }
                    p.rec_state = "ready";
                }
            }
            app.show_recs(&id);
            app.spawn_check_uris(uris);
        });
    }

    fn show_recs(self: &Arc<Self>, id: &str) {
        let id = id.to_string();
        self.ui_do(move |app, ui| {
            let page = {
                let st = app.st();
                (st.page_id == id).then(|| st.pages.get(&id).cloned()).flatten()
            };
            if let Some(p) = page {
                app.render_recs(ui, &p);
            }
        });
    }

    pub(crate) fn render_recs(self: &Arc<Self>, ui: &AppWindow, p: &PageData) {
        let (own, flags) = {
            let st = self.st();
            (self.is_own(&st, p), p.recs.iter().map(|t| st.is_liked(&t.uri)).collect::<Vec<bool>>())
        };
        let state = if own && !(p.rec_state == "ready" && p.recs.is_empty()) { p.rec_state } else { "" };
        ui.global::<AppState>().set_page_recs_state(state.into());
        with_ui(|u| {
            let recs = if own { p.recs.clone() } else { Vec::new() };
            let items = track_items(u, &recs, &flags, Some(Cut::TRACK), 0..usize::MAX, 0);
            u.recs.model.set_vec(items);
            u.recs.tracks = recs;
        });
    }

    fn rec_at(&self, i: usize) -> Option<(String, Track)> {
        let st = self.st();
        let p = st.pages.get(&st.page_id)?;
        p.recs.get(i).map(|t| (p.id.clone(), t.clone()))
    }

    /// "Add": the song goes to the end of the playlist and the next recommendation takes its place.
    pub(crate) fn rec_add(self: &Arc<Self>, i: usize) {
        let Some((id, mut t)) = self.rec_at(i) else { return };
        let Some(pid) = id.strip_prefix("playlist:").map(String::from) else { return };
        let app = self.clone();
        self.rt.spawn(async move {
            let Some(api) = app.ensure_modify().await else { return };
            if let Err(e) = api.add_to_playlist(&pid, &[t.uri.clone()]).await {
                app.toast_any(tr!("Eklenemedi: {e}", "Couldn't add: {e}"));
                return;
            }
            let empty = {
                let mut st = app.st();
                let Some(p) = st.pages.get_mut(&id) else { return };
                p.next = None;
                p.recs.retain(|x| x.uri != t.uri);
                let have: HashSet<String> = p.tracks.iter().chain(&p.recs).map(|x| x.uri.clone()).chain([t.uri.clone()]).collect();
                p.rec_pool.retain(|x| !have.contains(&x.uri));
                if !p.rec_pool.is_empty() {
                    let next = p.rec_pool.remove(0);
                    p.recs.push(next);
                }
                p.total += 1;
                p.recs.is_empty()
            };
            t.added = util::now_secs();
            app.append_tracks(&id, vec![t]);
            app.show_recs(&id);
            app.toast_any(lang::t("Listeye eklendi", "Added to the playlist"));
            if empty {
                app.recommend_later(&id);
            }
        });
    }

    pub(crate) fn rec_play(self: &Arc<Self>, i: usize) {
        if let Some((_, t)) = self.rec_at(i) {
            self.play_context(
                format!("track:{}:{}", t.id, t.album_id),
                lang::t("Önerilen şarkılar", "Recommended songs").into(),
                vec![t],
                0,
            );
        }
    }

    pub(crate) fn rec_refresh(self: &Arc<Self>) {
        let (id, more) = {
            let mut st = self.st();
            let id = st.page_id.clone();
            let Some(p) = st.pages.get_mut(&id) else { return };
            let have: HashSet<String> = p.tracks.iter().chain(&p.recs).map(|t| t.uri.clone()).collect();
            let next = next_recs(&mut p.rec_pool, &have);
            let more = next.is_empty();
            if !more {
                p.recs = next;
            }
            (id, more)
        };
        if more {
            self.recommend_later(&id);
        } else {
            self.show_recs(&id);
        }
    }

    // ------------------------------------------------------------ artist discography

    pub(crate) fn set_disco(self: &Arc<Self>, id: &str, disco: Vec<(String, Vec<Card>)>) {
        {
            let mut st = self.st();
            let cards: Vec<Card> = disco.iter().flat_map(|s| s.1.iter().cloned()).collect();
            st.remember(&cards);
            if let Some(p) = st.pages.get_mut(id) {
                p.disco = disco.clone();
            }
        }
        let id = id.to_string();
        self.ui_do(move |_, _| {
            with_ui(|u| {
                if u.page_id == id {
                    set_sections(u, Secs::Disco, &disco);
                }
            });
        });
    }

    /// "Popular releases": the releases the artist's most played songs are on. The songs and the
    /// releases arrive separately; whichever comes second fills the tab.
    pub(crate) fn popular_releases(self: &Arc<Self>, id: &str) {
        let name = lang::t("Popüler yayınlar", "Popular releases");
        let disco = {
            let st = self.st();
            let Some(p) = st.pages.get(id) else { return };
            if p.tracks.is_empty() || p.disco.is_empty() || p.disco[0].0 == name {
                return;
            }
            let mut seen = HashSet::new();
            let popular: Vec<Card> = p
                .tracks
                .iter()
                .map(|t| format!("album:{}", t.album_id))
                .filter(|a| seen.insert(a.clone()))
                .filter_map(|a| p.disco.iter().flat_map(|s| s.1.iter()).find(|c| c.id == a).cloned())
                .collect();
            if popular.len() < 2 {
                return;
            }
            let mut disco = p.disco.clone();
            disco.insert(0, (name.into(), popular));
            disco
        };
        self.set_disco(id, disco);
    }

    // ------------------------------------------------------------ radio

    /// The radio of a song, artist, album or playlist (Spotify makes it as a playlist): opened, or
    /// played without leaving the page. `id`: the card it was started from ("" for menus).
    pub(crate) fn open_radio(self: &Arc<Self>, uri: String, id: String, play: bool) {
        let app = self.clone();
        self.rt.spawn(async move {
            let known = app.st().radio_pid(&uri);
            let pid = match known {
                Some(p) => p,
                None => {
                    app.toast_any(lang::t("Radyo hazırlanıyor", "Getting the radio ready"));
                    let Some(session) = app.wait_session(Duration::from_secs(20)).await else {
                        app.toast_any(lang::t(
                            "Spotify oturumu hazır değil; birazdan yeniden dene",
                            "The Spotify session isn't ready; try again in a moment",
                        ));
                        return;
                    };
                    match spot::radio_playlist(&session, &uri).await {
                        Ok(pid) => {
                            app.st().radios.insert(uri.clone(), pid.clone());
                            pid
                        }
                        Err(e) => {
                            log(format!("could not get the radio ({id}): {e:#}"));
                            app.toast_any(lang::t("Bunun için radyo bulunamadı", "No radio was found for this"));
                            return;
                        }
                    }
                }
            };
            let page = format!("playlist:{pid}");
            if play {
                app.play_item(page);
            } else {
                app.ui_do(move |app, ui| app.navigate(ui, Nav::Page(page)));
            }
        });
    }

    /// A song card that isn't in a loaded list (e.g. in "Recent searches").
    pub(crate) fn play_track_id(self: &Arc<Self>, id: String, tid: String) {
        let app = self.clone();
        self.rt.spawn(async move {
            let Some(api) = app.api() else { return };
            match api.track(&tid).await {
                Ok(t) => app.play_context(id, t.title.clone(), vec![t], 0),
                Err(e) => app.toast_any(tr!("Çalınamadı: {e}", "Couldn't play: {e}")),
            }
        });
    }

    /// The track of a `track:` card, for its menu.
    pub(crate) fn card_track(&self, id: &str, rest: &str) -> Option<Track> {
        let mut parts = rest.split(':');
        let (tid, album) = (parts.next()?, parts.next().unwrap_or(""));
        let st = self.st();
        let uri = format!("spotify:track:{tid}");
        st.find_track(&uri).or_else(|| {
            let c = st.known.get(id).or_else(|| st.recent_searches.iter().find(|c| c.id == id))?;
            Some(Track {
                uri: uri.clone(),
                id: tid.to_string(),
                title: c.title.clone(),
                artists: vec![(String::new(), c.subtitle.clone())],
                album_id: album.to_string(),
                img_s: c.img_s.clone(),
                img_l: c.img_l.clone(),
                ..Default::default()
            })
        })
    }

    // ------------------------------------------------------------ home

    pub(crate) fn home_chip_changed(self: &Arc<Self>, ui: &AppWindow) {
        self.render_home(ui);
        let g = ui.global::<AppState>();
        let load = g.get_home_chip().as_str() == "podcast" && !self.st().pod_loaded && self.api().is_some();
        g.set_home_loading(load);
        if load {
            let app = self.clone();
            self.rt.spawn(async move { app.load_podcast_home().await });
        }
    }

    /// Podcast rows of the home page: followed podcasts, their new episodes, popular ones.
    pub(crate) async fn load_podcast_home(self: &Arc<Self>) {
        let Some(api) = self.api() else { return };
        let shows = {
            let mut st = self.st();
            if std::mem::replace(&mut st.pod_loaded, true) {
                return;
            }
            st.pod_at = util::now_secs();
            st.shows.clone()
        };
        let mut secs: Vec<(String, Vec<Card>)> = Vec::new();
        let mut episodes = Vec::new();
        let mut answered = false;
        for s in shows.iter().take(10) {
            let sid = s.id.strip_prefix("show:").unwrap_or("");
            match api.show_episodes(sid, &s.title, 0, 2).await {
                Ok((list, _)) => {
                    answered = true;
                    episodes.extend(list);
                }
                Err(e) => log(format!("could not get the episodes of a podcast: {e:#}")),
            }
        }
        episodes.sort_by_key(|e: &Episode| std::cmp::Reverse(e.at));
        episodes.truncate(20);
        if !episodes.is_empty() {
            secs.push((
                lang::t("Podcast'lerinden yeni bölümler", "New episodes from your podcasts").into(),
                episodes.iter().map(api::episode_card).collect(),
            ));
        }
        if !shows.is_empty() {
            secs.push((lang::t("Takip ettiğin podcast'ler", "Podcasts you follow").into(), shows.clone()));
        }
        for (title, q) in [
            (lang::t("Popüler podcast'ler", "Popular podcasts"), lang::t("podcast türkçe", "podcast")),
            (lang::t("Sohbet ve komedi", "Talk & Comedy"), lang::t("komedi sohbet", "comedy talk")),
            (lang::t("Bilim ve tarih", "Science & History"), lang::t("tarih bilim", "history science")),
        ] {
            match api.search_types(q, "show").await {
                Ok(r) => {
                    answered = true;
                    if !r.shows.is_empty() {
                        secs.push((title.into(), r.shows));
                    }
                }
                Err(e) => log(format!("could not search podcasts: {e:#}")),
            }
        }
        {
            let mut st = self.st();
            if answered {
                let all: Vec<Card> = secs.iter().flat_map(|s| s.1.iter().cloned()).collect();
                st.remember(&all);
                st.home_pod = secs.into_iter().map(|(t, c)| Shelf::new("podcasts", t, c)).collect();
                st.pod_episodes = episodes;
            } else {
                // No connection: what was there stays, and it is asked for again the next time.
                st.pod_loaded = false;
            }
        }
        self.ui_do(|app, ui| {
            ui.global::<AppState>().set_home_loading(false);
            app.render_home(ui);
        });
    }

    // ------------------------------------------------------------ search page: recent searches, Browse

    /// Remembers what was opened or played from the search results.
    pub(crate) fn note_search(self: &Arc<Self>, ui: &AppWindow, id: &str) {
        let g = ui.global::<AppState>();
        if g.get_view().as_str() != "search" || g.get_search_text().trim().is_empty() || id.is_empty() {
            return;
        }
        let card = {
            let st = self.st();
            let ep = id.strip_prefix("episode:").and_then(|i| st.search.episodes.iter().find(|e| e.id == i)).map(api::episode_card);
            let song = st.search.tracks.iter().map(api::track_card).find(|c| c.id == id);
            ep.or(song).or_else(|| st.known.get(id).cloned())
        };
        if let Some(mut c) = card {
            // As on Spotify, the kind is shown below the name.
            let kind = match c.id.split(':').next().unwrap_or("") {
                "track" => tr!("Şarkı • {}", "Song • {}", c.subtitle),
                "episode" => tr!("Bölüm • {}", "Episode • {}", c.subtitle),
                "show" => "Podcast".into(),
                _ => c.subtitle.clone(),
            };
            c.subtitle = kind;
            c.desc.clear();
            self.put_recent_search(ui, c);
        }
    }

    pub(crate) fn note_search_track(self: &Arc<Self>, ui: &AppWindow, i: usize) {
        let id = self.st().search.tracks.get(i).map(|t| api::track_card(t).id);
        if let Some(id) = id {
            self.note_search(ui, &id);
        }
    }

    fn put_recent_search(self: &Arc<Self>, ui: &AppWindow, c: Card) {
        {
            let mut st = self.st();
            st.recent_searches.retain(|x| x.id != c.id);
            st.recent_searches.insert(0, c);
            st.recent_searches.truncate(20);
        }
        self.save_searches(ui);
    }

    pub(crate) fn remove_recent_search(self: &Arc<Self>, ui: &AppWindow, i: Option<usize>) {
        {
            let mut st = self.st();
            match i {
                Some(i) if i < st.recent_searches.len() => {
                    st.recent_searches.remove(i);
                }
                Some(_) => return,
                None => st.recent_searches.clear(),
            }
        }
        self.save_searches(ui);
    }

    fn save_searches(self: &Arc<Self>, ui: &AppWindow) {
        write_json("searches.json", &self.st().recent_searches);
        self.render_browse(ui);
    }

    pub(crate) fn render_browse(self: &Arc<Self>, _ui: &AppWindow) {
        let cards = {
            let mut st = self.st();
            let cards = st.recent_searches.clone();
            st.remember(&cards);
            cards
        };
        with_ui(|u| {
            let items = card_items(u, &cards, IMG_L, Cut::CARD, 12);
            u.recent_cards.model.set_vec(items);
            u.recent_cards.cards = cards;
        });
    }

    /// The Browse button in the search field: the search page with an empty query.
    pub(crate) fn open_browse(self: &Arc<Self>, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        g.set_search_text(SharedString::new());
        self.navigate(ui, Nav::Search(String::new()));
        self.render_browse(ui);
    }

    pub(crate) fn open_tile(self: &Arc<Self>, ui: &AppWindow, i: usize) {
        if i < CATEGORIES.len() {
            self.navigate(ui, Nav::Page(format!("genre:{i}")));
        }
    }

    /// Pictures of the visible tiles: a playlist cover of the category, asked for one at a time and
    /// kept in `tiles.json`.
    pub(crate) fn tiles_visible(self: &Arc<Self>, first: usize, count: usize) {
        let wanted: Vec<usize> = with_ui(|u| {
            let to = (first + count).min(u.tile_urls.len());
            let mut wanted = Vec::new();
            for i in first.min(to)..to {
                let url = u.tile_urls[i].clone();
                if url.is_empty() {
                    wanted.push(i);
                } else if let Some(mut it) = u.tiles.row_data(i).filter(|it| it.cover.size().width == 0) {
                    let image = u.image(&url, IMG_L, Cut::Plain, true);
                    if image.size().width > 0 {
                        it.cover = image;
                        u.tiles.set_row_data(i, it);
                    }
                }
            }
            wanted
        })
        .unwrap_or_default();
        let start = {
            let mut st = self.st();
            st.tile_queue = wanted;
            !st.tile_queue.is_empty() && !st.tile_busy && self.api().is_some()
        };
        if start {
            self.st().tile_busy = true;
            let app = self.clone();
            self.rt.spawn(async move { app.load_tiles().await });
        }
    }

    async fn load_tiles(self: Arc<Self>) {
        loop {
            let next = {
                let mut st = self.st();
                if st.tile_queue.is_empty() { None } else { Some(st.tile_queue.remove(0)) }
            };
            let (Some(i), Some(api)) = (next, self.api()) else { break };
            let q = lang::t(CATEGORIES[i].3, CATEGORIES[i].4);
            let q = if q.is_empty() { "mix" } else { q };
            let kind = if i == PODCASTS { "show" } else { "playlist" };
            match api.search_types(q, kind).await {
                Ok(r) => {
                    let url = r.shows.iter().chain(&r.playlists).map(|c| c.img_l.clone()).find(|u| !u.is_empty()).unwrap_or_default();
                    if !url.is_empty() {
                        self.ui_do(move |_, _| {
                            with_ui(|u| {
                                u.tile_urls[i] = url.clone();
                                let cover = u.image(&url, IMG_L, Cut::Plain, true);
                                if let Some(mut it) = u.tiles.row_data(i) {
                                    it.cover = cover;
                                    u.tiles.set_row_data(i, it);
                                }
                                let map: HashMap<&str, &String> =
                                    CATEGORIES.iter().zip(&u.tile_urls).filter(|x| !x.1.is_empty()).map(|(c, x)| (c.0, x)).collect();
                                write_json("tiles.json", &map);
                            });
                        });
                    }
                }
                Err(e) => {
                    log(format!("could not get a category picture: {e:#}"));
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let mut st = self.st();
        st.tile_busy = false;
        st.tile_queue.clear();
    }

    pub(crate) async fn fetch_genre(self: &Arc<Self>, api: &Arc<Api>, id: &str) -> Result<()> {
        let i: usize = id.strip_prefix("genre:").and_then(|x| x.parse().ok()).unwrap_or(usize::MAX);
        let (tr, en, rgb, q_tr, q_en, artists) = *CATEGORIES.get(i).context("no such category")?;
        let (name, q) = (lang::t(tr, en), lang::t(q_tr, q_en));
        let mut secs: Vec<(String, Vec<Card>)> = Vec::new();
        let mut add = |title: &str, cards: Vec<Card>| {
            if !cards.is_empty() {
                secs.push((title.to_string(), cards));
            }
        };
        match i {
            PODCASTS => {
                let shows = self.st().shows.clone();
                add(lang::t("Takip ettiğin podcast'ler", "Podcasts you follow"), shows);
                for (title, q) in [
                    (lang::t("Popüler podcast'ler", "Popular podcasts"), lang::t("podcast türkçe", "podcast")),
                    (lang::t("Komedi", "Comedy"), lang::t("komedi", "comedy")),
                    (lang::t("Tarih", "History"), lang::t("tarih", "history")),
                    (lang::t("Bilim ve teknoloji", "Science & Technology"), lang::t("bilim teknoloji", "science technology")),
                    (
                        lang::t("İş ve kişisel gelişim", "Business & Self-improvement"),
                        lang::t("girişimcilik gelişim", "business self improvement"),
                    ),
                    (lang::t("Spor", "Sports"), lang::t("futbol spor", "sports")),
                    (lang::t("Suç ve gizem", "True crime"), lang::t("suç gizem", "true crime")),
                ] {
                    add(title, api.search_types(q, "show").await?.shows);
                }
            }
            MADE_FOR_YOU => {
                let (ta, own, home) = {
                    let st = self.st();
                    let own: Vec<Card> = st.playlists.iter().filter(|c| c.owner_id == "spotify").cloned().collect();
                    let kinds = ["made", "mixes", "stations", "fans", "best"];
                    let home: Vec<(String, Vec<Card>)> = kinds
                        .iter()
                        .flat_map(|k| st.home.iter().filter(move |s| s.kind == *k))
                        .map(|s| (s.title.clone(), s.cards.clone()))
                        .collect();
                    (st.artists.clone(), own, home)
                };
                add(lang::t("Spotify'ın senin için hazırladıkları", "Made by Spotify for you"), own);
                for (t, c) in home {
                    add(&t, c);
                }
                add(lang::t("Takip ettiğin sanatçıların radyoları", "Radio of artists you follow"), stations(&ta));
            }
            NEW => {
                add(
                    lang::t("Yeni albümler ve single'lar", "New albums and singles"),
                    api.search_types("tag:new", "album").await?.albums,
                );
                add(lang::t("Yeni müzik listeleri", "New music playlists"), api.search_types(q, "playlist").await?.playlists);
                add(
                    lang::t("Bu yıl çıkanlar", "Released this year"),
                    api.search_types(&format!("year:{}", util::year_now()), "album").await?.albums,
                );
            }
            _ => {
                add(lang::t("Popüler çalma listeleri", "Popular playlists"), api.search_types(q, "playlist").await?.playlists);
                if !artists.is_empty() {
                    add(
                        lang::t("Sanatçılar", "Artists"),
                        api.search_types(&format!("genre:\"{artists}\""), "artist").await?.artists,
                    );
                }
                add(lang::t("Karışımlar", "Mixes"), api.search_types(&format!("{q} mix"), "playlist").await?.playlists);
                add(lang::t("Albümler", "Albums"), api.search_types(q, "album").await?.albums);
            }
        }
        let empty = secs.is_empty();
        let mut st = self.st();
        let all: Vec<Card> = secs.iter().flat_map(|s| s.1.iter().cloned()).collect();
        st.remember(&all);
        st.put_page(PageData {
            id: id.into(),
            title: name.into(),
            color: Some(rgb),
            sections: secs,
            note: if empty {
                lang::t("Burada gösterilecek bir şey bulunamadı.", "There is nothing to show here.").into()
            } else {
                String::new()
            },
            ready: true,
            ..Default::default()
        });
        Ok(())
    }

    // ------------------------------------------------------------ podcasts

    pub(crate) async fn fetch_show(self: &Arc<Self>, api: &Arc<Api>, id: &str, sid: &str) -> Result<()> {
        let card = api.show(sid).await?;
        let (episodes, total) = api.show_episodes(sid, &card.title, 0, 50).await?;
        let publisher = card.owner_name.clone();
        {
            let mut st = self.st();
            st.remember(&[card.clone()]);
            st.put_page(PageData {
                id: id.into(),
                label: "Podcast".into(),
                title: card.title.clone(),
                desc: card.desc.clone(),
                owner: publisher.clone(),
                cover: card.img_l.clone(),
                total: total.max(card.total),
                episodes,
                ready: true,
                ..Default::default()
            });
        }
        self.check_episodes(id);
        if publisher.is_empty() {
            let (app, id, sid) = (self.clone(), id.to_string(), sid.to_string());
            self.rt.spawn(async move {
                let Some(session) = app.wait_session(Duration::from_secs(25)).await else { return };
                match spot::show_publisher(&session, &sid).await {
                    Ok(p) if !p.is_empty() => app.page_update(&id, |x| x.owner = p),
                    Ok(_) => {}
                    Err(e) => log(format!("could not get the podcast's publisher: {e:#}")),
                }
            });
        }
        Ok(())
    }

    /// Asks which of the page's episodes are saved.
    fn check_episodes(self: &Arc<Self>, id: &str) {
        let uris: Vec<String> =
            self.st().pages.get(id).map(|p| p.episodes.iter().map(|e| e.uri.clone()).collect()).unwrap_or_default();
        self.spawn_check_uris(uris);
    }

    pub(crate) fn more_episodes(self: &Arc<Self>) {
        let (id, title, have) = {
            let st = self.st();
            let Some(p) = st.pages.get(&st.page_id) else { return };
            (p.id.clone(), p.title.clone(), p.episodes.len())
        };
        let app = self.clone();
        self.rt.spawn(async move {
            let (Some(api), Some(sid)) = (app.api(), id.strip_prefix("show:")) else { return };
            match api.show_episodes(sid, &title, have as u32, 50).await {
                Ok((list, _)) => {
                    let page = {
                        let mut st = app.st();
                        let Some(p) = st.pages.get_mut(&id) else { return };
                        if p.episodes.len() != have {
                            return; // clicked twice
                        }
                        p.episodes.extend(list);
                        (p.episodes.clone(), p.total)
                    };
                    app.check_episodes(&id);
                    app.ui_do(move |app, ui| {
                        if app.st().page_id == id {
                            ui.global::<AppState>().set_page_episodes_more((page.0.len() as u32) < page.1 && page.0.len() > have);
                            app.set_episodes(true, page.0);
                        }
                    });
                }
                Err(e) => app.toast_any(tr!("Bölümler alınamadı: {e}", "Couldn't load the episodes: {e}")),
            }
        });
    }

    /// Fills the episode list of the podcast page (`page`) or of the search results.
    pub(crate) fn set_episodes(&self, page: bool, episodes: Vec<Episode>) {
        let flags: Vec<bool> = {
            let st = self.st();
            episodes.iter().map(|e| st.is_liked(&e.uri)).collect()
        };
        let now = util::now_secs();
        with_ui(|u| {
            let items: Vec<EpisodeItem> = episodes.iter().zip(flags).map(|(e, l)| episode_item(u, e, l, now)).collect();
            let l = if page { &mut u.page_eps } else { &mut u.search_eps };
            l.model.set_vec(items);
            l.list = episodes;
        });
    }

    fn episode_at(&self, origin: &str, i: usize) -> Option<Episode> {
        let st = self.st();
        match origin {
            "page" => st.pages.get(&st.page_id).and_then(|p| p.episodes.get(i).cloned()),
            "search" => st.search.episodes.get(i).cloned(),
            _ => st.menu_ep.clone(),
        }
    }

    pub(crate) fn find_episode(&self, id: &str) -> Option<Episode> {
        let st = self.st();
        st.search
            .episodes
            .iter()
            .chain(&st.pod_episodes)
            .chain(st.pages.values().flat_map(|p| p.episodes.iter()))
            .chain(st.news.iter().filter_map(|n| n.episode.as_ref()))
            .chain(&st.menu_ep)
            .find(|e| e.id == id)
            .cloned()
    }

    pub(crate) fn play_episode(self: &Arc<Self>, ui: &AppWindow, origin: &str, i: usize) {
        let Some(e) = self.episode_at(origin, i) else { return };
        if self.st().cur.as_ref().is_some_and(|t| t.uri == e.uri) {
            self.toggle_play();
            return;
        }
        if origin == "page" {
            let page = {
                let st = self.st();
                st.pages.get(&st.page_id).map(|p| (p.id.clone(), p.title.clone(), p.episodes.iter().map(Episode::to_track).collect::<Vec<_>>()))
            };
            if let Some((id, title, tracks)) = page {
                self.play_context(id, title, tracks, i);
            }
            return;
        }
        if origin == "search" {
            self.note_search(ui, &format!("episode:{}", e.id));
        }
        self.play_one_episode(e);
    }

    fn play_one_episode(self: &Arc<Self>, e: Episode) {
        self.play_context(format!("episode:{}", e.id), e.show.clone(), vec![e.to_track()], 0);
    }

    pub(crate) fn play_episode_id(self: &Arc<Self>, id: String) {
        if let Some(e) = self.find_episode(&id) {
            self.play_one_episode(e);
            return;
        }
        let app = self.clone();
        self.rt.spawn(async move {
            let Some(api) = app.api() else { return };
            match api.episode(&id).await {
                Ok(e) => app.play_one_episode(e),
                Err(e) => app.toast_any(tr!("Bölüm açılamadı: {e}", "Couldn't open the episode: {e}")),
            }
        });
    }

    pub(crate) fn open_episode(self: &Arc<Self>, ui: &AppWindow, origin: &str, i: usize) {
        if let Some(e) = self.episode_at(origin, i) {
            if origin == "search" {
                self.note_search(ui, &format!("episode:{}", e.id));
            }
            self.episode_dialog(ui, e);
        }
    }

    pub(crate) fn open_episode_id(self: &Arc<Self>, ui: &AppWindow, id: &str) {
        if let Some(e) = self.find_episode(id) {
            self.episode_dialog(ui, e);
            return;
        }
        let (app, id) = (self.clone(), id.to_string());
        self.rt.spawn(async move {
            let Some(api) = app.api() else { return };
            match api.episode(&id).await {
                Ok(e) => app.ui_do(move |app, ui| app.episode_dialog(ui, e)),
                Err(e) => app.toast_any(tr!("Bölüm açılamadı: {e}", "Couldn't open the episode: {e}")),
            }
        });
    }

    fn episode_dialog(self: &Arc<Self>, ui: &AppWindow, e: Episode) {
        let liked = {
            let mut st = self.st();
            st.menu_ep = Some(e.clone());
            st.is_liked(&e.uri)
        };
        let g = ui.global::<AppState>();
        if let Some(item) = with_ui(|u| {
            u.dialog_cover = e.img_l.clone();
            episode_item(u, &e, liked, util::now_secs())
        }) {
            g.set_episode(item);
            g.set_dialog("episode".into());
        }
    }

    pub(crate) fn episode_menu(self: &Arc<Self>, ui: &AppWindow, origin: &str, i: usize) {
        if let Some(e) = self.episode_at(origin, i) {
            self.episode_menu_for(ui, e);
        }
    }

    pub(crate) fn episode_menu_for(self: &Arc<Self>, ui: &AppWindow, e: Episode) {
        let t = e.to_track();
        let item = with_ui(|u| track_items(u, std::slice::from_ref(&t), &[], Some(Cut::Plain), 0..1, 0).remove(0));
        if let Some(item) = item {
            self.track_menu_for(ui, item, vec![t], "episode", -1);
        }
    }

    // ------------------------------------------------------------ profile

    fn range(&self) -> String {
        let r = self.st().profile_range.clone();
        if r.is_empty() { "short_term".into() } else { r }
    }

    pub(crate) async fn fetch_profile(self: &Arc<Self>, api: &Arc<Api>) -> Result<()> {
        let range = self.range();
        let (artists, tracks) = tokio::join!(api.top_artists(&range), api.top_tracks(&range, 20));
        let (artists, tracks) = (artists?, tracks?);
        let mut st = self.st();
        st.remember(&artists);
        let own: Vec<Card> = st.playlists.iter().filter(|c| c.owner_id == st.user.id).cloned().collect();
        let (public, private): (Vec<Card>, Vec<Card>) = own.into_iter().partition(|c| c.public == Some(true));
        let following = st.artists.clone();
        let p = Self::profile_page(&st, tracks, artists, public, private, following);
        st.put_page(p);
        Ok(())
    }

    pub(crate) fn profile_page(
        st: &State,
        tracks: Vec<Track>,
        artists: Vec<Card>,
        public: Vec<Card>,
        private: Vec<Card>,
        following: Vec<Card>,
    ) -> PageData {
        let mut meta = Vec::new();
        if !public.is_empty() {
            meta.push(util::count(public.len() as u64, "herkese açık çalma listesi", "public playlist"));
        }
        if st.user.followers > 0 {
            meta.push(util::count(st.user.followers as u64, "takipçi", "follower"));
        }
        if !following.is_empty() {
            meta.push(tr!("{} takip edilen", "{} following", following.len()));
        }
        // The first section is always the top artists (the page's layout counts on it).
        let mut sections = vec![(lang::t("En çok dinlediğin sanatçılar", "Top artists").to_string(), artists)];
        for (title, cards) in [
            (lang::t("Herkese açık çalma listeleri", "Public Playlists"), public),
            (lang::t("Çalma listelerin", "Your playlists"), private),
            (lang::t("Takip edilenler", "Following"), following),
        ] {
            if !cards.is_empty() {
                sections.push((title.into(), cards));
            }
        }
        PageData {
            id: PROFILE.into(),
            label: lang::t("Profil", "Profile").into(),
            title: st.user.name.clone(),
            year: meta.join(" • "),
            cover: st.user.img_l.clone(),
            round: true,
            total: tracks.len() as u32,
            tracks,
            sections,
            has_album: true,
            has_cover: true,
            ready: true,
            ..Default::default()
        }
    }

    pub(crate) fn set_profile_range(self: &Arc<Self>, ui: &AppWindow, range: &str) {
        ui.global::<AppState>().set_profile_range(range.into());
        {
            let mut st = self.st();
            if st.profile_range == range {
                return;
            }
            st.profile_range = range.to_string();
        }
        let (app, range) = (self.clone(), range.to_string());
        self.rt.spawn(async move {
            let Some(api) = app.api() else { return };
            let r = app.fetch_profile(&api).await;
            app.ui_do(move |app, ui| {
                if let Err(e) = r {
                    app.toast(ui, &tr!("Liste alınamadı: {e}", "Couldn't load the playlist: {e}"));
                    return;
                }
                let page = {
                    let st = app.st();
                    (st.page_id == PROFILE && st.profile_range == range).then(|| st.pages.get(PROFILE).cloned()).flatten()
                };
                if let Some(p) = page {
                    app.show_page(ui, &p, false);
                }
            });
        });
    }

    // ------------------------------------------------------------ "What's new" and "Recently played"

    /// New albums, singles and podcast episodes of the artists and podcasts the user follows.
    pub(crate) async fn load_news(self: &Arc<Self>) {
        let Some(api) = self.api() else { return };
        let now = util::now_secs();
        let (artists, shows) = {
            let mut st = self.st();
            // Lists from before the artist was kept are fetched again.
            let old = st.news.iter().any(|n| n.episode.is_none()) && st.news.iter().all(|n| n.artist.is_empty());
            if st.news_busy || (now - st.news_at < NEWS_TTL && !old) {
                drop(st);
                self.news_dot();
                return;
            }
            st.news_busy = true;
            let mut seen = HashSet::new();
            let artists: Vec<Card> = st.artists.iter().chain(&st.hd.top).filter(|c| seen.insert(c.id.clone())).take(40).cloned().collect();
            (artists, st.shows.clone())
        };
        self.ui_do(|_, ui| ui.global::<AppState>().set_feed_loading(true));
        let mut items: Vec<News> = Vec::new();
        let mut answered = false;
        for a in &artists {
            match api.new_releases(a.id.strip_prefix("artist:").unwrap_or(""), "album,single").await {
                Ok(list) => {
                    answered = true;
                    items.extend(list.into_iter().filter(|c| now - c.released < 90 * 86400).map(|c| News {
                        id: c.id,
                        title: c.title,
                        sub: c.subtitle,
                        kind: c.desc,
                        img_s: c.img_s,
                        img_l: c.img_l,
                        at: c.released,
                        episode: None,
                        artist: a.title.clone(),
                        artist_id: a.id.strip_prefix("artist:").unwrap_or("").to_string(),
                        artist_img: a.img_s.clone(),
                    }));
                }
                Err(e) => log(format!("could not get an artist's new releases: {e:#}")),
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        for s in shows.iter().take(20) {
            if let Ok((list, _)) = api.show_episodes(s.id.strip_prefix("show:").unwrap_or(""), &s.title, 0, 3).await {
                answered = true;
                items.extend(list.into_iter().filter(|e| now - e.at < 30 * 86400).map(|e| News {
                    id: format!("episode:{}", e.id),
                    title: e.title.clone(),
                    sub: e.show.clone(),
                    kind: "Podcast".into(),
                    img_s: e.img_s.clone(),
                    img_l: e.img_l.clone(),
                    at: e.at,
                    episode: Some(e),
                    ..Default::default()
                }));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        if !answered {
            // Offline, or nothing is followed: what is known stays, and the next visit asks again.
            self.st().news_busy = false;
            self.news_dot();
            self.ui_do(|_, ui| ui.global::<AppState>().set_feed_loading(false));
            return;
        }
        let mut seen = HashSet::new();
        items.retain(|n| seen.insert(n.id.clone()));
        items.sort_by_key(|n| std::cmp::Reverse(n.at));
        items.truncate(100);
        {
            let mut st = self.st();
            let cards: Vec<Card> = items
                .iter()
                .filter(|n| n.episode.is_none())
                .map(|n| Card {
                    id: n.id.clone(),
                    title: n.title.clone(),
                    subtitle: n.sub.clone(),
                    img_s: n.img_s.clone(),
                    img_l: n.img_l.clone(),
                    ..Default::default()
                })
                .collect();
            st.remember(&cards);
            st.news = items;
            st.news_at = now;
            st.news_busy = false;
        }
        self.save_news();
        self.news_dot();
        self.news_on_home();
        self.ui_do(|app, ui| {
            let g = ui.global::<AppState>();
            g.set_feed_loading(false);
            if g.get_view().as_str() == "feed" && g.get_feed_kind().as_str() == "news" {
                app.render_feed(ui);
            }
        });
    }

    fn save_news(&self) {
        let st = self.st();
        write_json("news.json", &NewsFile { fetched: st.news_at, seen: st.news_seen, items: st.news.clone() });
    }

    /// The blue dot on the bell: something came out after the page was last opened.
    fn news_dot(self: &Arc<Self>) {
        let dot = {
            let st = self.st();
            st.news.first().is_some_and(|n| n.at > st.news_seen)
        };
        self.ui_do(move |_, ui| ui.global::<AppState>().set_news_dot(dot));
    }

    pub(crate) fn show_feed(self: &Arc<Self>, ui: &AppWindow, kind: &str) {
        let g = ui.global::<AppState>();
        g.set_feed_kind(kind.into());
        g.set_feed_filter(SharedString::new());
        if kind == "news" {
            g.set_feed_title(lang::t("Yenilikler", "What's New").into());
            g.set_feed_sub(
                lang::t(
                    "Takip ettiğin sanatçılardan, podcast'lerden ve programlardan yeni çıkanlar.",
                    "The latest releases from artists, podcasts, and shows you follow.",
                )
                .into(),
            );
            g.set_feed_note(
                lang::t(
                    "Takip ettiğin sanatçılar ve podcast'ler yeni bir şey yayınladığında burada görünür.",
                    "When artists and podcasts you follow release something new, it shows up here.",
                )
                .into(),
            );
            g.set_feed_loading(self.st().news_busy);
            g.set_news_dot(false);
            {
                let mut st = self.st();
                st.news_seen = st.news.first().map_or(st.news_seen, |n| n.at.max(st.news_seen));
            }
            self.save_news();
            let app = self.clone();
            self.rt.spawn(async move { app.load_news().await });
        } else {
            g.set_feed_title(lang::t("Son çalınanlar", "Recently played").into());
            g.set_feed_sub(SharedString::new());
            g.set_feed_note(
                lang::t(
                    "Çaldığın şarkılar, albümler ve listeler burada görünür.",
                    "The songs, albums and playlists you play show up here.",
                )
                .into(),
            );
            g.set_feed_loading(self.st().recent_tracks.is_empty() && self.api().is_some());
            let app = self.clone();
            self.rt.spawn(async move {
                let Some(api) = app.api() else { return };
                let r = api.recently_played().await;
                app.ui_do(move |app, ui| {
                    let g = ui.global::<AppState>();
                    g.set_feed_loading(false);
                    match r {
                        Ok(list) => app.st().recent_tracks = list,
                        Err(e) => log(format!("could not get recently played: {e:#}")),
                    }
                    if g.get_view().as_str() == "feed" && g.get_feed_kind().as_str() == "recents" {
                        app.render_feed(ui);
                    }
                });
            });
        }
        g.set_view("feed".into());
        self.render_feed(ui);
    }

    pub(crate) fn render_feed(self: &Arc<Self>, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        let news = g.get_feed_kind().as_str() == "news";
        let rows = if news { self.news_rows(&g.get_feed_filter()) } else { self.recent_rows() };
        let (list, items): (Vec<FeedRow>, Vec<(FeedItem, String)>) = rows.into_iter().unzip();
        self.st().feed = list;
        with_ui(|u| {
            let mut urls = Vec::new();
            let mut out = Vec::new();
            for (mut it, url) in items {
                it.cover = u.image(&url, IMG_S, Cut::Plain, true);
                out.push(it);
                urls.push(url);
            }
            u.feed.set_vec(out);
            u.feed_urls = urls;
        });
    }

    fn news_rows(&self, filter: &str) -> Vec<(FeedRow, (FeedItem, String))> {
        let now = util::now_secs();
        let off = util::local_offset();
        let day = |ts: i64| (ts + off).div_euclid(86400);
        let mut last = "";
        let st = self.st();
        st.news
            .iter()
            .filter(|n| filter.is_empty() || (filter == "podcast") == n.episode.is_some())
            .map(|n| {
                let group = match day(now) - day(n.at) {
                    i64::MIN..=0 => lang::t("Bugün", "Today"),
                    1..=6 => lang::t("Bu hafta", "This week"),
                    7..=30 => lang::t("Bu ay", "This month"),
                    _ => lang::t("Daha önce", "Earlier"),
                };
                let head = if group == last { "" } else { group };
                last = group;
                let when = util::fmt_day(n.at, now);
                let item = FeedItem {
                    id: n.id.as_str().into(),
                    uri: n.episode.as_ref().map(|e| e.uri.as_str()).unwrap_or("").into(),
                    title: n.title.as_str().into(),
                    sub: n.sub.as_str().into(),
                    meta: match &n.episode {
                        Some(e) => format!("{when} • {}", util::fmt_len(e.duration_ms as u64)),
                        None => format!("{} • {when}", n.kind),
                    }
                    .into(),
                    cover: Image::default(),
                    round: false,
                    explicit: n.episode.as_ref().is_some_and(|e| e.explicit),
                    head: head.into(),
                };
                (FeedRow { id: n.id.clone(), track: None, episode: n.episode.clone() }, (item, n.img_s.clone()))
            })
            .collect()
    }

    /// Grouped by day; several songs in a row from one playlist, album or artist become one row.
    fn recent_rows(&self) -> Vec<(FeedRow, (FeedItem, String))> {
        let now = util::now_secs();
        let off = util::local_offset();
        let st = self.st();
        let mut groups: Vec<(String, Option<String>, Vec<&(Track, String, i64)>)> = Vec::new();
        for x in &st.recent_tracks {
            let day = util::day_label(x.2, now, off);
            let ctx = ctx_card_id(&x.1);
            match groups.last_mut() {
                Some(g) if g.0 == day && g.1 == ctx && ctx.is_some() => g.2.push(x),
                _ => groups.push((day, ctx, vec![x])),
            }
        }
        let mut last = String::new();
        let mut out = Vec::new();
        for (day, ctx, list) in groups {
            let head = if day == last { String::new() } else { day.clone() };
            last = day;
            let time = util::clock(list[0].2, off);
            let card = ctx.as_ref().and_then(|id| if id == LIKED { Some(liked_card(st.liked_total)) } else { st.known.get(id).cloned() });
            match card {
                Some(c) if list.len() > 1 => {
                    let kind = match c.id.split(':').next().unwrap_or("") {
                        "album" => lang::t("Albüm", "Album"),
                        "artist" => lang::t("Sanatçı", "Artist"),
                        "show" => "Podcast",
                        _ => lang::t("Çalma listesi", "Playlist"),
                    };
                    let item = FeedItem {
                        id: c.id.as_str().into(),
                        uri: c.id.as_str().into(),
                        title: c.title.as_str().into(),
                        sub: tr!("{kind} • {} çalındı", "{kind} • {} played", util::count(list.len() as u64, "şarkı", "song"))
                            .into(),
                        meta: time.into(),
                        cover: Image::default(),
                        round: c.round,
                        explicit: false,
                        head: head.into(),
                    };
                    let url = if c.liked { String::new() } else { c.img_s.clone() };
                    out.push((FeedRow { id: c.id.clone(), ..Default::default() }, (item, if url.is_empty() { list[0].0.img_s.clone() } else { url })));
                }
                _ => {
                    let mut head = head;
                    for x in list {
                        let t = &x.0;
                        let item = FeedItem {
                            id: format!("track:{}:{}", t.id, t.album_id).into(),
                            uri: t.uri.as_str().into(),
                            title: t.title.as_str().into(),
                            sub: tr!("Şarkı • {}", "Song • {}", t.artist_line()).into(),
                            meta: util::clock(x.2, off).into(),
                            cover: Image::default(),
                            round: false,
                            explicit: t.explicit,
                            head: std::mem::take(&mut head).into(),
                        };
                        out.push((
                            FeedRow { id: format!("track:{}:{}", t.id, t.album_id), track: Some(t.clone()), episode: None },
                            (item, t.img_s.clone()),
                        ));
                    }
                }
            }
        }
        out
    }

    fn feed_row(&self, i: usize) -> Option<FeedRow> {
        self.st().feed.get(i).cloned()
    }

    pub(crate) fn feed_open(self: &Arc<Self>, ui: &AppWindow, i: usize) {
        match self.feed_row(i) {
            Some(FeedRow { episode: Some(e), .. }) => self.episode_dialog(ui, e),
            Some(r) => self.open_item(ui, &r.id),
            None => {}
        }
    }

    pub(crate) fn feed_play(self: &Arc<Self>, i: usize) {
        match self.feed_row(i) {
            Some(FeedRow { episode: Some(e), .. }) => self.play_one_episode(e),
            Some(FeedRow { track: Some(t), id, .. }) => self.play_context(id, t.title.clone(), vec![t], 0),
            Some(r) => self.play_item(r.id),
            None => {}
        }
    }

    pub(crate) fn feed_menu(self: &Arc<Self>, ui: &AppWindow, i: usize) {
        match self.feed_row(i) {
            Some(FeedRow { episode: Some(e), .. }) => self.episode_menu_for(ui, e),
            Some(FeedRow { track: Some(t), .. }) => {
                let item = with_ui(|u| track_items(u, std::slice::from_ref(&t), &[], Some(Cut::Plain), 0..1, 0).remove(0));
                if let Some(item) = item {
                    self.track_menu_for(ui, item, vec![t], "recents", i as i32);
                }
            }
            Some(r) => self.open_card_menu(ui, &r.id),
            None => {}
        }
    }

    // ------------------------------------------------------------ credits

    pub(crate) fn open_credits(self: &Arc<Self>, ui: &AppWindow, t: Track) {
        let g = ui.global::<AppState>();
        g.set_credits_title(t.title.as_str().into());
        g.set_credits_source(SharedString::new());
        g.set_credits_state("loading".into());
        g.set_credits(ModelRc::new(VecModel::<CreditItem>::default()));
        g.set_dialog("credits".into());
        let app = self.clone();
        self.rt.spawn(async move {
            let (credits, source) = app.credits_of(&t).await;
            app.ui_do(move |_, ui| {
                let g = ui.global::<AppState>();
                if g.get_credits_title().as_str() != t.title {
                    return; // the dialog was opened for another song meanwhile
                }
                let mut last = String::new();
                let items: Vec<CreditItem> = credits
                    .into_iter()
                    .map(|c| {
                        let head = if c.group == last { "" } else { c.group.as_str() };
                        let item =
                            CreditItem { head: head.into(), name: c.name.into(), role: c.group.as_str().into(), id: c.id.into() };
                        last = c.group;
                        item
                    })
                    .collect();
                g.set_credits_state(if items.is_empty() { "none" } else { "ready" }.into());
                g.set_credits(ModelRc::new(VecModel::from(items)));
                g.set_credits_source(source.into());
            });
        });
    }

    /// The people behind a song and where that comes from; without an answer from Spotify, its artists.
    pub(crate) async fn credits_of(self: &Arc<Self>, t: &Track) -> (Vec<spot::Credit>, String) {
        // In the test hook's demo mode there is no session to wait for.
        if self.api().is_some() {
            if let Some(session) = self.wait_session(Duration::from_secs(15)).await {
                match spot::credits(&session, &t.id).await {
                    Ok(r) if !r.0.is_empty() => return r,
                    Ok(_) => {}
                    Err(e) => log(format!("could not get the credits: {e:#}")),
                }
            }
        }
        (t.artists.iter().map(|(id, name)| spot::Credit::performer(id, name)).collect(), String::new())
    }

    // ------------------------------------------------------------ full screen, mini player, start with Windows

    pub(crate) fn set_fullscreen(self: &Arc<Self>, ui: &AppWindow, on: bool) {
        let g = ui.global::<AppState>();
        if on && g.get_mini() {
            self.set_mini(ui, false);
        }
        g.set_fullscreen(on);
        // Keys go to the window again, not to a search field left behind the view (Escape must leave it).
        g.set_focus_tick(g.get_focus_tick() + 1);
        // The test hook only changes the view: a real full screen window would cover the user's desktop.
        if self.debug.is_none() {
            ui.window().set_fullscreen(on);
        }
        if on && g.get_fs_lyrics() {
            self.load_lyrics();
        }
    }

    /// The mini player is the same window made small: its size and place come back on the way out.
    pub(crate) fn set_mini(self: &Arc<Self>, ui: &AppWindow, on: bool) {
        const W: f32 = 300.0;
        const H: f32 = 392.0;
        let g = ui.global::<AppState>();
        if on == g.get_mini() {
            return;
        }
        let w = ui.window();
        if on {
            if g.get_fullscreen() {
                self.set_fullscreen(ui, false);
            }
            let maximized = w.is_maximized();
            if maximized {
                w.set_maximized(false);
            }
            *lock(&self.mini_from) = Some(Geometry { size: w.size(), pos: w.position(), maximized });
            g.set_menu_open(false);
            g.set_dialog(SharedString::new());
            g.set_mini(true);
            g.set_focus_tick(g.get_focus_tick() + 1);
        } else {
            g.set_mini(false);
        }
        // The window's size limits follow `mini`; the new size is set once they apply.
        let (app, weak) = (self.clone(), ui.as_weak());
        slint::Timer::single_shot(Duration::from_millis(40), move || {
            let Some(ui) = weak.upgrade() else { return };
            let w = ui.window();
            if on {
                let scale = w.scale_factor();
                w.set_size(slint::LogicalSize::new(W, H));
                if app.debug.is_none() {
                    if let Some(from) = lock(&app.mini_from).as_ref() {
                        // The bottom right corner stays where it was.
                        let x = from.pos.x + from.size.width as i32 - (W * scale) as i32;
                        let y = from.pos.y + from.size.height as i32 - (H * scale) as i32;
                        w.set_position(slint::PhysicalPosition::new(x, y));
                    }
                }
            } else if let Some(from) = lock(&app.mini_from).take() {
                w.set_size(from.size);
                if app.debug.is_none() {
                    w.set_position(from.pos);
                    if from.maximized {
                        w.set_maximized(true);
                    }
                }
            }
        });
    }

    pub(crate) fn set_start_win(self: &Arc<Self>, ui: &AppWindow, on: bool) {
        let g = ui.global::<AppState>();
        if self.debug.is_none() {
            let exe = std::env::current_exe().ok();
            let r = match (&exe, on) {
                (Some(p), true) => setupkit::set_autostart(Some(p)),
                (None, true) => Err(lang::t("programın yeri bulunamadı", "the program wasn't found").into()),
                _ => setupkit::set_autostart(None),
            };
            if let Err(e) = r {
                log(format!("could not change the start with Windows setting: {e}"));
                self.toast(ui, lang::t("Bu ayar kaydedilemedi", "This setting couldn't be saved"));
                g.set_start_win(!on);
                return;
            }
        }
        g.set_start_win(on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(title: &str, artist: &str, added: i64, ms: u32) -> Track {
        Track {
            uri: format!("spotify:track:{title}"),
            title: title.into(),
            artists: vec![(String::new(), artist.into())],
            album: "Albüm".into(),
            added,
            duration_ms: ms,
            ..Default::default()
        }
    }

    fn list() -> Vec<Track> {
        vec![t("Çiçek", "Mor", 3, 200), t("Imagine", "Ada", 1, 100), t("Ay", "Mor", 2, 300), t("Cam", "Zor", 4, 100)]
    }

    #[test]
    fn page_search_ignores_case_and_accents() {
        let l = list();
        assert_eq!(view_order(&l, "cicek", "", false), [0]);
        assert_eq!(view_order(&l, "imagine", "", false), [1]);
        assert_eq!(view_order(&l, "MOR", "", false), [0, 2]);
        assert_eq!(view_order(&l, " ", "", false), [0, 1, 2, 3]);
        assert!(view_order(&l, "yok", "", false).is_empty());
    }

    #[test]
    fn page_sort_follows_the_turkish_alphabet_and_is_stable() {
        let l = list();
        assert_eq!(view_order(&l, "", "title", false), [2, 3, 0, 1]);
        assert_eq!(view_order(&l, "", "title", true), [1, 0, 3, 2]);
        assert_eq!(view_order(&l, "", "added", true), [3, 0, 2, 1]);
        assert_eq!(view_order(&l, "", "duration", false), [1, 3, 0, 2]);
        assert_eq!(view_order(&l, "mor", "title", false), [2, 0]);
    }

    #[test]
    fn library_order_puts_liked_songs_and_pins_first() {
        let card = |id: &str, title: &str, owner: &str, added: i64| Card {
            id: id.into(),
            title: title.into(),
            owner_name: owner.into(),
            added,
            ..Default::default()
        };
        let st = State {
            playlists: vec![card("playlist:1", "Zeytin", "Ali", 5), card("playlist:2", "Çay", "Veli", 9)],
            albums: vec![card("album:1", "Ağaç", "Banu", 7)],
            pins: vec!["playlist:1".into(), "playlist:gone".into()],
            lib_loaded: true,
            ..Default::default()
        };
        let ids = |f: &str, q: &str, s: &str| library_cards(&st, f, q, s).into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids("", "", "alpha"), ["liked", "playlist:1", "album:1", "playlist:2"]);
        assert_eq!(ids("", "", "added"), ["liked", "playlist:1", "playlist:2", "album:1"]);
        assert_eq!(ids("album", "", "recent"), ["album:1"]);
        assert_eq!(ids("", "cay", "recent"), ["playlist:2"]);
    }

    #[test]
    fn recommendations_come_in_batches_without_repeats() {
        let mut pool: Vec<Track> = (0..14).map(|i| t(&format!("s{i}"), "x", 0, 0)).collect();
        let have: HashSet<String> = ["spotify:track:s0".to_string()].into();
        let first = next_recs(&mut pool, &have);
        assert_eq!((first.len(), first[0].title.as_str()), (10, "s1"));
        assert_eq!(next_recs(&mut pool, &have).len(), 3);
        assert!(next_recs(&mut pool, &have).is_empty());
    }

    #[test]
    fn genre_pages_have_a_name_and_colour() {
        assert_eq!(genre("genre:0").map(|g| g.0), Some("Podcast'ler"));
        assert!(genre("genre:999").is_none() && genre("album:1").is_none());
        let names: HashSet<&str> = CATEGORIES.iter().map(|c| c.0).collect();
        assert_eq!(names.len(), CATEGORIES.len());
    }
}
