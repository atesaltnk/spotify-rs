![spotify-rs — RUST   /   WINDOWS DESKTOP CLIENT — 5cf795](.github/readme-cover.png)

# spotify-rs

**Tired of Spotify Desktop App weighing down your PC while you just want some music for a game or for work?** So was
I. **The exact same app, now much lighter and faster.** spotify-rs is a full Spotify desktop client for Windows, written from scratch in Rust and
[Slint](https://slint.dev) to be **super fast and responsive**: its home page is ready in about 3 seconds instead
of 8, and with a song playing in an open window it uses less than half the CPU of the official app
([measured](#benchmarks)).

[Download](https://github.com/atesaltnk/spotify-rs/releases/latest) ·
[Benchmarks](#benchmarks) · [Features](#features) · [Getting started](#getting-started) · [How it works](#how-it-works) ·
[Building](#building-from-source)

![Home page with the library on the left and the playing song on the right](.github/screenshots/home.png)

## About

I obviously know that there is already a spotify client for windows, yet it's super slow and I'm not even going to talk about how much CPU and RAM usage it has.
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

## Benchmarks

The official Spotify app and spotify-rs on the same PC, with the same account, one at a time. The hidden Edge that spotify-rs uses for audio is **included** in all of its numbers.

| Opening the app | Official Spotify | spotify-rs |
|---|--:|--:|
| Window on screen | 2.3 s | **0.9 s** |
| Home page drawn | 8.1 s | **3.1 s** |
| Processor time used until then | 16.8 s | **4.8 s** |
| Size on disk | 460 MB | **40 MB** ¹ |

| While running | Official Spotify | spotify-rs |
|---|--:|--:|
| **CPU**: idle, window open | 0.4 % (peak 7 %) | **0.3 %** (peak 10 %) |
| **CPU**: playing, window open | 4.0 % (peak **28 %**) | **1.7 %** (peak **3.5 %**) |
| **CPU**: playing, minimized | 1.0 % (peak **25 %**) | 1.2 % (peak **3.5 %**) |
| **Memory**: idle / playing / minimized | 424 / 427 / 419 MB | **283 / 297 / 300 MB** |
| **GPU**: playing, window open / minimized | **0 %** ² | 2.6 % / 0.1 % |
| **GPU memory**: playing, window open / minimized | **0 MB** ² | 73 / 32 MB |
| **File and pipe I/O**: idle / playing / minimized | 180 / 2,763 / 717 KB/s | **6 / 105 / 95 KB/s** |

¹ The program itself. It uses the Microsoft Edge that comes with Windows.<br>
² On this PC the official app drew its window with the CPU and did not use the GPU.

<details>
<summary><b>Proof: output of the measuring scripts, and how to repeat it</b></summary>

| Official Spotify | spotify-rs |
|---|---|
| ![Results of the official app, round 1](benchmarks/results/official-round-1.png) | ![Results of spotify-rs, round 1](benchmarks/results/spotify-rs-round-1.png) |
| ![Results of the official app, round 2](benchmarks/results/official-round-2.png) | ![Results of spotify-rs, round 2](benchmarks/results/spotify-rs-round-2.png) |

- **Setup**: Core i5-6402P (4 cores), 32 GB RAM, GeForce GTX 1050 Ti, 1920×1080, Windows 10; Spotify
  1.314.3042 from the Microsoft Store, Edge 159; 26 December 2026.
- **Opening**: median of 6 starts. The app had run before, so these are not first starts after a reboot. The
  very first start of spotify-rs took longer (window 4.7 s, page 7.4 s) and is part of the median.
- **Running**: average of 2 rounds of 45 seconds, one sample per second, with
  the window maximized or minimized. CPU is a share of the whole
  processor, memory is the private working set; both are what Task Manager shows.
- **Limits**: one PC and one account. Other hardware will give other numbers.

The scripts and every sample are in [`benchmarks/`](benchmarks). To measure your own PC, start the app and
run:

```powershell
.\benchmarks\benchmark.ps1 -Process Spotify -Label "playing"
.\benchmarks\benchmark.ps1 -Process spotify-rs -Label "playing"
```

</details>

### Task Manager snapshots during playback

Both apps were playing Drake’s *Champagne Poetry* with the window open. Windows Task Manager showed the following values in each app’s row.

| | Official Spotify | spotify-rs |
|---|--:|--:|
| Playback position | 0:10 | 1:14 |
| CPU | 18.9 % | 0.3 % |
| Memory | 588.7 MB | 130.7 MB |

These are single readings at different points in the track. The benchmark averages above also count the hidden Edge process used for playback, which isn’t shown in the spotify-rs row.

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
- **Artists**: popular songs, discography tabs, related artists, "appears on", monthly listeners, and an
  "About" card that opens the full biography with pictures, followers and links.
- **Now playing panel**: a lyrics preview that follows the song, the artist's music videos (they open in
  the browser), the artist with monthly listeners and a follow button, the people behind the song, and
  what comes next. The panel can be made wider or narrower, or closed to a narrow strip.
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
  apps: songs of playlists you do not own, an artist's popular songs, radio, similar songs, lyrics,
  credits and artist pictures. Monthly listeners and music videos are read from the artist's public page.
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
| `src/about.rs` | cards of the "Now playing" panel: artist, music videos, credits |
| `src/extras.rs` | browse, podcasts, profile, library order, full screen and the mini player |
| `src/api.rs`, `src/oauth.rs` | Web API client and sign-in |
| `src/meta.rs`, `src/spot.rs` | data read through librespot |
| `src/web.rs`, `src/player.html` | the hidden browser player and its local server |
| `src/player.rs` | librespot session and the optional librespot audio engine |
| `src/pace.rs`, `src/covers.rs` | frames in step with the screen, and covers prepared so that scrolling stays smooth |
| `src/update.rs`, `src/setupkit.rs`, `src/uninstall.rs` | updates, install and uninstall |
| `src/lang.rs`, `lang/` | interface language: Turkish texts sit in the code, English ones next to them or in the `.po` files |
| `src/debug.rs`, `src/demo.rs` | test hook for scripted screenshots, with made-up data |
| `ui/` | Slint interface, icons and the Figtree font |
| `installer/` | setup wizard (`spotify-rs-setup`) |
| `benchmarks/` | scripts that compare the app with the official one, and their results |
| `assets/` | app icon, generated by `make_icon.py` |

## Credits

[Slint](https://slint.dev) for the interface, [librespot](https://github.com/librespot-org/librespot)
for the Spotify session, and [Figtree](https://github.com/erikdkennedy/figtree) for the typeface
([SIL Open Font License](ui/fonts/OFL.txt)).
