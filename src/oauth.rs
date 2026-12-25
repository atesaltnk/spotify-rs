// Spotify sign-in: authorization code flow with PKCE. The browser returns to a small listener
// on 127.0.0.1; the wait can be cancelled (librespot-oauth's can't).

use anyhow::{Context, Result, bail};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

use crate::lang;
use crate::util::{dec, enc, now_secs};

#[derive(Clone, Debug)]
pub struct Token {
    pub access: String,
    pub refresh: String,
    pub expires_at: i64,
    pub scopes: Vec<String>,
}

pub struct Pending {
    pub url: String,
    pub port: u16,
    verifier: String,
    state: String,
    client_id: String,
    redirect: String,
}

pub fn random_string(n: usize) -> String {
    const CH: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    let mut buf = vec![0u8; n];
    if getrandom::fill(&mut buf).is_err() {
        use std::hash::{BuildHasher, Hasher};
        for (i, b) in buf.iter_mut().enumerate() {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_usize(i);
            *b = h.finish() as u8;
        }
    }
    buf.iter().map(|b| CH[(*b as usize) % CH.len()] as char).collect()
}

pub fn begin(client_id: &str, redirect: &str, scopes: &[&str]) -> Pending {
    let verifier = random_string(64);
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_string(16);
    let url = format!(
        "https://accounts.spotify.com/authorize?client_id={}&response_type=code&redirect_uri={}&code_challenge_method=S256&code_challenge={}&state={}&scope={}",
        enc(client_id),
        enc(redirect),
        challenge,
        enc(&state),
        enc(&scopes.join(" "))
    );
    let port = redirect
        .rsplit(':')
        .next()
        .and_then(|p| p.split('/').next())
        .and_then(|p| p.parse().ok())
        .unwrap_or(8898);
    Pending { url, port, verifier, state, client_id: client_id.to_string(), redirect: redirect.to_string() }
}

pub async fn listen(port: u16) -> Result<TcpListener> {
    let mut last = None;
    for _ in 0..10 {
        match TcpListener::bind(("127.0.0.1", port)).await {
            Ok(l) => return Ok(l),
            Err(e) => last = Some(e),
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    Err(last.unwrap()).with_context(|| {
        tr!("{port} numaralı port başka bir program tarafından kullanılıyor", "port {port} is used by another program")
    })
}

fn page(title: &str, text: &str) -> String {
    format!(
        "<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\"><title>{title}</title></head>\
         <body style=\"margin:0;height:100vh;display:flex;align-items:center;justify-content:center;\
         background:#121212;color:#fff;font-family:Segoe UI,Lato,sans-serif\"><div style=\"text-align:center\">\
         <div style=\"width:64px;height:64px;border-radius:50%;background:#1ed760;margin:0 auto 24px;\
         display:flex;align-items:center;justify-content:center;color:#000;font-size:34px\">&#10003;</div>\
         <h1 style=\"font-size:28px;margin:0 0 8px\">{title}</h1><p style=\"color:#b3b3b3;margin:0\">{text}</p>\
         </div></body></html>",
        lang::code()
    )
}

async fn respond(sock: &mut TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = sock.write_all(resp.as_bytes()).await;
    let _ = sock.shutdown().await;
}

fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (dec(k) == key).then(|| dec(v))
    })
}

/// Waits for the browser to come back and returns the authorization code.
pub async fn wait_code(listener: &TcpListener, p: &Pending) -> Result<String> {
    loop {
        let (mut sock, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let mut n = 0;
        let read = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let k = sock.read(&mut buf[n..]).await?;
                if k == 0 {
                    break;
                }
                n += k;
                if n == buf.len() || buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Ok::<_, std::io::Error>(())
        })
        .await;
        if !matches!(read, Ok(Ok(()))) {
            continue;
        }
        let req = String::from_utf8_lossy(&buf[..n]).to_string();
        let target = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("").to_string();
        let (route, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
        if route != "/login" {
            respond(&mut sock, "404 Not Found", "").await;
            continue;
        }
        // State first: a callback from an old tab (or from someone else) must not break this attempt.
        if query_param(query, "state").as_deref() != Some(p.state.as_str()) {
            respond(
                &mut sock,
                "400 Bad Request",
                &page(
                    lang::t("Geçersiz istek", "Invalid request"),
                    lang::t("Bu bağlantı eski bir giriş denemesine ait.", "This link belongs to an earlier login attempt."),
                ),
            )
            .await;
            continue;
        }
        if let Some(err) = query_param(query, "error") {
            respond(
                &mut sock,
                "200 OK",
                &page(
                    lang::t("Giriş iptal edildi", "Login cancelled"),
                    lang::t("spotify-rs'e dönüp yeniden deneyebilirsin.", "You can go back to spotify-rs and try again."),
                ),
            )
            .await;
            bail!(tr!("Spotify girişi onaylanmadı ({err})", "the Spotify login wasn't approved ({err})"));
        }
        if let Some(code) = query_param(query, "code") {
            respond(
                &mut sock,
                "200 OK",
                &page(
                    lang::t("Giriş tamamlandı", "You're logged in"),
                    lang::t("Bu sekmeyi kapatıp spotify-rs'e dönebilirsin.", "You can close this tab and go back to spotify-rs."),
                ),
            )
            .await;
            return Ok(code);
        }
        respond(&mut sock, "400 Bad Request", "").await;
    }
}

pub async fn exchange(http: &reqwest::Client, p: &Pending, code: &str) -> Result<Token> {
    let body = format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={}",
        enc(code),
        enc(&p.redirect),
        enc(&p.client_id),
        enc(&p.verifier)
    );
    token_request(http, body).await
}

pub async fn refresh(http: &reqwest::Client, client_id: &str, refresh_token: &str) -> Result<Token> {
    let body = format!("grant_type=refresh_token&refresh_token={}&client_id={}", enc(refresh_token), enc(client_id));
    let mut t = token_request(http, body).await?;
    if t.refresh.is_empty() {
        t.refresh = refresh_token.to_string();
    }
    Ok(t)
}

#[derive(Debug)]
pub struct TokenError {
    pub status: u16,
    pub code: String,
    pub desc: String,
}

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let why = if self.desc.is_empty() { &self.code } else { &self.desc };
        f.write_str(&tr!("Spotify anahtar vermedi ({}): {why}", "Spotify gave no key ({}): {why}", self.status))
    }
}

impl std::error::Error for TokenError {}

async fn token_request(http: &reqwest::Client, body: String) -> Result<Token> {
    let resp = http
        .post("https://accounts.spotify.com/api/token")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .context(lang::t("Spotify'a bağlanılamadı", "couldn't connect to Spotify"))?;
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(TokenError {
            status,
            code: v["error"].as_str().unwrap_or("").to_string(),
            desc: v["error_description"].as_str().unwrap_or("").to_string(),
        }
        .into());
    }
    Ok(Token {
        access: v["access_token"]
            .as_str()
            .context(lang::t("yanıtta access_token yok", "there is no access_token in the answer"))?
            .to_string(),
        refresh: v["refresh_token"].as_str().unwrap_or("").to_string(),
        expires_at: now_secs() + v["expires_in"].as_i64().unwrap_or(3600),
        scopes: v["scope"].as_str().unwrap_or("").split_whitespace().map(String::from).collect(),
    })
}
