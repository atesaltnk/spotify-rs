//! The cards below the cover in the "Now playing" panel and the "About the artist" dialog: monthly
//! listeners, biography, pictures and music videos of the artist, and the people behind the song.
//!
//! The Web API gives none of this to new apps. Listeners, biography and videos are on the artist's
//! public page (open.spotify.com/artist/ID, the same for everyone, without a login); the pictures and
//! the people come through the librespot session.

use super::*;
use base64::Engine;
use serde_json::Value;
use slint::StyledText;

/// For how many seconds what is known of an artist is used; after a failure it is tried again sooner.
const LIFE: i64 = 6 * 3600;
const RETRY: i64 = 300;
/// How many artists are remembered, and how many videos a row has at most.
const KEPT: usize = 60;
const VIDEOS: usize = 12;
/// How many people the credits card names.
const PEOPLE: usize = 3;
/// How many large pictures are kept (each takes 0.7 - 2.4 MB).
const LARGE_KEPT: usize = 8;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Video {
    pub uri: String,
    pub title: String,
    /// (id, name)
    pub artists: Vec<(String, String)>,
    pub img: String,
    pub explicit: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct About {
    pub name: String,
    /// 0 if unknown.
    pub listeners: u64,
    pub followers: u64,
    /// As it came: with links to other artists.
    pub bio: String,
    pub avatar: String,
    pub gallery: Vec<String>,
    /// (site, address)
    pub links: Vec<(String, String)>,
    pub videos: Vec<Video>,
    /// Unix seconds after which it is asked for again.
    pub until: i64,
}

impl About {
    /// The pictures of the dialog; the card shows the first one.
    fn pictures(&self) -> Vec<String> {
        if self.gallery.is_empty() && !self.avatar.is_empty() { vec![self.avatar.clone()] } else { self.gallery.clone() }
    }
}

/// Somebody who worked on the song, with everything they did.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Person {
    pub name: String,
    pub id: String,
    pub roles: Vec<String>,
    /// Performs the song; the others are only named.
    pub artist: bool,
}

/// What the app knows for the cards.
#[derive(Default)]
pub(crate) struct Facts {
    pub known: HashMap<String, Arc<About>>,
    busy: HashSet<String>,
    /// Artists followed or unfollowed here: the library list follows later.
    pub follow: HashMap<String, bool>,
    /// (track address, people)
    pub people: Option<(String, Vec<Person>)>,
    people_busy: String,
    /// The videos in the panel, in the order shown.
    videos: Vec<Video>,
    /// The artist of the open dialog and the picture it shows.
    dialog: String,
    picture: usize,
}

/// What the cards show right now, and the large pictures.
#[derive(Default)]
pub(crate) struct Cards {
    videos: Vec<Video>,
    video_rows: Rc<VecModel<VideoItem>>,
    people: Vec<(Person, bool)>,
    /// Newest last: (key, picture).
    large: VecDeque<(String, Image)>,
    large_busy: HashSet<String>,
    pub cover: String,
    pub artist: String,
    dialog: String,
    page: String,
}

// ---------------------------------------------------------------- pure helpers

/// The data a public Spotify page is drawn from.
fn page_data(html: &str) -> Option<Value> {
    let at = html.find("id=\"initialState\"")?;
    let from = at + html[at..].find('>')? + 1;
    let to = from + html[from..].find('<')?;
    let raw = base64::engine::general_purpose::STANDARD.decode(html[from..to].trim()).ok()?;
    serde_json::from_slice(&raw).ok()
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn video_of(v: &Value) -> Option<Video> {
    let uri = v["uri"].as_str().filter(|u| u.starts_with("spotify:track:"))?;
    let title = v["name"].as_str().filter(|n| !n.is_empty())?;
    let artists = list(&v["artists"]["items"])
        .filter_map(|a| {
            let id = a["uri"].as_str()?.strip_prefix("spotify:artist:")?;
            Some((id.to_string(), a["profile"]["name"].as_str()?.to_string()))
        })
        .collect();
    Some(Video {
        uri: uri.into(),
        title: title.into(),
        artists,
        img: api::pick_img(&v["albumOfTrack"]["coverArt"]["sources"], 400),
        explicit: list(&v["contentRatingV2"]["labels"]).any(|l| l.as_str() == Some("EXPLICIT")),
    })
}

/// Reads the artist's public page.
fn parse_artist(html: &str, id: &str) -> Option<About> {
    let data = page_data(html)?;
    let a = &data["entities"]["items"][format!("spotify:artist:{id}").as_str()];
    let name = a["profile"]["name"].as_str()?.to_string();
    let mut videos: Vec<Video> = Vec::new();
    for v in list(&a["relatedMusicVideos"]["items"]).filter_map(|x| video_of(&x["data"])) {
        if videos.len() < VIDEOS && videos.iter().all(|o| o.uri != v.uri) {
            videos.push(v);
        }
    }
    Some(About {
        name,
        listeners: a["stats"]["monthlyListeners"].as_u64().unwrap_or(0),
        followers: a["stats"]["followers"].as_u64().unwrap_or(0),
        bio: text(&a["profile"]["biography"]["text"]),
        avatar: api::pick_img(&a["visuals"]["avatarImage"]["sources"], 640),
        links: list(&a["profile"]["externalLinks"]["items"])
            .filter_map(|l| Some((site_name(l["name"].as_str()?), safe_link(l["url"].as_str()?)?)))
            .collect(),
        videos,
        ..Default::default()
    })
}

/// "INSTAGRAM" -> "Instagram"
fn site_name(s: &str) -> String {
    if s.eq_ignore_ascii_case("twitter") {
        return "X".into();
    }
    let low = s.to_ascii_lowercase();
    let mut c = low.chars();
    c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
}

/// An address from a page that may be given to the browser.
fn safe_link(url: &str) -> Option<String> {
    let url = url.strip_prefix("http://").map(|r| format!("https://{r}")).unwrap_or_else(|| url.to_string());
    let plain = url.chars().all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\'' | '<' | '>' | '\\' | '`' | '|' | '^'));
    (url.starts_with("https://") && plain).then_some(url)
}

/// The biography as markdown, one text per paragraph: the names of other artists are links.
fn paragraphs(html: &str) -> Vec<String> {
    /// Nothing in the text itself may count as markup.
    fn escape(s: &str) -> String {
        let mut out = String::with_capacity(s.len() + 8);
        for c in spot::unescape(s).chars() {
            if c.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(if c.is_whitespace() { ' ' } else { c });
        }
        out
    }
    let mut out = vec![String::new()];
    let mut link: Option<(String, String)> = None; // (address, name so far)
    let add = |out: &mut Vec<String>, link: &mut Option<(String, String)>, s: &str| {
        if let Some((_, name)) = link {
            name.push_str(s);
            return;
        }
        for (i, line) in s.split('\n').enumerate() {
            if i > 0 {
                out.push(String::new());
            }
            if let Some(p) = out.last_mut() {
                p.push_str(&escape(line));
            }
        }
    };
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        add(&mut out, &mut link, &rest[..i]);
        let Some(j) = rest[i..].find('>') else {
            rest = "";
            break;
        };
        let tag = &rest[i + 1..i + j];
        rest = &rest[i + j + 1..];
        let low = tag.to_ascii_lowercase();
        if low.starts_with("a ") {
            let uri = tag.split(['"', '\'']).nth(1).unwrap_or("");
            let inside = ["spotify:artist:", "spotify:album:"]
                .iter()
                .any(|k| uri.strip_prefix(k).is_some_and(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())));
            if inside {
                link = Some((uri.to_string(), String::new()));
            }
        } else if low == "/a" {
            if let Some((uri, name)) = link.take() {
                let name = name.trim();
                if let (Some(p), false) = (out.last_mut(), name.is_empty()) {
                    p.push_str(&format!("[**{}**]({uri})", escape(name)));
                }
            }
        } else if low.starts_with("br") || low == "/p" {
            out.push(String::new());
        }
    }
    // A link that never ended is ordinary text.
    if let Some((_, name)) = link.take() {
        add(&mut out, &mut None, &name);
    }
    add(&mut out, &mut None, rest);
    out.iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// "Song (feat. Somebody) - Remastered" -> "song"
fn bare_title(s: &str) -> String {
    let cut = [" (", " [", " - "].iter().filter_map(|m| s.find(m)).min().unwrap_or(s.len());
    util::fold(s[..cut].trim())
}

/// The videos of the playing song come first.
fn ordered(videos: &[Video], title: &str) -> Vec<Video> {
    let song = bare_title(title);
    let mut out = videos.to_vec();
    out.sort_by_key(|v| bare_title(&v.title) != song);
    out
}

/// One entry for everybody, with all of their roles; who performs the song comes first.
pub(crate) fn people(credits: &[spot::Credit]) -> Vec<Person> {
    let mut out: Vec<Person> = Vec::new();
    for c in credits {
        let i = out.iter().position(|p| p.name == c.name && (p.id == c.id || p.id.is_empty() || c.id.is_empty()));
        let p = match i {
            Some(i) => &mut out[i],
            None => {
                out.push(Person { name: c.name.clone(), ..Default::default() });
                out.last_mut().expect("just added")
            }
        };
        if p.id.is_empty() {
            p.id = c.id.clone();
        }
        p.artist |= c.artist;
        if !p.roles.contains(&c.role) {
            p.roles.push(c.role.clone());
        }
    }
    out.sort_by_key(|p| !p.artist);
    out
}

pub(crate) fn listeners_text(n: u64) -> String {
    if n == 0 {
        return String::new();
    }
    tr!("Aylık {} dinleyici", "{} monthly listeners", util::num(n))
}

/// The address of the cover in the large size, if it is one of Spotify's album covers.
fn large_cover(url: &str) -> String {
    url.replace("/ab67616d00001e02", "/ab67616d0000b273")
}

fn artist_of(uri_or_id: &str) -> bool {
    !uri_or_id.is_empty() && !uri_or_id.contains(':')
}

// ---------------------------------------------------------------- large pictures

impl UiState {
    /// A picture in a size of its own. Empty until it is here; then `large_arrived` puts it in its place.
    pub(crate) fn large(&mut self, url: &str, size: u32) -> Image {
        if url.is_empty() {
            return Image::default();
        }
        let key = img_key(url, size);
        if let Some(i) = self.cards.large.iter().position(|(k, _)| *k == key) {
            if let Some(it) = self.cards.large.remove(i) {
                self.cards.large.push_back(it);
            }
            return self.cards.large.back().map(|(_, i)| i.clone()).unwrap_or_default();
        }
        if self.cards.large_busy.insert(key.clone()) {
            self.app.fetch_image(url.to_string(), size, key);
        }
        Image::default()
    }

    /// The cover of the playing song for the panel and the full screen view.
    pub(crate) fn np_large(&mut self, cover: &str) -> Image {
        self.cards.cover = large_cover(cover);
        let url = self.cards.cover.clone();
        self.large(&url, IMG_M)
    }

    /// The picture of the artist card.
    pub(crate) fn np_artist(&mut self, url: &str) -> Image {
        self.cards.artist = url.to_string();
        self.large(url, IMG_M)
    }
}

pub(crate) fn large_arrived(key: String, url: &str, size: u32, img: Option<api::Rgba>) {
    with_ui(|u| {
        u.cards.large_busy.remove(&key);
        let Some(px) = img else { return };
        let image = Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&px.data, px.w, px.h));
        u.cards.large.push_back((key, image.clone()));
        while u.cards.large.len() > LARGE_KEPT {
            u.cards.large.pop_front();
        }
        let Some(ui) = u.app.ui.upgrade() else { return };
        let g = ui.global::<AppState>();
        if size == IMG_M {
            if u.cards.cover == url {
                g.set_np_cover_l(image.clone());
            }
            if u.cards.artist == url {
                g.set_np_artist_img(image);
            }
            return;
        }
        if u.cards.dialog == url {
            g.set_about_img(image.clone());
        }
        if u.cards.page == url {
            g.set_page_about_img(image);
        }
    });
}

/// A picture of the video row has arrived.
pub(crate) fn refresh_videos(u: &UiState, url: &str, pic: &mut Picture) {
    for (i, _) in u.cards.videos.iter().enumerate().filter(|(_, v)| v.img == url) {
        if let Some(mut row) = u.cards.video_rows.row_data(i) {
            row.cover = pic.get(Cut::Plain);
            u.cards.video_rows.set_row_data(i, row);
        }
    }
}

// ---------------------------------------------------------------- app

impl State {
    pub(crate) fn follows(&self, arid: &str) -> bool {
        self.facts.follow.get(arid).copied().unwrap_or_else(|| {
            let id = format!("artist:{arid}");
            self.artists.iter().any(|c| c.id == id)
        })
    }

    /// Name and picture of an artist, as good as they are known.
    pub(crate) fn artist_face(&self, arid: &str) -> (String, String) {
        let (name, avatar) = self.artist_info.get(arid).cloned().unwrap_or_default();
        let Some(a) = self.facts.known.get(arid) else { return (name, avatar) };
        let pic = a.pictures().into_iter().next().unwrap_or(avatar);
        (if name.is_empty() { a.name.clone() } else { name }, pic)
    }

    /// Artists have their monthly listeners in the place where lists have the number of songs.
    pub(crate) fn page_meta(&self, p: &PageData) -> String {
        match p.id.strip_prefix("artist:") {
            Some(arid) => self.facts.known.get(arid).map(|a| listeners_text(a.listeners)).unwrap_or_default(),
            None => p.meta(),
        }
    }
}

impl App {
    /// The panel has come on the screen, or another track plays while it is there.
    pub(crate) fn load_cards(self: &Arc<Self>, ui: &AppWindow) {
        if !ui.global::<AppState>().get_np_open() {
            return;
        }
        let Some(t) = self.st().cur.clone() else { return };
        self.load_lyrics();
        self.load_people(t.clone());
        self.load_about(&t.artist_id());
        self.render_cards(ui);
    }

    /// Reads what there is to know of an artist, unless that was done a short while ago.
    pub(crate) fn load_about(self: &Arc<Self>, arid: &str) {
        if !artist_of(arid) || self.api().is_none() {
            return;
        }
        {
            let mut st = self.st();
            if st.facts.known.get(arid).is_some_and(|a| util::now_secs() < a.until) || !st.facts.busy.insert(arid.to_string()) {
                return;
            }
        }
        let (app, arid) = (self.clone(), arid.to_string());
        self.rt.spawn(async move {
            let extra = {
                let (app, arid) = (app.clone(), arid.clone());
                app.rt.clone().spawn(async move {
                    let session = app.wait_session(Duration::from_secs(20)).await?;
                    match spot::biography(&session, &arid).await {
                        Ok(r) => Some(r),
                        Err(e) => {
                            log(format!("could not get the artist's pictures: {e:#}"));
                            None
                        }
                    }
                })
            };
            let page = async {
                let url = format!("https://open.spotify.com/artist/{arid}");
                let html = app.http.get(url).send().await?.error_for_status()?.text().await?;
                parse_artist(&html, &arid).ok_or_else(|| anyhow!("there is no data in it"))
            };
            let (mut about, life) = match page.await {
                Ok(a) => (a, LIFE),
                Err(e) => {
                    log(format!("could not read the artist's page: {e:#}"));
                    (About::default(), RETRY)
                }
            };
            about.until = util::now_secs() + life;
            // The pictures are usually here first. If the session is still being set up, the rest doesn't wait.
            tokio::pin!(extra);
            if let Ok(r) = tokio::time::timeout(Duration::from_millis(700), &mut extra).await {
                about.add(r.ok().flatten());
                app.keep_about(&arid, about);
            } else {
                app.keep_about(&arid, about.clone());
                about.add(extra.await.ok().flatten());
                app.keep_about(&arid, about);
            }
            app.st().facts.busy.remove(&arid);
        });
    }

    fn keep_about(self: &Arc<Self>, arid: &str, a: About) {
        {
            let mut st = self.st();
            if st.facts.known.len() >= KEPT && !st.facts.known.contains_key(arid) {
                let old = st.facts.known.iter().min_by_key(|(_, a)| a.until).map(|(k, _)| k.clone());
                if let Some(k) = old {
                    st.facts.known.remove(&k);
                }
            }
            st.facts.known.insert(arid.to_string(), Arc::new(a));
        }
        let arid = arid.to_string();
        self.ui_do(move |app, ui| {
            let (playing, page, dialog) = {
                let st = app.st();
                let id = format!("artist:{arid}");
                (st.cur.as_ref().is_some_and(|t| t.artist_id() == arid), (st.page_id == id).then_some(id), st.facts.dialog == arid)
            };
            if playing {
                app.render_np(ui);
                app.render_cards(ui);
            }
            if let Some(id) = page {
                app.sync_page(ui, &id);
            }
            if dialog {
                app.render_about(ui);
            }
        });
    }

    /// Who worked on the song, for the credits card.
    fn load_people(self: &Arc<Self>, t: Track) {
        if !t.uri.starts_with("spotify:track:") || self.api().is_none() {
            return;
        }
        {
            let mut st = self.st();
            if st.facts.people.as_ref().is_some_and(|(u, _)| *u == t.uri) || st.facts.people_busy == t.uri {
                return;
            }
            st.facts.people_busy = t.uri.clone();
        }
        let app = self.clone();
        self.rt.spawn(async move {
            let (credits, _) = app.credits_of(&t).await;
            let here = {
                let mut st = app.st();
                // Another song may have been asked for meanwhile.
                if st.facts.people_busy == t.uri {
                    st.facts.people_busy.clear();
                }
                let here = st.cur.as_ref().is_some_and(|c| c.uri == t.uri);
                if here {
                    st.facts.people = Some((t.uri.clone(), people(&credits)));
                }
                here
            };
            if here {
                app.ui_do(|app, ui| app.render_cards(ui));
            }
        });
    }

    /// Fills the artist card, the videos and the credits of the panel with what is known by now.
    pub(crate) fn render_cards(self: &Arc<Self>, ui: &AppWindow) {
        let (about, following, people, videos) = {
            let mut guard = self.st();
            let st = &mut *guard;
            let Some(t) = st.cur.clone() else { return };
            let arid = t.artist_id();
            let about = st.facts.known.get(&arid).cloned();
            let people: Vec<(Person, bool)> = match &st.facts.people {
                Some((u, p)) if *u == t.uri => p.iter().take(PEOPLE).map(|p| (p.clone(), st.follows(&p.id))).collect(),
                _ => Vec::new(),
            };
            let videos = about.as_ref().map(|a| ordered(&a.videos, &t.title)).unwrap_or_default();
            st.facts.videos = videos.clone();
            (about, st.follows(&arid), people, videos)
        };
        let g = ui.global::<AppState>();
        g.set_np_listeners(about.as_ref().map(|a| listeners_text(a.listeners)).unwrap_or_default().into());
        g.set_np_bio(about.as_ref().map(|a| spot::strip_html(&a.bio)).unwrap_or_default().into());
        g.set_np_following(following);
        with_ui(|u| {
            // The rows are only made again if they are others: the row keeps its place while it is looked at.
            if u.cards.videos != videos {
                let rows: Vec<VideoItem> = videos
                    .iter()
                    .map(|v| VideoItem {
                        title: v.title.as_str().into(),
                        artist: v.artists.iter().map(|a| a.1.as_str()).collect::<Vec<_>>().join(", ").into(),
                        cover: u.image(&v.img, IMG_L, Cut::Plain, true),
                        explicit: v.explicit,
                    })
                    .collect();
                u.cards.video_rows = Rc::new(VecModel::from(rows));
                u.cards.videos = videos;
                g.set_np_videos(ModelRc::from(u.cards.video_rows.clone()));
            }
            if u.cards.people != people {
                let rows: Vec<PersonItem> = people
                    .iter()
                    .map(|(p, following)| PersonItem {
                        name: p.name.as_str().into(),
                        role: p.roles.join(", ").into(),
                        id: p.id.as_str().into(),
                        artist: p.artist && !p.id.is_empty(),
                        following: *following,
                    })
                    .collect();
                u.cards.people = people;
                g.set_np_people(ModelRc::new(VecModel::from(rows)));
            }
        });
    }

    // ------------------------------------------------------------ header and title of the panel

    /// "…" of the panel: the menu of the playing song.
    pub(crate) fn np_menu(self: &Arc<Self>, ui: &AppWindow) {
        let Some(t) = self.st().cur.clone() else { return };
        let item = with_ui(|u| track_items(u, std::slice::from_ref(&t), &[], Some(Cut::Plain), 0..0, 0).remove(0));
        if let Some(item) = item {
            self.track_menu_for(ui, item, vec![t], "card", -1);
        }
    }

    pub(crate) fn np_copy(self: &Arc<Self>, ui: &AppWindow) {
        let Some(uri) = self.st().cur.as_ref().map(|t| t.uri.clone()) else { return };
        self.copy_link(ui, &uri);
    }

    // ------------------------------------------------------------ videos

    /// The app plays sound only: the video opens in the browser.
    pub(crate) fn open_video(self: &Arc<Self>, ui: &AppWindow, i: usize) {
        let Some(v) = self.st().facts.videos.get(i).cloned() else { return };
        self.open_link(&features::spotify_link(&v.uri));
        self.toast(ui, lang::t("Video tarayıcında açılıyor", "The video opens in your browser"));
    }

    /// "…" or a right-click on a video: the menu of the song.
    pub(crate) fn video_menu(self: &Arc<Self>, ui: &AppWindow, i: usize) {
        let Some(v) = self.st().facts.videos.get(i).cloned() else { return };
        let id = v.uri.rsplit(':').next().unwrap_or("").to_string();
        let t = Track {
            uri: v.uri.clone(),
            id: id.clone(),
            title: v.title,
            artists: v.artists,
            img_s: v.img.clone(),
            img_l: v.img,
            explicit: v.explicit,
            ..Default::default()
        };
        let item = with_ui(|u| track_items(u, std::slice::from_ref(&t), &[], Some(Cut::Plain), 0..0, 0).remove(0));
        let Some(item) = item else { return };
        self.track_menu_for(ui, item, vec![t], "card", -1);
        // The page doesn't tell the album and the length: they are added before something is chosen.
        let Some(api) = self.api() else { return };
        let app = self.clone();
        self.rt.spawn(async move {
            if let Ok(full) = api.track(&id).await {
                let mut st = app.st();
                if let [only] = st.menu_tracks.as_mut_slice() {
                    if only.uri == v.uri {
                        *only = full;
                    }
                }
            }
        });
    }

    // ------------------------------------------------------------ "About the artist" dialog

    /// `id` is the one of the artist or of their page ("artist:…").
    pub(crate) fn open_about(self: &Arc<Self>, ui: &AppWindow, id: &str) {
        let arid = id.strip_prefix("artist:").unwrap_or(id);
        if !artist_of(arid) {
            return;
        }
        {
            let mut st = self.st();
            st.facts.dialog = arid.to_string();
            st.facts.picture = 0;
        }
        self.load_about(arid);
        self.render_about(ui);
        ui.global::<AppState>().set_dialog("about".into());
    }

    /// The next (1) or the previous (-1) picture.
    pub(crate) fn about_step(self: &Arc<Self>, ui: &AppWindow, d: i32) {
        {
            let mut guard = self.st();
            let st = &mut *guard;
            let n = st.facts.known.get(&st.facts.dialog).map(|a| a.pictures().len()).unwrap_or(0);
            st.facts.picture = (st.facts.picture as i32 + d).clamp(0, n.max(1) as i32 - 1) as usize;
        }
        self.render_about(ui);
    }

    fn render_about(self: &Arc<Self>, ui: &AppWindow) {
        let (name, face, about, at) = {
            let st = self.st();
            let (name, face) = st.artist_face(&st.facts.dialog);
            (name, face, st.facts.known.get(&st.facts.dialog).cloned().unwrap_or_default(), st.facts.picture)
        };
        let num = |n: u64| if n == 0 { SharedString::new() } else { util::num(n).into() };
        let pictures = about.pictures();
        let g = ui.global::<AppState>();
        g.set_about_name(name.into());
        g.set_about_followers(num(about.followers));
        g.set_about_listeners(num(about.listeners));
        let bio: Vec<StyledText> = paragraphs(&about.bio)
            .iter()
            .map(|p| StyledText::from_markdown(p).unwrap_or_else(|_| StyledText::from_plain_text(&spot::strip_html(p))))
            .collect();
        g.set_about_bio(ModelRc::new(VecModel::from(bio)));
        let links: Vec<LinkItem> =
            about.links.iter().map(|(n, u)| LinkItem { name: n.as_str().into(), url: u.as_str().into() }).collect();
        g.set_about_links(ModelRc::new(VecModel::from(links)));
        g.set_about_pics(pictures.len() as i32);
        g.set_about_pic(at as i32);
        let url = pictures.get(at).cloned().unwrap_or(face);
        with_ui(|u| {
            u.cards.dialog = url.clone();
            g.set_about_img(u.large(&url, IMG_XL));
            // The next one is ready when it is asked for.
            if let Some(next) = pictures.get(at + 1) {
                u.large(next, IMG_XL);
            }
        });
    }

    /// A link in the biography or below the numbers.
    pub(crate) fn about_link(self: &Arc<Self>, ui: &AppWindow, link: &str) {
        for kind in ["artist", "album"] {
            if let Some(id) = link.strip_prefix(&format!("spotify:{kind}:")) {
                ui.global::<AppState>().set_dialog(SharedString::new());
                self.navigate(ui, Nav::Page(format!("{kind}:{id}")));
                return;
            }
        }
        if let Some(url) = safe_link(link) {
            self.open_link(&url);
        }
    }

    /// The picture of the "About" card on an artist's page.
    pub(crate) fn page_about(&self, ui: &AppWindow, p: &PageData) {
        let g = ui.global::<AppState>();
        let (bio, pic) = match p.id.strip_prefix("artist:") {
            Some(arid) => {
                let st = self.st();
                let known = st.facts.known.get(arid).map(|a| spot::strip_html(&a.bio)).filter(|b| !b.is_empty());
                (known.unwrap_or_else(|| p.bio.clone()), st.artist_face(arid).1)
            }
            None => Default::default(),
        };
        g.set_page_bio(bio.as_str().into());
        with_ui(|u| {
            u.cards.page = if bio.is_empty() { String::new() } else { pic };
            let url = u.cards.page.clone();
            g.set_page_about_img(u.large(&url, IMG_XL));
        });
    }
}

impl About {
    /// Adds what comes through the session: the text, if the page had none, and the pictures.
    fn add(&mut self, extra: Option<(String, Vec<String>)>) {
        let Some((bio, pictures)) = extra else { return };
        if self.bio.is_empty() {
            self.bio = bio;
        }
        self.gallery = pictures;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(v: &Value) -> String {
        let b = base64::engine::general_purpose::STANDARD.encode(v.to_string());
        format!("<html><script id=\"initialState\" type=\"text/plain\">{b}</script><script>x</script></html>")
    }

    fn video(uri: &str, name: &str) -> Value {
        serde_json::json!({"data": {
            "uri": uri, "name": name,
            "artists": {"items": [
                {"uri": "spotify:artist:a1", "profile": {"name": "One"}},
                {"uri": "spotify:artist:a2", "profile": {"name": "Two"}}]},
            "contentRatingV2": {"labels": ["EXPLICIT"]},
            "albumOfTrack": {"coverArt": {"sources": [
                {"url": "https://i/1280", "width": 1280, "height": 720},
                {"url": "https://i/640", "width": 640, "height": 360}]}}}})
    }

    #[test]
    fn reads_the_public_page_of_an_artist() {
        let v = serde_json::json!({"entities": {"items": {"spotify:artist:x1": {
            "profile": {
                "name": "Somebody",
                "biography": {"text": "Sings <a href=\"spotify:artist:a1\">One</a>."},
                "externalLinks": {"items": [
                    {"name": "INSTAGRAM", "url": "https://instagram.com/somebody"},
                    {"name": "TWITTER", "url": "http://twitter.com/somebody"},
                    {"name": "BAD", "url": "javascript:alert(1)"}]}},
            "stats": {"monthlyListeners": 96163233, "followers": 1200},
            "visuals": {"avatarImage": {"sources": [
                {"url": "https://i/160", "width": 160}, {"url": "https://i/640", "width": 640}]}},
            "relatedMusicVideos": {"items": [
                video("spotify:track:t1", "First"), video("spotify:track:t1", "First"),
                video("spotify:track:t2", "Second"), {"data": {"name": "No address"}}]}
        }}}});
        let a = parse_artist(&page(&v), "x1").expect("an artist");
        assert_eq!((a.name.as_str(), a.listeners, a.followers), ("Somebody", 96163233, 1200));
        assert_eq!(a.avatar, "https://i/640");
        assert_eq!(a.pictures(), ["https://i/640"]);
        assert_eq!(
            a.links,
            [
                ("Instagram".to_string(), "https://instagram.com/somebody".to_string()),
                ("X".to_string(), "https://twitter.com/somebody".to_string())
            ]
        );
        assert_eq!(a.videos.len(), 2);
        let v = &a.videos[0];
        assert_eq!((v.uri.as_str(), v.img.as_str(), v.explicit), ("spotify:track:t1", "https://i/640", true));
        assert_eq!(v.artists[1], ("a2".to_string(), "Two".to_string()));
        assert!(parse_artist(&page(&v_empty()), "x1").is_none());
        assert!(parse_artist("<html>no data</html>", "x1").is_none());
    }

    fn v_empty() -> Value {
        serde_json::json!({"entities": {"items": {}}})
    }

    #[test]
    fn biography_becomes_paragraphs_with_links() {
        let p = paragraphs("Born in *1986* &amp; raised.\n\nWorks with <a href=\"spotify:artist:abc1\">A_B</a>, <a href=\"https://x\">them</a>.<br/>End");
        assert_eq!(p, [
            "Born in \\*1986\\* \\& raised\\.",
            "Works with [**A\\_B**](spotify:artist:abc1)\\, them\\.",
            "End",
        ]);
        for x in &p {
            assert!(StyledText::from_markdown(x).is_ok(), "{x}");
        }
        assert!(paragraphs("").is_empty());
        assert_eq!(paragraphs("open <a href=\"spotify:artist:abc1\">end"), ["open end"]);
    }

    #[test]
    fn videos_of_the_song_come_first() {
        let v = |t: &str| Video { title: t.into(), uri: t.into(), ..Default::default() };
        let o = ordered(&[v("Other"), v("Song (Official Video)"), v("Third")], "Song - Remastered 2011");
        assert_eq!(o.iter().map(|v| v.title.as_str()).collect::<Vec<_>>(), ["Song (Official Video)", "Other", "Third"]);
    }

    #[test]
    fn people_are_named_once() {
        let c = |role: &str, name: &str, id: &str, artist: bool| spot::Credit {
            group: role.into(),
            role: role.into(),
            name: name.into(),
            id: id.into(),
            artist,
        };
        let p = people(&[c("Writer", "B", "", false), c("Main artist", "A", "1", true), c("Writer", "A", "1", false), c("Writer", "B", "", false)]);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].name.as_str(), p[0].artist, p[0].roles.join(", ").as_str()), ("A", true, "Main artist, Writer"));
        assert_eq!((p[1].name.as_str(), p[1].artist), ("B", false));
    }

    #[test]
    fn listeners_in_both_languages() {
        assert_eq!(listeners_text(96163233), "Aylık 96.163.233 dinleyici");
        assert_eq!(listeners_text(0), "");
        lang::set(true);
        assert_eq!(listeners_text(1500), "1,500 monthly listeners");
        lang::set(false);
    }

    #[test]
    fn large_covers() {
        assert_eq!(large_cover("https://i.scdn.co/image/ab67616d00001e02ff"), "https://i.scdn.co/image/ab67616d0000b273ff");
        assert_eq!(large_cover("demo:album1"), "demo:album1");
    }
}
