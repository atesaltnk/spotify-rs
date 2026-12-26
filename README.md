![spotify-rs — RUST   /   WINDOWS DESKTOP CLIENT — 5cf795](.github/readme-cover.png)

# spotify-rs

A full Spotify desktop client for Windows, written from scratch in Rust and [Slint](https://slint.dev).

[Download](https://github.com/atesaltnk/spotify-rs/releases/latest) ·
[Features](#features) · [Getting started](#getting-started) · [How it works](#how-it-works) ·
[Building](#building-from-source)

![Home page with the library on the left and the playing song on the right](.github/screenshots/home.png)

## About

I obviously know that there is already a spotify client for windows. But it's super slow and I'm not even going to talk about how much CPU and RAM useage it has.
spotify-rs rebuilds the Spotify desktop experience as a native application: the home page, library,
search, playlists, artists, podcasts, lyrics, queue and Connect devices, in a layout that follows
Spotify's own. The interface is drawn by Slint and compiled into the program, not loaded as a web page.

Spotify's public Web API covers only part of what its desktop app shows. The recommendation rows on the
home page, radios, lyrics and the songs of playlists made by Spotify are all missing from it. Much of
this project is the work of closing that gap: the app combines several sources, and puts together
itself what none of them offers.

| | |
|---|---|
| **Platform** | Windows, with Microsoft Edge installed (used for audio) |
| **Account** | Spotify Premium, and your own free Spotify developer app |
| **Interface language** | English and Turkish. The first start follows the language of Windows; you can change it in Settings or on the sign-in screen |
| **Built with** | Rust 2024, Slint, Tokio, reqwest, librespot |
| **Size** | about 23,000 lines of Rust and Slint, including the setup wizard |
| **Delivery** | setup wizard without administrator rights, updates from inside the app |

> Spotify is a trademark of Spotify AB. This project is not affiliated with or endorsed by Spotify.

## Screenshots

| Playlist | Artist |
|---|---|
| ![Playlist page](.github/screenshots/playlist.png) | ![Artist page](.github/screenshots/artist.png) |
| **Browse** | **Full screen** |
| ![Browse page](.github/screenshots/browse.png) | ![Full screen player](.github/screenshots/full-screen.png) |

The pictures show the app's built-in demo data. All names and covers in them are made up.

## Features

- **Home**: the rows you know from Spotify: shortcuts, a new release of an artist you follow,
  recommended stations, mixes, recently played on any device, popular radios of your country, "for fans
  of", "made for you", "This Is" lists, and tabs for music and podcasts. The page is put
  together anew through the day and follows what you played lately. Daily mixes and similar lists that
  Spotify makes for your account are shown when they are in your library or were played lately; otherwise
  the app makes its own from what you listen to.
- **Your Library**: playlists, albums, artists and podcasts as a list, compact list, grid or compact
  grid; sorted by recent, date added, name or creator; pinned items stay on top.
- **Playlists**: search and sort inside the list, compact rows, select several songs with Ctrl or Shift,
  edit, make public or private, and recommended songs below your own playlists.
- **Search and Browse**: songs, artists, albums, playlists, podcasts and episodes; recent searches; 52
  categories with genre and mood pages.
- **Artists**: popular songs, discography tabs, related artists, "appears on" and the biography.
- **Podcasts**: show pages, episodes, saving and following.
- **What's new** and **Recently played** pages, and a profile page with your top songs and artists for
  the last four weeks, six months or year.
- **Player**: queue with "play next", autoplay, song/artist/album/playlist radio, time-synced lyrics,
  song credits, sleep timer, Spotify Connect devices, full screen view (F11) and a mini player that
  stays on top (Alt+Shift+M).
- **Settings**: language, start with Windows, compact library, autoplay. Press Ctrl+/ for all keyboard shortcuts.

### Keyboard shortcuts

| Playback | | Navigation | |
|---|---|---|---|
| Play / pause | `Space` | Search | `Ctrl+K` |
| Next / previous | `Ctrl+→` / `Ctrl+←` | Find in list | `Ctrl+F` |
| Volume | `Ctrl+↑` / `Ctrl+↓` | Back / forward | `Alt+←` / `Alt+→` |
| Mute | `M` | Home | `Alt+Shift+H` |
| Shuffle / repeat | `Ctrl+S` / `Ctrl+R` | Queue | `Alt+Shift+Q` |
| Like | `Alt+Shift+B` | Full screen | `F11` |
| New playlist | `Ctrl+N` | Mini player | `Alt+Shift+M` |

### What is not included

Not possible through Spotify's official interfaces, so not included: downloads for offline listening,
equalizer and crossfade, videos and Canvas, friend activity, Jam and Blend, play counts.

## Getting started

1. Download `spotify-rs-setup.exe` from the
   [latest release](https://github.com/atesaltnk/spotify-rs/releases/latest) and run it. It installs to
   `%LOCALAPPDATA%\Programs\spotify-rs` and adds a Start menu shortcut and, if you choose, a desktop
   shortcut.
2. Create an app in the [Spotify developer dashboard](https://developer.spotify.com/dashboard). Add
   `http://127.0.0.1:8898/login` as a Redirect URI and select **Web API** and **Web Playback SDK**.
3. Paste the app's Client ID into the field on the login screen and sign in through your browser. The
   login screen shows these steps too.

Spotify may ask for permission a second time, for the playback session. To use another Client ID later,
use the link for changing it on the login screen.

To uninstall: Settings > Apps > spotify-rs > Uninstall. It asks whether to delete your settings and
sign-in data as well.

## How it works

```text
Slint interface
      │
App core (Rust + Tokio)
      ├── Spotify Web API ......... library, search, playback control
      ├── librespot session ....... playlist contents, radio, lyrics
      └── hidden Edge window ...... audio, through the Web Playback SDK
```

- **Audio** comes from Spotify's official Web Playback SDK, which needs a browser. The app runs it in a
  hidden Edge window with a separate profile, so your own Edge is not touched, and Edge closes whenever
  the app does. If Spotify drops the player's device after a long time, the app connects it again.
- **Data** comes from the Web API first. A librespot session fills in what the API does not give to new
  apps: songs of playlists you do not own, an artist's popular songs, radio, similar songs, lyrics and
  biographies.
- **The home page** is built in two steps. One collects radios, mixes and "This Is" lists in the
  background; the other arranges the page from them at once, following what you played lately and
  holding back what was just shown. This happens at every start and about every 45 minutes while the
  app stays open.

### Privacy and security

- The app has no server of its own and collects no usage data. It talks to Spotify, and to GitHub to
  check for updates.
- Sign-in happens in your browser with OAuth (authorization code with PKCE). The app never sees your
  password, and no client secret is needed.
- Settings, sign-in tokens and the log are kept in `%APPDATA%\spotify-rs`. The tokens are stored there
  unencrypted, so do not share that folder.
- The local player server listens only on `127.0.0.1` and refuses requests without a random secret.

### Updates

Every code change pushed to `main` is built by [GitHub Actions](.github/workflows/release.yml) and
published as release `build-<n>`. The installed app checks for a newer build at startup and every half
hour, and shows an "Update available" button in the top bar. Clicking it downloads the
setup file, verifies its size and SHA-256, and reopens the app on the new version.

## Building from source

You need Windows and a current stable [Rust toolchain](https://rustup.rs).

```powershell
cargo build --release                       # app: target\release\spotify-rs.exe
cargo build --release -p spotify-rs-setup   # setup wizard, embeds the app built above
cargo test                                  # unit tests
```

Local builds do not check for updates; the build number comes from the `SPOTIFY_RS_BUILD` environment
variable.

### Project layout

| Path | Contents |
|---|---|
| `src/main.rs` | app state, page loading, playback and the link to the interface |
| `src/home.rs` | the home page: collecting and arranging its rows |
| `src/features.rs` | queue, autoplay, menus, lyrics, sleep timer, Connect devices, playlist editing |
| `src/extras.rs` | browse, podcasts, profile, library order, full screen and the mini player |
| `src/api.rs`, `src/oauth.rs` | Web API client and sign-in |
| `src/meta.rs`, `src/spot.rs` | data read through librespot |
| `src/web.rs`, `src/player.html` | the hidden browser player and its local server |
| `src/player.rs` | librespot session and the optional librespot audio engine |
| `src/update.rs`, `src/setupkit.rs`, `src/uninstall.rs` | updates, install and uninstall |
| `src/lang.rs`, `lang/` | interface language: Turkish texts sit in the code, English ones next to them or in the `.po` files |
| `src/debug.rs`, `src/demo.rs` | test hook for scripted screenshots, with made-up data |
| `ui/` | Slint interface, icons and the Figtree font |
| `installer/` | setup wizard (`spotify-rs-setup`) |
| `assets/` | app icon, generated by `make_icon.py` |

## Credits

[Slint](https://slint.dev) for the interface, [librespot](https://github.com/librespot-org/librespot)
for the Spotify session, and [Figtree](https://github.com/erikdkennedy/figtree) for the typeface
([SIL Open Font License](ui/fonts/OFL.txt)).
