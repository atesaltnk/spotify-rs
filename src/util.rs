// Small helpers: config folder, log, URL encoding, dates and durations, colour.

use crate::lang;
use std::{
    fs::File,
    io::Write,
    path::PathBuf,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("spotify-rs")
}

pub fn load_client_id() -> Option<String> {
    if let Ok(v) = std::env::var("SPOTIFY_CLIENT_ID") {
        if !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    let txt = std::fs::read_to_string(config_dir().join("config.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(txt.trim_start_matches('\u{feff}')).ok()?;
    v.get("client_id")?.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Validates the Client ID the user pasted: Spotify's are 32 hex characters.
pub fn parse_client_id(s: &str) -> Result<String, &'static str> {
    let id: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if id.is_empty() {
        return Err(lang::t("Client ID'yi yapıştır.", "Paste the Client ID."));
    }
    if id.len() != 32 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(lang::t(
            "Bu bir Client ID'ye benzemiyor: 32 karakter, yalnız rakam ve a–f harfleri olmalı. Client Secret'ı değil, Client ID'yi kopyala.",
            "This doesn't look like a Client ID: it has 32 characters, only digits and the letters a–f. Copy the Client ID, not the Client Secret.",
        ));
    }
    Ok(id.to_ascii_lowercase())
}

/// Writes the Client ID to config.json; other settings in the file are kept.
pub fn save_client_id(id: &str) -> std::io::Result<()> {
    let dir = config_dir();
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("config.json");
    let mut v = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}));
    v["client_id"] = serde_json::Value::String(id.to_string());
    let txt = serde_json::to_string_pretty(&v).map_err(std::io::Error::other)?;
    std::fs::write(path, txt)
}

static LOG: Mutex<Option<File>> = Mutex::new(None);

pub fn log_init() {
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    // Right after the previous run closes, the file may be held for a moment (e.g. by a virus scan):
    // it is tried for up to 5 s, otherwise this run would have no log at all.
    for _ in 0..50 {
        if let Ok(f) = File::create(dir.join("log.txt")) {
            *LOG.lock().unwrap() = Some(f);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Writes to the log. Access tokens are never written here.
pub fn log(msg: impl AsRef<str>) {
    let s = now_secs();
    let line = format!("[{:02}:{:02}:{:02}] {}\n", (s / 3600) % 24, (s / 60) % 60, s % 60, msg.as_ref());
    if cfg!(debug_assertions) {
        eprint!("{line}");
    }
    if let Ok(mut g) = LOG.lock() {
        if let Some(f) = g.as_mut() {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

/// How many times Spotify refused or didn't answer a request for a track's decryption key
/// (librespot "audio key" error). When the player sees this, it stops skipping tracks.
pub static KEY_REFUSALS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Forwards librespot's own warnings and errors to the log. Detailed trace records (they can
/// contain keys) are not taken: only warnings and above, plus the info level for the player.
struct LibLog;

impl ::log::Log for LibLog {
    fn enabled(&self, m: &::log::Metadata) -> bool {
        let t = m.target();
        t.starts_with("librespot")
            && (m.level() <= ::log::Level::Warn || (t.starts_with("librespot_playback") && m.level() <= ::log::Level::Info))
    }

    fn log(&self, r: &::log::Record) {
        if self.enabled(r.metadata()) {
            if r.level() == ::log::Level::Error && r.target().starts_with("librespot_core::audio_key") {
                KEY_REFUSALS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            log(format!("{} {}: {}", r.level(), r.target(), r.args()));
        }
    }

    fn flush(&self) {}
}

static LIB_LOG: LibLog = LibLog;

pub fn lib_log_init() {
    if ::log::set_logger(&LIB_LOG).is_ok() {
        ::log::set_max_level(::log::LevelFilter::Info);
    }
}

pub fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// RFC 3986 percent-encoding (only unreserved characters stay as they are).
pub fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn dec(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                match hex {
                    Some(v) => {
                        out.push(v);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn fmt_ms(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Total length of a playlist: "yaklaşık 3 sa. 15 dk." ("about 3 hr 15 min") or "45 dk. 3 sn." ("45 min 3 sec").
pub fn fmt_total(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        let m = (s / 60) % 60;
        if m == 0 {
            tr!("yaklaşık {} sa.", "about {} hr", s / 3600)
        } else {
            tr!("yaklaşık {} sa. {} dk.", "about {} hr {} min", s / 3600, m)
        }
    } else {
        tr!("{} dk. {} sn.", "{} min {} sec", s / 60, s % 60)
    }
}

/// 1234 -> "1.234" ("1,234")
pub fn num(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(if lang::en() { ',' } else { '.' });
        }
        out.push(c);
    }
    out
}

/// "12 şarkı", "12 songs" or "1 song". (After a number Turkish has one form.)
pub fn count(n: u64, tr: &str, en: &str) -> String {
    match lang::en() {
        false => format!("{} {tr}", num(n)),
        true => format!("{} {en}{}", num(n), if n == 1 { "" } else { "s" }),
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// "2024-03-05T12:34:56Z" or "2024-03-05" -> unix seconds
pub fn parse_iso(s: &str) -> Option<i64> {
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let m: i64 = s.get(5..7).and_then(|v| v.parse().ok()).unwrap_or(1);
    let d: i64 = s.get(8..10).and_then(|v| v.parse().ok()).unwrap_or(1);
    let (hh, mm, ss): (i64, i64, i64) = if s.len() >= 19 {
        (s.get(11..13)?.parse().ok()?, s.get(14..16)?.parse().ok()?, s.get(17..19)?.parse().ok()?)
    } else {
        (0, 0, 0)
    };
    Some(days_from_civil(y, m, d) * 86400 + hh * 3600 + mm * 60 + ss)
}

const MONTHS: [&str; 12] = ["Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara"];
const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The day and month of a date, "5 Kas" or "Nov 5", and its year.
fn day_and_year(ts: i64) -> (String, i64) {
    let (y, m, d) = civil_from_days(ts.div_euclid(86400));
    let m = (m - 1).clamp(0, 11) as usize;
    (if lang::en() { format!("{} {d}", MONTHS_EN[m]) } else { format!("{d} {}", MONTHS[m]) }, y)
}

/// "5 Kas 2025", "Nov 5, 2025"
pub fn date_str(ts: i64) -> String {
    let (day, y) = day_and_year(ts);
    tr!("{day} {y}", "{day}, {y}")
}

/// Date added: "3 gün önce" ("3 days ago") for recent ones, "5 Kas 2025" for older ones.
pub fn fmt_added(ts: i64, now: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let diff = now - ts;
    if diff < 0 {
        return date_str(ts);
    }
    if diff < 3600 {
        return ago((diff / 60).max(1), "dakika", "minute");
    }
    if diff < 86400 {
        return ago(diff / 3600, "saat", "hour");
    }
    if diff < 7 * 86400 {
        return ago(diff / 86400, "gün", "day");
    }
    if diff < 30 * 86400 {
        return ago(diff / (7 * 86400), "hafta", "week");
    }
    date_str(ts)
}

fn ago(n: i64, tr: &str, en: &str) -> String {
    let n = count(n as u64, tr, en);
    tr!("{n} önce", "{n} ago")
}

pub fn year_of(release_date: &str) -> String {
    release_date.get(0..4).unwrap_or("").to_string()
}

const MONTHS_LONG: [&str; 12] =
    ["Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım", "Aralık"];
#[rustfmt::skip]
const MONTHS_LONG_EN: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Release date at the bottom of an album page: "6 Ağustos 2021" ("August 6, 2021"), "Ağustos 2021" or "2021".
pub fn fmt_release(date: &str, precision: &str) -> String {
    let y = date.get(0..4).unwrap_or("");
    let m: usize = date.get(5..7).and_then(|v| v.parse().ok()).unwrap_or(0);
    let d: u32 = date.get(8..10).and_then(|v| v.parse().ok()).unwrap_or(0);
    let month = m.checked_sub(1).and_then(|i| if lang::en() { &MONTHS_LONG_EN } else { &MONTHS_LONG }.get(i));
    match (precision, month) {
        ("day", Some(mn)) if d > 0 => tr!("{d} {mn} {y}", "{mn} {d}, {y}"),
        ("day" | "month", Some(mn)) => format!("{mn} {y}"),
        _ => y.to_string(),
    }
}

/// Lowercase close to Turkish rules (for matching in search).
pub fn tr_lower(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'I' => 'ı',
            'İ' => 'i',
            c => c.to_lowercase().next().unwrap_or(c),
        })
        .collect()
}

/// Sort key in Turkish alphabetical order (a b c ç d … ı i … s ş … z), with digits and signs first.
/// In English letters with a mark go with the plain ones.
pub fn tr_key(s: &str) -> Vec<u32> {
    const ABC: &str = "abcçdefgğhıijklmnoöpqrsştuüvwxyz";
    let s = if lang::en() { fold(s.trim()) } else { tr_lower(s.trim()) };
    s.chars()
        .map(|c| match ABC.chars().position(|x| x == c) {
            Some(i) => 0x1000 + i as u32,
            None if c.is_ascii() => c as u32,
            // Letters of other alphabets come after the Turkish ones.
            None => 0x2000 + c as u32,
        })
        .collect()
}

/// For search: lowercase without accents, so "sarki" finds "Şarkı" and "imagine" finds "Imagine".
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .filter_map(|c| {
            Some(match c {
                'ı' => 'i',
                'ç' | 'ć' | 'č' => 'c',
                'ğ' => 'g',
                'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => 'o',
                'ş' | 'š' => 's',
                'ü' | 'ú' | 'ù' | 'û' => 'u',
                'â' | 'á' | 'à' | 'ä' | 'ã' | 'å' => 'a',
                'é' | 'è' | 'ê' | 'ë' => 'e',
                'î' | 'í' | 'ì' | 'ï' => 'i',
                'ñ' => 'n',
                '’' => '\'',
                '\u{307}' => return None, // the dot left over from "İ"
                c => c,
            })
        })
        .collect()
}

pub fn year_now() -> i64 {
    civil_from_days(now_secs().div_euclid(86400)).0
}

/// Release day: "Bugün" ("Today"), "Dün" ("Yesterday"), "12 Ara" or, in another year, "12 Ara 2025".
pub fn fmt_day(ts: i64, now: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let (d, today) = (ts.div_euclid(86400), (now + local_offset()).div_euclid(86400));
    match today - d {
        i64::MIN..=0 => lang::t("Bugün", "Today").into(),
        1 => lang::t("Dün", "Yesterday").into(),
        _ => {
            let (day, y) = day_and_year(ts);
            if y == day_and_year(now).1 { day } else { date_str(ts) }
        }
    }
}

/// Day heading: "Bugün", "Dün" or "20 Ara Paz" ("Sun, Dec 20"), in local time.
pub fn day_label(ts: i64, now: i64, offset: i64) -> String {
    let (d, today) = ((ts + offset).div_euclid(86400), (now + offset).div_euclid(86400));
    match today - d {
        0 => lang::t("Bugün", "Today").into(),
        1 => lang::t("Dün", "Yesterday").into(),
        _ => {
            const DAYS: [&str; 7] = ["Pzt", "Sal", "Çar", "Per", "Cum", "Cmt", "Paz"];
            const DAYS_EN: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            // The year only if it isn't this one.
            let (day, y) = day_and_year(ts + offset);
            let date = if y == day_and_year(now + offset).1 { day } else { date_str(ts + offset) };
            // 1970-01-01 was a Thursday.
            let wd = if lang::en() { DAYS_EN } else { DAYS }[(d + 3).rem_euclid(7) as usize];
            tr!("{date} {wd}", "{wd}, {date}")
        }
    }
}

/// "14.05" ("14:05") in local time.
pub fn clock(ts: i64, offset: i64) -> String {
    let s = (ts + offset).rem_euclid(86400);
    tr!("{:02}.{:02}", "{:02}:{:02}", s / 3600, s % 3600 / 60)
}

/// The computer's current offset from UTC in seconds.
#[cfg(windows)]
pub fn local_offset() -> i64 {
    #[repr(C)]
    struct TimeZoneInfo {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: [u16; 8],
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: [u16; 8],
        daylight_bias: i32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTimeZoneInformation(info: *mut TimeZoneInfo) -> u32;
    }
    // SAFETY: a plain structure of integers with the layout of TIME_ZONE_INFORMATION, filled by the call.
    let (r, tz) = unsafe {
        let mut tz: TimeZoneInfo = std::mem::zeroed();
        (GetTimeZoneInformation(&mut tz), tz)
    };
    let bias = match r {
        1 => tz.bias + tz.standard_bias,
        2 => tz.bias + tz.daylight_bias,
        0 => tz.bias,
        _ => 0,
    };
    -(bias as i64) * 60
}

#[cfg(not(windows))]
pub fn local_offset() -> i64 {
    0
}

/// Episode length: "48 dk", "1 sa. 12 dk" ("48 min", "1 hr 12 min").
pub fn fmt_len(ms: u64) -> String {
    let m = (ms + 30_000) / 60_000;
    if m >= 60 { tr!("{} sa. {} dk", "{} hr {} min", m / 60, m % 60) } else { tr!("{} dk", "{} min", m.max(1)) }
}

/// Strips HTML tags and entities from Spotify descriptions.
pub fn clean_desc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#x2F;", "/")
        .replace("&nbsp;", " ")
        .trim()
        .to_string()
}

fn rgb_to_hsl(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if (max - min).abs() < 1e-9 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } / 6.0;
    (h, s, l)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    if s <= 0.0 {
        return (l, l, l);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0))
}

/// Dominant colour of the cover for the header background: saturated, mid-brightness pixels
/// weigh more; the result is kept dark enough for white text to stay readable.
pub fn dominant(rgba: &[u8]) -> (u8, u8, u8) {
    let (mut r, mut g, mut b, mut wsum) = (0f64, 0f64, 0f64, 0f64);
    for px in rgba.chunks_exact(4).step_by(3) {
        let (pr, pg, pb) = (px[0] as f64 / 255.0, px[1] as f64 / 255.0, px[2] as f64 / 255.0);
        let (_, s, l) = rgb_to_hsl(pr, pg, pb);
        let w = 0.04 + s * (1.0 - (l - 0.5).abs() * 1.6).max(0.0);
        r += pr * w;
        g += pg * w;
        b += pb * w;
        wsum += w;
    }
    if wsum <= 0.0 {
        return (83, 83, 83);
    }
    let (h, s, l) = rgb_to_hsl(r / wsum, g / wsum, b / wsum);
    let (r, g, b) = hsl_to_rgb(h, s.min(0.72), l.clamp(0.24, 0.42));
    ((r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8)
}

/// Background and text of the lyrics preview, from the background Spotify picks for the lyrics: the same
/// hue, dark and calm, with light text on it.
pub fn preview_colors(r: u8, g: u8, b: u8) -> ((u8, u8, u8), (u8, u8, u8)) {
    let (h, s, _) = rgb_to_hsl(r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let make = |s: f64, l: f64| {
        let (r, g, b) = hsl_to_rgb(h, s, l);
        ((r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8)
    };
    (make((s * 0.7).min(0.45), 0.21), make((s * 0.5).min(0.35), 0.81))
}

/// Simple random generator (xorshift); good enough for shuffle order.
pub struct Rng(u64);

impl Default for Rng {
    fn default() -> Self {
        Self::new()
    }
}

impl Rng {
    pub fn new() -> Self {
        let mut seed = [0u8; 8];
        let _ = getrandom::fill(&mut seed);
        let s = u64::from_le_bytes(seed) ^ (now_secs() as u64).wrapping_mul(0x9E3779B97F4A7C15);
        Rng(if s == 0 { 0x2545F4914F6CDD1D } else { s })
    }
    /// The same order for the same seed.
    pub fn seeded(seed: u64) -> Self {
        let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
        r.next();
        r
    }
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i + 1);
            v.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_lengths_in_both_languages() {
        // Sunday, 20 December 2026, 14:05
        let now = parse_iso("2026-12-20T14:05:00Z").unwrap();
        let day = 86_400;
        let all = || {
            [
                fmt_added(now - 60, now),
                fmt_added(now - 3 * day, now),
                fmt_added(now - 45 * day, now),
                day_label(now, now, 0),
                day_label(now - 2 * day, now, 0),
                day_label(now - 360 * day, now, 0),
                fmt_day(now - 2 * day, now),
                fmt_release("2021-08-06", "day"),
                fmt_release("2021-08", "month"),
                fmt_total(3 * 3_600_000 + 15 * 60_000),
                fmt_total(45 * 60_000 + 3_000),
                fmt_len(72 * 60_000),
                clock(now, 0),
                count(1, "şarkı", "song"),
                count(1234, "şarkı", "song"),
            ]
        };
        #[rustfmt::skip]
        assert_eq!(all(), [
            "1 dakika önce", "3 gün önce", "5 Kas 2026", "Bugün", "18 Ara Cum", "25 Ara 2025 Per", "18 Ara", "6 Ağustos 2021",
            "Ağustos 2021", "yaklaşık 3 sa. 15 dk.", "45 dk. 3 sn.", "1 sa. 12 dk", "14.05", "1 şarkı", "1.234 şarkı",
        ]);
        lang::set(true);
        #[rustfmt::skip]
        assert_eq!(all(), [
            "1 minute ago", "3 days ago", "Nov 5, 2026", "Today", "Fri, Dec 18", "Thu, Dec 25, 2025", "Dec 18", "August 6, 2021",
            "August 2021", "about 3 hr 15 min", "45 min 3 sec", "1 hr 12 min", "14:05", "1 song", "1,234 songs",
        ]);
    }

    #[test]
    fn the_alphabet_of_the_language() {
        let sorted = || {
            let mut v = ["Çiçek", "Dağ", "Cuma", "Zor", "Şans", "Sen"];
            v.sort_by_key(|s| tr_key(s));
            v
        };
        assert_eq!(sorted(), ["Cuma", "Çiçek", "Dağ", "Sen", "Şans", "Zor"]);
        lang::set(true);
        assert_eq!(sorted(), ["Çiçek", "Cuma", "Dağ", "Şans", "Sen", "Zor"]);
    }
}
