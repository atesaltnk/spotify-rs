//! Made-up data for checking the look. Only enabled through the test hook (SPOTIFY_RS_DEBUG):
//! the `demo` command fills the UI with a sample library, pages and "now playing" without
//! signing in or using the network. Covers are generated in code from "demo:" addresses.
//! All names are made up. They come in both languages, like the interface.

use crate::{
    about::{self, About, Video},
    App, AppState, AppWindow, IMG_S, LIKED, Nav, PageData,
    api::{self, Card, Episode, Rgba, Track},
    covers::Cut,
    extras::{self, News},
    home::{self, Shelf},
    lang, liked_card, util, with_ui,
};
use slint::ComponentHandle;
use std::{collections::HashMap, sync::Arc, time::Instant};

type Text = (&'static str, &'static str);

/// The made-up text in the language of the interface.
fn say(t: Text) -> &'static str {
    lang::t(t.0, t.1)
}

const ARTISTS: [Text; 8] = [
    ("Deniz Aksu", "Dawn Whitaker"),
    ("Mavi Kuşlar", "The Blue Finches"),
    ("Ekin Yıldız", "Milo Hart"),
    ("Kuzey Işıkları", "Northern Glow"),
    ("Lale Orkestrası", "Lily Street Orchestra"),
    ("Arda Sel", "Owen Reed"),
    ("Gece Treni", "Night Train"),
    ("Nehir Kara", "River Lane"),
];

/// (name, artist index, year, type)
const ALBUMS: [(Text, usize, &str, &str); 10] = [
    (("Kıyı Şeridi", "Shoreline"), 0, "2024", "album"),
    (("Yankılar", "Echoes"), 1, "2023", "album"),
    (("Ayna", "Mirror"), 2, "2025", "album"),
    (("Kutup Yıldızı", "North Star"), 3, "2022", "album"),
    (("Bahar Valsi", "Spring Waltz"), 4, "2021", "album"),
    (("Sessiz Sokaklar", "Quiet Streets"), 5, "2024", "ep"),
    (("Son Durak", "Last Stop"), 6, "2023", "album"),
    (("Akıntı", "Undertow"), 7, "2025", "single"),
    (("Gün Batımı Seansları", "Sunset Sessions"), 0, "2022", "album"),
    (("Rüzgâr Gülü", "Windmill"), 1, "2025", "single"),
];

const DEMO_USER: Text = ("Demo Kullanıcı", "Demo User");

/// (name, owner, description)
const PLAYLISTS: [(Text, Text, Text); 12] = [
    (
        ("Gece Sürüşü", "Night Drive"),
        DEMO_USER,
        ("Şehir ışıkları altında uzun yollar için.", "For long roads under the city lights."),
    ),
    (("Sabah Kahvesi", "Morning Coffee"), DEMO_USER, ("", "")),
    (
        ("Odaklan", "Focus"),
        ("Ece", "Emma"),
        ("Sözsüz, sakin, dikkat dağıtmayan parçalar.", "No words, calm, nothing that distracts."),
    ),
    (("Yaz Akşamı", "Summer Evening"), DEMO_USER, ("", "")),
    (("Spor Salonu", "Workout"), ("Bora", "Ben"), ("Tempo hiç düşmesin.", "The tempo never drops.")),
    (("Yağmurlu Günler", "Rainy Days"), DEMO_USER, ("", "")),
    (("Yol Şarkıları", "Road Songs"), DEMO_USER, ("Camlar açık, ses sonuna kadar.", "Windows down, volume all the way up.")),
    (("Akustik Pazar", "Acoustic Sunday"), ("Ece", "Emma"), ("", "")),
    (("Eski Defterler", "Old Notebooks"), DEMO_USER, ("", "")),
    (("Mutfakta Dans", "Kitchen Dance Floor"), DEMO_USER, ("", "")),
    (("Uyku Öncesi", "Before Sleep"), ("Bora", "Ben"), ("Yavaş ve yumuşak.", "Slow and soft.")),
    (("Hafta Sonu Karışık", "Weekend Shuffle"), DEMO_USER, ("", "")),
];

/// (name, publisher, description)
const SHOWS: [(Text, Text, Text); 6] = [
    (
        ("Gece Vardiyası", "Night Shift"),
        ("Kıyı Medya", "Shoreline Media"),
        (
            "Geceleri çalışanlarla uykusuz sohbetler. Her hafta farklı bir meslek, farklı bir şehir ve sabaha kadar süren bir hikâye. Konuklarımız arasında fırıncılar, hemşireler, kaptanlar ve radyocular var. Bölümler her salı ve cuma yayınlanıyor; sorularını ve hikâyelerini bize yazabilirsin.",
            "Sleepless talks with people who work at night. Every week another job, another city and a story that goes on until morning. Our guests include bakers, nurses, captains and radio hosts. Episodes come out every Tuesday and Friday; you can write to us with your questions and stories.",
        ),
    ),
    (
        ("Eski Haritalar", "Old Maps"),
        ("Ece Tunç", "Emma Dunn"),
        (
            "Unutulmuş yollar, değişen sınırlar ve haritaların anlatmadıkları.",
            "Forgotten roads, moving borders and what the maps don't tell.",
        ),
    ),
    (
        ("Beş Dakikada Bilim", "Science in Five"),
        ("Merak Ofisi", "Office of Curiosity"),
        ("Tek soru, beş dakika, anlaşılır bir yanıt.", "One question, five minutes, an answer you can follow."),
    ),
    (
        ("Sahne Arkası", "Backstage"),
        ("Bora Kaya", "Ben Carter"),
        (
            "Konserlerin görünmeyen yüzü: ses, ışık, yol ve kahve.",
            "The side of concerts nobody sees: sound, light, the road and coffee.",
        ),
    ),
    (
        ("Kısa Film Kulübü", "Short Film Club"),
        ("Kıyı Medya", "Shoreline Media"),
        ("Her hafta bir kısa film, iki farklı görüş.", "One short film a week, two different views."),
    ),
    (("Mutfak Notları", "Kitchen Notes"), ("Lale Demir", "Lily Demir"), ("Tarif değil, hikâye.", "Not recipes, stories.")),
];

const EPISODES: [Text; 12] = [
    ("Limandaki ilk gece", "The first night in the harbor"),
    ("Fırıncının saati", "The baker's clock"),
    ("Kayıp sınır taşı", "The lost border stone"),
    ("Neden gökyüzü siyah?", "Why is the sky black?"),
    ("Turne otobüsünde bir hafta", "A week on the tour bus"),
    ("Sessiz film, yüksek ses", "Silent film, loud sound"),
    ("Annemin defteri", "My mother's notebook"),
    (
        "Kuzeye giden tren ve yolda unutulan bavulun hikâyesi: ikinci ve son bölüm",
        "The train going north and the story of the suitcase left on the way: second and last part",
    ),
    ("Işıkları kim kapattı?", "Who turned off the lights?"),
    ("Bir dakikada deprem", "Earthquakes in a minute"),
    ("Şehrin altındaki şehir", "The city under the city"),
    ("Yılın son bölümü", "The last episode of the year"),
];

const TITLES: [Text; 40] = [
    ("Uzak Kıyılar", "Distant Shores"),
    ("Mavi Saat", "Blue Hour"),
    ("Kırık Pusula", "Broken Compass"),
    ("Yavaş Çekim", "Slow Motion"),
    ("Gece Yarısı Treni", "Midnight Train"),
    ("Rüzgârın Sesi", "The Sound of the Wind"),
    ("Altın Saat", "Golden Hour"),
    ("Son Mektup", "The Last Letter"),
    ("Kâğıt Gemiler", "Paper Boats"),
    ("Ay Işığında", "By Moonlight"),
    ("Eski Plaklar", "Old Records"),
    ("Sonsuz Yaz", "Endless Summer"),
    ("Neon Sokaklar", "Neon Streets"),
    ("Kar Tanesi", "Snowflake"),
    ("İlk Adım", "First Step"),
    ("Ters Akıntı", "Countercurrent"),
    ("Uykusuz", "Sleepless"),
    ("Kayıp Şehir", "Lost City"),
    ("Sessiz Liman", "Quiet Harbor"),
    ("Pencere Kenarı", "Window Seat"),
    ("Yıldız Tozu", "Stardust"),
    ("Çatı Katı", "The Attic"),
    ("Dönme Dolap", "Ferris Wheel"),
    ("Güneşe Doğru", "Toward the Sun"),
    ("Kısa Devre", "Short Circuit"),
    ("Sarı Yapraklar", "Yellow Leaves"),
    ("Taş Duvarlar", "Stone Walls"),
    ("Gece Mavisi", "Midnight Blue"),
    ("Hafif Rüzgâr", "Light Breeze"),
    ("Köprü Altı", "Under the Bridge"),
    (
        "Bir Zamanlar Şehrin Öbür Ucunda Unutulmuş Bir Şarkı (Akustik Versiyon)",
        "A Song Forgotten Once Upon a Time at the Other End of the City (Acoustic Version)",
    ),
    ("Sis Perdesi", "Curtain of Fog"),
    ("Derin Nefes", "Deep Breath"),
    ("Mor Bulutlar", "Purple Clouds"),
    ("Uzun Yol", "Long Road"),
    ("Tren Garı", "Train Station"),
    ("Kum Saati", "Hourglass"),
    ("Okyanus", "Ocean"),
    ("Martılar", "Seagulls"),
    ("Sonbahar", "Autumn"),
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
    // Videos are wide, the pictures of an artist have all kinds of shapes.
    let m = match key {
        k if k.starts_with("video") => n * 9 / 16,
        k if k.ends_with("-wide") => n * 2 / 3,
        k if k.ends_with("-tall") => n * 5 / 4,
        _ => n,
    };
    let mut data = Vec::with_capacity((n * m * 4) as usize);
    for y in 0..m {
        for x in 0..n {
            let (fx, fy) = (x as f32 / n as f32, y as f32 / m as f32);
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
    Some(Rgba { w: n, h: m, data })
}

fn img(key: &str) -> (String, String) {
    (format!("demo:{key}"), format!("demo:{key}"))
}

/// What the cards of the "Now playing" panel say about an artist.
fn about(i: usize) -> About {
    let name = say(ARTISTS[i]);
    let other = (i + 2) % ARTISTS.len();
    let friend = format!("<a href=\"spotify:artist:dR{other}\">{}</a>", say(ARTISTS[other]));
    let bio = tr!(
        "{name}, bu demo kitaplığındaki uydurma bir sanatçıdır. İlk şarkılarını {friend} ile birlikte küçük bir odada kaydetti; \
         gerçek hesapla girişte burada Spotify'daki biyografi görünür.\n\nİkinci paragraf yalnızca uzun yazıların nasıl \
         durduğunu göstermek için var: satırlar sütunun sonunda kırılır, isimler tıklanabilir ve paragrafların arası açıktır. \
         Uzun bir turneden sonra yeni albümü için yeniden stüdyoya girdi.\n\nSon paragraf kısadır.",
        "{name} is a made-up artist of this demo library. The first songs were recorded in a small room together with {friend}; \
         with a real account the biography from Spotify shows up here.\n\nThe second paragraph is only here to show what long \
         texts look like: lines break at the end of the column, names can be clicked and there is space between paragraphs. \
         After a long tour it was back to the studio for a new album.\n\nThe last paragraph is a short one."
    );
    let video = |k: usize| {
        let t = track(i + k * ARTISTS.len(), 0);
        Video { uri: t.uri, title: t.title, artists: t.artists, img: format!("demo:video{i}{k}"), explicit: k == 1 }
    };
    About {
        name: name.into(),
        listeners: [96_163_233, 1_204_518, 48_902, 7_315_006][i % 4],
        followers: [121_480_772, 890_114, 12_037, 3_960_245][i % 4],
        // One without a biography and one without videos, as it happens.
        bio: if i == 5 { String::new() } else { bio },
        avatar: format!("demo:artist{i}"),
        gallery: ["-wide", "-tall", ""].iter().map(|s| format!("demo:artist{i}{s}")).collect(),
        links: [("Instagram", "instagram"), ("X", "x"), ("Wikipedia", "wikipedia")]
            .iter()
            .map(|(n, a)| (n.to_string(), format!("https://example.com/{a}")))
            .collect(),
        videos: if i == 4 { Vec::new() } else { (0..6).map(video).collect() },
        until: i64::MAX,
    }
}

fn kind_name(kind: &str) -> &'static str {
    match kind {
        "single" => "Single",
        "ep" => "EP",
        _ => lang::t("Albüm", "Album"),
    }
}

fn artist_card(i: usize) -> Card {
    let (s, l) = img(&format!("artist{i}"));
    Card {
        id: format!("artist:dR{i}"),
        title: say(ARTISTS[i]).into(),
        subtitle: lang::t("Sanatçı", "Artist").into(),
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
        title: say(ALBUMS[i].0).into(),
        subtitle,
        img_s: s,
        img_l: l,
        total: 10,
        owner_name: say(ARTISTS[ALBUMS[i].1]).into(),
        added: util::now_secs() - 86_400 * (9 + 7 * i as i64),
        ..Default::default()
    }
}

fn show_card(i: usize) -> Card {
    let (name, publisher, desc) = SHOWS[i];
    let (name, publisher, desc) = (say(name), say(publisher), say(desc));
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
        title: format!("{}. {}", 64 - k, say(EPISODES[(k + show * 5) % EPISODES.len()])),
        show_id: format!("dS{show}"),
        show: say(SHOWS[show].0).into(),
        desc: tr!(
            "{} programının bu bölümünde bir soruyla başlıyor, konuğumuzla uzun bir yolculuğa çıkıyoruz. Yol boyunca duyduğun sesler gerçek kayıtlardan; bölümün sonunda dinleyici mektuplarını okuyoruz.",
            "This episode of {} starts with a question, and then we go on a long journey with our guest. The sounds you hear on the way are real recordings; at the end of the episode we read letters from our listeners.",
            say(SHOWS[show].0)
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
    let mine = owner == DEMO_USER;
    let (name, owner, desc) = (say(name), say(owner), say(desc));
    let (s, l) = img(&format!("playlist{i}"));
    Card {
        id: format!("playlist:dP{i}"),
        title: name.into(),
        subtitle: tr!("Çalma listesi • {owner}", "Playlist • {owner}"),
        img_s: s,
        img_l: l,
        // The demo user's own playlists (for the edit / delete / remove track menus).
        owner_id: if mine { "demo".into() } else { owner.into() },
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
    let mut artists = vec![(format!("dR{ar}"), say(ARTISTS[ar]).to_string())];
    if n % 7 == 3 {
        let other = (ar + 3) % ARTISTS.len();
        artists.push((format!("dR{other}"), say(ARTISTS[other]).to_string()));
    }
    let (s, l) = img(&format!("album{al}"));
    let h = hash(&format!("t{n}"));
    Track {
        uri: format!("spotify:track:demo{n}"),
        id: format!("demo{n}"),
        title: say(TITLES[n % TITLES.len()]).into(),
        artists,
        album: say(ALBUMS[al].0).into(),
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
            .filter(|&i| ALBUMS[i].3 == "album")
            .map(|i| album_card(i, tr!("Albüm • {}", "Album • {}", say(ARTISTS[ALBUMS[i].1]))))
            .collect();
        let playlists: Vec<Card> = (0..PLAYLISTS.len()).map(playlist_card).collect();

        let liked_tracks: Vec<Track> = (0..40).map(|n| track(n * 3 + 1, now)).collect();
        let liked_total = liked_tracks.len() as u32;
        let mut pages: Vec<PageData> = Vec::new();
        pages.push(PageData {
            id: LIKED.into(),
            label: lang::t("Çalma listesi", "Playlist").into(),
            title: lang::t("Beğenilen Şarkılar", "Liked Songs").into(),
            owner: say(DEMO_USER).into(),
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
                label: lang::t("Çalma listesi", "Playlist").into(),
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
                "single" => 1,
                "ep" => 5,
                _ => 11,
            };
            let tracks: Vec<Track> = (0..count)
                .map(|k| {
                    let mut t = track(i + k * ALBUMS.len(), now);
                    t.album = say(*name).into();
                    t.album_id = format!("dA{i}");
                    t.artists[0] = (format!("dR{ar}"), say(ARTISTS[*ar]).into());
                    t.number = k as u32 + 1;
                    t.added = 0;
                    t
                })
                .collect();
            let more: Vec<Card> = (0..ALBUMS.len())
                .filter(|&j| j != i)
                .take(7)
                .map(|j| album_card(j, format!("{} • {}", ALBUMS[j].2, say(ARTISTS[ALBUMS[j].1]))))
                .collect();
            pages.push(PageData {
                id: format!("album:dA{i}"),
                label: kind_name(kind).into(),
                title: say(*name).into(),
                owner: say(ARTISTS[*ar]).into(),
                year: (*year).into(),
                cover: format!("demo:album{i}"),
                total: tracks.len() as u32,
                tracks,
                sections: vec![(tr!("{} tarafından daha fazlası", "More by {}", say(ARTISTS[*ar])), more)],
                saved: Some(i % 2 == 0),
                ready: true,
                ..Default::default()
            });
        }
        for (i, name) in ARTISTS.iter().enumerate() {
            let name = say(*name);
            let top: Vec<Track> = (0..10).map(|k| track(i + k * ARTISTS.len(), now)).collect();
            let own = |single: bool| -> Vec<Card> {
                (0..ALBUMS.len())
                    .filter(|&j| (ALBUMS[j].3 == "album") != single)
                    .map(|j| album_card(j, format!("{} • {}", ALBUMS[j].2, kind_name(ALBUMS[j].3))))
                    .collect()
            };
            pages.push(PageData {
                id: format!("artist:dR{i}"),
                title: name.into(),
                cover: format!("demo:artist{i}"),
                round: true,
                total: top.len() as u32,
                tracks: top,
                has_cover: true,
                disco: vec![
                    (lang::t("Popüler yayınlar", "Popular releases").into(), own(true).into_iter().chain(own(false)).collect()),
                    (lang::t("Albümler", "Albums").into(), own(false)),
                    (lang::t("Single'lar ve EP'ler", "Singles and EPs").into(), own(true)),
                ],
                sections: vec![
                    (
                        lang::t("Hayranların beğendikleri", "Fans also like").into(),
                        (0..ARTISTS.len()).filter(|&j| j != i).map(artist_card).collect(),
                    ),
                    (lang::t("Yer aldığı albümler", "Appears On").into(), own(false)),
                ],
                saved: Some(i % 3 == 0),
                bio: tr!(
                    "{name}, bu demo kitaplığındaki uydurma bir sanatçıdır. Gerçek hesapla girişte burada Spotify'daki biyografi görünür.",
                    "{name} is a made-up artist of this demo library. With a real account the biography from Spotify shows up here."
                ),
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
                    (lang::t("Popüler çalma listeleri", "Popular playlists").into(), playlists.clone()),
                    (lang::t("Sanatçılar", "Artists").into(), artists.clone()),
                    (lang::t("Albümler", "Albums").into(), albums.clone()),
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
        // What the home page is put together from, with drawn covers.
        let names = |from: usize, n: usize| -> Vec<(String, String)> {
            (1..=n).map(|k| (from + k) % ARTISTS.len()).map(|k| (format!("dR{k}"), say(ARTISTS[k]).to_string())).collect()
        };
        let line = |i: usize| {
            tr!(
                "{} ve daha fazlası ile",
                "With {} and more",
                names(i, 3).iter().map(|n| n.1.as_str()).collect::<Vec<_>>().join(", ")
            )
        };
        let mut radio = home::Radios::new();
        for i in 0..ARTISTS.len() {
            let r = home::Radio {
                name: say(ARTISTS[i]).into(),
                songs: 50,
                line: line(i),
                deep: true,
                near: names(i, 6),
                albums: (0..3).map(|k| albums[(i * 2 + k) % albums.len()].clone()).collect(),
                img: format!("demo:artist{i}"),
                at: now,
                ..Default::default()
            };
            radio.insert(format!("artist:dR{i}"), r);
        }
        for (i, t) in top_tracks.iter().enumerate() {
            let r = home::Radio { name: t.title.clone(), by: t.artist_line(), songs: 50, line: line(i), img: t.img_l.clone(), at: now, ..Default::default() };
            radio.insert(format!("track:{}", t.id), r);
        }
        let mix = |n: usize| home::Mix {
            n,
            line: line(n),
            artists: names(n, 4),
            songs: top_tracks.iter().skip(n % 7).map(|t| t.id.clone()).collect(),
            img: format!("demo:artist{}", n % ARTISTS.len()),
        };
        let hd = home::HomeData {
            user: String::new(),
            top: artists.clone(),
            top_at: now,
            radio,
            mix: (0..16).map(mix).collect(),
            chart: (0..ARTISTS.len()).rev().map(|i| (format!("dR{i}"), say(ARTISTS[i]).to_string())).collect(),
            this_is: (0..ARTISTS.len()).map(|i| (format!("dR{i}"), format!("dP{}", i % playlists.len()))).collect(),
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
                name: say(DEMO_USER).into(),
                img: "demo:avatar".into(),
                img_l: "demo:avatar".into(),
                followers: 18,
            };
            st.shows = shows[..3].to_vec();
            st.pins = vec!["playlist:dP6".into(), "artist:dR2".into()];
            st.pod_loaded = true;
            st.pod_episodes = (0..10).map(|k| episode(k % 3, k / 3, now)).collect();
            st.home_pod = vec![
                Shelf::new(
                    "podcasts",
                    lang::t("Podcast'lerinden yeni bölümler", "New episodes from your podcasts"),
                    st.pod_episodes.iter().map(api::episode_card).collect(),
                ),
                Shelf::new("podcasts", lang::t("Takip ettiğin podcast'ler", "Podcasts you follow"), st.shows.clone()),
                Shelf::new("podcasts", lang::t("Popüler podcast'ler", "Popular podcasts"), shows.clone()),
            ];
            st.news = (0..9)
                .map(|k| News {
                    id: format!("album:dA{k}"),
                    title: say(ALBUMS[k].0).into(),
                    sub: say(ARTISTS[ALBUMS[k].1]).into(),
                    kind: kind_name(ALBUMS[k].3).into(),
                    img_s: format!("demo:album{k}"),
                    img_l: format!("demo:album{k}"),
                    at: now - 86_400 * (k * k) as i64,
                    episode: None,
                    artist: say(ARTISTS[ALBUMS[k].1]).into(),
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
            // The others are what the home page can suggest.
            st.albums = albums[..2].to_vec();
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
            let name = lang::t("Bu aralar en çok dinlediklerin", "Your top songs lately").to_string();
            let list = Arc::new(top_tracks.clone());
            for c in &top_cards {
                st.track_lists.insert(c.id.clone(), (name.clone(), list.clone()));
            }
            st.hd = hd;
            st.top_tracks = top_tracks.clone();
            st.old_tracks = (0..10).map(|n| track(n * 3 + 1, now)).collect();
            st.arrange(now);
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
                st.artist_info.insert(format!("dR{i}"), (say(*a).to_string(), format!("demo:artist{i}")));
            }
            for i in 0..ARTISTS.len() {
                st.facts.known.insert(format!("dR{i}"), Arc::new(about(i)));
            }
            st.facts.follow.insert("dR0".into(), false);
            st.facts.people = cur.as_ref().map(|t| {
                let mut c: Vec<_> = t.artists.iter().map(|(id, name)| crate::spot::Credit::performer(id, name)).collect();
                let first = t.artists[0].1.as_str();
                for (role, name) in [
                    (lang::t("Yazar", "Writer"), say(ARTISTS[5])),
                    (lang::t("Yazar", "Writer"), first),
                    (lang::t("Prodüktör", "Producer"), say(ARTISTS[5])),
                ] {
                    c.push(crate::spot::Credit { group: role.into(), role: role.into(), name: name.into(), ..Default::default() });
                }
                (t.uri.clone(), about::people(&c))
            });
            st.history = vec![Nav::Home];
            st.hist_pos = 0;
            st.queue = queue.clone();
            st.order = (0..queue.len()).collect();
            st.ctx_len = queue.len();
            st.qpos = qpos;
            st.ctx_id = "playlist:dP0".into();
            st.ctx_name = say(PLAYLISTS[0].0).into();
            // Made-up lines, only to look at the lyrics views.
            st.lyrics = cur.as_ref().map(|t| {
                let lines = (0..24)
                    .map(|i| crate::spot::LyricLine {
                        start_ms: i * 7000,
                        text: if i % 8 == 7 {
                            String::new()
                        } else {
                            tr!(
                                "Deneme satırı {}: burada şarkının sözü yazar",
                                "Sample line {}: the words of the song go here",
                                i + 1
                            )
                        },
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
        g.set_user_name(say(DEMO_USER).into());
        g.set_user_initial("D".into());
        if let Some(i) = with_ui(|u| {
            u.avatar = "demo:avatar".into();
            u.image("demo:avatar", IMG_S, Cut::Plain, true)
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
