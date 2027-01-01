//! App side of the extra parts of the Spotify desktop app: the queue (tracks the user added),
//! autoplay (similar songs when the context ends), song radio, the right-click menu, time-synced
//! lyrics, the sleep timer, Spotify Connect devices, artist extras, save/follow and playlist editing.

use super::*;

/// The latest tracks given to autoplay as seeds, which it must not repeat.
const PLAYED_MAX: usize = 50;
/// The most tracks one autoplay request adds to the queue.
const AUTO_BATCH: usize = 30;
/// How long to wait before retrying after a failed autoplay request.
const AUTO_RETRY: Duration = Duration::from_secs(60);

pub(crate) fn note_played(st: &mut State, t: &Track) {
    if t.uri.is_empty() || st.played.back().is_some_and(|u| u.uri == t.uri) {
        return;
    }
    st.played.push_back(t.clone());
    while st.played.len() > PLAYED_MAX {
        st.played.pop_front();
    }
}

/// The Spotify address of the playing context (for autoplay); the current track if unknown.
fn ctx_uri(st: &State) -> String {
    let cur = st.cur.as_ref().map(|t| t.uri.clone()).unwrap_or_default();
    if st.ctx_id == LIKED && !st.user.id.is_empty() {
        return format!("spotify:user:{}:collection", st.user.id);
    }
    for kind in ["playlist", "album", "artist"] {
        if let Some(id) = st.ctx_id.strip_prefix(&format!("{kind}:")) {
            return format!("spotify:{kind}:{id}");
        }
    }
    cur
}

/// Writes text to the Windows clipboard (in test mode it leaves the clipboard alone and writes to `clip.txt`).
pub(crate) fn copy_text(debug: Option<&Path>, text: &str) -> bool {
    if let Some(d) = debug {
        return std::fs::write(d.join("clip.txt"), text).is_ok();
    }
    clipboard_set(text)
}

#[cfg(windows)]
fn clipboard_set(text: &str) -> bool {
    use std::ffi::c_void;
    const CF_UNICODETEXT: u32 = 13;
    const GMEM_MOVEABLE: u32 = 0x0002;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(format: u32, mem: *mut c_void) -> *mut c_void;
        fn CloseClipboard() -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
        fn GlobalLock(mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(mem: *mut c_void) -> i32;
        fn GlobalFree(mem: *mut c_void) -> *mut c_void;
    }
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: Win32 clipboard calls; once the memory block is handed to the clipboard the system owns
    // it, and if it can't be handed over it is freed here.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        let mut ok = false;
        if EmptyClipboard() != 0 {
            let mem = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
            if !mem.is_null() {
                let p = GlobalLock(mem) as *mut u16;
                if !p.is_null() {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                    GlobalUnlock(mem);
                    ok = !SetClipboardData(CF_UNICODETEXT, mem).is_null();
                }
                if !ok {
                    GlobalFree(mem);
                }
            }
        }
        CloseClipboard();
        ok
    }
}

#[cfg(not(windows))]
fn clipboard_set(_text: &str) -> bool {
    false
}

pub(crate) fn spotify_link(uri: &str) -> String {
    let mut it = uri.split(':');
    match (it.next(), it.next(), it.next()) {
        (Some("spotify"), Some(kind), Some(id)) => format!("https://open.spotify.com/{kind}/{id}"),
        _ => uri.to_string(),
    }
}

fn device_kind(kind: &str) -> String {
    match kind.to_ascii_lowercase().as_str() {
        "computer" => lang::t("Bilgisayar", "Computer").into(),
        "smartphone" => lang::t("Telefon", "Phone").into(),
        "tablet" => "Tablet".into(),
        "speaker" => lang::t("Hoparlör", "Speaker").into(),
        "tv" => lang::t("Televizyon", "TV").into(),
        "avr" | "stb" | "audio_dongle" | "castaudio" | "castvideo" | "cast_audio" | "cast_video" => {
            lang::t("Yayın cihazı", "Cast device").into()
        }
        "gameconsole" | "game_console" => lang::t("Oyun konsolu", "Game console").into(),
        "automobile" => lang::t("Araç", "Car").into(),
        "" | "unknown" => String::new(),
        other => other.to_string(),
    }
}

fn argb_color(v: u32) -> Color {
    Color::from_argb_u8((v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Whether the page is in the library: Spotify's answer or, until it arrives, the library list.
fn page_saved(st: &State, p: &PageData) -> Option<bool> {
    p.saved.or_else(|| st.playlists.iter().chain(&st.albums).chain(&st.artists).chain(&st.shows).any(|c| c.id == p.id).then_some(true))
}

/// Whether the words of the song are on the screen: in a view of their own or in the panel.
pub(crate) fn lyrics_shown(g: &AppState) -> bool {
    g.get_view().as_str() == "lyrics" || (g.get_fullscreen() && g.get_fs_lyrics()) || g.get_np_open()
}

impl App {
    // ------------------------------------------------------------ queue

    /// If the list in the browser player is no longer valid after a queue change, it is sent again
    /// from the current position (as with shuffle); while paused, it is sent when playback starts.
    pub(crate) fn resend_if_loaded(self: &Arc<Self>) {
        if !self.web_mode() {
            return;
        }
        let resend = {
            let mut st = self.st();
            if !st.player_loaded || st.web_window.last() == Some(&st.qpos) {
                None
            } else if st.playing {
                Some(st.position())
            } else {
                st.player_loaded = false;
                st.pos_ms = st.position();
                None
            }
        };
        if let Some(pos) = resend {
            self.web_play(pos);
        }
    }

    /// Spotify's "Add to queue": after the current track, behind the tracks added earlier.
    pub(crate) fn add_to_queue(self: &Arc<Self>, tracks: Vec<Track>) {
        if tracks.is_empty() {
            return;
        }
        let n = tracks.len();
        let empty = self.st().cur.is_none();
        if empty {
            // Nothing is loaded: the added tracks become the queue itself (paused).
            {
                let mut st = self.st();
                st.ctx_gen += 1;
                st.queue = tracks;
                st.ctx_len = st.queue.len();
                st.order = (0..st.queue.len()).collect();
                st.qpos = 0;
                st.uq = 0;
                st.auto_from = None;
                st.auto_next.clear();
                st.ctx_id.clear();
                st.ctx_name.clear();
                st.restored = false;
            }
            self.load_current(false);
        } else {
            {
                let mut guard = self.st();
                let st = &mut *guard;
                let at = (st.qpos + 1 + st.uq).min(st.order.len());
                for (k, t) in tracks.into_iter().enumerate() {
                    let i = st.queue.len();
                    st.queue.push(t);
                    st.order.insert(at + k, i);
                }
                st.uq += n;
                if let Some(a) = st.auto_from.as_mut() {
                    if *a >= at {
                        *a += n;
                    }
                }
            }
            self.resend_if_loaded();
        }
        self.toast_any(if n == 1 {
            lang::t("Sıraya eklendi", "Added to queue").to_string()
        } else {
            tr!("{n} şarkı sıraya eklendi", "{n} songs added to queue")
        });
        self.ui_do(|app, ui| {
            app.render_np(ui);
            app.render_queue(ui);
        });
    }

    /// "Play next": right after the current track, in front of the tracks added earlier.
    pub(crate) fn play_next(self: &Arc<Self>, tracks: Vec<Track>) {
        if self.st().cur.is_none() {
            self.add_to_queue(tracks);
            return;
        }
        let n = tracks.len();
        if n == 0 {
            return;
        }
        {
            let mut guard = self.st();
            let st = &mut *guard;
            let at = (st.qpos + 1).min(st.order.len());
            for (k, t) in tracks.into_iter().enumerate() {
                let i = st.queue.len();
                st.queue.push(t);
                st.order.insert(at + k, i);
            }
            st.uq += n;
            if let Some(a) = st.auto_from.as_mut() {
                if *a >= at {
                    *a += n;
                }
            }
        }
        self.resend_if_loaded();
        self.toast_any(if n == 1 {
            lang::t("Sonraki olarak çalınacak", "Will play next").to_string()
        } else {
            tr!("{n} şarkı sonraki olarak çalınacak", "{n} songs will play next")
        });
        self.ui_do(|app, ui| app.render_queue(ui));
    }

    /// Removes item `i` of the "Next in queue" list (the tracks the user added) from the queue.
    pub(crate) fn remove_queued(self: &Arc<Self>, i: usize) {
        {
            let mut guard = self.st();
            let st = &mut *guard;
            if i >= st.uq {
                return;
            }
            let pos = st.qpos + 1 + i;
            if pos >= st.order.len() {
                return;
            }
            st.order.remove(pos);
            st.uq -= 1;
            if let Some(a) = st.auto_from.as_mut() {
                if *a > pos {
                    *a -= 1;
                }
            }
        }
        self.resend_if_loaded();
        self.ui_do(|app, ui| app.render_queue(ui));
    }

    pub(crate) fn clear_queue(self: &Arc<Self>) {
        {
            let mut guard = self.st();
            let st = &mut *guard;
            if st.uq == 0 {
                return;
            }
            let from = (st.qpos + 1).min(st.order.len());
            let to = (from + st.uq).min(st.order.len());
            st.order.drain(from..to);
            let removed = to - from;
            st.uq = 0;
            if let Some(a) = st.auto_from.as_mut() {
                if *a >= to {
                    *a -= removed;
                }
            }
        }
        self.resend_if_loaded();
        self.ui_do(|app, ui| app.render_queue(ui));
    }

    // ------------------------------------------------------------ autoplay

    pub(crate) fn set_autoplay(self: &Arc<Self>, on: bool) {
        {
            let mut st = self.st();
            st.autoplay = on;
            st.auto_fail_at = None;
            if !on {
                // Autoplay tracks that haven't played yet leave the queue.
                if let Some(a) = st.auto_from.take() {
                    let keep = a.max(st.qpos + 1);
                    st.order.truncate(keep);
                }
                st.auto_next.clear();
                st.auto_resume = false;
            }
        }
        if on {
            self.check_autoplay();
        } else {
            self.resend_if_loaded();
        }
        self.ui_do(move |app, ui| {
            ui.global::<AppState>().set_autoplay(on);
            app.render_queue(ui);
        });
    }

    /// Once the end of the context is reached (at most one track left), similar songs are requested.
    pub(crate) fn check_autoplay(self: &Arc<Self>) {
        let go = {
            let mut st = self.st();
            let remaining = st.order.len().saturating_sub(st.qpos + 1);
            let ok = st.autoplay
                && st.repeat == 0
                && !st.auto_busy
                && !st.restored
                && st.cur.as_ref().is_some_and(|t| !t.uri.starts_with("spotify:episode:"))
                && remaining <= 1
                && st.auto_fail_at.is_none_or(|t| t.elapsed() > AUTO_RETRY);
            if ok {
                st.auto_busy = true;
                Some(st.ctx_gen)
            } else {
                None
            }
        };
        if let Some(seq) = go {
            let app = self.clone();
            self.rt.spawn(async move { app.fetch_autoplay(seq).await });
        }
    }

    async fn fetch_autoplay(self: Arc<Self>, seq: u64) {
        let (ctx, cur, recent, more, have) = {
            let st = self.st();
            let recent: Vec<String> = st.played.iter().rev().take(20).map(|t| t.uri.clone()).collect();
            let have: HashSet<String> = st.order.iter().filter_map(|&i| st.queue.get(i).map(|t| t.uri.clone())).collect();
            let more = (st.auto_from.is_some() && !st.auto_next.is_empty()).then(|| st.auto_next.clone());
            (ctx_uri(&st), st.cur.as_ref().map(|t| t.uri.clone()).unwrap_or_default(), recent, more, have)
        };
        let result: Result<(Vec<Track>, String)> = async {
            let session = self
                .wait_session(Duration::from_secs(20))
                .await
                .ok_or_else(|| anyhow!(lang::t("Spotify oturumu hazır değil", "the Spotify session isn't ready")))?;
            let (mut uris, next) = match more {
                Some(url) => spot::autoplay_more(&session, &url).await?,
                None => match spot::autoplay(&session, &ctx, &recent).await {
                    Ok(r) if !r.0.is_empty() => r,
                    other => {
                        if let Err(e) = &other {
                            log(format!("autoplay from the context failed ({ctx}): {e:#}; trying from the track"));
                        }
                        spot::autoplay(&session, &cur, &recent).await?
                    }
                },
            };
            let recent_set: HashSet<&String> = recent.iter().collect();
            let mut seen = HashSet::new();
            uris.retain(|u| !have.contains(u) && !recent_set.contains(u) && seen.insert(u.clone()));
            uris.truncate(AUTO_BATCH);
            let list = uris.iter().filter_map(|u| SpotifyUri::from_uri(u).ok().map(|x| (x, 0))).collect();
            Ok((meta::tracks(&session, list).await, next))
        }
        .await;
        enum After {
            Nothing,
            Resume,
            GiveUp,
        }
        let after = {
            let mut guard = self.st();
            let st = &mut *guard;
            st.auto_busy = false;
            if st.ctx_gen != seq {
                // Something else started playing meanwhile: the response is stale. The new context may have
                // waited because of this request, so it is checked again.
                drop(guard);
                self.check_autoplay();
                return;
            }
            match result {
                Ok((tracks, next)) if !tracks.is_empty() => {
                    let start = st.order.len();
                    let n = tracks.len();
                    for t in tracks {
                        let i = st.queue.len();
                        st.queue.push(t);
                        st.order.push(i);
                    }
                    if st.auto_from.is_none() {
                        st.auto_from = Some(start);
                    }
                    st.auto_next = next;
                    st.auto_fail_at = None;
                    log(format!("autoplay: added {n} similar songs to the queue"));
                    if std::mem::take(&mut st.auto_resume) { After::Resume } else { After::Nothing }
                }
                other => {
                    match other {
                        Err(e) => log(format!("autoplay request failed: {e:#}")),
                        Ok(_) => log("autoplay: Spotify gave no recommendations"),
                    }
                    st.auto_fail_at = Some(Instant::now());
                    if std::mem::take(&mut st.auto_resume) { After::GiveUp } else { After::Nothing }
                }
            }
        };
        self.ui_do(|app, ui| app.render_queue(ui));
        match after {
            After::Resume => self.next(true),
            After::GiveUp => {
                // No recommendations: go back to the start of the context, paused, as Spotify does.
                self.st().qpos = 0;
                self.load_current(false);
            }
            After::Nothing => {
                // If the queue is at the end of the list sent to Spotify, the new tracks go with the next pass.
            }
        }
    }

    // ------------------------------------------------------------ right-click menu

    /// The track the menu was opened on: the full track info is looked up from the row in the UI.
    fn menu_track(&self, item: &TrackItem) -> Track {
        let uri = item.uri.as_str();
        let st = self.st();
        st.find_track(uri)
            .or_else(|| st.recent_view.iter().find(|t| t.uri == uri).cloned())
            .or_else(|| st.recent_tracks.iter().find(|x| x.0.uri == uri).map(|x| x.0.clone()))
            // If it isn't in a known list, it is built from the row's info (without cover and length).
            .unwrap_or_else(|| Track {
                uri: uri.to_string(),
                id: uri.rsplit(':').next().unwrap_or("").to_string(),
                title: item.title.to_string(),
                artists: vec![(item.artist_id.to_string(), item.artist.to_string())],
                album: item.album.to_string(),
                album_id: item.album_id.to_string(),
                ..Default::default()
            })
    }

    pub(crate) fn open_track_menu(self: &Arc<Self>, ui: &AppWindow, item: TrackItem, origin: &str, index: i32) {
        if item.uri.is_empty() {
            return;
        }
        // Right-click on a selected row: the menu acts on the whole selection; on another row: only on that one.
        let mut tracks = Vec::new();
        if origin == "page" && index >= 0 {
            let row = index as usize;
            if !self.st().sel.contains(&row) {
                self.page_select(ui, index, false, false);
            }
            tracks = self.selected_tracks();
        }
        if tracks.is_empty() {
            tracks.push(self.menu_track(&item));
        }
        self.track_menu_for(ui, item, tracks, origin, index);
    }

    /// Opens the track menu for `tracks` (`item`: the row it was opened on).
    pub(crate) fn track_menu_for(self: &Arc<Self>, ui: &AppWindow, item: TrackItem, tracks: Vec<Track>, origin: &str, index: i32) {
        let g = ui.global::<AppState>();
        let (own_playlist, queued, liked, playlists) = {
            let mut st = self.st();
            let own_playlist = origin == "page"
                && st.page_id.starts_with("playlist:")
                && st.pages.get(&st.page_id).is_some_and(|p| self.is_own(&st, p));
            let queued = origin == "queue" && index >= 0 && (index as usize) < st.uq;
            let liked = tracks.iter().all(|t| st.is_liked(&t.uri));
            let playlists: Vec<Card> =
                st.playlists.iter().filter(|c| c.owner_id == st.user.id && !st.user.id.is_empty()).cloned().collect();
            st.menu_tracks = tracks.clone();
            (own_playlist, queued, liked, playlists)
        };
        g.set_menu_kind("track".into());
        g.set_menu_episode(tracks.iter().any(|t| t.uri.starts_with("spotify:episode:")));
        g.set_menu_count(tracks.len() as i32);
        g.set_menu_item(item);
        g.set_menu_origin(origin.into());
        g.set_menu_index(index);
        g.set_menu_own_playlist(own_playlist);
        g.set_menu_queued(queued);
        g.set_menu_liked(liked);
        let items: Vec<CardItem> = playlists
            .iter()
            .map(|c| CardItem { id: c.id.as_str().into(), title: c.title.as_str().into(), ..Default::default() })
            .collect();
        g.set_menu_playlists(ModelRc::new(VecModel::from(items)));
        g.set_menu_open(true);
    }

    pub(crate) fn is_own(&self, st: &State, p: &PageData) -> bool {
        p.id.starts_with("playlist:") && !st.user.id.is_empty() && p.owner_id == st.user.id
    }

    pub(crate) fn menu_action(self: &Arc<Self>, ui: &AppWindow, action: &str) {
        let g = ui.global::<AppState>();
        g.set_menu_open(false);
        match g.get_menu_kind().as_str() {
            "page" => {
                let id = self.st().page_id.clone();
                self.item_action(ui, id, action);
            }
            "card" => {
                let id = self.st().menu_card.as_ref().map(|c| c.id.clone()).unwrap_or_default();
                self.item_action(ui, id, action);
            }
            "sleep" => self.set_sleep(action.parse().unwrap_or(0)),
            "lib-sort" => {
                g.set_lib_sort(action.into());
                self.render_library(ui);
            }
            "page-sort" => match action {
                "compact" | "list" => g.set_page_compact(action == "compact"),
                other => {
                    if let Some(key) = other.strip_prefix("sort:") {
                        self.page_sort_by(ui, key);
                    }
                }
            },
            _ => self.track_action(ui, action),
        }
    }

    fn track_action(self: &Arc<Self>, ui: &AppWindow, action: &str) {
        let g = ui.global::<AppState>();
        let tracks = self.st().menu_tracks.clone();
        let Some(first) = tracks.first().cloned() else { return };
        let uris: Vec<String> = tracks.iter().map(|t| t.uri.clone()).collect();
        match action {
            "next" => self.play_next(tracks),
            "queue" => self.add_to_queue(tracks),
            "remove-queue" => self.remove_queued(g.get_menu_index().max(0) as usize),
            "radio" => self.open_radio(first.uri.clone(), String::new(), false),
            "artist" => {
                let id = first.artist_id();
                if id.contains(':') {
                    self.navigate(ui, Nav::Page(id)); // an episode's podcast
                } else if !id.is_empty() {
                    self.navigate(ui, Nav::Page(format!("artist:{id}")));
                }
            }
            "album" => {
                if !first.album_id.is_empty() {
                    self.navigate(ui, Nav::Page(format!("album:{}", first.album_id)));
                }
            }
            "credits" => self.open_credits(ui, first),
            "like" => {
                let liked = {
                    let st = self.st();
                    uris.iter().all(|u| st.is_liked(u))
                };
                self.like_many(ui, uris, !liked);
            }
            "copy" => self.copy_link(ui, &first.uri),
            "remove-playlist" => {
                let pid = self.st().page_id.strip_prefix("playlist:").map(String::from);
                if let Some(pid) = pid {
                    self.remove_from_playlist(pid, uris);
                }
            }
            "new-playlist" => {
                let name = (tracks.len() == 1).then(|| first.title.clone());
                self.create_playlist(name, uris);
            }
            other => {
                if let Some(pid) = other.strip_prefix("playlist:") {
                    self.add_uris_to_playlist(pid.to_string(), uris);
                }
            }
        }
    }

    pub(crate) fn copy_link(self: &Arc<Self>, ui: &AppWindow, uri: &str) {
        let ok = !uri.is_empty() && copy_text(self.debug.as_deref(), &spotify_link(uri));
        let msg = if ok {
            lang::t("Bağlantı panoya kopyalandı", "Link copied to clipboard")
        } else {
            lang::t("Bağlantı kopyalanamadı", "The link couldn't be copied")
        };
        self.toast(ui, msg);
    }

    /// Right-click on a card, a library row or a shortcut.
    pub(crate) fn open_card_menu(self: &Arc<Self>, ui: &AppWindow, id: &str) {
        let g = ui.global::<AppState>();
        if let Some(rest) = id.strip_prefix("track:") {
            if let Some(t) = self.card_track(id, rest) {
                let item = with_ui(|u| track_items(u, std::slice::from_ref(&t), &[], Some(Cut::Plain), 0..1, 0).remove(0));
                if let Some(item) = item {
                    self.track_menu_for(ui, item, vec![t], "card", -1);
                }
            }
            return;
        }
        if let Some(ep) = id.strip_prefix("episode:") {
            if let Some(e) = self.find_episode(ep) {
                self.episode_menu_for(ui, e);
            }
            return;
        }
        let (card, kind, own, saved, public, pinned) = {
            let mut st = self.st();
            let card = if id == LIKED { liked_card(st.liked_total) } else { st.known.get(id).cloned().unwrap_or_default() };
            if card.id.is_empty() {
                return;
            }
            let kind = id.split(':').next().unwrap_or("").to_string();
            let own = kind == "playlist" && !st.user.id.is_empty() && card.owner_id == st.user.id;
            let in_library = st.playlists.iter().chain(&st.albums).chain(&st.artists).chain(&st.shows).any(|c| c.id == id);
            st.menu_card = Some(card.clone());
            let pinned = st.pins.iter().any(|p| p == id);
            (card.clone(), kind, own, in_library, own.then_some(card.public).flatten(), pinned)
        };
        let item = with_ui(|u| card_items(u, std::slice::from_ref(&card), IMG_S, Cut::Plain, 1).remove(0)).unwrap_or_default();
        g.set_menu_kind("card".into());
        g.set_menu_card(item);
        g.set_menu_card_kind(kind.as_str().into());
        g.set_menu_own_playlist(own);
        g.set_menu_saved(saved as i32);
        g.set_menu_public(public.map_or(-1, |p| p as i32));
        g.set_menu_pinned(pinned);
        g.set_menu_open(true);
    }

    pub(crate) fn open_page_menu(self: &Arc<Self>, ui: &AppWindow) {
        let (own, public, pinned) = {
            let st = self.st();
            let p = st.pages.get(&st.page_id);
            let own = p.is_some_and(|p| self.is_own(&st, p));
            (own, p.and_then(|p| p.public).filter(|_| own), st.pins.contains(&st.page_id))
        };
        let g = ui.global::<AppState>();
        g.set_menu_kind("page".into());
        g.set_menu_own_playlist(own);
        g.set_menu_public(public.map_or(-1, |p| p as i32));
        g.set_menu_pinned(pinned);
        g.set_menu_open(true);
    }

    /// An action of the page's "…" menu or of a card's menu on the playlist, album, artist or podcast `id`.
    fn item_action(self: &Arc<Self>, ui: &AppWindow, id: String, action: &str) {
        if id.is_empty() {
            return;
        }
        let g = ui.global::<AppState>();
        match action {
            "play" => self.play_item(id),
            "next" | "queue" => {
                let (app, next) = (self.clone(), action == "next");
                self.rt.spawn(async move {
                    match app.item_tracks(&id).await {
                        Ok(tracks) if tracks.is_empty() => app.toast_any(lang::t(
                            "Burada sıraya eklenecek şarkı yok",
                            "There are no songs here to add to the queue",
                        )),
                        Ok(tracks) if next => app.play_next(tracks),
                        Ok(tracks) => app.add_to_queue(tracks),
                        Err(e) => app.toast_any(tr!("Sıraya eklenemedi: {e}", "Couldn't add to queue: {e}")),
                    }
                });
            }
            "radio" => {
                if let Some(uri) = page_uri(&id) {
                    self.open_radio(uri, String::new(), false);
                }
            }
            "save" => {
                let saved = {
                    let st = self.st();
                    st.playlists.iter().chain(&st.albums).chain(&st.artists).chain(&st.shows).any(|c| c.id == id)
                };
                self.save_item(ui, id, !saved);
            }
            "copy" => self.copy_link(ui, &page_uri(&id).unwrap_or_default()),
            "edit" | "delete" => {
                let (title, desc) = {
                    let mut st = self.st();
                    st.dialog_id = id.clone();
                    match (st.pages.get(&id), st.known.get(&id)) {
                        (Some(p), _) => (p.title.clone(), p.desc.clone()),
                        (None, Some(c)) => (c.title.clone(), c.desc.clone()),
                        _ => return,
                    }
                };
                g.set_dialog_name(title.as_str().into());
                g.set_dialog_desc(desc.as_str().into());
                g.set_dialog(action.into());
            }
            "public" => self.toggle_public(id),
            "pin" => {
                let pinned = {
                    let mut st = self.st();
                    let was = st.pins.iter().position(|p| *p == id);
                    match was {
                        Some(i) => {
                            st.pins.remove(i);
                        }
                        None => st.pins.push(id),
                    }
                    was.is_none()
                };
                self.render_library(ui);
                self.toast(
                    ui,
                    if pinned {
                        lang::t("Kitaplığın en üstüne sabitlendi", "Pinned to the top of the library")
                    } else {
                        lang::t("Sabitleme kaldırıldı", "Unpinned")
                    },
                );
            }
            _ => {}
        }
    }

    /// All songs of a playlist, album, artist or liked songs; waits until a long list has fully arrived.
    async fn item_tracks(self: &Arc<Self>, id: &str) -> Result<Vec<Track>> {
        self.ensure_page(id).await?;
        for _ in 0..300 {
            let (tracks, busy) = {
                let st = self.st();
                let Some(p) = st.pages.get(id) else { return Ok(Vec::new()) };
                (p.tracks.clone(), p.busy || p.next.is_some())
            };
            if !busy {
                return Ok(tracks);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Err(anyhow!(lang::t("liste zamanında yüklenemedi", "the playlist wasn't loaded in time")))
    }

    fn toggle_public(self: &Arc<Self>, id: String) {
        let app = self.clone();
        self.rt.spawn(async move {
            let Some(pid) = id.strip_prefix("playlist:") else { return };
            let now = {
                let st = app.st();
                st.pages.get(&id).and_then(|p| p.public).or_else(|| st.known.get(&id).and_then(|c| c.public)).unwrap_or(false)
            };
            let Some(api) = app.ensure_modify().await else { return };
            match api.set_public(pid, !now).await {
                Ok(()) => {
                    {
                        let mut st = app.st();
                        for c in st.playlists.iter_mut().filter(|c| c.id == id) {
                            c.public = Some(!now);
                        }
                        if let Some(c) = st.known.get_mut(&id) {
                            c.public = Some(!now);
                        }
                        if let Some(p) = st.pages.get_mut(&id) {
                            p.edit(|p| p.public = Some(!now));
                        }
                    }
                    app.toast_any(if now {
                        lang::t("Liste artık gizli", "The playlist is private now")
                    } else {
                        lang::t("Liste artık herkese açık", "The playlist is public now")
                    });
                }
                Err(e) => app.toast_any(tr!("Değiştirilemedi: {e}", "Couldn't change it: {e}")),
            }
        });
    }

    /// Asks once for the playlist editing scopes (added later) if they are missing.
    pub(crate) async fn ensure_modify(self: &Arc<Self>) -> Option<Arc<Api>> {
        let api = self.api()?;
        if api.has_scopes(api::MODIFY_SCOPES).await {
            return Some(api);
        }
        let cid = self.client_id()?;
        self.toast_any(lang::t("Bu işlem için Spotify bir kez izin isteyecek", "Spotify will ask for permission for this once"));
        match self.oauth_flow(&cid, api::WEB_REDIRECT, api::SCOPES).await {
            Ok(tok) => {
                api.set_token(tok).await;
                Some(api)
            }
            Err(e) => {
                if e.downcast_ref::<Cancelled>().is_none() {
                    self.toast_any(tr!("İzin alınamadı: {e}", "Couldn't get permission: {e}"));
                }
                None
            }
        }
    }

    pub(crate) fn add_uris_to_playlist(self: &Arc<Self>, pid: String, uris: Vec<String>) {
        let app = self.clone();
        self.rt.spawn(async move {
            let Some(api) = app.ensure_modify().await else { return };
            let name = app.st().known.get(&format!("playlist:{pid}")).map(|c| c.title.clone()).unwrap_or_default();
            match api.add_to_playlist(&pid, &uris).await {
                Ok(()) => {
                    app.toast_any(if name.is_empty() {
                        lang::t("Çalma listesine eklendi", "Added to playlist").to_string()
                    } else {
                        tr!("{name} listesine eklendi", "Added to {name}")
                    });
                    // Reload the open page if it is this playlist.
                    let id = format!("playlist:{pid}");
                    {
                        let mut st = app.st();
                        st.pages.remove(&id);
                    }
                    let open = app.st().page_id == id;
                    if open {
                        app.ui_do(move |app, ui| app.open_page(ui, id));
                    }
                }
                Err(e) => app.toast_any(tr!("Eklenemedi: {e}", "Couldn't add: {e}")),
            }
        });
    }

    fn remove_from_playlist(self: &Arc<Self>, pid: String, uris: Vec<String>) {
        let app = self.clone();
        self.rt.spawn(async move {
            let Some(api) = app.ensure_modify().await else { return };
            match api.remove_from_playlist(&pid, &uris).await {
                Ok(()) => {
                    let id = format!("playlist:{pid}");
                    let n = uris.len();
                    app.page_update(&id, |p| {
                        let before = p.tracks.len();
                        p.tracks.retain(|t| !uris.contains(&t.uri));
                        p.total = p.total.saturating_sub((before - p.tracks.len()) as u32);
                        p.next = None;
                    });
                    app.toast_any(if n == 1 {
                        lang::t("Bu çalma listesinden kaldırıldı", "Removed from this playlist").to_string()
                    } else {
                        tr!("{n} şarkı bu çalma listesinden kaldırıldı", "{n} songs removed from this playlist")
                    });
                }
                Err(e) => app.toast_any(tr!("Kaldırılamadı: {e}", "Couldn't remove: {e}")),
            }
        });
    }

    /// New playlist; if `uris` is given they are added to it, then the playlist is opened.
    pub(crate) fn create_playlist(self: &Arc<Self>, name: Option<String>, uris: Vec<String>) {
        let app = self.clone();
        self.rt.spawn(async move {
            let Some(api) = app.ensure_modify().await else { return };
            let name = name.unwrap_or_else(|| {
                let n =
                    app.st().playlists.iter().filter(|c| c.title.starts_with(lang::t("Çalma listem #", "My Playlist #"))).count()
                        + 1;
                tr!("Çalma listem #{n}", "My Playlist #{n}")
            });
            match api.create_playlist(&name).await {
                Ok(card) => {
                    let pid = card.id.strip_prefix("playlist:").unwrap_or("").to_string();
                    if !uris.is_empty() && !pid.is_empty() {
                        if let Err(e) = api.add_to_playlist(&pid, &uris).await {
                            app.toast_any(tr!(
                                "Liste oluşturuldu ama şarkı eklenemedi: {e}",
                                "The playlist was created, but the song couldn't be added: {e}"
                            ));
                        }
                    }
                    let id = card.id.clone();
                    {
                        let mut st = app.st();
                        st.playlists.insert(0, card.clone());
                        st.remember(&[card]);
                    }
                    app.toast_any(tr!("{name} oluşturuldu", "{name} created"));
                    app.ui_do(move |app, ui| {
                        app.render_library(ui);
                        app.navigate(ui, Nav::Page(id));
                    });
                }
                Err(e) => app.toast_any(tr!("Liste oluşturulamadı: {e}", "Couldn't create the playlist: {e}")),
            }
        });
    }

    // ------------------------------------------------------------ page: save, follow, menu

    /// Whether the album, someone else's playlist or the artist is in the library (asked when the page opens).
    pub(crate) fn spawn_check_saved(self: &Arc<Self>, id: &str) {
        let Some(uri) = page_uri(id) else { return };
        let (app, id) = (self.clone(), id.to_string());
        self.rt.spawn(async move {
            let Some(api) = app.api() else { return };
            if let Ok(v) = api.contains(&[uri]).await {
                let saved = v.first().copied().unwrap_or(false);
                app.page_update(&id, |p| p.saved = Some(saved));
                app.ui_do(move |app, ui| {
                    if app.st().page_id == id {
                        let g = ui.global::<AppState>();
                        g.set_page_saved(saved);
                        g.set_page_can_save(true);
                    }
                });
            }
        });
    }

    pub(crate) fn page_save(self: &Arc<Self>, ui: &AppWindow) {
        let (id, saved) = {
            let st = self.st();
            let saved = st.pages.get(&st.page_id).and_then(|p| page_saved(&st, p)).unwrap_or(false);
            (st.page_id.clone(), saved)
        };
        self.save_item(ui, id, !saved);
    }

    /// Adds the album, playlist, artist or podcast to the library (follows it) or removes it.
    pub(crate) fn save_item(self: &Arc<Self>, ui: &AppWindow, id: String, want: bool) {
        let Some(uri) = page_uri(&id) else { return };
        // Show it right away; undo it if Spotify refuses.
        self.page_update(&id, |p| p.saved = Some(want));
        self.note_follow(&id, want);
        if self.st().page_id == id {
            ui.global::<AppState>().set_page_saved(want);
        }
        let app = self.clone();
        self.rt.spawn(async move {
            let needs_follow = uri.starts_with("spotify:artist:") || uri.starts_with("spotify:playlist:");
            let api = if needs_follow { app.ensure_modify().await } else { app.api() };
            let res = match api {
                Some(api) => api.set_saved(&uri, want).await,
                None => Err(anyhow!(lang::t("izin yok", "no permission"))),
            };
            match res {
                Ok(()) => {
                    let msg = match (uri.split(':').nth(1).unwrap_or(""), want) {
                        ("artist", true) => lang::t("Sanatçı takip ediliyor", "Following the artist"),
                        ("artist", false) => lang::t("Sanatçı takipten çıkarıldı", "Unfollowed the artist"),
                        ("show", true) => lang::t("Podcast takip ediliyor", "Following the podcast"),
                        ("show", false) => lang::t("Podcast takipten çıkarıldı", "Unfollowed the podcast"),
                        (_, true) => lang::t("Kitaplığına eklendi", "Added to Your Library"),
                        (_, false) => lang::t("Kitaplığından kaldırıldı", "Removed from Your Library"),
                    };
                    app.toast_any(msg);
                    app.load_library().await;
                    app.ui_do(|app, ui| app.render_library(ui));
                }
                Err(e) => {
                    log(format!("save failed: {e:#}"));
                    app.page_update(&id, |p| p.saved = Some(!want));
                    app.note_follow(&id, !want);
                    app.ui_do(move |app, ui| {
                        if app.st().page_id == id {
                            ui.global::<AppState>().set_page_saved(!want);
                        }
                    });
                    app.toast_any(lang::t("Spotify bu değişikliği kabul etmedi", "Spotify didn't accept this change"));
                }
            }
        });
    }

    /// The follow buttons of the "Now playing" panel go along with the one on the artist's page.
    fn note_follow(self: &Arc<Self>, id: &str, on: bool) {
        if let Some(arid) = id.strip_prefix("artist:") {
            self.st().facts.follow.insert(arid.to_string(), on);
            self.ui_do(|app, ui| app.render_cards(ui));
        }
    }

    /// "Save" or "Delete" in the edit / delete dialog.
    pub(crate) fn dialog_ok(self: &Arc<Self>, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        let kind = g.get_dialog().to_string();
        let name = g.get_dialog_name().trim().to_string();
        let desc = g.get_dialog_desc().trim().to_string();
        if kind == "edit" && name.is_empty() {
            // The dialog stays open, as on Spotify.
            self.toast(ui, lang::t("Liste adı boş olamaz", "The playlist needs a name"));
            return;
        }
        g.set_dialog("".into());
        let id = self.st().dialog_id.clone();
        let Some(pid) = id.strip_prefix("playlist:").map(String::from) else { return };
        let app = self.clone();
        match kind.as_str() {
            "edit" => {
                self.rt.spawn(async move {
                    let Some(api) = app.ensure_modify().await else { return };
                    match api.edit_playlist(&pid, &name, &desc).await {
                        Ok(()) => {
                            app.page_update(&id, |p| {
                                p.edit(|p| {
                                    p.title = name.clone();
                                    p.desc = desc.clone();
                                });
                            });
                            {
                                let mut st = app.st();
                                for c in st.playlists.iter_mut().filter(|c| c.id == id) {
                                    c.title = name.clone();
                                    c.desc = desc.clone();
                                }
                                if let Some(c) = st.known.get_mut(&id) {
                                    c.title = name.clone();
                                    c.desc = desc.clone();
                                }
                            }
                            app.ui_do(move |app, ui| {
                                app.sync_page(ui, &id);
                                app.render_library(ui);
                            });
                            app.toast_any(lang::t("Liste güncellendi", "Playlist updated"));
                        }
                        Err(e) => app.toast_any(tr!("Kaydedilemedi: {e}", "Couldn't save: {e}")),
                    }
                });
            }
            "delete" => {
                self.rt.spawn(async move {
                    let Some(api) = app.ensure_modify().await else { return };
                    match api.set_saved(&format!("spotify:playlist:{pid}"), false).await {
                        Ok(()) => {
                            app.st().playlists.retain(|c| c.id != id);
                            app.toast_any(lang::t("Kitaplığından silindi", "Deleted from Your Library"));
                            app.ui_do(move |app, ui| {
                                app.render_library(ui);
                                if app.st().page_id == id && ui.global::<AppState>().get_view().as_str() == "page" {
                                    app.navigate(ui, Nav::Home);
                                }
                            });
                        }
                        Err(e) => app.toast_any(tr!("Silinemedi: {e}", "Couldn't delete: {e}")),
                    }
                });
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ recently played and shortcuts

    /// "Recently played" in the queue panel: tracks played in this session (newest on top), followed
    /// by the ones in Spotify's history.
    pub(crate) fn recent_list(st: &State) -> Vec<Track> {
        let cur = st.cur.as_ref().map(|t| t.uri.as_str()).unwrap_or("");
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let session = st.played.iter().rev().skip_while(|t| t.uri == cur).cloned();
        let older = st.recent_tracks.iter().map(|x| x.0.clone());
        for t in session.chain(older) {
            if out.len() >= 50 {
                break;
            }
            if seen.insert(t.uri.clone()) {
                out.push(t);
            }
        }
        out
    }

    pub(crate) fn play_recent(self: &Arc<Self>, i: usize) {
        let t = self.st().recent_view.get(i).cloned();
        if let Some(t) = t {
            self.play_context(String::new(), String::new(), vec![t], 0);
        }
    }

    pub(crate) fn key_action(self: &Arc<Self>, ui: &AppWindow, action: &str) {
        match action {
            "like" => {
                let uri = self.st().cur.as_ref().map(|t| t.uri.clone());
                if let Some(uri) = uri {
                    let liked = self.st().is_liked(&uri);
                    self.like(ui, uri, !liked);
                }
            }
            "liked" => self.navigate(ui, Nav::Page(LIKED.into())),
            _ => {}
        }
    }

    /// State of the save / follow / "…" buttons in the page header.
    pub(crate) fn page_flags(&self, ui: &AppWindow, p: &PageData) {
        let g = ui.global::<AppState>();
        let (own, saved) = {
            let st = self.st();
            (self.is_own(&st, p), page_saved(&st, p))
        };
        g.set_page_own(own);
        g.set_page_can_save(!own && saved.is_some() && page_uri(&p.id).is_some());
        g.set_page_saved(saved.unwrap_or(false));
        self.page_about(ui, p);
    }

    // ------------------------------------------------------------ lyrics

    pub(crate) fn toggle_lyrics(self: &Arc<Self>, ui: &AppWindow) {
        if ui.global::<AppState>().get_view().as_str() == "lyrics" {
            let can_back = self.st().hist_pos > 0;
            if can_back {
                self.nav_step(ui, -1);
            } else {
                self.navigate(ui, Nav::Home);
            }
        } else {
            self.navigate(ui, Nav::Lyrics);
        }
    }

    pub(crate) fn lyrics_seek(self: &Arc<Self>, ms: i32) {
        let dur = self.st().cur.as_ref().map(|t| t.duration_ms).unwrap_or(0);
        if dur > 0 && ms >= 0 {
            self.seek_ms((ms as u32).min(dur.saturating_sub(1000)));
        }
    }

    /// Lyrics view: while it is open, the current track's lyrics are loaded.
    pub(crate) fn show_lyrics(self: &Arc<Self>, ui: &AppWindow) {
        ui.global::<AppState>().set_view("lyrics".into());
        self.load_lyrics();
    }

    /// Requests the current track's lyrics (unless cached) and puts them in the UI.
    pub(crate) fn load_lyrics(self: &Arc<Self>) {
        let (uri, cached) = {
            let st = self.st();
            let uri = st.cur.as_ref().map(|t| t.uri.clone()).unwrap_or_default();
            let cached = st.lyrics.as_ref().filter(|(u, _)| *u == uri).map(|(_, l)| l.clone());
            (uri, cached)
        };
        if uri.is_empty() {
            self.ui_do(|_, ui| ui.global::<AppState>().set_lyrics_state("none".into()));
            return;
        }
        if let Some(l) = cached {
            self.ui_do(move |app, ui| app.render_lyrics(ui, l.as_ref()));
            return;
        }
        if self.st().lyrics_busy == uri {
            return;
        }
        self.st().lyrics_busy = uri.clone();
        self.ui_do(|_, ui| ui.global::<AppState>().set_lyrics_state("loading".into()));
        let app = self.clone();
        self.rt.spawn(async move {
            let res = match app.wait_session(Duration::from_secs(20)).await {
                Some(s) => spot::lyrics(&s, &uri).await,
                None => Err(anyhow!(lang::t("Spotify oturumu hazır değil", "the Spotify session isn't ready"))),
            };
            let l = match res {
                Ok(l) => l,
                Err(e) => {
                    log(format!("could not get the lyrics: {e:#}"));
                    app.st().lyrics_busy.clear();
                    app.ui_do(|_, ui| ui.global::<AppState>().set_lyrics_state("error".into()));
                    return;
                }
            };
            let still = {
                let mut st = app.st();
                st.lyrics_busy.clear();
                st.lyrics = Some((uri.clone(), l.clone()));
                st.cur.as_ref().is_some_and(|t| t.uri == uri)
            };
            if still {
                app.ui_do(move |app, ui| app.render_lyrics(ui, l.as_ref()));
            }
        });
    }

    fn render_lyrics(&self, ui: &AppWindow, l: Option<&spot::Lyrics>) {
        let g = ui.global::<AppState>();
        let Some(l) = l else {
            g.set_lyrics_state("none".into());
            g.set_lyrics_lines(ModelRc::new(VecModel::<LyricItem>::default()));
            return;
        };
        let lines: Vec<LyricItem> = l
            .lines
            .iter()
            .map(|x| LyricItem { text: x.text.as_str().into(), ms: x.start_ms.min(i32::MAX as u32) as i32 })
            .collect();
        g.set_lyrics_lines(ModelRc::new(VecModel::from(lines)));
        g.set_lyrics_synced(l.synced);
        g.set_lyrics_bg(argb_color(l.bg));
        g.set_lyrics_text(argb_color(l.text));
        g.set_lyrics_hi(argb_color(l.highlight));
        let [_, r, gr, b] = l.bg.to_be_bytes();
        let (bg, text) = util::preview_colors(r, gr, b);
        g.set_preview_bg(Color::from_rgb_u8(bg.0, bg.1, bg.2));
        g.set_preview_text(Color::from_rgb_u8(text.0, text.1, text.2));
        g.set_lyrics_provider(l.provider.as_str().into());
        g.set_lyrics_current(-1);
        g.set_lyrics_state("ready".into());
        self.lyrics_tick(ui);
    }

    /// The line being sung (for time-synced lyrics): called from `tick`.
    pub(crate) fn lyrics_tick(&self, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        if !lyrics_shown(&g) || g.get_lyrics_state().as_str() != "ready" || !g.get_lyrics_synced() {
            return;
        }
        let pos = self.st().position() as i32 + 250;
        let lines = g.get_lyrics_lines();
        let mut cur = -1;
        for i in 0..lines.row_count() {
            match lines.row_data(i) {
                Some(l) if l.ms <= pos => cur = i as i32,
                _ => break,
            }
        }
        if g.get_lyrics_current() != cur {
            g.set_lyrics_current(cur);
        }
    }

    // ------------------------------------------------------------ sleep timer

    /// Minutes; -1 means at the end of the track, 0 means off.
    pub(crate) fn set_sleep(self: &Arc<Self>, minutes: i32) {
        {
            let mut st = self.st();
            st.sleep_eot = minutes == -1;
            st.sleep_at = (minutes > 0).then(|| Instant::now() + Duration::from_secs(minutes as u64 * 60));
        }
        let msg = match minutes {
            0 => lang::t("Uyku zamanlayıcısı kapatıldı", "Sleep timer turned off").to_string(),
            -1 => lang::t("Çalma bu parçanın sonunda duracak", "Playback will stop at the end of this track").to_string(),
            m if m % 60 == 0 => tr!("Çalma {} saat sonra duracak", "Playback will stop in {} hr", m / 60),
            m => tr!("Çalma {m} dakika sonra duracak", "Playback will stop in {m} min"),
        };
        self.toast_any(msg);
        self.ui_do(|app, ui| app.sleep_tick(ui));
    }

    /// Pauses playback once the timer runs out; updates the remaining time in the UI.
    pub(crate) fn sleep_tick(self: &Arc<Self>, ui: &AppWindow) {
        let (label, fire) = {
            let mut st = self.st();
            if st.sleep_eot {
                (lang::t("Parçanın sonunda", "End of track").to_string(), false)
            } else if let Some(at) = st.sleep_at {
                let now = Instant::now();
                if now >= at {
                    st.sleep_at = None;
                    (String::new(), st.playing)
                } else {
                    let left = (at - now).as_secs();
                    (tr!("{} dk kaldı", "{} min left", left.div_ceil(60)), false)
                }
            } else {
                (String::new(), false)
            }
        };
        let g = ui.global::<AppState>();
        if g.get_sleep_label().as_str() != label {
            g.set_sleep_label(label.as_str().into());
        }
        if fire {
            log("sleep timer ran out: pausing playback");
            self.toggle_play();
        }
    }

    // ------------------------------------------------------------ Spotify Connect devices

    pub(crate) fn open_devices(self: &Arc<Self>, ui: &AppWindow) {
        let g = ui.global::<AppState>();
        if g.get_devices_open() {
            g.set_devices_open(false);
            return;
        }
        g.set_devices_open(true);
        g.set_devices_busy(true);
        let app = self.clone();
        self.rt.spawn(async move {
            let Some(api) = app.api() else {
                app.ui_do(|_, ui| ui.global::<AppState>().set_devices_busy(false));
                return;
            };
            let own = app.web_device().unwrap_or_default();
            let list = api.devices().await.unwrap_or_else(|e| {
                log(format!("could not get the devices: {e:#}"));
                Vec::new()
            });
            app.ui_do(move |app, ui| {
                let g = ui.global::<AppState>();
                let remote = app.st().remote.clone();
                let items: Vec<DeviceItem> = list
                    .iter()
                    .filter(|d| d.id != own)
                    .map(|d| DeviceItem {
                        id: d.id.as_str().into(),
                        name: d.name.as_str().into(),
                        kind: device_kind(&d.kind).into(),
                        active: !remote.is_empty() && (d.active || d.name == remote),
                    })
                    .collect();
                g.set_devices(ModelRc::new(VecModel::from(items)));
                g.set_devices_busy(false);
            });
        });
    }

    /// Moves playback to the chosen device; "" is this computer.
    pub(crate) fn pick_device(self: &Arc<Self>, ui: &AppWindow, id: &str, name: &str) {
        ui.global::<AppState>().set_devices_open(false);
        let own = self.web_device().unwrap_or_default();
        let to_self = id.is_empty() || id == own;
        if to_self {
            if self.st().remote.is_empty() {
                return;
            }
            if own.is_empty() {
                self.toast(
                    ui,
                    lang::t("Bu bilgisayardaki çalıcı henüz hazır değil", "The player on this computer isn't ready yet"),
                );
                return;
            }
        }
        let target = if to_self { own } else { id.to_string() };
        let name = name.to_string();
        let app = self.clone();
        self.rt.spawn(async move {
            let Some(api) = app.api() else { return };
            if let Err(e) = api.transfer(&target, true).await {
                app.toast_any(tr!("Cihaza geçilemedi: {e}", "Couldn't switch to the device: {e}"));
                return;
            }
            if to_self {
                app.st().remote.clear();
                app.ui_do(|_, ui| ui.global::<AppState>().set_remote_name("".into()));
            } else {
                {
                    let mut st = app.st();
                    st.remote = name.clone();
                    st.player_loaded = false;
                }
                app.ui_do(move |_, ui| ui.global::<AppState>().set_remote_name(name.as_str().into()));
                app.clone().remote_loop().await;
            }
        });
    }

    /// While playing on another device, reads what's playing (and the position) from Spotify every few seconds.
    async fn remote_loop(self: Arc<Self>) {
        // If the device is changed several times in a row, one loop is enough.
        {
            let mut st = self.st();
            if st.remote_polling {
                return;
            }
            st.remote_polling = true;
        }
        self.clone().remote_poll().await;
        self.st().remote_polling = false;
    }

    async fn remote_poll(self: Arc<Self>) {
        let own = self.web_device().unwrap_or_default();
        loop {
            tokio::time::sleep(Duration::from_millis(2500)).await;
            if self.st().remote.is_empty() {
                return;
            }
            let Some(api) = self.api() else { return };
            let Ok(v) = api.playback().await else { continue };
            let dev_id = v["device"]["id"].as_str().unwrap_or("").to_string();
            if v.is_null() || dev_id.is_empty() || dev_id == own {
                self.st().remote.clear();
                self.ui_do(|_, ui| ui.global::<AppState>().set_remote_name("".into()));
                return;
            }
            let name = v["device"]["name"].as_str().unwrap_or("").to_string();
            let item = api::parse_track(&v["item"]);
            let playing = v["is_playing"].as_bool().unwrap_or(false);
            let pos = v["progress_ms"].as_u64().unwrap_or(0) as u32;
            {
                let mut st = self.st();
                st.remote = name.clone();
                if let Some(t) = item {
                    if st.cur.as_ref().map(|c| &c.uri) != Some(&t.uri) {
                        st.cur = Some(t);
                    }
                }
                st.playing = playing;
                st.pos_ms = pos;
                st.pos_at = playing.then(Instant::now);
            }
            self.ui_do(move |app, ui| {
                ui.global::<AppState>().set_remote_name(name.as_str().into());
                app.render_np(ui);
            });
        }
    }

    pub(crate) fn remote_active(&self) -> bool {
        !self.st().remote.is_empty()
    }

    /// Remote control while playing on another device: "pause", "play", "next", "previous".
    pub(crate) fn remote_cmd(self: &Arc<Self>, cmd: &'static str) {
        {
            let mut st = self.st();
            match cmd {
                "pause" => {
                    st.pos_ms = st.position();
                    st.playing = false;
                    st.pos_at = None;
                }
                "play" => {
                    st.playing = true;
                    st.pos_at = Some(Instant::now());
                }
                _ => {}
            }
        }
        self.ui_do(|app, ui| app.render_np(ui));
        let app = self.clone();
        self.rt.spawn(async move {
            if let Some(api) = app.api() {
                if let Err(e) = api.remote(cmd).await {
                    app.toast_any(tr!("Diğer cihaz komutu almadı: {e}", "The other device didn't take the command: {e}"));
                }
            }
        });
    }

    // ------------------------------------------------------------ artist extras

    /// Biography and "Fans also like" for the artist page.
    pub(crate) fn spawn_artist_extras(self: &Arc<Self>, id: &str, arid: &str) {
        self.load_about(arid);
        let (app, id, arid) = (self.clone(), id.to_string(), arid.to_string());
        self.rt.spawn(async move {
            let Some(session) = app.wait_session(Duration::from_secs(25)).await else { return };
            let ex = match spot::artist_extras(&session, &arid).await {
                Ok(x) => x,
                Err(e) => {
                    log(format!("could not get the artist extras: {e:#}"));
                    return;
                }
            };
            if !ex.bio.is_empty() {
                let bio = ex.bio.clone();
                app.page_update(&id, |p| p.bio = bio);
            }
            let mut cards = Vec::new();
            if let Some(api) = app.api() {
                for (rid, name) in ex.related.iter().take(10) {
                    let card = match api.artist(rid).await {
                        Ok(info) => Card {
                            id: format!("artist:{rid}"),
                            title: if info.name.is_empty() { name.clone() } else { info.name },
                            subtitle: lang::t("Sanatçı", "Artist").into(),
                            img_s: info.img_s,
                            img_l: info.img_l,
                            round: true,
                            ..Default::default()
                        },
                        Err(_) => Card {
                            id: format!("artist:{rid}"),
                            title: name.clone(),
                            subtitle: lang::t("Sanatçı", "Artist").into(),
                            round: true,
                            ..Default::default()
                        },
                    };
                    cards.push(card);
                }
            }
            if !cards.is_empty() {
                let mut secs = app.st().pages.get(&id).map(|p| p.sections.clone()).unwrap_or_default();
                secs.retain(|(t, _)| t != lang::t("Hayranların beğendikleri", "Fans also like"));
                secs.insert(0, (lang::t("Hayranların beğendikleri", "Fans also like").into(), cards));
                app.set_page_sections(&id, secs);
            }
            app.ui_do(move |app, ui| {
                if app.st().page_id == id {
                    app.sync_page(ui, &id);
                }
            });
        });
    }
}

/// The Spotify address of the page that can be saved/followed (liked songs and one's own playlists
/// are not filtered out; for one's own playlist the UI doesn't show the button anyway).
pub(crate) fn page_uri(id: &str) -> Option<String> {
    for kind in ["album", "artist", "playlist", "show"] {
        if let Some(x) = id.strip_prefix(&format!("{kind}:")) {
            return Some(format!("spotify:{kind}:{x}"));
        }
    }
    None
}
