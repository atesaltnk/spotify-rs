//! Made-up data for checking the look. Only enabled through the test hook (SPOTIFY_RS_DEBUG):
//! the `demo` command fills the UI with a sample library, pages and "now playing" without
//! signing in or using the network. Covers are generated in code from "demo:" addresses.
//! All names are made up.

use crate::{
    AppState, AppWindow, IMG_S, LIKED, Nav, PageData,
    api::{self, Card, Rgba, Track},
    liked_card, util, with_ui,
};
use slint::ComponentHandle;
use std::{collections::HashMap, sync::Arc, time::Instant};

const ARTISTS: [&str; 8] =
    ["Deniz Aksu", "Mavi Kuşlar", "Ekin Yıldız", "Kuzey Işıkları", "Lale Orkestrası", "Arda Sel", "Gece Treni", "Nehir Kara"];

/// (name, artist index, year, type)
const ALBUMS: [(&str, usize, &str, &str); 10] = [
    ("Kıyı Şeridi", 0, "2024", "Albüm"),
    ("Yankılar", 1, "2023", "Albüm"),
    ("Ayna", 2, "2025", "Albüm"),
    ("Kutup Yıldızı", 3, "2022", "Albüm"),
    ("Bahar Valsi", 4, "2021", "Albüm"),
    ("Sessiz Sokaklar", 5, "2024", "EP"),
    ("Son Durak", 6, "2023", "Albüm"),
    ("Akıntı", 7, "2025", "Single"),
    ("Gün Batımı Seansları", 0, "2022", "Albüm"),
    ("Rüzgâr Gülü", 1, "2025", "Single"),
];

/// (name, owner, description)
const PLAYLISTS: [(&str, &str, &str); 12] = [
    ("Gece Sürüşü", "Demo Kullanıcı", "Şehir ışıkları altında uzun yollar için."),
    ("Sabah Kahvesi", "Demo Kullanıcı", ""),
    ("Odaklan", "Ece", "Sözsüz, sakin, dikkat dağıtmayan parçalar."),
    ("Yaz Akşamı", "Demo Kullanıcı", ""),
    ("Spor Salonu", "Bora", "Tempo hiç düşmesin."),
    ("Yağmurlu Günler", "Demo Kullanıcı", ""),
    ("Yol Şarkıları", "Demo Kullanıcı", "Camlar açık, ses sonuna kadar."),
    ("Akustik Pazar", "Ece", ""),
    ("Eski Defterler", "Demo Kullanıcı", ""),
    ("Mutfakta Dans", "Demo Kullanıcı", ""),
    ("Uyku Öncesi", "Bora", "Yavaş ve yumuşak."),
    ("Hafta Sonu Karışık", "Demo Kullanıcı", ""),
];

const TITLES: [&str; 40] = [
    "Uzak Kıyılar",
    "Mavi Saat",
    "Kırık Pusula",
    "Yavaş Çekim",
    "Gece Yarısı Treni",
    "Rüzgârın Sesi",
    "Altın Saat",
    "Son Mektup",
    "Kâğıt Gemiler",
    "Ay Işığında",
    "Eski Plaklar",
    "Sonsuz Yaz",
    "Neon Sokaklar",
    "Kar Tanesi",
    "İlk Adım",
    "Ters Akıntı",
    "Uykusuz",
    "Kayıp Şehir",
    "Sessiz Liman",
    "Pencere Kenarı",
    "Yıldız Tozu",
    "Çatı Katı",
    "Dönme Dolap",
    "Güneşe Doğru",
    "Kısa Devre",
    "Sarı Yapraklar",
    "Taş Duvarlar",
    "Gece Mavisi",
    "Hafif Rüzgâr",
    "Köprü Altı",
    "Bir Zamanlar Şehrin Öbür Ucunda Unutulmuş Bir Şarkı (Akustik Versiyon)",
    "Sis Perdesi",
    "Derin Nefes",
    "Mor Bulutlar",
    "Uzun Yol",
    "Tren Garı",
    "Kum Saati",
    "Okyanus",
    "Martılar",
    "Sonbahar",
];

fn hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Generates the cover for a "demo:<key>" address: a two-colour diagonal gradient, a soft circle
/// and lines that vary with the key.
pub fn image(url: &str, size: u32) -> Option<Rgba> {
    let key = url.strip_prefix("demo:")?;
    const PAL: [(u8, u8, u8); 12] = [
        (232, 17, 91),
        (30, 50, 100),
        (20, 138, 8),
        (141, 103, 171),
        (225, 51, 0),
        (13, 115, 236),
        (186, 93, 7),
        (39, 133, 106),
        (220, 20, 140),
        (71, 125, 149),
        (245, 155, 35),
        (80, 55, 80),
    ];
    let h = hash(key);
    let a = PAL[(h % 12) as usize];
    let b = PAL[((h >> 8) % 12) as usize];
    let b = if a == b { PAL[((h >> 8) as usize + 5) % 12] } else { b };
    let cx = 0.25 + ((h >> 16) % 50) as f32 / 100.0;
    let cy = 0.25 + ((h >> 24) % 50) as f32 / 100.0;
    let rad = 0.22 + ((h >> 32) % 20) as f32 / 100.0;
    let stripes = (h >> 40) % 3 == 0;
    let n = size.max(8);
    let mut data = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 / n as f32, y as f32 / n as f32);
            let t = ((fx + fy) / 2.0).clamp(0.0, 1.0);
            let mut c = [
                a.0 as f32 + (b.0 as f32 - a.0 as f32) * t,
                a.1 as f32 + (b.1 as f32 - a.1 as f32) * t,
                a.2 as f32 + (b.2 as f32 - a.2 as f32) * t,
            ];
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            if d < rad {
                let k = 0.35 * (1.0 - d / rad);
                for v in &mut c {
                    *v += (255.0 - *v) * k;
                }
            }
            if stripes && ((fy * 18.0) as u32) % 2 == 0 && fx > 0.55 {
                for v in &mut c {
                    *v *= 0.82;
                }
            }
            data.extend_from_slice(&[c[0] as u8, c[1] as u8, c[2] as u8, 255]);
        }
    }
    Some(Rgba { w: n, h: n, data })
}

fn img(key: &str) -> (String, String) {
    (format!("demo:{key}"), format!("demo:{key}"))
}

fn artist_card(i: usize) -> Card {
    let (s, l) = img(&format!("artist{i}"));
    Card {
        id: format!("artist:dR{i}"),
        title: ARTISTS[i].into(),
        subtitle: "Sanatçı".into(),
        img_s: s,
        img_l: l,
        round: true,
        ..Default::default()
    }
}

fn album_card(i: usize, subtitle: String) -> Card {
    let (s, l) = img(&format!("album{i}"));
    Card { id: format!("album:dA{i}"), title: ALBUMS[i].0.into(), subtitle, img_s: s, img_l: l, total: 10, ..Default::default() }
}

fn playlist_card(i: usize) -> Card {
    let (name, owner, desc) = PLAYLISTS[i];
    let (s, l) = img(&format!("playlist{i}"));
    Card {
        id: format!("playlist:dP{i}"),
        title: name.into(),
        subtitle: format!("Çalma listesi • {owner}"),
        img_s: s,
        img_l: l,
        // The demo user's own playlists (for the edit / delete / remove track menus).
        owner_id: if owner == "Demo Kullanıcı" { "demo".into() } else { owner.into() },
        owner_name: owner.into(),
        desc: desc.into(),
        total: 24,
        ..Default::default()
    }
}

/// The n-th made-up track: its name, album and length are derived from n.
fn track(n: usize, now: i64) -> Track {
    let al = n % ALBUMS.len();
    let ar = ALBUMS[al].1;
    let mut artists = vec![(format!("dR{ar}"), ARTISTS[ar].to_string())];
    if n % 7 == 3 {
        let other = (ar + 3) % ARTISTS.len();
        artists.push((format!("dR{other}"), ARTISTS[other].to_string()));
    }
    let (s, l) = img(&format!("album{al}"));
    let h = hash(&format!("t{n}"));
    Track {
        uri: format!("spotify:track:demo{n}"),
        id: format!("demo{n}"),
        title: TITLES[n % TITLES.len()].into(),
        artists,
        album: ALBUMS[al].0.into(),
        album_id: format!("dA{al}"),
        img_s: s,
        img_l: l,
        duration_ms: 130_000 + (h % 200_000) as u32,
        explicit: n % 9 == 4,
        added: now - (n as i64) * 86_400 * 3 - (h % 40_000) as i64,
        number: 0,
    }
}

/// Searches the demo library (with the Web API's limit of 10 results per type).
pub fn search(st: &crate::State, q: &str) -> api::SearchRes {
    let ql = util::tr_lower(q.trim());
    let hit = |s: &str| util::tr_lower(s).contains(&ql);
    let mut seen = std::collections::HashSet::new();
    let mut tracks: Vec<Track> = Vec::new();
    for p in st.pages.values() {
        for t in &p.tracks {
            if (hit(&t.title) || hit(&t.artist_line())) && seen.insert(t.uri.clone()) {
                tracks.push(t.clone());
            }
        }
    }
    tracks.sort_by(|a, b| a.title.cmp(&b.title));
    tracks.truncate(10);
    let pick = |prefix: &str| -> Vec<Card> {
        let mut v: Vec<Card> =
            st.known.values().filter(|c| c.id.starts_with(prefix) && (hit(&c.title) || hit(&c.subtitle))).cloned().collect();
        v.sort_by(|a, b| a.title.cmp(&b.title));
        v.truncate(10);
        v
    };
    api::SearchRes { tracks, artists: pick("artist:"), albums: pick("album:"), playlists: pick("playlist:") }
}

impl crate::App {
    pub fn demo(self: &Arc<Self>, ui: &AppWindow) -> String {
        let now = util::now_secs();
        let artists: Vec<Card> = (0..ARTISTS.len()).map(artist_card).collect();
        let albums: Vec<Card> = (0..ALBUMS.len())
            .filter(|&i| ALBUMS[i].3 == "Albüm")
            .map(|i| album_card(i, format!("Albüm • {}", ARTISTS[ALBUMS[i].1])))
            .collect();
        let playlists: Vec<Card> = (0..PLAYLISTS.len()).map(playlist_card).collect();

        let liked_tracks: Vec<Track> = (0..40).map(|n| track(n * 3 + 1, now)).collect();
        let liked_total = liked_tracks.len() as u32;
        let mut pages: Vec<PageData> = Vec::new();
        pages.push(PageData {
            id: LIKED.into(),
            label: "Çalma listesi".into(),
            title: "Beğenilen Şarkılar".into(),
            owner: "Demo Kullanıcı".into(),
            liked: true,
            tracks: liked_tracks.clone(),
            total: liked_total,
            has_dates: true,
            has_album: true,
            has_cover: true,
            ready: true,
            ..Default::default()
        });
        for (i, c) in playlists.iter().enumerate() {
            let tracks: Vec<Track> = (0..24).map(|k| track(i * 5 + k * 2, now)).collect();
            pages.push(PageData {
                id: c.id.clone(),
                label: "Çalma listesi".into(),
                title: c.title.clone(),
                desc: c.desc.clone(),
                owner: c.owner_name.clone(),
                owner_id: c.owner_id.clone(),
                cover: c.img_l.clone(),
                total: tracks.len() as u32,
                tracks,
                has_dates: true,
                has_album: true,
                has_cover: true,
                ready: true,
                ..Default::default()
            });
        }
        for (i, (name, ar, year, kind)) in ALBUMS.iter().enumerate() {
            let count = match *kind {
                "Single" => 1,
                "EP" => 5,
                _ => 11,
            };
            let tracks: Vec<Track> = (0..count)
                .map(|k| {
                    let mut t = track(i + k * ALBUMS.len(), now);
                    t.album = (*name).into();
                    t.album_id = format!("dA{i}");
                    t.artists[0] = (format!("dR{ar}"), ARTISTS[*ar].into());
                    t.number = k as u32 + 1;
                    t.added = 0;
                    t
                })
                .collect();
            let more: Vec<Card> = (0..ALBUMS.len())
                .filter(|&j| j != i)
                .take(7)
                .map(|j| album_card(j, format!("{} • {}", ALBUMS[j].2, ARTISTS[ALBUMS[j].1])))
                .collect();
            pages.push(PageData {
                id: format!("album:dA{i}"),
                label: (*kind).into(),
                title: (*name).into(),
                owner: ARTISTS[*ar].into(),
                year: (*year).into(),
                cover: format!("demo:album{i}"),
                total: tracks.len() as u32,
                tracks,
                sections: vec![(format!("{} tarafından daha fazlası", ARTISTS[*ar]), more)],
                saved: Some(i % 2 == 0),
                ready: true,
                ..Default::default()
            });
        }
        for (i, name) in ARTISTS.iter().enumerate() {
            let top: Vec<Track> = (0..10).map(|k| track(i + k * ARTISTS.len(), now)).collect();
            let own = |single: bool| -> Vec<Card> {
                (0..ALBUMS.len())
                    .filter(|&j| (ALBUMS[j].3 == "Albüm") != single)
                    .map(|j| album_card(j, format!("{} • {}", ALBUMS[j].2, ALBUMS[j].3)))
                    .collect()
            };
            pages.push(PageData {
                id: format!("artist:dR{i}"),
                title: (*name).into(),
                cover: format!("demo:artist{i}"),
                round: true,
                total: top.len() as u32,
                tracks: top,
                has_cover: true,
                sections: vec![("Albümler".into(), own(false)), ("Single'lar ve EP'ler".into(), own(true))],
                saved: Some(i % 3 == 0),
                bio: format!("{name}, bu demo kitaplığındaki uydurma bir sanatçıdır. Gerçek hesapla girişte burada Spotify'daki biyografi görünür."),
                ready: true,
                ..Default::default()
            });
        }

        let top_tracks: Vec<Track> = (0..10).map(|n| track(n * 4 + 2, now)).collect();
        let top_cards: Vec<Card> = top_tracks.iter().map(api::track_card).collect();
        let recent: Vec<Card> = vec![
            playlists[0].clone(),
            albums[1].clone(),
            playlists[2].clone(),
            artists[3].clone(),
            albums[0].clone(),
            playlists[6].clone(),
            albums[3].clone(),
            playlists[4].clone(),
        ];
        let mut shortcuts = vec![liked_card(liked_total)];
        shortcuts.extend(recent.iter().filter(|c| !c.id.starts_with("artist:")).take(7).cloned());
        let home = vec![
            ("Son çalınanlar".to_string(), recent.clone()),
            ("En sevdiğin sanatçılar".to_string(), artists.clone()),
            ("Bu aralar en çok dinlediklerin".to_string(), top_cards.clone()),
            ("Çalma listelerin".to_string(), playlists.clone()),
            ("Kaydettiğin albümler".to_string(), albums.clone()),
            ("Takip ettiğin sanatçılar".to_string(), artists.clone()),
        ];

        let queue = pages.iter().find(|p| p.id == "playlist:dP0").map(|p| p.tracks.clone()).unwrap_or_default();
        let qpos = 3usize;
        let cur = queue.get(qpos).cloned();
        {
            let mut guard = self.st();
            let st = &mut *guard;
            st.user = api::User { id: "demo".into(), name: "Demo Kullanıcı".into(), img: "demo:avatar".into() };
            st.playlists = playlists.clone();
            st.albums = albums.clone();
            st.artists = artists.clone();
            st.liked_total = liked_total;
            st.lib_loaded = true;
            let mut recents = HashMap::new();
            for (k, c) in recent.iter().enumerate() {
                recents.insert(c.id.clone(), now - k as i64 * 3600);
            }
            st.recents = recents;
            let all: Vec<Card> = playlists.iter().chain(&albums).chain(&artists).chain(&top_cards).cloned().collect();
            st.remember(&all);
            st.remember(&[liked_card(liked_total)]);
            for t in &liked_tracks {
                st.liked.insert(t.uri.clone());
            }
            let name = "Bu aralar en çok dinlediklerin".to_string();
            let list = Arc::new(top_tracks.clone());
            for c in &top_cards {
                st.track_lists.insert(c.id.clone(), (name.clone(), list.clone()));
            }
            st.home = home;
            st.shortcuts = shortcuts;
            // The page cache holds 30 pages; the most important ones (liked songs, the first playlists) are
            // added last, so if it overflows the artist pages drop out first.
            pages.reverse();
            for p in pages {
                st.put_page(p);
            }
            for (i, a) in ARTISTS.iter().enumerate() {
                st.artist_info.insert(format!("dR{i}"), (a.to_string(), format!("demo:artist{i}")));
            }
            st.history = vec![Nav::Home];
            st.hist_pos = 0;
            st.queue = queue.clone();
            st.order = (0..queue.len()).collect();
            st.ctx_len = queue.len();
            st.qpos = qpos;
            st.ctx_id = "playlist:dP0".into();
            st.ctx_name = PLAYLISTS[0].0.into();
            st.cur = cur;
            st.playing = true;
            st.pos_ms = 83_000;
            st.pos_at = Some(Instant::now());
        }
        let g = ui.global::<AppState>();
        g.set_user_name("Demo Kullanıcı".into());
        g.set_user_initial("D".into());
        if let Some(i) = with_ui(|u| {
            u.avatar = "demo:avatar".into();
            u.image("demo:avatar", IMG_S, true)
        }) {
            g.set_user_avatar(i);
        }
        g.set_view("home".into());
        g.set_login_state("ready".into());
        self.update_nav(ui);
        self.render_library(ui);
        self.render_home(ui);
        self.render_np(ui);
        self.render_queue(ui);
        "demo verisi yüklendi".into()
    }
}
