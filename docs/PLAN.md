# Freya – architecture plan (revision 2)

A cross-platform (macOS, Windows, Linux) music player written in Rust, with its own skin format. Readability and efficiency come first: everything is drawn at the screen's physical resolution and stays crisp at any size.

## Why revision 2

Milestones M0–M5 built a Winamp 2.x clone: an audio engine, Winamp `.wsz` skins, a playlist editor and an equalizer. It worked, but Winamp skins are BMP pixel art drawn for CRT screens around the year 2000. A play button is 23×18 pixels and a letter is 5×6 pixels. On a modern HiDPI screen they can at best be enlarged in whole steps. They can never be sharper or more detailed than they were drawn, and text in them never becomes readable modern text. Readability is the most important requirement, so we pivot:

- **No Winamp skins.** The `.wsz` code is removed. It remains in git history (up to commit `c7de778`).
- **One window with a modern layout** instead of Winamp's separate docked windows. This is simpler on every platform and avoids Wayland's ban on positioning windows.
- **Our own skin format** where a skin controls both layout and style, with vector graphics and real fonts.

## Decisions

| Area | Decision |
|---|---|
| Platforms | macOS, Windows, Linux |
| UI toolkit | **Slint**: declarative UI, crisp text, HiDPI, built-in text input, scrolling and accessibility |
| Skins | `.slint` files loaded at runtime with `slint-interpreter`. A skin controls the whole layout and style |
| Skin package | A folder or `.ampskin` (zip) containing `skin.slint`, plus SVG icons and any fonts |
| Built-in skin | `freya`: our own design, embedded in the binary, loaded through the same interpreter as other skins |
| Layout | One window with panels (now playing, playlist, equalizer, later library) |
| Formats | MP3, FLAC, WAV, OGG Vorbis, Opus, AAC/M4A, ALAC, HTTP streams (unchanged) |
| Licence | Slint's royalty-free licence, which requires crediting Slint, e.g. in the About box. Freya's own code stays MIT OR Apache-2.0 |

### Why Slint

| | Slint | iced | Own renderer (tiny-skia + cosmic-text) |
|---|---|---|---|
| Skin decides the layout | Yes, `.slint` loaded at runtime | No, themes only (colors, fonts, sizes) | Yes |
| Text input, IME, scrolling, accessibility | Built in | Built in | Must be built ourselves |
| Rendering | GPU (FemtoVG/Skia) or software with partial redraw | wgpu or tiny-skia | CPU, our own optimizations |
| Licence | GPL-3 / royalty-free with attribution / commercial | MIT | Ours |

Slint is the only option where a skin can truly redefine the player without us building and maintaining a UI toolkit.

## What we keep and what goes

| Kept as is | Removed |
|---|---|
| `freya-audio`: decoding, resampling, gapless playback, EQ, output | `ampwin-skin`: `.wsz` loading, sprite tables |
| `freya-library`: playlist model, M3U/PLS, tags, EQ presets and `.eqf` | `ampwin-ui`: pixel canvas, winit/softbuffer windows, Winamp window layouts |
| Terminal player (`freya play`) | `tools/skingen`: the BMP skin generator |
| Settings and playlist persistence (adapted) | The multi-window and docking logic |

## Architecture

```
freya/
├── crates/
│   ├── freya-audio/      # unchanged (+ visualization tap in a later milestone)
│   ├── freya-library/    # unchanged (+ SQLite media library later)
│   └── freya-skin/       # NEW: skin loading (folder/.freyaskin), skin API, binding to the app
├── freya/                # binary: Slint event loop, app state, settings, CLI
└── skins/freya/          # the built-in skin: skin.slint + SVG icons
```

### Skin API

The contract between the app and skins is a set of Slint **globals** defined in `api.slint`, which every skin imports:

```slint
export global Player {
    in property <string> title;
    in property <string> artist;
    in property <duration> position;
    in property <duration> length;
    in property <PlaybackState> state;
    in-out property <float> volume;
    callback play(); callback pause(); callback stop();
    callback next(); callback previous();
    callback seek(float);           // 0.0 to 1.0
}
export global Playlist { in property <[TrackRow]> rows; callback play-row(int); /* ... */ }
export global Equalizer { /* bands, preamp, presets */ }
export global Spectrum  { in property <[float]> bars; } // later
```

- The app writes state into the globals and reacts to callbacks. A skin is pure presentation and has no access to files or the network.
- The API carries a version number. Skins declare which version they target, and the app reports a clear error for incompatible skins.
- Skins can be loaded and switched at runtime. For skin authors there is a reload-on-save mode.

### Thread model

The audio side is unchanged: decoder thread, then a lock-free ring buffer, then the audio callback. The UI runs on Slint's event loop. A Slint `Timer` at about 30 Hz moves position and status from `Player::status()` into the globals, and runs at 60 Hz only while visualization is shown. Nothing is redrawn while nothing changes.

### Readability rules for the built-in skin

- System font (SF Pro / Segoe UI / Cantarell) with a minimum size of 12 logical points for body text.
- Contrast of at least WCAG AA (4.5:1) for all text.
- Follows the system's light and dark mode, and respects the OS display scaling.
- Every control can be reached and operated from the keyboard, and screen readers work through Slint's AccessKit integration.

## Milestones

M0–M5 are done (see git history; the app was called ampwin then). New milestones:

| # | Milestone | Done when |
|---|---|---|
| **M6** | **Rename to Freya**: the app, binary, crates, threads, settings folder and documentation are renamed from ampwin to Freya. The Winamp UI code is removed at the same time, since renaming it first would be wasted work | Everything builds and tests pass under the new name; `freya play` works |
| **M7** | **Spike and foundation**: Slint window that loads the built-in skin via the interpreter; skin API v0 (transport, position, title, volume) wired to `freya-audio` | Plays music from a crisp window; idle CPU under 1 %; choice of renderer (FemtoVG/Skia/software) settled with measurements |
| **M8** | **Built-in skin, part 1**: now playing (cover art from tags), transport, seek, volume; playlist panel with a virtualized list, multi-select, drag and drop, reordering, keyboard control | Everything from the old M4 works, but crisp at any size |
| **M9** | **Equalizer panel** (presets, `.eqf`), settings, light/dark variants | Everything from the old M5 works |
| **M10** | **Visualization**: spectrum and oscilloscope from an audio tap, exposed to skins | Smooth without affecting audio; see results for the CPU cost |
| **M11** | **Skin system**: `.freyaskin` packages, skin picker, API versioning, reload on save, guide for skin authors | Someone else can build a skin from the documentation alone |
| **M12** | **Media library**: SQLite, scanning, fast search, browsing by artist/album | 10 000+ tracks, search under 50 ms |
| **M13** | **Internet radio**: HTTP streams, ICY metadata, .pls/.m3u from radio directories | A SomaFM stream plays with live title updates |
| **M14** | **OS integration, optimization and packaging**: media keys, Now Playing, Opus, visualization CPU (see risk 7), .app/.dmg, .msi, AppImage | Installable on all three platforms; visualization well below today's 9 % CPU |

### The new layout (from 2026-10-16)

The built-in skin moves to the layout of a desktop music library: navigation down the left
side, a toolbar with back and search above the content, and a player bar along the bottom. The
navigation is meant to grow over time.

| # | Milestone | Done when |
|---|---|---|
| **U1** | **Layout** with what exists: navigation (Artists, Up Next, Visualizer, Equalizer), toolbar, player bar; the visualizer and equalizer become views of their own. Skin API: `Visualizer.set-mode` and `Visualizer.showing` | Everything from before works in the new layout; the visualizer costs nothing while its view is hidden |
| **U2** | **Library views**: Songs (all tracks in a table), Albums (a grid with covers), Genres | Browsing 10 000+ tracks stays fast; covers are small cached images |
| **U3** | **Radio**: saved stations to play, add and remove | Stations survive a restart |
| **U4** | **Playlists**: several named playlists in the navigation; Up Next is the queue | Playlists are kept by Freya, not only as files |
| **U5** | **Recents**: recently added, recently played, most played | Play history is stored in the library database |
| **U6** | **macOS window**: the window buttons inside the navigation, without a separate title bar | |
| **U7** | **Advanced visualizer**: new modes drawn by the graphics card (Metal, Direct3D, OpenGL/Vulkan) through a native layer like the spectrum's | Planned with the user when U1–U6 are done |

### Client and server (from 2026-10-20)

Freya splits in two: a server that keeps the music, the library and everything known of it,
and a client that shows it and plays it. A client on another computer, or later a phone, uses
a server elsewhere on the home network; on the server's own computer a client runs beside it.
A client always needs a server.

- **`freya-server`** runs as a service without a window. It owns the database, the pictures,
  scans, the folders' watch and schedule, what is asked of the internet, and Last.fm
  scrobbling.
- **`freya`**, the client, finds a server on its own computer by itself, and others by
  Bonjour or an address typed in.
- **`freya-protocol`** holds what the two say to each other: plain data, with serde.
- The API is HTTP with JSON. Each track's audio has an address of its own, read with Range
  requests so it can be sought in, unchanged from its file. Changes on the server (scans,
  new pictures) reach clients as a stream of events. Clients keep pictures by their checksum,
  which never changes for a picture.
- TLS with a certificate the server makes itself, pinned by the client the first time.
  A client on the server's computer pairs itself through a one-time key in the server's
  data folder; others log in with a password, and each device gets a token of its own that
  can be revoked. One user now; the data model is ready for more.
- Kept by the server: the library, pictures, genres, what the user changed about artists,
  matches, music folders and scans; and for each user plays, favourites, playlists, the
  albums' order and Last.fm. Kept by the client: the skin, the window, volume, equalizer,
  visualizer, audio output and the queue.

| # | Milestone | Done when |
|---|---|---|
| **K1** ✓ | **The client stops touching the database**: the shared types move to `freya-protocol`; a `Service` in `freya-server` takes over scans, the watch and the schedule; the client uses the library through one interface, in the same process for now | No `Library`, `Pictures` or library files used in the GUI's code |
| **K2** ✓ | **The server is a program of its own**: `freya-server` serves the API on `localhost`; scans, the watch, the schedule, the internet and Last.fm move there; the event stream and the client's picture cache; the user's data moves to the server's folder | Client and server run as two processes and everything works as before |
| **K3** ✓ | **Audio from the server**: a seekable HTTP source in `freya-audio`, with Range requests and a buffer; CUE tracks as parts of a file as now | Playing, seeking and the queue work against the server; a dropped connection does not crash playback |
| **K4** ✓ | **Security and users**: users and passwords, device tokens, pairing on the same computer, plays, favourites and playlists per user in the data model | The server refuses all without a valid token |
| **K5** ✓ | **The home network**: TLS with a certificate the server makes, pinned by the client the first time (moved here from K4: loopback traffic never leaves the computer, and the certificate must name what clients on the network call the server); the server listens on the network and answers clients looking for it over UDP (no Bonjour: nothing to install on Windows or Linux); choosing a server and logging in; reconnecting when the connection drops; pictures uploaded from the client; choosing music folders among the server's | A Windows client is used fully against a Mac |
| **K6** ✓ | **The service**: a launchd agent with a menu bar icon on macOS, a systemd user unit on Linux, a Run entry at login on Windows (the user's own music and folders, which a system service could not reach); the server in releases and updated by the signed updater, beside Freya | The server starts with the computer and runs without any client open |

Later: AirPlay, transcoding, offline, a phone app, and more than one user.

### Better log-in (from 2026-10-22)

Logging in moves to the browser, so a password manager fills it in and keeps it, and the
tokens it gives stop working by themselves. Decided with the user: no logging in with Google
or Apple for now, no second factor, and roles for the users to come; the server is to be
reached from the internet later, so it is built to stand that.

The server's certificate is its own, so a browser opened on the server itself would warn about
it, and a password manager would find no steady address to keep the login for. Freya instead
opens the login page on `http://127.0.0.1:47477` and carries it to the server over the pinned
TLS connection: nothing leaves the computer unencrypted, and the address is the same on every
computer. The flow is OAuth's authorization code with PKCE, which the phone app can use later.

| # | Milestone | Done when |
|---|---|---|
| **A1** ✓ | **Settings in tabs**: General (appearance, visualizer), Library (folders, scans, artists), Server (which server, the network, starting at login) and Account (the user, devices, Last.fm) | Each tab fits without searching |
| **A2** ✓ | **Logging in in the browser**: the server's login page, opened by the client on 127.0.0.1:47477; changing the password there too, so the password manager keeps the new one; the login form in the app goes | The password manager fills in the login and Freya is logged in after |
| **A3** ✓ | **Tokens that end**: an access token for an hour, signed by the server so it outlasts a restart, renewed with a refresh token that changes each time; one used twice logs the device out (a lost answer may be asked again for two minutes); the client's refresh tokens in the system's keychain on Windows (Credential Manager) and Linux (Secret Service), in a file only the user reads on macOS until Freya is signed with a Developer ID (an ad hoc signature changes with each version, and the keychain would ask for the user's password after every update); devices logged in already renew with the token they have | A stolen token stops working by itself |
| **A4** ✓ | **Guessing slowed, and roles**: tries are counted before the password is checked, so many at once do not slip past; five wrong for a user from an address, or from an address, are free, twenty for a user from anywhere; then none is tried for 30 seconds, twice as long after each, up to 15 minutes, forgotten a day after (pairing on the server's computer needs no password); admin and listener in the data model, the server allowing a listener only the calls `LISTENER_CALLS` names, reading and playing the library everyone shares, a new call refused until named; plays, favourites, playlists and Last.fm are the owner's until each user has their own, so a listener has none yet; users from before are admins | A listener can play but not change the server; a thousand guesses take hours |

### Hardening the server and its clients (from 2026-10-22)

Three independent reviews (the server's HTTP and TLS, the login, and what the client trusts)
found no sign of anything malicious in Freya's dependencies; what they found is Freya's own.
The worst: a process of another user on the same computer can answer on 127.0.0.1:47474 before
Freya's server does, and be handed the refresh token and the pairing key; and anyone on the
network can exhaust the server's memory and connections without logging in. Decided with the
user: a new device proves the server with a code shown on the server's computer for ten minutes (50 bits, its key stretched by PBKDF2, so a proof cannot be searched for the code),
which replaces comparing fingerprints, and is done first; changing the password asks whether
to log the other devices out.

| # | Milestone | Done when |
|---|---|---|
| **S6** ✓ | **First contact without blind trust, and least privilege** (first): a code shown on the server's computer proves the certificate a new device was given; TLS 1.3 only; the systemd unit hardened | Another computer answering in the server's place cannot take a login |
| **S1** ✓ | **The same computer**: the local connection over TLS pinned to the certificate in the user's private folder; pairing by challenge and answer, the key never sent, and not changed by a wrong one; the server says so when another user holds its port; "local" meaning a paired device; the password page's ticket kept in the proxy, never in a URL | Another account on the computer cannot pose as the server or learn a secret |
| **S2** ✓ | **The HTTP server under load**: connections capped in all and per address; deadlines for headers and writes, a short keep-alive; body limits per route before reading, 16 KB without a token; connections closed when the network is turned off; events in a bounded queue; discovery answering private addresses only, limited; strict Content-Length | A device on the network cannot make the server stop answering |
| **S3** ✓ | **The files**: /audio and covers serve only regular files within the music folders; accounts and the key never replaced silently; private log; control characters out of log lines | No file outside the music can be read |
| **S4** ✓ | **Logging in and accounts**: the same answer and time whether a name exists; throttling per IPv6 network and bounded; gentler for addresses that logged in before; codes sent to Freya's own address only; changing the password offers to log the other devices out; a listener's own events only | Guessing, locking out and finding names do not work |
| **S5** ✓ | **The client trusts the server less**: a library elsewhere always streamed, never looked for by its paths here; limits on all a server sends (1 MB for small answers and event lines, 32 MB for pictures), pictures decoded within 12,000 pixels and 256 MB; the picture cache taking only bytes whose SHA-256 is their name; the proxy setting its own security headers (no script on a page, so one cannot read what a password manager fills in) and letting a page send the browser only to its own pages or the callback; the fingerprint shown computed from the certificate pinned, and a found server whose certificate is not the one it named refused; at most 32 found; pages opened only over HTTPS, or Freya's own, in plain URL characters. Not done: an origin of its own per server for the login page (Safari does not reach `*.localhost`, and macOS has only 127.0.0.1): a server is logged in to only once its connection code proved it | A hostile server cannot harm the client or draw out a password |
| **S7** ✓ | **Checking**: hostile and random input against the HTTP parser and the forms; `docs/SECURITY.md` with the threat model; a new independent review of all of it | The review finds nothing serious |
| **S8** ✓ | **A second pass over the server and the connection** (2026-11-07): every page Freya opens in the browser, the login's and the one adopting or joining the server too, opened with a start that works once and a cookie that alone opens it, so another user of the computer, who can reach `127.0.0.1`, learns neither the page nor the claim's ticket; secrets compared in constant time; a device's token kept by the server's certificate, not its address; a known device's address holding at most 64 connections; discovery bounded in all; proofs counted by network; pictures kept only if they are pictures, and at most six decoded at once; a search's words bounded; API answers `no-store` and `nosniff`; the server's folder and settings the user's alone; no program found on the path run; what a hostile server says bounded on the client | Another user of the computer cannot adopt the server in the user's place, and nothing a device or a server sends takes the memory |

### Adopting the server, and its users (from 2026-10-23)

Users belong to the server: they are kept in its `accounts.json`, and there is no account
anywhere else. Until now the server made its owner itself, named after the system's user it
runs as and without a password, and only Freya on the server's own computer could be that
owner's first device (its pairing key is readable by that system user alone). A server
without a screen, like a Mac mini that only serves, could not be given a password from
another computer, and there was no way to add users.

Decided with the user: a server is adopted, as a new device of its own kind proves it knows
the connection code shown on the server's computer (not, as some servers do, by anyone on the
network); users are invited with a one-time code, so the owner never knows their passwords.

| # | Milestone | Done when |
|---|---|---|
| **B1** ✓ | **Adopting**: a server whose owner has no password is not adopted yet. A device that typed its connection code proves it knows it too, and the server's page in the browser lets it choose the owner's name and password, logging it in as the owner. On the server's own computer, choosing the password chooses the name too. Without a screen, `freya-server --code` shows the code a server not adopted keeps | A Mac mini that only serves is adopted from another computer |
| **B2** ✓ | **Users**: the owner, and any admin, adds a user as an admin or a listener and is given a one-time code for them, lasting a week. Typed on the user's computer, the code proves the server, as a connection code does, and opens a page where the user chooses their password. Users are listed with their devices, invited again with a new code, and removed with their devices | A listener joins from their own computer without the owner knowing their password |
| **B3** ✓ | **A server is a server, wherever it runs**: Freya uses only a server that is adopted, and logs in to Freya Server on its own computer as to any other, in the browser; there it types no code, as the server's certificate and, while it is not adopted, the code it is adopted with are read from its folder, which only its computer's user can read. Pairing with the key in that folder, which logged Freya there in as an owner without a password, is gone from the server and from Freya | Freya on the server's computer adopts it on first use, and nothing logs in without a password |

### Two packages: Freya and Freya Server (from 2026-10-24)

Until now one package carried both programs, and Freya started `freya-server` from beside
itself, quit a server of another version and started its own, and registered it to start at
login. Decided with the user, as with servers of this kind: two packages, Freya and Freya
Server. Freya does nothing without a server: connecting to one is the first thing it asks,
in a welcome view, whether the server is on this computer or another. Freya Server runs a
library on a computer with or without a screen, as on a Mac mini that only serves. Both on
one computer are installed as two.

The API still changes from version to version, so for now Freya and its server are of the
same version; once the API is stable, they are to work across versions. Nothing is carried
over from the single package: 0.3 is uninstalled, and the next version comes split. Updates
are never installed by themselves, the server's no more than Freya's.

| # | Milestone | Done when |
|---|---|---|
| **D1** ✓ | **Freya connects first**: a welcome view on the first start, and whenever no server is chosen: this computer's server when one answers, the servers found on the network, or one typed in, with its connection code; nothing in Freya works before. Freya never starts, quits or replaces a server; one of another version is refused with which side to update; why a server cannot be reached shows in the Server tab and the welcome view, not only in the log | Freya with no server shows only the welcome view, and gets to the library of a server here or elsewhere through it |
| **D2** ✓ | **Freya Server on its own**: it registers itself to start at login (launchd, systemd user unit, Run entry), switched on and off in its own menu; a menu bar icon on macOS as now, and the same in the notification area on Windows; "Open Freya" only when Freya is installed; it finds its own updates with the signed updater and installs them when its owner says so, in its menu or from Freya's Server tab | Freya Server installed alone starts at login, is adopted from another computer, and updates itself when told to |
| **D3** ✓ | **Packages and releases**: `Freya-*` and `FreyaServer-*` for each system (`.app`/`.dmg`, `.msi`, `.deb`/`.AppImage`), built, smoke-tested and signed by the release workflow under one `SHA256SUMS`; Windows' installer closes the server through its window, as it does Freya; the release notes say to uninstall 0.3 first | A release publishes both, and each installs, upgrades and uninstalls without the other |
| **D4** ✓ | **Freya without the server's code**: what both use moves out of `freya-server`: the local address, the pairing key's and certificate's file names and the fingerprint into `freya-protocol`, the HTTP server into `freya-http`, for the server and Freya's login proxy; the library's database and scans behind a feature of `freya-library`, which Freya does without. `freya-server` is only one of Freya's test dependencies | `cargo tree -p freya` shows neither `freya-server`, `rusqlite` nor `notify`, and everything works as before |
| **D5** ✓ | **Each crate one thing**: `freya-library` held three: what both sides read of music files, Up Next and the equalizer's presets, which only Freya uses, and the library's database and scans, only the server's. Split into `freya-media` (files, tags, CUE sheets, entries and playlist files, covers, pictures), `freya-library` (the server's library, without a feature to leave it out) and Freya's own modules; Freya's library panel, 5,600 lines, split into modules of its own, its tests that run a server beside them apart | Every crate holds only what its users use, and the panel's parts can be read one at a time |

Checked before the first release of the two: `Freya Server.app` built, signed and packaged
on macOS (a menu bar app, without a Dock icon); both AppImages and `.deb`s built for Linux
(arm64, in Docker); both Windows programs cross-compiled with their icons. The `.msi`s, and
installing, upgrading and uninstalling each without the other, are first seen in that release.

## The window, as desktop apps have it (W1–W4)

Decided with the user: what a desktop music app's window offers, and Freya's did not. On
macOS, the app's menu is in the system's menu bar, as Mac apps have it, not in the window.

| # | Milestone | Done when |
|---|---|---|
| **W1** ✓ | **The account's button**: the user's initial in a circle at the right of the toolbar; its menu names the user, their role and the server, and opens the account's page in the browser (the password changed there), Settings, Activity and About, and logs out | The account is one click away, and so is logging out |
| **W2** ✓ | **The app's menu**: File, Edit, View, Playback and Help, with keyboard shortcuts as other music apps have them (Ctrl+N a playlist, Ctrl+S shuffle, Ctrl+R repeat, Ctrl+→ and Ctrl+← next and previous, Ctrl+↑ and Ctrl+↓ the volume, Ctrl+Shift+W log out, Ctrl+Shift+Q exit; ⌘ on macOS): on Windows and Linux from a button at the top left of the window, on macOS in the system's menu bar, with the app menu macOS gives (About, Hide, Quit). What the toolbar's "More" menu held moved there | Everything Freya does is in its menu, with its shortcut |
| **W3** ✓ | **The close button keeps Freya running**: a setting, on at first as music apps have it. Freya's close button leaves Freya playing in the notification area on Windows, with an icon there that opens the window again and plays, skips and quits from its menu; minimized in the taskbar on Linux, where not every desktop has a notification area. The system asking the window to close (the taskbar's Close window, Alt+F4) quits, as does Exit (Ctrl+Shift+Q). On macOS closing the window (or File → Close Window, ⌘W) leaves Freya in the Dock, and a click there opens it again, as Mac apps do. One module decides what closing does, by what asked and on which system | Closing the window does not stop the music, and Freya can always be quit |
| **W4** ✓ | **Scrolling by the middle button**: a click with the mouse wheel marks the place, and moving the mouse away scrolls whatever is under it, faster the farther; another click, any other button, or Esc stops it; held down, it scrolls until let go. Freya takes the button from the window's events and asks the window as by the wheel, at the mark, every frame while it scrolls; the skin marks the place | Every list scrolls so, without each view doing it |

## After trying Freya on Windows (T1–T12)

Decided with the user, trying the `.msi`s on a Windows computer with a library on a network
drive. Music files play only from the library; radio and streams are the exception. A song is
always reached through its artist, album or playlist; only Up Next lists songs.

| # | Milestone | Done when |
|---|---|---|
| **T1** ✓ | **Small things**: no tooltip on the volume slider; the window dragged by its top while a dialog is open; one Scan button for the library in Settings; Stop ends a run of tracks that cannot be opened, and Freya gives up after a few of them in a row, saying how many; the artist page and the grids show only what there is, without placeholders, and their headers do not move | Nothing jumps or blinks, and nothing keeps trying behind the user's back |
| **T2** ✓ | **Only the library's files play**: files dropped, opened or given to Freya are added as the library's tracks they are; a folder not in the library is offered to an admin as a music folder; anything else is left out, and Freya says how much. Up Next keeps only the library's tracks. Up Next never asks the server for a file it does not know | Every track that plays is the library's |
| **T3** ✓ | **The folder picker**: places on the left (home, drives, network drives, mounted volumes) and the folders where it is on the right; a path to type or paste, a Windows share's `\\server` listing its shares; its own dialog with Cancel and Add. What it shows is the server's view, and the server takes network paths as music folders | A network share is added from the server's own view, as Plex does |
| **T4** ✓ | **Activity**: each thing running has its own Cancel; a scan's result shows when it ends, in Activity and by the Scan button; an admin sees the server's log among Freya's | What runs can be stopped, and a scan shows what it did |
| **T5** ✓ | **No lists of songs**: Songs is gone; a song found by search opens its album at the song; Most Played lists albums and playlists | Songs are reached through their albums, artists and playlists |
| **T6** ✓ | **Recents**: a feed by day, of the albums and playlists played (with the songs played, folded) and of albums added and playlists made, filtered by played, added, radio and most played; opened from the toolbar, not the sidebar. The server keeps what each play was played from | What was played and added lately is one page, out of the way |
| **T7** ✓ | **Two panels on black**: the sidebar and the page as two panels of one colour with rounded corners, on the window's black, the toolbar and the player on it too; light in the light theme | Freya's window looks as current music apps do |
| **T8** ✓ | **Backup and restore**: decided with the user: everything the server keeps (its database as one consistent copy, the pictures and covers, playlists, stations, settings, accounts, certificate and key, Last.fm), in one zip in a folder an admin chooses on the server's computer, optionally under a password (AES-256-GCM, a key from PBKDF2); no backups on a schedule. Restored on the server, which checks it, starts again, and keeps what it had in a folder beside, until removed | A server is moved to another computer, or back to a day, without losing anything |
| **T9** ✓ | **Export and import**: what all users made (playlists, plays, favourites, stations, edits and matches), found again by the path within a music folder and by tags, so another library takes it; import adds and never removes, and says what found no track | What was made with one library is taken into another |
| **T10** ✓ | **Albums, singles and EPs, compilations**: each album gets a kind: album, single, EP or compilation. Read first from its files' tags (`RELEASETYPE`, MusicBrainz Album Type, and the compilation flag `TCMP`, `cpil`, `COMPILATION`), the kind most of its tracks have; else from its release group in MusicBrainz, found by album artist and title as Fix Match finds it, asked during the scan at most once a second and again after a while when none was found; an album matched by the user takes its release group's kind. A secondary type Compilation makes a compilation; Live, Soundtrack and the rest stay albums, as do Broadcast and Other. Asking MusicBrainz is a switch in Settings › Library, saying what it is told. The server keeps the kind with where it came from; an album with none is an album. On an artist's page, a filter over their albums: All, Albums, Singles and EPs, Compilations, shown when they have more than one kind | An artist's albums can be narrowed to their albums, their singles and EPs, or their compilations |
| **T11** ✓ | **Playing through a slow network**, as measured streaming music players do it: a track from a server on another computer comes in Range requests a few seconds long each, all of it, as fast as it comes, in order from where it plays; a seek fetches from there first. Its start and end are asked for at once, so it opens quickly. Whether to start, or go on after running dry, is told by a Markov chain of the throughput each second over the last 15 minutes, in 33 levels: the rest of the track is played 100 times with it, and with more than one running dry, it waits. Running dry, it pauses where it is, with Buffering… shown, rather than stuttering, and waits again; a server that sends nothing for a minute is given up on. The next track starts coming 30 seconds before the one playing ends. What came is kept on disk, parts too, by the server's version of the file (its ETag, now sent with every file), so a track played again comes from there; the oldest used go first beyond a limit: a tenth of the free space, at least 50 MB and at most 10 GB, or 5, 20 or 50 GB, with Clear, in Settings › General | A track keeps playing through a slow or unsteady network, and plays again without the network |
| **T12** ✓ | **Smaller on a slow network**: the server makes a track smaller when a client asks, `/audio?quality=high` (160 kbit/s) or `normal` (96): decoded and encoded again as Opus in Ogg at a constant bitrate, every packet as long as the next, so the file's length is known before it is made and any part of it is answered as soon as it is encoded, as Range requests ask. Made in a thread of its own, at most two at once, and kept in the server's cache for the next time, within 4 GB; a file not half again as large as the smaller one is sent as it is. Quality in Settings › General: Automatic, Original, High or Normal. Automatic chooses for each track as it opens, with the throughput model of T11: as it is when that plays through without waiting, with what of it is kept, else the largest smaller one that does, else the smallest | A track plays without waiting on a network too slow for it as it is |

## Radio directory (R1–R4)

Decided with the user: a large section of radio stations, found by tags rather than by
categories alone. A station has tags of several kinds at once, "Jazz", "Italy", "Italian" and
"Lossless", and filtering combines them; the first page's rows are a few tags, or tags
together, picked by Freya. The stations come from Radio Browser, the open directory anyone may
add to and read without a key, and from a list Freya picks, whose streams were tried, for the
lossless and hi-res stations Radio Browser hardly marks. The directory is the server's, as the
stations kept for its users are; Freya asks it.

| # | Milestone | Done when |
|---|---|---|
| **R1** ✓ | **The server's directory**: Radio Browser's stations fetched about once a week, a page at a time from the servers it lists, and kept in the server's folder; its country, languages and codec made tags as they are, and its own tags, written as anyone likes, made the genres, decades and formats Freya knows; one station of a name in a country, and none Freya cannot play (HLS, video). Calls to find stations by tags and words, with the tags of those found, the directory's tags, and its first page; a listener may make them. A server setting turns Radio Browser off, leaving the stations Freya picked | The server finds Italian jazz among some 45,000 stations in a millisecond, and its first page shows without the internet |
| **R2** ✓ | **Stations Freya picks**: 97 long-running stations whose streams were tried, with Freya's tags: 19 lossless ones, 5 of them hi-res (24 bits), as their streams' own headers say; the rest public and listener-supported stations across genres and countries. They come first, and the rows of the directory's first page show them; the server keeps none for its users at first, where it kept five | Each picked stream is decoded by Freya, and its quality tag is what its stream is |
| **R3** ✓ | **Radio in Freya**: the radio view's Browse tab: the directory's tags by kind and its first page's rows, tags to click and combine, words to search, more stations as the list is scrolled; a station is played from there, and an admin keeps it among the server's stations with a click, which the Saved tab shows. Settings' Library tab turns Radio Browser off. A play is told the server, which counts it for Radio Browser | A listener finds a station by tags and plays it; an admin keeps it |
| **R4** ✓ | **Logos**: the stations' logos, as Radio Browser names them and, for 67 of the picked stations, their own sites give them; fetched by Freya as streams are, made small and kept in its cache | Logos show in the rows and tiles, and a station without one keeps the radio icon |

### Speed between server and client (from 2026-10-22)

Measured on the dev library (7,832 tracks, 782 albums) over TLS with a delay each way: every
call costs a round trip and more, the whole library is 3 MB of JSON each time it is asked
for, the answer is built through a JSON tree on the server (13 ms of 16), nothing is
compressed or kept, and covers come one at a time. Worse, the client makes every call on the
UI thread: startup takes some 20 calls and one per artist, every click four more, search
eight per keystroke with the whole artist, album and genre lists again, and a scan reloads the
view every second. The library's SQL is not the slow part.

| At 10 ms each way (Wi-Fi) | Now |
|---|---|
| `all_tracks` | 72 ms, 3.0 MB |
| A call on a connection made | 25 ms; a new connection 47 ms |
| 60 covers of a grid | 1.4 s, 3.6 MB |
| A search keystroke | 8 calls on the UI thread |
| The next track | opened when the last ends, from a 1 MB first part |

Decided with the user: as fast as it can be made. Each step is measured before and after
with the same rig (`measure_a_real_library`, a delay between client and server), and keeps
what the hardening made: answers per user and role, nothing compressed that carries a secret.

| # | Milestone | Done when |
|---|---|---|
| **P1** ✓ | **Measuring**: the rig for the library's calls, covers, the time to the first sound, seeking and the gap between tracks, at 0, 2 and 10 ms each way; the client logs every call made on the UI thread and how long it waited | Each number below has a before |
| **P2** ✓ | **The server answers at once**: answers serialized straight to bytes; gzip for large answers; readers that do not wait for each other (a pool of SQLite connections), SQLite tuned (statement cache, cache, memory-mapped reads); a whole answer in one write, audio in 64 KB writes, a socket's deadline set only when it changes; connections and the event stream kept open minutes for known devices | `all_tracks` in under a third of the time and bytes |
| **P3** ✓ | **Nothing fetched twice**: the library has a generation, bumped by every change; answers carry it as an ETag and a client that has them gets 304 with no body; the client keeps the answers in memory and the whole-library ones on disk, so it shows the library at once on start and checks it after; favourites and edits kept until they change; a scan's progress reloads the view at most every few seconds | Going back to a view costs one round trip without a body; the library shows before the server answers |
| **P4** ✓ | **Fewer round trips**: several calls in one request; a playlist's tracks in one call; an artist's page, a genre's page and search each one call on the server, search waiting for a pause in typing; no call per artist for its picture | A page is one round trip; a keystroke at most one |
| **P5** ✓ | **The window never waits**: every call to the server made on a worker, its answer applied when it comes, an older one dropped; connecting and renewing tokens off the UI thread too | No call on the UI thread in the log; scrolling stays smooth with 100 ms each way |
| **P6** ✓ | **Pictures**: thumbnails made and kept by the server in the sizes the grid asks for; several fetched at once, the ones in view first; the cover of what plays from what the scan kept instead of read from the file each time | 60 covers at 10 ms each way in under 0.2 s |
| **P7** ✓ | **Sound**: the next track opened and its first part fetched before the current ends, so tracks follow without a gap; a first part small enough to start at once, later ones larger; MP3s sought by estimate first; a part no longer needed given up; the audio connection kept warm | The first sound in two round trips and a little; no gap between tracks at 10 ms each way |

#### Measured before (P1)

`FREYA_BENCH_LIBRARY=<a copy of a server's folder> FREYA_BENCH_DELAY_MS=<ms each way> cargo
test --release -p freya-client measure -- --ignored --nocapture`; the dev library, 7,832
tracks, its music on a NAS and read once before, so the disk is not measured. Milliseconds.

| Each way | 0 | 2 | 10 | 40 |
|---|---|---|---|---|
| A call, connection made | 0.1–1 | 5.2 | 25 | 88 |
| The first call, new connection | 2.8 | 12 | 47 | 176 |
| `all_tracks` (3.0 MB; 16 ms in the server's process) | 40 | 42 | 72 | 141 |
| `all_albums` (172 KB) | 3.7 | 8.9 | 31 | 101 |
| 60 covers of the grid (3.4 MB) | 36 | 308 | 1,403 | 4,515 |
| The first sound (MP3, FLAC, M4A) | 17–24 | 32–39 | 83–128 | 278–372 |
| Silent after seeking to 70 % | 11–32 | 11–53 | 21–139 | 85–437 |
| Gap between two tracks (MP3 and FLAC; M4A) | 0; 11 | 0; 11 | 0; 32 | 0–17; 75 |

The window, started against its own server on the same computer (no delay): 475 calls on
the UI thread in its first 20 seconds, 289 of them `albums` and 168 `artist_mbid`, made
for the artists' pictures. Each would hold the window up 25 ms at 10 ms each way: 12 seconds
in all. The client logs each such call, `freya_client::window`.

#### P2

`all_tracks` at 10 ms each way 72 → 63 ms, and 3.0 MB → 675 KB on the network (gzip at
level 1, 8 ms; the client's unzipping 4 ms). Of what is left, 16 ms is the query, 4 ms the
JSON, 8 ms reading it on the client: the bytes are under a third, the time is not, and comes
with the next step, which keeps answers instead of making them again. The answer goes straight from its types to bytes (13 ms of a tree before), four
connections answer at once, a known device's connection waits two minutes for its next
request, answers go out in 64 KB writes with their head. Not done: setting a socket's
deadline only when it changes, which costs a microsecond a write now that writes are large.
Calls measured at 10 ms each way cost 23–30 ms, before and after: the rig's sleeping adds
some.

#### P3

The calls that only read the library (`CACHED_CALLS`) are answered from what the server
kept for the library's generation (SQLite's `data_version` on a connection that only
watches, and the writes made on the others), tagged with half the SHA-256 of the answer, so
an answer the same in a new generation has the same tag. A client asks with the tag it has
and is answered 304 without a body; it keeps answers in memory, and those over 16 KB on disk
for a server elsewhere, and gives them again without asking while the server's events say
nothing changed (a listener is not told of changes, which the owner's plays make, and asks
each time). Its own call that is not a read, a refusal and logging out make it ask again;
logging out forgets them, on disk too. `all_tracks` asked again at 10 ms each way 72 → 36 ms
(a round trip, the rig's sleep and 8 ms reading the JSON), and 0 when nothing changed. A
scan reads rows and pictures anew every 3 s rather than every second. Not done here: the
library shown before the server answers, which needs the calls off the window's thread
(P5).

#### P4

`/calls` answers many reading calls in one request, each from what the server keeps, with
no body for those the client has; the client asks with `prefetch` before a view, a page, a
playlist's pictures or its tracks are read, and each call that follows is answered from it
once, within two seconds, also without the server's events. At 10 ms each way an artist's
page went from 161–184 ms to 23–26 ms, a playlist's 200 tracks from 4.5–5.0 s to 24 ms. The
artists' pictures are made from one `all_albums`, not `albums` an artist. Search and
suggestions against a server elsewhere wait for a pause of 150 ms in the typing, a key after
a pause answered at once. The window, started against its own server: 475 calls in its first
20 seconds before, now 10 that reach the server, two of them six calls each.

#### P5

Connecting, pairing or logging in, the server's settings, events, account, playlists and
how scrobbling goes are asked on a thread of their own, and the window takes them once
there. A server reached over the network has what a view, a page, the covers and the
artists' pictures read asked all at once on a thread, and the rows are read from what came,
the old rows shown meanwhile; what follows the rows, like showing the track playing, waits
for them. A play noted, what plays now and a scrobble go on an errands' thread, in order,
and quitting waits a moment for them. Two forms asked for an artist's id with no artist
being changed. The window against its own server 100 ms away each way, through a proxy:
nothing held it up in its first 30 seconds, where before every call would have, 475 of
them. Since: a favourite made, a playlist saved, renamed or taken away, the settings changed,
a scan started or stopped, and a playlist shown (when its tracks were added is noted, then
read) go on the errands' thread too, in order, and every read asked ahead waits behind them,
so it sees them. What still waits a round trip: saving the forms that change an artist, an
album's match or a genre, which read back what they wrote.

#### P6

The server makes a picture small (300 pixels, a JPEG) the first time a grid asks for it and
keeps it beside the pictures, taken away with them; up to 64 are asked for at once
(`/pictures/small`). The client makes its covers on four threads, each asking for up to 16
at once, the ones asked for last first, as those scrolled past are not shown any longer;
those of a server elsewhere are kept apart, as they cannot be checked against their name.
60 covers of a grid at 10 ms each way: 1.4–1.7 s and 3.3 MB before, 90 ms and 1.5 MB now; at
40 ms, 4.5–5.6 s before, 225 ms now. The cover of what plays is the one the scan kept,
fetched once by its checksum, rather than read from the file, decoded and scaled by the
server at each track; and the album of the track playing is looked up on a thread.

#### P7

The next track read from a server is opened on a thread as soon as it is queued, its first
audio decoded, so it follows without waiting for the server. A file's end is asked for
beside its start, as tags and indexes are read there before anything else, and the four
parts read last are kept, so going back to the start asks nothing. Parts start at 1 MB and
grow to 4 MB while they come within a second (a smaller first part was tried: with the
network's delay what costs is round trips, and it took more of them); one fetched ahead and
no longer wanted after a seek is given up. Tracks are read on the library's connections, so
the first part needs no connection made. What was measured as M4A's gap was the silence
after the first of the two tracks started near its end, not between them: measured from a
second into it, there is no gap in any kind of file. MP3s are still sought exactly, not by estimate first: an
estimate puts the position shown off in a file whose bitrate varies.

A FLAC file without a seek table is sought by halving its frames' bytes until the frame is
found, each half far from the last a round trip. Its search is followed ahead, from where
its metadata says the frames start, for the aim and 2.5 % of the audio either side, as the
bytes a second vary: those places, 32 KB each, and the part it ends in are asked for at
once, about 0.6 MB more a seek. Sought to 70 % at 40 ms each way, 437 → 235 ms: one round
trip for the search, one for the frames played from, when the aim was off.

#### Measured after (P1–P7)

The same rig and library as before; "again" is a call asked again by a client not following
the server's events, which one that does answers without asking. Milliseconds.

| Each way | 0 | 2 | 10 | 40 |
|---|---|---|---|---|
| `all_tracks` (3.0 MB; 675 KB on the network) | 40 → 44 | 42 → 54 | 72 → 89 | 141 → 154 |
| `all_tracks` again | 40 → 8 | 42 → 15 | 72 → 41 | 141 → 99 |
| An artist's page | 3 → 0.3 | 45 → 7 | 196 → 25 | 677 → 99 |
| A playlist's 200 tracks | 25 → 2 | 1,286 → 14 | 5,446 → 38 | 18,739 → 106 |
| 60 covers of the grid (3.4 → 1.5 MB) | 36 → 13 | 308 → 24 | 1,403 → 58 | 4,515 → 190 |
| The first sound | 17–24 → 11–30 | 32–39 → 18–43 | 83–128 → 34–64 | 278–372 → 101–111 |
| Silent after seeking to 70 % | 11–32 → 11–21 | 11–53 → 11–64 | 21–139 → 32–75 | 85–437 → 85–235 |
| Gap between tracks, any kind of file | 0–11 → 0 | 0–11 → 0 | 0–32 → 0 | 0–75 → 0 |

The window: 475 calls held it up in its first 20 seconds before; none now, with its server
100 ms away each way. The first call of all costs the new connection a TLS handshake more.

### U7: the hologram (from 2026-10-17)

The advanced visualizer becomes a hologram in the style of Joi in Blade Runner 2049: a woman
projected in translucent pink, violet and cyan light, with scanlines, flicker, glitches and a
soft glow, over a dark city in the rain with blurred neon. She is Freya's own character, the
README's listener (blonde bob, white headphones, black top, peach choker), photorealistic,
and resembles no real person. She breathes and sways a little, and moves from pose to pose
with a hologram glitch; the bass drives the glitches and the glow. Decided with the user
(2026-10-17), after a first try in the Amiga demoscene style was not what they wanted.

Her poses are photographs the user makes (with Codex): the same woman in five poses, on pure
black, so black is see-through in the hologram. The graphics card does everything else.

It is drawn by the Metal layer of the first try: a thread of its own, in step with the display
(120 Hz measured), asleep while hidden; per frame the CPU only hands over the time, the bass
and which poses to blend. macOS first; the shaders stay simple enough to port.

| # | Milestone | Done when |
|---|---|---|
| **H1** | **The Metal layer** (done in the first try): a CAMetalLayer drawn by its own thread at the display's rate, the bass handed over | 120 frames per second |
| **H2** | **The city**: night, fog, rain and blurred neon, drawn by the shader | Looks like the film's streets |
| **H3** | **The hologram**: the poses as textures, tinted light added over the city, scanlines, flicker, colour fringes, glitch slices and glow; breathing and sway; glitch transitions between poses; the bass in the glitches | She reads as a hologram, and the user likes it |
| **H4** | **In Freya**: the mode named and documented, other systems told it is macOS only, CPU measured | Under 1 % of a core at 120 Hz for the drawing |

### Releases (from 2026-10-17, before U7)

Freya gets the release machinery of the user's earlier project Bird: GitHub Releases as the
update feed, with a signed list of checksums as the trust anchor. Decided with the user:

- **macOS signing**: ad hoc for now, as Bird. The pipeline is ready for a Developer ID
  certificate and notarization to be plugged in later.
- **Windows signing**: none for now (SmartScreen warns on first start); the pipeline has a
  place for it.
- **Home**: the GitHub repository `alexvikman/freya`; bundle identifier
  `io.github.alexvikman.freya`. Nothing is pushed until the user publishes.
- **Updates** always ask: Freya looks at launch and once a day (which can be turned off), shows
  the version and its notes, and installs only when the user says so.
- **Secrets**: every commit and every release is scanned, so no credential is pushed by
  mistake. Credentials are only referred to (environment variable names, keychain profiles),
  never written into files.

| # | Milestone | Done when |
|---|---|---|
| **R1** | **Icon**: Freya's icon in the Dock and window also when the program runs outside an app bundle; icon and version resource in `freya.exe`; the real bundle identifier; `CFBundleVersion` from the version | No generic icon anywhere |
| **R2** | **Secret scanning**: gitleaks as a pre-commit hook kept in the repository, and as a step in CI and in the release | A test secret is refused at commit |
| **R3** | **Signing**: ad hoc with the hardened runtime on macOS, scripted so a Developer ID and notarization only need credentials | The packaged app passes `codesign --verify --deep --strict` |
| **R4** | **Updates**: releases read from GitHub; `SHA256SUMS` signed with Ed25519 (SSH signature format, verified with `ring`, which Freya already has) against a public key built into Freya; skin API for "update available", its notes, Install, Later and Skip; the app swapped atomically and restarted | A local test release is found, verified, refused when tampered with, and installed |
| **R5** | **Release pipeline**: a version tag builds every platform, packages and signs them, writes and signs `SHA256SUMS` in an approval-gated environment, checks the signature against the built-in key, attests the build and creates the GitHub Release with notes from the git log; a script bumps the version | The workflow passes `actionlint`, and its steps run locally as far as they can without GitHub |

### U8: Settings and About (from 2026-10-17)

A settings view and an About view in the main window, with what Bird's have, opened from the
"⋯" menu at the top right and laid out as a page: a large title, bold section
headings straight on the page, each setting's control at the far right, using the view's width. Settings that are their own
features (playback, Last.fm) come as steps of their own.

| | Step | Done when |
|---|---|---|
| **S1** | **Settings and About views** in the built-in skin. Settings: color scheme, skin, music folders (add, remove, check for changes), visualization and frame rate. About: icon, version, build date, updates (check, install, check automatically), links (GitHub, release notes, issues, license), the Slint credit. Cmd+, (Ctrl+,) opens Settings; the "⋯" menu keeps only what concerns the lists | Done: `App.build-date`, `App.open-link(name)` (Freya's own pages only), `Visualizer.fps` and `set-fps` in the skin API |
| **S2** | **Freya's About window** (F1, for other skins): the icon, the links, and dark mode | |
| **S3** ✓ | **Third-party licenses**, generated at build time (`cargo-about`) and shown from About: MIT and Apache-2.0 ask for their notices to go with the binaries Freya ships | Done: `licenses/THIRD-PARTY.html`, made offline by `ci/check.sh licenses` and checked against the dependencies by `ci/check.sh deps` and CI; built into Freya (About, Third-Party Licenses) and in every package |
| Later | **Playback**: output device, and maybe ReplayGain, gapless and crossfade | |
| **L1** | **Last.fm's API**: signed calls (MD5 of Freya's own, tested against RFC 1321), signing in through the browser; Freya's API key from the build's environment or the checkout's `.env`, never the repository | Done |
| **L2** | **Scrobbling**: now playing on start and resume; a play once heard for half its length or four minutes, if tagged with artist and title, longer than 30 seconds, not a placeholder, not radio | Done |
| **L3** | **Queue and retries**: plays kept on disk for one account, sent 50 at a time, again after 30 s doubling to 30 min while Last.fm cannot be reached | Done |
| **L4** | **Settings**: connect (Freya connects by itself once the user allows it), disconnect, scrobbling on or off, plays waiting, the last error. The session key in the Credential Manager on Windows and an owner-only file elsewhere (on macOS first in the login keychain, which asked for permission after every build of an app signed ad hoc) | Done; tried against Last.fm on 2026-10-17: connected through the browser, the session kept in the keychain, "now playing" shown and the play scrobbled with its start time |

## Results from M7

Measured on an Apple Silicon MacBook (release build, built-in skin, 560×260 window):

| | FemtoVG (GPU) | Software |
|---|---|---|
| CPU idle | 0.3 % | 0.5 % |
| CPU while playing | 1.5 % | 4.1 % |
| Skin compile time | ~90 ms | ~100 ms |
| Time to first frame | ~320 ms | — |
| Memory (physical footprint) | 58 MB | — |

- The audio engine alone uses 0.1 % CPU; the rest is redrawing. Reporting the position in 250 ms steps instead of every 33 ms cut playback CPU from 5 % to 1.5 % with FemtoVG.
- FemtoVG is the default renderer; Slint picks a fallback if it cannot start. Skia was not tried (large C++ dependency); revisit if FemtoVG causes trouble.
- Time to first frame is slightly above the 300 ms goal. The skin compiles in about 90 ms; most of the rest is creating the window, the GL context and the audio output, which could start in parallel.
- Skins must re-export the API globals (`export { Player } from "@freya/v1.slint";`) because Slint only exposes globals exported from the main document. The loader reports a clear error otherwise.
- Screenshot tests render with Slint's software renderer and the system font, so they run on macOS only.

## Results from M8

- One window: now playing (cover art, title, artist, format, seek, transport, shuffle, repeat, volume) above a playlist with a virtualized list, multi-select, drag-to-reorder, keyboard control and an empty state. Checked in light and dark mode in headless renders.
- Files dropped from the file manager are taken from winit through Slint's `unstable-winit-030` hook, since Slint itself does not deliver them. That hook is tied to winit 0.30 and may change with Slint updates.
- Freya's own About window (`AboutFreya` in the skin API, with Slint's `AboutSlint`) fulfils the attribution requirement regardless of skin. It opens from the skin (F1 or the info button).
- CPU while playing rose to 2.2 % with the larger window (560×680), because FemtoVG redraws the whole window. Position is now reported in 500 ms steps. A renderer with partial redraws could bring this down; not pursued yet.
- Time to first frame: about 315 ms; the larger skin compiles in about 140 ms.

## Results from M9

- Equalizer panel in the built-in skin: on/off switch, preamp and ten band sliders (sweep across bands, double-click to reset, screen-reader increment/decrement), the response curve, Winamp's presets and `.eqf` files.
- The curve is a pure callback, `Equalizer.curve(width, height, bands)`: Slint's `Path` keeps the viewbox's aspect ratio, so a fixed 100 × 100 path could not stretch to the panel. The skin passes its own size and gets path data that fits exactly.
- Appearance can follow the system or be forced light or dark (`App.theme`); saved with the equalizer settings.
- A headless integration test drives the built-in skin's callbacks against the app (`Player::silent` plays into nothing at real-time speed), so the wiring is tested without a window or audio device.
- CPU while playing: 1.9 %.

## Results from M10

- The audio callback copies played samples (after the equalizer, before volume, mixed to mono) into a lock-free ring buffer, only while visualization is wanted. A 2048-point FFT with a Hann window gives log-spaced bars from 40 Hz to 16 kHz in dBFS, with instant rise, smooth fall and peak markers; the oscilloscope shows the last 10 ms.
- `Visualizer` global in the skin API: the skin chooses its bar count; clicking cycles spectrum, oscilloscope, off. Frames run on their own timer, only while something plays (and until the bars have fallen), so a paused or stopped player does not redraw.
- **Cost:** every frame redraws the whole window. Measured on an Apple Silicon MacBook while playing: visualization off 1.9–2.2 % CPU, spectrum at 30 fps 8.6–10 %, at 60 fps 11–15 %. Skia (14 %) and the software renderer (38 %) were no better than FemtoVG, and Slint's `cache-rendering-hint` on the static parts did not help. A profile shows about 60 % of render time in walking and drawing the item tree and 40 % in presenting the GL surface. The default is 30 fps (`visualizer_fps`); turning visualization off brings CPU back to about 2 %.
- During the measurements CoreAudio twice reported buffer under/overruns at the moment the process was killed under load; they could not be reproduced in four further runs and did not occur during playback.

## Results from M11

- Skins come as a single `.slint` file, a folder (`skin.slint`, an optional `skin.toml` manifest, images, fonts, imported files) or a `.freyaskin` package (a zip of a folder). Packages are unpacked to a cache folder keyed by path, size and modification time; unpacking rejects paths outside the folder and limits file count and size. A manifest asking for a newer API version is refused with a clear message.
- The skin picker (`F2`, `App.show-skins()`) is Freya's own window, like About, so it works with any skin. It lists the built-in skin and everything in the skins folder, installs packages and opens the folder. Switching skins rebuilds the window in place: playback, playlist, position and cover art are kept.
- A skin used from a file or folder is checked for changes once a second and reloaded on save; compile errors keep the current skin and show in the picker. A saved skin that no longer loads falls back to the built-in skin at startup.
- `freya skin check` and `freya skin pack` support authors; [skins.md](skins.md) documents the API. The Mini skin shows that a skin can use only `Player`.

## Results from M12

- The library is an SQLite database (`library.sqlite3` in Freya's data folder, bundled SQLite) holding each track's path, size, modification time and tags, plus an FTS5 table of words for searching. It only holds what can be read back from the files, so a database from an older layout is simply rebuilt by the next scan.
- Scans run on a background thread: unchanged files (same size and modification time) are skipped, new and changed files have their tags read by up to eight threads, and changes are committed every half second so the library fills up visibly. Files under a folder that is missing (an unplugged drive) are kept. Freya scans at startup and when folders change; watching the folders while running is left for later.
- Search: every typed word must start a word of the artist, album artist, album, title, genre or file name (FTS5 prefix queries, diacritics ignored), so "beyonce" finds "Beyoncé". Typed text is quoted, so query syntax cannot cause errors.
- `Library` global in the skin API (an addition to v1): browsing artists → albums → tracks, search, play or enqueue any row, folders and scan status. The built-in skin has Playlist and Library tabs.
- **Measured** on an Apple Silicon MacBook, release build, 10,000 files on the internal SSD: first scan 0.55 s, a scan with nothing changed 63 ms, search 2 ms, list of artists 0.5 ms. In the test suite, with 12,000 tracks: every query under 3 ms against the goal of 50 ms.

## Results from M13

- `Player::play` takes `http://` and `https://` URLs. A network thread (ureq, rustls) reads the stream into a buffer of up to 1 MiB; playback starts once two seconds of audio are buffered, and buffers again if the network falls behind. The decoder never waits on the network directly: playing something else interrupts any wait at once, and a station that sends nothing for 15 seconds is given up on.
- ICY metadata (`icy-metaint`) is taken out of the audio and each `StreamTitle` is kept in place in the buffer, so a new title shows when its song is heard (within a quarter of a second), not when it arrives. The timeline gets a new segment for the same track, so position carries on. Chained Ogg streams, as Ogg stations send, get a new decoder and their new Vorbis comments at each song.
- Station playlists (`.pls`, `.m3u`) are downloaded in the background; their entries keep the station's title whole. HLS playlists are refused with a clear message.
- Skin API additions: `Player.live`, `Player.error` (any track that fails to play), `Playlist.add-url`. The built-in skin has "Play stream URL…", shows "Live" instead of the remaining time, and shows errors in red.
- Tested against a local station in the test suite (titles, interruption of a silent station, station playlists through the skin), and by hand against SomaFM's Groove Salad in MP3 and AAC: playback starts after 0.8 s and titles change with the songs.

## Results from M14

### Visualization CPU

Measured on an Apple Silicon MacBook, release build, built-in skin at 560×680, a test signal that changes the spectrum every frame (CPU time over ten seconds, volume 0):

| | Before | After |
|---|---|---|
| Visualization off | 2.5 % | 2.4 % |
| Spectrum, window in front (30 fps) | 13.4 % | 11.1–11.4 % |
| Spectrum, another app in front (15 fps) | 13.4 % | 7.9 % |
| Spectrum, window hidden or minimized | 13.4 % | as off: frames stop |

- The spectrum is drawn as two `Path` elements whose data Freya computes (`Visualizer.bars-path`, `peaks-path`), instead of 48 rectangles with interpreted bindings: about 10 % less CPU while drawing.
- Frames stop while the window is hidden (winit's `Occluded`) and drop to 15 fps while it does not have focus.
- **Native spectrum (after M14):** on macOS the spectrum is now drawn by Freya in a Core Animation layer on top of the window: one sublayer per bar and peak marker, moved each frame, while Slint only redraws for the position (2 frames a second). The skin places a `NativeSpectrum` component, which reports where it is and draws with Slint where Freya cannot. With the window in front: **3.4–3.5 % CPU, against 11.1–11.4 % before and 3.0 % with visualization off.** Checked in screenshots of Freya's window: light and dark mode, a wider window, and the oscilloscope (layer hidden).
- **Windows:** the same with Windows.UI.Composition: a `DesktopWindowTarget` on top of the window (topmost) holds one solid-color `SpriteVisual` per bar and peak marker, placed in physical pixels with the window's current scale. Cross-compiled and linted in Docker, but **not yet run on Windows**: if composition cannot be set up, Freya logs why and the skin draws the spectrum itself.
- **Linux:** on Wayland, a subsurface of the player's surface (sharing winit's connection), painted into two shared-memory buffers and taking no input; on X11, a child window with an empty input shape, drawn through a pixmap and filled with the skin's `background-color`. Run in Docker by `ci/check.sh gui` on virtual screens (Xvfb with OpenGL in software; headless Sway with Slint's software renderer), with the layer off and on: X11 48.8 % → 8.2 % CPU, Wayland 7.6 % → 2.6 %; screenshots show the bars in place. Not yet run on a real Linux desktop. `FREYA_NATIVE_SPECTRUM=off` turns the layer off.
- Found along the way: Freya refused to start without a sound device (it now plays silently in real time and says so); souvlaki's MPRIS thread panicked without a D-Bus session (the controls are now skipped then); the `.deb` lacked the X11 and Wayland libraries winit loads; Weston 9's headless backend crashes Slint's software renderer even without the layer, so the test uses Sway.
- What remains without the native layer is a fixed cost of redrawing a window with FemtoVG on macOS: an almost empty skin costs 5.5 percentage points at 30 fps, independent of window size; the built-in skin adds about 4. The profile shows little work in Freya or Slint, so most of it is OpenGL (emulated on Metal) presenting frames. Tried and rejected: the WGPU version of FemtoVG (in Slint 1.18 it never draws a frame on macOS), Skia and the software renderer (M10). A renderer with partial redraws would be the real fix.

### Opus

- Opus files and Ogg Opus streams decode with libopus, registered alongside Symphonia's own decoders. A one-second fixture (made with libopus, with Vorbis comments) plays to within one 20 ms frame of its exact length, with tags.

### System media controls

- Freya connects to Now Playing on macOS, the media overlay on Windows and MPRIS on Linux: title, artist, album or station, length, cover art (written as a PNG to Freya's cache folder) and play state. The system moves the position along by itself; Freya only reports it when playback changes or the position jumps. Media keys and the system's controls play, pause, skip, seek and, through MPRIS, set the volume.
- First built on `souvlaki`; replaced after M14 by Freya's own thin integration (`gui/system_media/`), which cut about 60 crates, among them an old zbus 3, `windows 0.44` and the unmaintained `derivative` and `block 0.1.6` (risk 9). One small `Controls` per system sits behind the same interface: the MediaPlayer framework through `objc2-media-player` on macOS, SystemMediaTransportControls through the `windows` crate Freya already used, and MPRIS over the zbus 5 that Slint already brings. MPRIS now also reports Freya's real volume.
- Updating is cheap: a track that plays sends three updates in total, and CPU is unchanged. Media keys cannot be pressed from automated tests. On macOS the keys, the Now Playing widget and seeking in it were tried by hand (2026-10-16); on Linux the MPRIS interface was driven with playerctl in Docker (status, metadata, position, pause, seek, volume, next, previous, stop, quit, and the change signals); the Windows overlay is built and linted but not yet tried on a Windows machine.

### Packaging

- cargo-packager makes `Freya.app` and a `.dmg` on macOS (15 MB), an `.msi` on Windows and an AppImage and `.deb` on Linux, with the app icon (rendered to PNGs and an `.ico` from `assets/icon-art.png` by `ci/make-icons.swift`). See [PACKAGING.md](PACKAGING.md).
- Built and started from the bundle on macOS. Linux and Windows are checked locally in Docker with `ci/check.sh` (no GitHub until release): on Linux all tests pass and the `.deb` and AppImage install and run on a clean Ubuntu 22.04; for Windows, a MinGW cross-build passes clippy and links. The MSVC build, the `.msi` and x86-64 Linux packages still need a run on those systems.
- Found by the local checks: the `.deb` declared no dependencies (it now needs ALSA, fontconfig, xkbcommon, EGL and GL), the Windows-only console code broke the `unsafe` lint, and libopus needs `libssp` when cross-built with MinGW.
- Found while testing the bundle: quitting from the system (Cmd+Q, the Dock) ended the process without returning from the event loop, so settings and the playlist were not saved. Freya now also saves in winit's `exiting` hook.
- Windows release builds are window apps (no console window); started from a terminal, they attach to it so `freya play` and `freya skin` still print. A terminal does not wait for a window app, though, so the installer also puts `freya-cli.exe` next to it, a console program that runs Freya in the terminal, waits for it and passes on its exit code, and adds Freya's folder to the PATH: `freya-cli play song.mp3`.
- Not done: signing and notarization (they need the owner's certificates), and the bundle identifier `app.freya.player` is a placeholder.

## Results after M14: CPU and memory

Measured on an Apple Silicon MacBook, release build, 560×680 window in front, volume 0:

| | Before | After |
|---|---|---|
| Idle (nothing plays) | ~1.1 % | 0.20 % |
| Playing, no visualization | 2.5 % | 2.2 % |
| Playing, spectrum | 3.0 % | 2.5 % |
| Binary size | 39.4 MB | 29.2 MB |

- The audio device is stopped after five seconds with nothing playing, so it and the system's audio service can rest; playing, seeking or stopping starts it again (in about 20 ms) before the engine asks it to drop its buffer.
- The app's timer runs 30 times a second only while something plays or the library is read, otherwise 5 times.
- The position is shown in whole seconds, so the window redraws once a second while playing instead of twice.
- Release builds use whole-program optimization (`lto = "fat"`, one codegen unit): 26 % smaller, at about three minutes per release build.
- **The built-in skin is compiled into Freya** (`freya/build.rs`, `slint-build`) instead of read by the interpreter. Slint's interpreter keeps the compiler's data for its own tools, about 30 MB for this skin. The app still talks to every skin by name: `SkinWindow` is either the compiled skin or an interpreted one, and `builtin_skin.rs` maps the skin API, listed once in a table, to the generated Rust methods; a test checks the table against the API. Other skins, and the built-in one started with `--skin skins/freya`, are interpreted as before.

| | Before | After |
|---|---|---|
| Memory (footprint) | 101 MB | 63 MB |
| of which heap | 48 MB | 16 MB |
| CPU playing, spectrum | 2.5 % | 2.1 % |
| CPU playing, no visualization | 2.2 % | 1.6 % |
| CPU idle | 0.20 % | 0.10 % |
| First frame | ~360 ms | 319 ms |

- What remains of memory: about 23 MB of window buffers (GPU; they grow with the window), 16 MB of heap, and code and mapped files.

## Results: CUE sheets

A disc ripped as one audio file with a CUE sheet next to it (`Album.flac` + `Album.cue`) is
listed and played as its tracks, in the library and in the playlist.

- **Reading sheets** (`freya-library/src/cue/`): a small parser of our own, no new crate. It
  reads FILE, TRACK, INDEX 01, TITLE, PERFORMER and REM GENRE, DATE and DISCNUMBER, and skips
  the rest. Text is UTF-8 (with or without BOM), UTF-16 with BOM, or else Windows-1251 or
  Windows-1252: Cyrillic words are runs of bytes from 0xC0 up, while Western European text has
  its accented letters one at a time. The gap before a track (INDEX 00) is played at the end
  of the track before, as most players do. Sheets often name the file wrongly (a `.wav` that
  became a `.flac`); the file is then found by its stem, by the sheet's own name, or as the
  folder's only audio file. "Artist - Title" given as both title and performer is split. A
  sheet without a disc number takes one from its name (`[CD2]`), unless the album title has it.
- **Which file is what:** a file that a sheet cuts into tracks is replaced by them. A FILE
  listed as one track from the start is left as it is, with its own tags (some sheets list a
  folder of files that are tracks already). When two sheets cut the same file, the one named
  after it wins.
- **Library:** a row says what it was read from (`source`: the audio file, or the sheet) and,
  for a track of a sheet, which part of the file it is (`start_ms`, `end_ms`). A sheet's stamp
  covers the sheet and its audio files, so editing either reads the disc again. Tracks take the
  sheet's tags, and the album, year and genre of the file where the sheet says nothing.
  Layout version 2.
- **Playing:** `Player::play` takes a `Media`: a path, optionally with where to start and stop
  and tags to show instead of the file's. The source seeks to the start and stops at the exact
  end frame, keeping what it decoded past it. When the next track is the part of the same file
  that follows, decoding simply goes on, so the tracks of a disc play without a gap and without
  reopening the file. Position, length and seeking count from the track's start.
- **Playlist:** entries carry their part. M3U files keep it in a `#FREYA-PART:start,end` line
  before the path, which other players ignore (they play the whole file). PLS cannot say it,
  so a track of a sheet is saved there as its whole file.
- **Tested:** the parser, encodings, finding files and sheets with generated files; a scan of a
  generated WAV with a sheet (tracks, editing the sheet, removing it); the engine with
  generated WAV and the FLAC fixture: exact lengths, gapless parts at the output's rate and
  resampled, parts across FLAC packets, seeking within a part. On the user's collection (read
  only, Freya in an isolated home folder, volume 0): 22 discs became 435 tracks with their
  real artists, and a sheet cutting a FLAC disc into 4-second tracks played them in turn with
  the right titles in Now Playing. The scan of the folder took 4.2 s, most of it walking a
  slow external disk.
- **Not done:** a CUE sheet embedded in a FLAC file's tags is not read. (Monkey's Audio, left
  out here at first, came next; see below.)

## Results: Monkey's Audio

Many CUE rips are `Album.ape`, which Symphonia cannot decode: 12 discs in the collection above.

- **Choice:** a decoder of Freya's own (`freya-decode/src/ape/`, about 1270 lines plus 230 of
  tests) over a crate. `ape-decoder` 0.3.2 decoded 9 of the 12 discs exactly but failed every
  frame of the 3 made with version 3.97 (it only has the entropy coder of 3.99 on, yet accepts
  older files), and comes from one publisher who released it in a day and not since.
  `oxideav-ape` 0.0.4 decoded them all but wants the whole file in memory (300-400 MB a disc).
  Freya's own needs no new dependency, so nothing to audit.
- **What it decodes:** files from version 3.95 (2002) on, both header layouts, all five
  compression levels, mono and stereo, 8, 16 and 24 bits. Older files, more channels, 32-bit
  and floating-point samples are refused with a message. It plugs into Symphonia as a format
  reader and a decoder, so tags (APEv2, through Symphonia's probe), seeking and the gapless
  parts of CUE sheets work as for FLAC; the library reads tags and length through lofty.
- **Frames:** a frame holds up to 294912 samples per channel, almost seven seconds. The reader
  hands each out in packets of 4096, which the decoder works through one at a time, so the
  work per packet stays small even in a debug build (about 6x real time there, against a
  quarter-second buffer). Each frame's CRC is checked at its end; a damaged frame is reported
  once and the rest of it is silence, so the position stays right. Seeking starts at the frame
  that holds the position and decodes up to it.
- **Tested:** 13 small fixtures, made once with `oxideav-ape`'s encoder from the WAV fixtures
  and from a synthetic signal, and checked with both crates (see
  `tests/fixtures/ape/README.md`): exact samples at every level and bit depth, silent and
  identical-channel frames, seeking, a damaged frame, tags, and parts of a file. On the
  collection (read only): all 12 discs, 3.97 and 3.99, Fast to Extra High, decode with every
  frame's CRC right and the exact length, at 130-150x real time including reading from the
  external disk (`decodes_real_files`, ignored by default); two of them played through the
  engine as 22 consecutive parts each came out sample-exact, and a part on its own as well
  (`plays_real_files_in_parts_without_a_gap`). In the app, in an isolated home folder at
  volume 0: the library scan listed all 12 discs as albums of their tracks, and a disc's sheet
  given on the command line played without errors.
- **Not done:** no file older than 3.97 or at level Insane was at hand from a real encoder;
  Insane is covered by the fixture only.

## Results: the hologram (U7)

Measured on an M-series MacBook, in a 1400 × 900 point box on its Retina screen (2800 × 1800
pixels), with `cargo test -p freya frame_cost -- --ignored --nocapture`:

| | CPU a frame | Graphics card a frame | At 120 frames a second |
|---|---|---|---|
| Everything at full resolution | 38 µs | 16 ms | 0.45 % of a core; 192 % of the graphics card, so not possible |
| The city at a quarter of the resolution | 34 µs | 3.0 ms | |
| Reading only the pose shown | 35 µs | 2.8 ms | |
| The city drawn 30 times a second | 27 µs | 1.8 ms | 0.3 % of a core, 22 % of the graphics card |

The city behind her was the work; she costs about 0.3 ms a frame. In Freya the drawing thread
logs its own CPU use with `RUST_LOG=freya::gui::hologram=debug`; it ran at the display's
120 Hz, and now at 60 (see below). It used to take several seconds to appear: scaling the poses on the CPU took four.
Uploaded at their own size, the five poses take 50 ms; with Metal and the shaders, all is
ready about 55 ms after Freya starts (240 ms when the shaders are not yet cached), on its own
thread and before the view is shown.

## Results: the full-screen visualizer and CPU, round two

The visualizer can fill the screen for a TV (`F`, the full-screen buttons, or a double-click):
what plays below it in large letters, and the controls, the visualizations and Up Next while
the mouse moves. Measured with it, on an M-series MacBook at full screen, playing a FLAC file,
release build, CPU as a share of one core:

| | Before | After |
|---|---|---|
| Queue view, no visualization | about 5 % | 1.1 % |
| Nothing playing | | 0.2 % |
| Full screen, spectrum | 6.7 % | about 3 % |
| Full screen, oscilloscope | 65 % | 2.9 % |
| Full screen, hologram | 17 % CPU, 17 % of the graphics card | 9.4 % CPU, 10 % of the graphics card |

The queue view and idle are measured with the built-in skin as compiled into Freya; the
full-screen rows with the skin read from its folder, which costs a little more.

- **The oscilloscope** was drawn by Slint, which on macOS draws on the CPU: its whole box, 30
  times a second. It now has a layer of its own like the spectrum (`NativeOscilloscope`, Core
  Animation on macOS), and the graphics card draws the line.
- **The hologram** shows each frame at least 1/60 s instead of at the display's 120 Hz. What it
  costs now is mostly the system handing frames to the screen (Metal and Core Animation
  threads, half of it in the kernel), about 0.1 ms of CPU a frame.
- **The audio engine** woke every 10 ms while its buffer was full, to top it up a little, and
  its channel spun a while before sleeping each time: half of Freya's CPU while playing. It
  now sleeps until the buffer is half empty, at most 50 ms; commands still wake it at once.
- **Redrawing the window** cost about 26 ms for any change, as softbuffer handed every frame to
  Core Animation as a new image to copy and color-convert on the CPU. Freya now builds with a
  patched softbuffer (see `vendor/README.md`) that keeps the pixels between frames, so Slint
  redraws only what changed, and shows them through IOSurfaces.
- **The time** shown while playing changes every second. Inside the player bar's layout, each
  change laid out the whole window again, and Slint redrew both lists' scroll bars, about 180,000
  pixels, though nothing moved: Slint marks everything that depends on a property as changed
  when it is set, without comparing values. The times are now drawn over fixed slots, outside the
  layout; a second now redraws a few thousand pixels.
- **Waking less:** the app's tick ran 30 times a second while playing, though the position
  shown moves once a second; it now runs five times a second, playing or not, and media keys
  wake it at once. The audio callback asks for 1024 frames (21 ms) where the device allows,
  rather than the usual 512, halving how often the audio thread wakes.
- **The spectrum** on macOS was one Core Animation layer per bar and per peak marker, moved
  every frame; it is now two shape layers, one path each. Freya spends a little more (0.5
  points) building the paths, the window server about 2 points less, and the graphics card
  draws the shapes (about 1.5 points more of it).
- **Tried and dropped:** pacing the hologram by sleeping and presenting plainly, instead of
  `presentDrawable:afterMinimumDuration:`, cost the same.
- **Assembler** was considered, and would not help: decoding FLAC takes about 0.03 % of a core,
  the audio output about 0.05 %, and the resampler's FFTs, which use rustfft's hand-written
  NEON (SIMD) code already, about 0.2 %. What
  cost was how often things woke and how much was copied, not how fast code ran; the
  hologram's shader runs on the graphics card, whose instruction set Apple does not publish.

## Results: client and server, K1 and K2 (2026-10-20)

- **`freya-protocol`** holds the shared data and the API as two lists of calls: what the
  library holds and what the user changes in it (`LibraryData`), and what the server is asked
  to do (`ServerControl`). The traits, the server's dispatch and the client's remote calls are
  all made from them, so a call is written once. Each argument goes as JSON in its owned form
  and is lent to the call; answers that were maps keyed by tuples are lists of pairs.
- **`freya-server`** is a program and a library. Its `Service` runs scans, the folders'
  watch, the schedule, what is asked of the internet, playlists and Last.fm scrobbling, and
  tells clients what happens as a stream of events, one JSON line each, starting with whether a
  scan runs. Its HTTP server is Freya's own, about 400 lines on `httparse` (already trusted),
  so no new crates came in. It answers only Freya's clients: a request with an `Origin`, a
  `Host` other than this computer's, or a body that is neither JSON nor bytes is refused, so a
  web page cannot call it before clients log in (K4).
- **`freya-client`** calls a server over HTTP with `ureq`, follows its events and connects
  again when they stop, starts `freya-server` beside it when none answers on this computer,
  and stops one of another version first, so an update does not leave the old one running.
  It keeps pictures of a server on another computer by their checksum.
- **Data**: the server keeps the library, pictures, playlists, its settings and Last.fm's
  session, queue and user in `…/Freya/server/`, taking each in from Freya's folders the first
  time it has none of its own.
- **Packages** carry `freya-server` beside Freya on every platform; on macOS it is signed
  inside the app before the app.
- Last.fm's web service is `freya-lastfm`, used by the server for what it says of artists and
  for scrobbling.

## Results: every part measured, and scans in a process of their own (2026-12-12)

Measured on an Apple M2 Pro with release builds, the sound at volume 0, and a made-up library:
12,437 tracks in 1,036 albums by 300 artists (3.6 GB), a 1000 × 1000 cover in every album.

| Part | Measured |
|---|---|
| Server, first scan | 5.0 s (tags 0.5 s, covers 4.3 s); 30 s of CPU on eight threads |
| Server, a scan that finds nothing changed | 88 ms |
| Server, at rest | 14 MB; 0.1 % of a core; answers 25 ms after it starts |
| Server, memory after a first scan | 179 MB, and 80 MB from 2.5 minutes on |
| Server's answers (TLS, no delay) | under 12 ms each, but all tracks (4.5 MB of JSON): 68 ms first, 12 ms again |
| Decoding | 60 to 8,000 times real time by format; FLAC to Opus 104 to 122 times |
| Freya, start to window | 0.5 s |
| Freya, idle, and playing with the queue shown | 0.5 % and 1.2 to 1.5 % of a core |
| Freya, memory with the library connected | 137 to 160 MB |
| Freya, a view until its rows are there | under 40 ms, but Genres the first time, with its covers: 173 ms |
| Freya, 60 covers of the grid | 355 ms |

- **The worst was the server's memory after a scan**: thirteen times what it holds at rest,
  with 5 MB of it in use. A cover is decoded and scaled in blocks of 1 to 9 MB, 13 MB an album
  at most, on eight threads, and macOS's allocator keeps such blocks when they are freed. It
  gives some back in the minutes after, and no more from 2.5 minutes to five.
- **Each scan now runs in a process of its own** (`freya_server::scans`): the server starts
  its own program with `--scan`, and the system has all of the scan's memory back when it
  ends. **The server holds 15 MB while the same scan runs, right after it and five minutes
  on**: a twelfth of the 179 MB, a fifth of the 80 MB. The scan takes as long, 5.0 to 5.3 s
  where it took 4.9 to 5.1, and its process holds 183 MB at most, as the server did (181 MB).
  Having given every picture to a client whose caches were empty, the server holds 18 to
  19 MB.
- **How**: the scan is told what to do on its input, as JSON, the user's fanart.tv key with
  it, so no other program sees it; what happens comes back on its output, an event a line,
  and what it logs on its errors' stream, into the server's log as before. Its input closed
  stops it, which the system does when the server ends, so no scan outlives its server; one
  that does not stop in 30 s is ended. A process that ends without saying how the scan went,
  brought down by a file or ended from outside, is a scan that failed, and the server runs
  on. A program an update put in the server's place, of another version, does not touch the
  library. Asking the internet and making albums' colors run there too. Tests of other
  things scan on a thread, as before.
- **Tried first, and not kept**: large blocks mapped from the system by themselves and
  unmapped when freed, by an allocator of the server's own. The server held 47 MB after the
  scan, the rest being small blocks the system's allocator keeps as well: SQLite's pages
  while the scan writes (19 MB), the tags and paths read (8.5 MB at most), and what it holds
  around them; mapping from 16 KB instead of 256 KB took none of it away. With scans apart
  it only lowered what the scan's process holds at most, 183 to 146 MB, for 0.2 s more, and
  listing all tracks took 14 ms where it takes 12.
- Measured on macOS alone. The tests run on Linux and Windows too, the scan's process among
  them; the one that ends that process from outside runs on macOS and Linux.

## Risks and open questions

1. **Slint's licence:** the royalty-free licence requires visible attribution. Accepted on 2026-10-10; fulfilled in M8 by Freya's About window, which credits Slint independent of the skin.
2. **Interpreter performance:** loading `.slint` at runtime adds startup time. To be measured in M7; the goal is under 300 ms to the first frame.
3. **API stability:** the skin API must be versioned from day one, otherwise every change breaks existing skins.
4. **macOS and OpenGL:** FemtoVG uses OpenGL, which is deprecated on macOS. The alternatives are Skia (large C++ dependency) or Slint's software renderer. Decided in M7 with measurements.
5. **Opus** pulls in libopus (C, built with CMake) through `symphonia-adapter-libopus`, behind the default `opus` feature of `freya-audio`. Chosen in M14 over the young pure-Rust decoders; revisit if Symphonia gains Opus.
6. **Name clash:** an unrelated Rust GUI library is also called Freya (`freya` on crates.io). Our crates are never published (`publish = false`), so this only matters if we ever publish.
7. **Visualization CPU:** solved with the native spectrum layer: measured on macOS (3.5 % in front, as low as visualization off) and on virtual Linux screens; Windows is built but has not run on a Windows machine yet.
8. **Radio limitations:** servers that answer with Shoutcast 1's `ICY 200 OK` status line instead of `HTTP/1.x` are not understood by the HTTP library; a dropped connection is not reconnected (the next playlist entry plays instead, which for a station playlist is the next mirror); HLS streams are not supported. To revisit if they turn out to matter.
9. **Old macOS dependency:** `souvlaki` (system media controls) pulled in `block 0.1.6`, which Rust warns will be rejected by a future compiler version. Solved: souvlaki was replaced by Freya's own integration on `objc2`, and `block 0.1.6` is gone.
10. **Monkey's Audio (APE):** many older CUE rips are `.ape`, which Symphonia cannot decode. Solved with a decoder of Freya's own (see "Results: Monkey's Audio"). Files before version 3.95 (2002) remain unsupported.

## Test strategy

- Unit tests for audio, playlist, formats and presets (the existing 33 tests in `freya-audio` and `freya-library` are kept).
- Every skin in the repository is loaded in tests and must compile without errors against the current skin API.
- Screenshot tests: the built-in skin is rendered with Slint's software renderer and compared against reference images.
- The audio engine is still tested with a null output.
