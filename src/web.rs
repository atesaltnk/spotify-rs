//! Spotify'ın resmî tarayıcı çalıcısı (Web Playback SDK), görünmez bir Microsoft Edge
//! penceresinde. librespot'a şarkı anahtarı verilmeyen hesaplarda ses buradan gelir.
//!
//! Sayfa uygulamanın 127.0.0.1'deki küçük sunucusundan açılır. Komutlar sayfaya olay akışıyla
//! (SSE, /events) gider; çalıcının durumu sayfadan /event'e POST edilir; SDK erişim anahtarını
//! /token'dan alır. Her istek adresteki rastgele gizli değeri ve doğru Host başlığını taşımak
//! zorundadır: başka sayfalar ve programlar anahtara ulaşamaz.
//!
//! Edge ayrı bir profille açılır (kullanıcının kendi Edge'ine dokunulmaz) ve bir Windows iş
//! nesnesine bağlanır: uygulama nasıl kapanırsa kapansın Edge de onunla kapanır.

use anyhow::{Context, Result};
use serde_json::Value;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{Notify, mpsc},
};

use crate::{
    api::Api,
    oauth::random_string,
    util::{self, dec, log},
};

const PAGE: &str = include_str!("player.html");

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub enum WebEvent {
    /// Çalıcı Spotify'a bağlandı; cihaz kimliği `WebPlayer::device`'ta.
    Ready,
    NotReady,
    /// `None`: bu cihazda çalma yok (başka cihaza aktarıldı ya da durdu).
    State(Option<SdkState>),
    Error {
        kind: String,
        message: String,
    },
}

#[derive(Clone, Debug, Default)]
pub struct SdkState {
    pub paused: bool,
    pub position: u32,
    pub duration: u32,
    pub shuffle: bool,
    /// 0 kapalı, 1 liste, 2 tek şarkı.
    pub repeat: i64,
    pub uri: String,
    /// Spotify parçayı başka bir sürümüyle çaldıysa istenen asıl adres.
    pub linked: String,
    pub id: String,
    pub name: String,
    pub artists: Vec<(String, String)>,
    pub album: String,
    pub album_id: String,
    pub img_s: String,
    pub img_l: String,
    /// Parça henüz yükleniyor: "çalıyor" görünse de konum ilerlemez.
    pub loading: bool,
    /// Sayfanın düzenli konum bildirimi (asıl bir değişiklik değil).
    pub tick: bool,
}

impl SdkState {
    /// Çalınan parça bu adres mi (yeniden bağlanmış sürümü de sayılır).
    pub fn is(&self, uri: &str) -> bool {
        !uri.is_empty() && (uri == self.uri || uri == self.linked)
    }
}

fn last_part(v: &Value) -> String {
    v.as_str().and_then(|u| u.rsplit(':').next()).unwrap_or("").to_string()
}

fn parse_state(v: &Value, tick: bool) -> Option<SdkState> {
    if !v.is_object() {
        return None;
    }
    let s = |x: &Value| x.as_str().unwrap_or("").to_string();
    let t = &v["track_window"]["current_track"];
    let mut imgs: Vec<(u64, String)> = t["album"]["images"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|i| (i["height"].as_u64().or(i["width"].as_u64()).unwrap_or(0), s(&i["url"])))
                .filter(|(_, u)| !u.is_empty())
                .collect()
        })
        .unwrap_or_default();
    imgs.sort_by_key(|(h, _)| *h);
    let img_s = imgs.first().map(|x| x.1.clone()).unwrap_or_default();
    let img_l = imgs.iter().find(|(h, _)| *h >= 300).or(imgs.last()).map(|x| x.1.clone()).unwrap_or_default();
    Some(SdkState {
        paused: v["paused"].as_bool().unwrap_or(true),
        position: v["position"].as_f64().unwrap_or(0.0).max(0.0) as u32,
        duration: v["duration"].as_f64().unwrap_or(0.0).max(0.0) as u32,
        shuffle: v["shuffle"].as_bool().unwrap_or(false),
        repeat: v["repeat_mode"].as_i64().unwrap_or(0),
        uri: s(&t["uri"]),
        linked: s(&t["linked_from"]["uri"]),
        id: s(&t["id"]),
        name: s(&t["name"]),
        artists: t["artists"]
            .as_array()
            .map(|a| a.iter().map(|x| (s(&x["name"]), last_part(&x["uri"]))).collect())
            .unwrap_or_default(),
        album: s(&t["album"]["name"]),
        album_id: last_part(&t["album"]["uri"]),
        img_s,
        img_l,
        loading: v["loading"].as_bool().unwrap_or(false),
        tick,
    })
}

struct Edge {
    child: std::process::Child,
    #[cfg(windows)]
    _job: Option<win::Job>,
}

pub struct WebPlayer {
    port: u16,
    secret: String,
    tag: String,
    cmds: Mutex<VecDeque<String>>,
    wake: Notify,
    poll_gen: AtomicU64,
    device: Mutex<Option<String>>,
    stop: Arc<AtomicBool>,
    windows: Arc<Mutex<Vec<isize>>>,
    /// Pencere gizli mi (gösterilmiş hâli de görünmezdir: saydam ve ekran dışında).
    hidden: Arc<AtomicBool>,
    /// Sayfa gerçekten ses çaldı mı (sonrasında gizliyken de parça yükleyebilir).
    played: AtomicBool,
    /// "Çalıyor" görünüp parçanın yüklenmeye başladığı an (takılmayı anlamak için).
    loading_since: Mutex<Option<Instant>>,
    edge: Mutex<Option<Edge>>,
    server: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl WebPlayer {
    /// Sunucuyu açar ve Edge'i başlatır. Çalıcı hazır olunca kanaldan `Ready` gelir.
    /// `debug`: sayfa aldığı komutları günlüğe yazar (test kancası açıkken).
    pub async fn start(
        api: Arc<Api>,
        volume: f32,
        debug: bool,
    ) -> Result<(Arc<Self>, mpsc::UnboundedReceiver<WebEvent>)> {
        let exe = find_edge().context("Microsoft Edge bulunamadı")?;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.context("yerel sunucu açılamadı")?;
        let port = listener.local_addr()?.port();
        let wp = Arc::new(WebPlayer {
            port,
            secret: random_string(40),
            tag: random_string(8),
            cmds: Mutex::new(VecDeque::new()),
            wake: Notify::new(),
            poll_gen: AtomicU64::new(0),
            device: Mutex::new(None),
            stop: Arc::new(AtomicBool::new(false)),
            windows: Arc::new(Mutex::new(Vec::new())),
            hidden: Arc::new(AtomicBool::new(true)),
            played: AtomicBool::new(false),
            loading_since: Mutex::new(None),
            edge: Mutex::new(None),
            server: Mutex::new(None),
        });
        let (tx, rx) = mpsc::unbounded_channel();
        let server = tokio::spawn(wp.clone().serve(listener, api, tx));
        *lock(&wp.server) = Some(server);
        let url = format!(
            "http://127.0.0.1:{port}/player?k={}&t={}&v={:.3}{}",
            util::enc(&wp.secret),
            util::enc(&wp.tag),
            volume.clamp(0.0, 1.0),
            if debug { "&d=1" } else { "" }
        );
        let edge = match launch_edge(&exe, &url) {
            Ok(e) => e,
            Err(e) => {
                wp.shutdown();
                return Err(e);
            }
        };
        let pid = edge.child.id();
        *lock(&wp.edge) = Some(edge);
        let (stop, windows, hidden) = (wp.stop.clone(), wp.windows.clone(), wp.hidden.clone());
        let title = format!("spotify-rs {}", wp.tag);
        let _ =
            std::thread::Builder::new().name("edge-gizle".into()).spawn(move || hide_loop(pid, title, stop, windows, hidden));
        Ok((wp, rx))
    }

    pub fn device(&self) -> Option<String> {
        lock(&self.device).clone()
    }

    /// Çalma komutundan önce: sayfa henüz hiç ses çalmadıysa pencere (görünmez biçimde)
    /// gösterilir. Chromium, gizli ve daha önce ses çalmamış bir sayfada ses yüklemeyi erteler.
    pub fn before_play(&self) {
        if !self.played.load(Ordering::SeqCst) {
            self.set_hidden(false);
        }
    }

    /// Spotify'ın bildirdiği her durumda çağrılır. Ses gerçekten ilerliyorsa pencere gizlenir
    /// (Edge çizim yapmayı bırakır; işlemci yükü yarıya iner). "Çalıyor" görünüp parça 3 sn'den
    /// uzun yüklenemiyorsa pencere yeniden gösterilir (ertelenen yükleme böylece sürer).
    pub fn on_state(&self, playing: bool, loading: bool, position: u32) {
        let mut since = lock(&self.loading_since);
        if playing && loading {
            let stuck = since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(3);
            drop(since);
            if stuck {
                self.set_hidden(false);
            }
        } else {
            *since = None;
            drop(since);
            if playing && position >= 1000 {
                self.played.store(true, Ordering::SeqCst);
                self.set_hidden(true);
            }
        }
    }

    fn set_hidden(&self, on: bool) {
        if self.hidden.swap(on, Ordering::SeqCst) == on {
            return;
        }
        #[cfg(windows)]
        for &h in lock(&self.windows).iter() {
            win::set_shown(h, !on);
        }
        log(if on { "Edge penceresi gizlendi (ses çalıyor)" } else { "Edge penceresi görünmez biçimde gösterildi (parça yüklensin diye)" });
    }

    /// Sayfaya komut gönderir (`{"cmd": "pause"}` gibi). Bağlantı yoksa kuyrukta bekler.
    pub fn send(&self, cmd: Value) {
        {
            let mut q = lock(&self.cmds);
            if q.len() >= 64 {
                q.pop_front();
            }
            q.push_back(cmd.to_string());
        }
        self.wake.notify_waiters();
    }

    /// Edge'i kapatır: önce penceresini kapatmasını ister, olmazsa süreci sonlandırır.
    /// Çağıranı en çok ~1,5 sn bekletir.
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        *lock(&self.device) = None;
        self.wake.notify_waiters();
        if let Some(t) = lock(&self.server).take() {
            t.abort();
        }
        let Some(mut edge) = lock(&self.edge).take() else { return };
        #[cfg(windows)]
        for &h in lock(&self.windows).iter() {
            win::close(h);
        }
        let until = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < until {
            if matches!(edge.child.try_wait(), Ok(Some(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = edge.child.kill();
        let _ = edge.child.wait();
        // `edge` düşerken iş nesnesi kapanır; geride kalan Edge süreçleri de sonlanır.
    }

    async fn serve(self: Arc<Self>, listener: TcpListener, api: Arc<Api>, tx: mpsc::UnboundedSender<WebEvent>) {
        loop {
            let Ok((sock, _)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let (me, api, tx) = (self.clone(), api.clone(), tx.clone());
            tokio::spawn(async move { me.handle(sock, api, tx).await });
        }
    }

    async fn handle(self: Arc<Self>, mut sock: TcpStream, api: Arc<Api>, tx: mpsc::UnboundedSender<WebEvent>) {
        let Some(req) = read_request(&mut sock).await else { return };
        let host_ok = req.host == format!("127.0.0.1:{}", self.port);
        let key_ok = query_param(&req.query, "k").is_some_and(|k| same(&k, &self.secret));
        if !host_ok || !key_ok {
            respond(&mut sock, "403 Forbidden", "text/plain", b"").await;
            return;
        }
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/player") => {
                respond(&mut sock, "200 OK", "text/html; charset=utf-8", PAGE.as_bytes()).await;
            }
            ("GET", "/token") => match api.access_token().await {
                Ok(t) => {
                    let body = serde_json::json!({ "token": t }).to_string();
                    respond(&mut sock, "200 OK", "application/json", body.as_bytes()).await;
                }
                Err(e) => {
                    log(format!("çalıcıya erişim anahtarı verilemedi: {e:#}"));
                    respond(&mut sock, "503 Service Unavailable", "text/plain", b"").await;
                }
            },
            ("GET", "/cmd") => self.poll(sock).await,
            ("POST", "/event") => {
                respond(&mut sock, "200 OK", "text/plain", b"").await;
                if let Ok(v) = serde_json::from_slice::<Value>(&req.body) {
                    self.on_post(&v, &tx);
                }
            }
            _ => {
                respond(&mut sock, "404 Not Found", "text/plain", b"").await;
            }
        }
    }

    /// Komut bekleme (uzun yoklama): kuyrukta komut varsa hemen, yoksa biri gelene kadar (en çok
    /// 20 sn) bekler ve hepsini JSON dizisi olarak verir. Aynı anda tek bekleyen geçerlidir:
    /// yenisi gelince eskisi boş döner.
    async fn poll(&self, mut sock: TcpStream) {
        let me = self.poll_gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.wake.notify_waiters();
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            if self.poll_gen.load(Ordering::SeqCst) != me || self.stop.load(Ordering::SeqCst) {
                respond(&mut sock, "200 OK", "application/json", b"[]").await;
                return;
            }
            let batch: Vec<String> = lock(&self.cmds).drain(..).collect();
            if !batch.is_empty() {
                let body = format!("[{}]", batch.join(","));
                if !respond(&mut sock, "200 OK", "application/json", body.as_bytes()).await {
                    // Sayfa bu arada gitmiş: komutlar bir sonraki yoklamaya kalsın.
                    let mut q = lock(&self.cmds);
                    for c in batch.into_iter().rev() {
                        q.push_front(c);
                    }
                }
                return;
            }
            let notified = self.wake.notified();
            tokio::pin!(notified);
            let _ = notified.as_mut().enable();
            let pending = !lock(&self.cmds).is_empty();
            if pending || self.poll_gen.load(Ordering::SeqCst) != me {
                continue;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                respond(&mut sock, "200 OK", "application/json", b"[]").await;
                return;
            }
            tokio::select! {
                _ = &mut notified => {}
                _ = tokio::time::sleep(left) => {}
            }
        }
    }

    fn on_post(&self, v: &Value, tx: &mpsc::UnboundedSender<WebEvent>) {
        let s = |x: &Value| x.as_str().unwrap_or("").to_string();
        let ev = match v["type"].as_str().unwrap_or("") {
            "ready" => {
                let id = s(&v["device_id"]);
                if id.is_empty() {
                    return;
                }
                *lock(&self.device) = Some(id);
                // Sayfa yeniden yüklenmiş olabilir: ilk çalmada pencere yine gösterilsin.
                self.played.store(false, Ordering::SeqCst);
                WebEvent::Ready
            }
            "not_ready" => {
                *lock(&self.device) = None;
                WebEvent::NotReady
            }
            "state" => WebEvent::State(parse_state(&v["state"], v["tick"].as_bool().unwrap_or(false))),
            "error" => WebEvent::Error { kind: s(&v["kind"]), message: s(&v["message"]) },
            "log" => {
                log(format!("çalıcı sayfası: {}", s(&v["msg"])));
                return;
            }
            _ => return,
        };
        let _ = tx.send(ev);
    }
}

// ---------------------------------------------------------------- küçük HTTP sunucusu

struct Request {
    method: String,
    path: String,
    query: String,
    host: String,
    body: Vec<u8>,
}

async fn read_request(sock: &mut TcpStream) -> Option<Request> {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        let n = tokio::time::timeout(Duration::from_secs(10), sock.read(&mut tmp)).await.ok()?.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > 32 * 1024 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_string();
    let target = first.next()?.to_string();
    let (mut host, mut len) = (String::new(), 0usize);
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "host" => host = v.trim().to_string(),
                "content-length" => len = v.trim().parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    if len > 1 << 20 {
        return None;
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = tokio::time::timeout(Duration::from_secs(10), sock.read(&mut tmp)).await.ok()?.ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(len);
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target, String::new()),
    };
    Some(Request { method, path, query, host, body })
}

/// Yanıtı yazar ve bağlantıyı kapatır; yazılabildiyse `true`.
async fn respond(sock: &mut TcpStream, status: &str, ctype: &str, body: &[u8]) -> bool {
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\ncache-control: no-store\r\n\
         referrer-policy: strict-origin\r\nx-content-type-options: nosniff\r\nconnection: close\r\n\r\n",
        body.len()
    );
    let ok = sock.write_all(head.as_bytes()).await.is_ok() && sock.write_all(body).await.is_ok();
    let _ = sock.shutdown().await;
    ok
}

fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (dec(k) == key).then(|| dec(v))
    })
}

/// Sabit sürede karşılaştırma (gizli değer zamanlamadan tahmin edilemesin).
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// ---------------------------------------------------------------- Edge

fn find_edge() -> Option<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .iter()
        .filter_map(|v| std::env::var_os(v))
        .map(|base| PathBuf::from(base).join(r"Microsoft\Edge\Application\msedge.exe"))
        .find(|p| p.is_file())
}

/// Edge'in bu uygulamaya ayrılmış profili (kullanıcının kendi Edge profili değil).
fn profile_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("spotify-rs").join("edge"))
        .unwrap_or_else(|| util::config_dir().join("edge"))
}

fn launch_edge(exe: &Path, url: &str) -> Result<Edge> {
    let profile = profile_dir();
    std::fs::create_dir_all(&profile).context("Edge profil klasörü açılamadı")?;
    // Kapatılan özellikler: pencere örtülü sayılmasın; Spotify çerçevesi ayrı süreçte açılmasın
    // ve yedek sayfa süreci tutulmasın (bellek); ses hizmeti ana süreçte çalışsın; gereksiz
    // arka plan hizmetleri. Bileşen güncellemesi açık kalmalı: Widevine onunla gelir.
    let disable = [
        "CalculateNativeWinOcclusion",
        "IsolateOrigins",
        "site-per-process",
        "SpareRendererForSitePerProcess",
        "AudioServiceOutOfProcess",
        "StorageServiceOutOfProcess",
        "Translate",
        "MediaRouter",
        "OptimizationHints",
        "AutofillServerCommunication",
    ];
    let mut cmd = std::process::Command::new(exe);
    cmd.arg(format!("--user-data-dir={}", profile.display())).arg(format!("--app={url}")).args([
        "--window-position=-32000,-32000",
        "--window-size=480,360",
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-extensions",
        "--disable-sync",
        "--disable-breakpad",
        // Pencere görünmez: GPU sürücüsünün ~80 MB'lık belleğine gerek yok (ses için GPU kullanılmaz).
        "--disable-gpu",
        "--hide-crash-restore-bubble",
        "--autoplay-policy=no-user-gesture-required",
        "--disable-background-timer-throttling",
        "--disable-renderer-backgrounding",
        "--disable-backgrounding-occluded-windows",
        "--disable-site-isolation-trials",
        "--no-pings",
        "--disable-default-apps",
        "--disable-domain-reliability",
        "--disable-client-side-phishing-detection",
        "--enable-features=NetworkServiceInProcess,NetworkServiceInProcess2",
    ]);
    cmd.arg(format!("--disable-features={}", disable.join(",")));
    // Deneme kancası: ek Edge bayrakları (ör. ölçüm için). Aynı bayrak yeniden verilirse sonuncusu geçer.
    if let Some(extra) = std::env::var_os("SPOTIFY_RS_EDGE_FLAGS") {
        cmd.args(extra.to_string_lossy().split_whitespace());
    }
    let child = cmd.spawn().context("Microsoft Edge başlatılamadı")?;
    #[cfg(windows)]
    let job = win::Job::kill_on_close(&child);
    #[cfg(windows)]
    if job.is_none() {
        log("Edge iş nesnesine bağlanamadı; uygulama çökerse Edge açık kalabilir");
    }
    Ok(Edge {
        child,
        #[cfg(windows)]
        _job: job,
    })
}

/// Edge'in pencerelerini görünmez yapar: ekran dışına alınır, tamamen saydam ve tıklanamaz
/// yapılır, görev çubuğundan ve Alt+Tab'dan çıkarılır; `hidden` açıksa ayrıca gizlenir.
/// (Chromium, gizli ve hiç ses çalmamış bir sayfada ses yüklemeyi erteler; bu yüzden ilk
/// çalmaya kadar pencere görünmez biçimde gösterilmiş kalır, bkz. `WebPlayer::before_play`.)
/// İlk saniyelerde sık, sonra seyrek bakar (Edge pencereyi geri getirirse diye).
#[cfg(windows)]
fn hide_loop(pid: u32, title: String, stop: Arc<AtomicBool>, seen: Arc<Mutex<Vec<isize>>>, hidden: Arc<AtomicBool>) {
    let start = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        for (h, wpid, text) in win::visible_windows() {
            if wpid == pid || text.starts_with(&title) {
                win::conceal(h);
                if hidden.load(Ordering::SeqCst) {
                    win::set_shown(h, false);
                }
                let mut s = lock(&seen);
                if !s.contains(&h) {
                    s.push(h);
                    log("Edge penceresi görünmez yapıldı");
                }
            }
        }
        let wait = if start.elapsed() < Duration::from_secs(10) { 25 } else { 1000 };
        std::thread::sleep(Duration::from_millis(wait));
    }
}

#[cfg(not(windows))]
fn hide_loop(_pid: u32, _title: String, _stop: Arc<AtomicBool>, _seen: Arc<Mutex<Vec<isize>>>, _hidden: Arc<AtomicBool>) {}

/// Gereken birkaç Win32 işlevi (ek bağımlılık olmadan).
#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    type Handle = *mut c_void;
    type Hwnd = *mut c_void;

    const SW_HIDE: i32 = 0;
    const SW_SHOWNOACTIVATE: i32 = 4;
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TRANSPARENT: isize = 0x0000_0020;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    const WS_EX_APPWINDOW: isize = 0x0004_0000;
    const WS_EX_LAYERED: isize = 0x0008_0000;
    const WS_EX_NOACTIVATE: isize = 0x0800_0000;
    const LWA_ALPHA: u32 = 0x2;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    /// Ekran dışı konum (Windows'un küçültülmüş pencereler için kullandığı köşe).
    const AWAY: i32 = -32000;
    const WM_CLOSE: u32 = 0x0010;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;

    #[repr(C)]
    #[derive(Default)]
    struct BasicLimit {
        per_process_user_time: i64,
        per_job_user_time: i64,
        limit_flags: u32,
        min_working_set: usize,
        max_working_set: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimit {
        basic: BasicLimit,
        io_counters: [u64; 6],
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attrs: *const c_void, name: *const u16) -> Handle;
        fn SetInformationJobObject(job: Handle, class: i32, info: *const c_void, len: u32) -> i32;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn CloseHandle(h: Handle) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumWindows(cb: unsafe extern "system" fn(Hwnd, isize) -> i32, lparam: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
        fn GetWindowTextW(hwnd: Hwnd, buf: *mut u16, max: i32) -> i32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        fn ShowWindowAsync(hwnd: Hwnd, cmd: i32) -> i32;
        fn PostMessageW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> i32;
        fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
        fn SetLayeredWindowAttributes(hwnd: Hwnd, key: u32, alpha: u8, flags: u32) -> i32;
        fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
        fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    }

    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    /// Kapanınca içindeki bütün süreçleri sonlandıran iş nesnesi.
    pub struct Job(Handle);

    // Tutamaç yalnız kapatılırken kullanılır.
    unsafe impl Send for Job {}

    impl Job {
        pub fn kill_on_close(child: &std::process::Child) -> Option<Job> {
            use std::os::windows::io::AsRawHandle;
            // SAFETY: tutamaçlar geçerli; bilgi yapısı Win32 düzeniyle aynı (repr(C)).
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return None;
                }
                let job = Job(h);
                let mut info = ExtendedLimit::default();
                info.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let set = SetInformationJobObject(
                    h,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                    &info as *const ExtendedLimit as *const c_void,
                    std::mem::size_of::<ExtendedLimit>() as u32,
                );
                (set != 0 && AssignProcessToJobObject(h, child.as_raw_handle() as Handle) != 0).then_some(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: tutamaç bu yapıya ait ve yalnız burada kapatılıyor.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    unsafe extern "system" fn collect(h: Hwnd, lp: isize) -> i32 {
        // SAFETY: `lp`, `visible_windows`'taki yerel Vec'in adresi; EnumWindows boyunca yaşıyor.
        unsafe { (*(lp as *mut Vec<Hwnd>)).push(h) };
        1
    }

    /// Görünür üst düzey pencereler: (tutamaç, süreç kimliği, başlık).
    pub fn visible_windows() -> Vec<(isize, u32, String)> {
        let mut all: Vec<Hwnd> = Vec::new();
        let mut out = Vec::new();
        // SAFETY: geri çağırma yalnız `all`'a ekler; tutamaçlar yalnız okunur.
        unsafe {
            EnumWindows(collect, &mut all as *mut Vec<Hwnd> as isize);
            for h in all {
                if IsWindowVisible(h) == 0 {
                    continue;
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(h, &mut pid);
                let mut buf = [0u16; 256];
                let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
                out.push((h as isize, pid, String::from_utf16_lossy(&buf[..n])));
            }
        }
        out
    }

    /// Pencereyi gösterilmiş bırakıp görünmez yapar: görev çubuğu ve Alt+Tab dışı (araç
    /// penceresi), etkinleşmez, tamamen saydam, tıklamalar içinden geçer, ekranın dışında.
    /// Her şey yerindeyse bir şey yapmaz.
    pub fn conceal(h: isize) {
        let h = h as Hwnd;
        // SAFETY: geçersiz bir tutamaçta bu işlevler yalnız hata döndürür; Rect, Win32 RECT düzeninde.
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let want = (ex | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT) & !WS_EX_APPWINDOW;
            if ex != want {
                let taskbar = ex & WS_EX_TOOLWINDOW == 0 || ex & WS_EX_APPWINDOW != 0;
                if taskbar {
                    // Görev çubuğu düğmesi ancak pencere yeniden gösterilince kalkar.
                    ShowWindow(h, SW_HIDE);
                }
                SetWindowLongPtrW(h, GWL_EXSTYLE, want);
                SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
                if taskbar {
                    ShowWindow(h, SW_SHOWNOACTIVATE);
                }
            }
            let mut r = Rect::default();
            if GetWindowRect(h, &mut r) != 0 && (r.left > AWAY / 2 || r.top > AWAY / 2) {
                SetWindowPos(h, std::ptr::null_mut(), AWAY, AWAY, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
    }

    /// Pencereyi gizler ya da etkinleştirmeden gösterir; Edge'in yanıt vermesini beklemez.
    pub fn set_shown(h: isize, shown: bool) {
        // SAFETY: geçersiz bir tutamaçta ShowWindowAsync yalnız hata döndürür.
        unsafe {
            ShowWindowAsync(h as Hwnd, if shown { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }

    pub fn close(h: isize) {
        // SAFETY: geçersiz bir tutamaçta PostMessageW yalnız hata döndürür.
        unsafe {
            PostMessageW(h as Hwnd, WM_CLOSE, 0, 0);
        }
    }
}
