//! Made-up data for checking the look. Only enabled through the test hook (SPOTIFY_RS_DEBUG):
//! the `demo` command fills the UI with a sample library, pages and "now playing" without
//! signing in or using the network. Covers are generated in code from "demo:" addresses.
//! All names are made up.

use crate::{
    App, AppState, AppWindow, IMG_S, LIKED, Nav, PageData,
    api::{self, Card, Episode, Rgba, Track},
    extras::{self, News},
    home::{self, Shelf},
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

/// (name, publisher, description)
const SHOWS: [(&str, &str, &str); 6] = [
    ("Gece Vardiyası", "Kıyı Medya", "Geceleri çalışanlarla uykusuz sohbetler. Her hafta farklı bir meslek, farklı bir şehir ve sabaha kadar süren bir hikâye. Konuklarımız arasında fırıncılar, hemşireler, kaptanlar ve radyocular var. Bölümler her salı ve cuma yayınlanıyor; sorularını ve hikâyelerini bize yazabilirsin."),
    ("Eski Haritalar", "Ece Tunç", "Unutulmuş yollar, değişen sınırlar ve haritaların anlatmadıkları."),
    ("Beş Dakikada Bilim", "Merak Ofisi", "Tek soru, beş dakika, anlaşılır bir yanıt."),
    ("Sahne Arkası", "Bora Kaya", "Konserlerin görünmeyen yüzü: ses, ışık, yol ve kahve."),
    ("Kısa Film Kulübü", "Kıyı Medya", "Her hafta bir kısa film, iki farklı görüş."),
    ("Mutfak Notları", "Lale Demir", "Tarif değil, hikâye."),
];

const EPISODES: [&str; 12] = [
    "Limandaki ilk gece",
    "Fırıncının saati",
    "Kayıp sınır taşı",
    "Neden gökyüzü siyah?",
    "Turne otobüsünde bir hafta",
    "Sessiz film, yüksek ses",
    "Annemin defteri",
    "Kuzeye giden tren ve yolda unutulan bavulun hikâyesi: ikinci ve son bölüm",
    "Işıkları kim kapattı?",
    "Bir dakikada deprem",
    "Şehrin altındaki şehir",
    "Yılın son bölümü",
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
    Card {
        id: format!("album:dA{i}"),
        title: ALBUMS[i].0.into(),
        subtitle,
        img_s: s,
        img_l: l,
        total: 10,
        owner_name: ARTISTS[ALBUMS[i].1].into(),
        added: util::now_secs() - 86_400 * (9 + 7 * i as i64),
        ..Default::default()
    }
}

fn show_card(i: usize) -> Card {
    let (name, publisher, desc) = SHOWS[i];
    let (s, l) = img(&format!("show{i}"));
    Card {
        id: format!("show:dS{i}"),
        title: name.into(),
        subtitle: format!("Podcast • {publisher}"),
        img_s: s,
        img_l: l,
        owner_name: publisher.into(),
        desc: desc.into(),
        total: 64,
        added: util::now_secs() - 86_400 * (20 + i as i64),
        ..Default::default()
    }
}

fn episode(show: usize, k: usize, now: i64) -> Episode {
    let (s, l) = img(&if k % 3 == 1 { format!("episode{show}-{k}") } else { format!("show{show}") });
    let h = hash(&format!("e{show}-{k}"));
    Episode {
        uri: format!("spotify:episode:dE{show}x{k}"),
        id: format!("dE{show}x{k}"),
        title: format!("{}. {}", 64 - k, EPISODES[(k + show * 5) % EPISODES.len()]),
        show_id: format!("dS{show}"),
        show: SHOWS[show].0.into(),
        desc: format!(
            "{} programının bu bölümünde bir soruyla başlıyor, konuğumuzla uzun bir yolculuğa çıkıyoruz. Yol boyunca duyduğun sesler gerçek kayıtlardan; bölümün sonunda dinleyici mektuplarını okuyoruz.",
            SHOWS[show].0
        ),
        at: now - 86_400 * (show as i64 + 4 * k as i64),
        duration_ms: 600_000 + (h % 5_000_000) as u32,
        img_s: s,
        img_l: l,
        explicit: k % 5 == 2,
    }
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
        added: util::now_secs() - 86_400 * (3 + 11 * ((i as i64 * 5) % 12)),
        public: Some(i % 3 == 0),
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
    let now = util::now_secs();
    let episodes = (0..SHOWS.len())
        .flat_map(|s| (0..4).map(move |k| episode(s, k, now)))
        .filter(|e| hit(&e.title) || hit(&e.show))
        .take(10)
        .collect();
    api::SearchRes {
        tracks,
        artists: pick("artist:"),
        albums: pick("album:"),
        playlists: pick("playlist:"),
        shows: pick("show:"),
        episodes,
    }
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
                public: c.public,
                recs: (0..10).map(|k| track(i * 3 + 101 + k * 3, now)).collect(),
                rec_pool: (0..15).map(|k| track(i * 3 + 201 + k * 3, now)).collect(),
                rec_state: "ready",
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
                disco: vec![
                    ("Popüler yayınlar".into(), own(true).into_iter().chain(own(false)).collect()),
                    ("Albümler".into(), own(false)),
                    ("Single'lar ve EP'ler".into(), own(true)),
                ],
                sections: vec![
                    (
                        "Hayranların beğendikleri".into(),
                        (0..ARTISTS.len()).filter(|&j| j != i).map(artist_card).collect(),
                    ),
                    ("Yer aldığı albümler".into(), own(false)),
                ],
                saved: Some(i % 3 == 0),
                bio: format!("{name}, bu demo kitaplığındaki uydurma bir sanatçıdır. Gerçek hesapla girişte burada Spotify'daki biyografi görünür."),
                ready: true,
                ..Default::default()
            });
        }

        let shows: Vec<Card> = (0..SHOWS.len()).map(show_card).collect();
        for (i, c) in shows.iter().enumerate() {
            pages.push(PageData {
                id: c.id.clone(),
                label: "Podcast".into(),
                title: c.title.clone(),
                desc: c.desc.clone(),
                owner: c.owner_name.clone(),
                cover: c.img_l.clone(),
                total: 64,
                episodes: (0..14).map(|k| episode(i, k, now)).collect(),
                saved: Some(i < 3),
                ready: true,
                ..Default::default()
            });
        }
        for g in [5usize, 8] {
            let id = format!("genre:{g}");
            let (name, rgb) = extras::genre(&id).unwrap_or_default();
            pages.push(PageData {
                id,
                title: name.into(),
                color: Some(rgb),
                sections: vec![
                    ("Popüler çalma listeleri".into(), playlists.clone()),
                    ("Sanatçılar".into(), artists.clone()),
                    ("Albümler".into(), albums.clone()),
                ],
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
        // Rows as they come from Spotify, with drawn covers.
        let names = |from: usize| -> Vec<(String, String)> {
            (1..4).map(|k| (from + k) % ARTISTS.len()).map(|k| (format!("dR{k}"), ARTISTS[k].to_string())).collect()
        };
        let line = |i: usize| format!("{} ve daha fazlası ile", names(i).iter().map(|n| n.1.as_str()).collect::<Vec<_>>().join(", "));
        let radio = |i: usize| home::artist_radio(&artists[i], &line(i));
        let list = |i: usize, title: String, art: u8| Card {
            id: format!("playlist:dP{}", i % playlists.len()),
            title,
            subtitle: line(i),
            img_s: format!("demo:artist{i}"),
            img_l: format!("demo:artist{i}"),
            art,
            bare: true,
            ..Default::default()
        };
        let mixes = ["Hip Hop Mix", "Türkçe Pop Mix", "2020'ler Mix", "Hype Mix", "Sakin Mix", "Rock Mix", "2010'lar Mix"];
        let fans = |i: usize| {
            let cards = (i..i + 4).flat_map(|k| {
                let k = k % artists.len();
                [list(k, format!("This Is {}", ARTISTS[k]), 0), radio(k)]
            });
            let mut s = Shelf::new("fans", format!("{} hayranları için", ARTISTS[i]), cards.collect());
            s.pic = artists[i].img_s.clone();
            s
        };
        let mut listeners = Shelf::new("listeners", ARTISTS[3], artists.iter().filter(|a| a.id != artists[3].id).cloned().collect());
        listeners.eyebrow = "Dinleyicileri arasında popüler:".into();
        listeners.pic = artists[3].img_s.clone();
        let hd = home::HomeData {
            user: String::new(),
            top: artists.clone(),
            stations: (0..artists.len()).map(radio).collect(),
            mixes: mixes.iter().enumerate().map(|(i, m)| list(i, m.to_string(), 2)).collect(),
            radios: (0..artists.len()).rev().map(radio).collect(),
            fans: vec![fans(0), fans(1), fans(2), listeners],
            best: (0..artists.len()).map(|i| list(i, format!("This Is {}", ARTISTS[i]), 0)).collect(),
            blends: (0..6)
                .map(|i| home::Blend { artists: names(i), img: format!("demo:artist{}", (i + 1) % ARTISTS.len()) })
                .collect(),
            played: recent.iter().enumerate().map(|(k, c)| (c.id.clone(), now - k as i64 * 3600)).collect(),
            top_img: "demo:album2".into(),
            old_img: "demo:album5".into(),
            ..Default::default()
        };

        let queue = pages.iter().find(|p| p.id == "playlist:dP0").map(|p| p.tracks.clone()).unwrap_or_default();
        let qpos = 3usize;
        let cur = queue.get(qpos).cloned();
        {
            let mut guard = self.st();
            let st = &mut *guard;
            st.user = api::User {
                id: "demo".into(),
                name: "Demo Kullanıcı".into(),
                img: "demo:avatar".into(),
                img_l: "demo:avatar".into(),
                followers: 18,
            };
            st.shows = shows[..3].to_vec();
            st.pins = vec!["playlist:dP6".into(), "artist:dR2".into()];
            st.pod_loaded = true;
            st.pod_episodes = (0..10).map(|k| episode(k % 3, k / 3, now)).collect();
            st.home_pod = vec![
                Shelf::new("podcasts", "Podcast'lerinden yeni bölümler", st.pod_episodes.iter().map(api::episode_card).collect()),
                Shelf::new("podcasts", "Takip ettiğin podcast'ler", st.shows.clone()),
                Shelf::new("podcasts", "Popüler podcast'ler", shows.clone()),
            ];
            st.news = (0..9)
                .map(|k| News {
                    id: format!("album:dA{k}"),
                    title: ALBUMS[k].0.into(),
                    sub: ARTISTS[ALBUMS[k].1].into(),
                    kind: ALBUMS[k].3.into(),
                    img_s: format!("demo:album{k}"),
                    img_l: format!("demo:album{k}"),
                    at: now - 86_400 * (k * k) as i64,
                    episode: None,
                    artist: ARTISTS[ALBUMS[k].1].into(),
                    artist_id: format!("dR{}", ALBUMS[k].1),
                    artist_img: format!("demo:artist{}", ALBUMS[k].1),
                })
                .chain((0..5).map(|k| {
                    let e = episode(k % 3, k, now);
                    News {
                        id: format!("episode:{}", e.id),
                        title: e.title.clone(),
                        sub: e.show.clone(),
                        kind: "Podcast".into(),
                        img_s: e.img_s.clone(),
                        img_l: e.img_l.clone(),
                        at: e.at,
                        episode: Some(e),
                        ..Default::default()
                    }
                }))
                .collect();
            st.news.sort_by_key(|n| std::cmp::Reverse(n.at));
            // 5 songs from a playlist, then single songs, 5 from an album, liked songs…
            st.recent_tracks = (0..24usize)
                .map(|k| {
                    let ctx = match k {
                        0..=4 => "spotify:playlist:dP0",
                        8..=12 => "spotify:album:dA1",
                        16..=20 => "spotify:user:demo:collection",
                        _ => "",
                    };
                    (track(k * 2 + 1, now), ctx.to_string(), now - 5_400 * k as i64 - 600)
                })
                .collect();
            st.recent_searches =
                vec![artists[4].clone(), albums[2].clone(), playlists[3].clone(), artists[6].clone(), shows[1].clone(), albums[0].clone()];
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
            let all: Vec<Card> = playlists
                .iter()
                .chain(&albums)
                .chain(&artists)
                .chain(&shows)
                .chain(&top_cards)
                .cloned()
                .collect();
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
            st.hd = hd;
            st.top_tracks = top_tracks.clone();
            st.old_tracks = (0..10).map(|n| track(n * 3 + 1, now)).collect();
            st.rebuild_home();
            // The lists the app makes itself.
            let made = st.home.iter().find(|s| s.kind == "made").map(|s| s.cards.clone()).unwrap_or_default();
            for (i, c) in made.into_iter().enumerate() {
                let tracks: Vec<Track> = (0..30).map(|n| track(n * 5 + i, now)).collect();
                pages.push(home::made_page(&c, tracks));
            }
            // The page cache holds 30 pages; the most important ones (liked songs, the first playlists) are
            // added last, so if it overflows the artist pages drop out first.
            pages.reverse();
            for p in pages {
                st.put_page(p);
            }
            let (public, private): (Vec<Card>, Vec<Card>) =
                playlists.iter().filter(|c| c.owner_id == "demo").cloned().partition(|c| c.public == Some(true));
            let profile = App::profile_page(st, top_tracks.clone(), artists.clone(), public, private, artists.clone());
            st.put_page(profile);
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
            // Made-up lines, only to look at the lyrics views.
            st.lyrics = cur.as_ref().map(|t| {
                let lines = (0..24)
                    .map(|i| crate::spot::LyricLine {
                        start_ms: i * 7000,
                        text: if i % 8 == 7 { String::new() } else { format!("Deneme satırı {}: burada şarkının sözü yazar", i + 1) },
                    })
                    .collect();
                let l = crate::spot::Lyrics {
                    synced: true,
                    lines,
                    bg: 0xFF8C5A1E,
                    text: 0xFF2A1A08,
                    highlight: 0xFFFFFFFF,
                    provider: "Demo".into(),
                };
                (t.uri.clone(), Some(l))
            });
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
        g.set_news_dot(true);
        // Pictures for the first Browse tiles (the rest stay without one, as before they are fetched).
        with_ui(|u| {
            for (i, url) in u.tile_urls.iter_mut().enumerate().take(24) {
                *url = format!("demo:tile{i}");
            }
        });
        g.set_login_state("ready".into());
        self.update_nav(ui);
        self.render_library(ui);
        self.render_home(ui);
        self.render_browse(ui);
        self.render_np(ui);
        self.render_queue(ui);
        "demo verisi yüklendi".into()
    }
}
