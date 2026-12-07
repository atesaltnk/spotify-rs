# spotify-rs

Rust ve [Slint](https://slint.dev) ile yazılmış, hızlı ve hafif bir Spotify masaüstü istemcisi (Windows).
Arayüz Spotify'ın masaüstü düzenini izler; ses, Spotify'ın resmî Web Playback SDK'sıyla görünmez bir
Edge penceresinde çalar, çalma Spotify Web API'siyle yönetilir.

> Spotify, Spotify AB'nin ticari markasıdır. Bu proje Spotify ile ilişkili değildir ve Spotify
> tarafından desteklenmez. Çalmak için Spotify Premium hesabı gerekir.

## Kurulum

[Sürümler](https://github.com/atesaltnk/spotify-rs/releases/latest) sayfasından
`spotify-rs-setup.exe`'yi indirip çalıştır. Kurulum yönetici izni istemez; uygulama
`%LOCALAPPDATA%\Programs\spotify-rs`'e kurulur, Başlat menüsüne ve (istersen) masaüstüne kısayol
eklenir. Kaldırmak için: Ayarlar > Uygulamalar > spotify-rs > Kaldır.

İlk açılışta giriş ekranı, kendi Spotify geliştirici uygulamanı nasıl oluşturacağını adım adım
gösterir: [geliştirici panelinde](https://developer.spotify.com/dashboard) bir uygulama aç, Redirect URI
olarak `http://127.0.0.1:8898/login` ekle, Web API ve Web Playback SDK'yı seç, Client ID'yi ekrandaki
alana yapıştır. Client ID `%APPDATA%\spotify-rs\config.json`'a kaydedilir; giriş bilgileri yalnız bu
bilgisayarda kalır. Giriş ekranındaki "Client ID'yi değiştir" ile sonradan değiştirilebilir.

## Güncellemeler

`main` dalına her push'ta GitHub Actions (`.github/workflows/release.yml`) uygulamayı ve kurulum
sihirbazını derleyip `build-<n>` adıyla yayınlar. Kurulu uygulama açılışta ve yarım saatte bir
`latest.json`'a bakar; yeni sürüm varsa üst çubukta, profil resminin solunda **Güncelleme var**
düğmesi çıkar. Basınca kurulum dosyası indirilir, SHA-256'sı doğrulanır, uygulama kapanıp yeni
sürümle yeniden açılır.

## Derleme

```powershell
cargo build --release                       # uygulama: target\release\spotify-rs.exe
cargo build --release -p spotify-rs-setup   # sihirbaz (uygulamayı içine gömer): target\release\spotify-rs-setup.exe
```

Yerel derlemeler güncelleme denetlemez; derleme numarasını `SPOTIFY_RS_BUILD` ortam değişkeni verir.

| Klasör | İçerik |
|---|---|
| `src/` | uygulama (`main.rs`, `web.rs` çalıcı, `api.rs` Web API, `update.rs`, `uninstall.rs`, `setupkit.rs`) |
| `ui/` | Slint arayüzü, simgeler, Figtree yazı tipi (SIL OFL, `ui/fonts/OFL.txt`) |
| `installer/` | kurulum sihirbazı (`spotify-rs-setup`) |
| `assets/` | logo (`make_icon.py` üretir) |
