# Game List Handheld

[![CI](https://github.com/briansunter/gamelist-handheld/actions/workflows/ci.yml/badge.svg)](https://github.com/briansunter/gamelist-handheld/actions/workflows/ci.yml)
[![Release](https://github.com/briansunter/gamelist-handheld/actions/workflows/release.yml/badge.svg)](https://github.com/briansunter/gamelist-handheld/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-7c5cff.svg)](LICENSE)

A native, 60fps [ROCKNIX](https://rocknix.org/) client for **[Game List](https://gamelist.thoughtbubble.dev)** built for 640×480 4:3 retro handhelds like the **Anbernic RG35XXSP** (Allwinner H700 `aarch64`) and other `aarch64` ROCKNIX devices.

Browse your synced Game List collections with cover art, inspect **in-game IGDB screenshots & artwork fullscreen**, rate games `0–10`, manage **The Pad** (`Bookmarked`, `Queued`, `Playing`, `In Library`, `Played`, `Finished`), search the IGDB catalog with a built-in D-pad on-screen keyboard, **discover & auto-import all games on your SD card into any list** (with strict platform verification and duplicate-match review), and **find & launch matching ROMs and PortMaster ports directly from your handheld**.

<p align="center">
  <img src="docs/demo.gif" width="76%" alt="Game List Handheld walkthrough video showing Home, Cover Art Grid, Chrono Trigger IGDB screenshots, Launch Picker, On-Device ROM Discovery with Disney's Aladdin SNES vs Genesis review, and GitHub Releases update popup" />
  <br />
  <sub><strong>60fps walkthrough:</strong> <a href="docs/demo.mp4">Watch full 1280×960 60fps MP4 (<code>docs/demo.mp4</code>)</a></sub>
</p>

<p align="center">
  <img src="docs/screenshots/01-home.png" width="49%" alt="Home dashboard with Now Playing hero and 6-item Pad quick lists" />
  <img src="docs/screenshots/03-collection-grid.png" width="49%" alt="3-column cover art grid with real box art and playable ROM badges" />
</p>
<p align="center">
  <img src="docs/screenshots/05-game-detail.png" width="49%" alt="Game Detail screen with 6-item Pad, rating bar, Play button, and IGDB screenshots strip" />
  <img src="docs/screenshots/06-game-screenshots.png" width="49%" alt="Fullscreen IGDB game screenshot viewer" />
</p>
<p align="center">
  <img src="docs/screenshots/12-device-discovery.png" width="49%" alt="On-Device ROM discovery with platform-verified matches, Auto-Import badge, and duplicate review alerts" />
  <img src="docs/screenshots/13-duplicate-review.png" width="49%" alt="Duplicate & platform-mismatch review modal asking the user to pick the exact SNES vs Genesis release" />
</p>

<details>
<summary><strong>More screenshots (Lists, Split View, Launch Picker, Quick Manage, Discover, Settings, On-Screen Keyboard)</strong></summary>

<p align="center">
  <img src="docs/screenshots/02-lists.png" width="49%" alt="Lists manager showing built-in and custom collections" />
  <img src="docs/screenshots/04-collection-split.png" width="49%" alt="Split list view with live cover and review preview" />
</p>
<p align="center">
  <img src="docs/screenshots/07-launch-picker.png" width="49%" alt="Local ROM launch picker modal" />
  <img src="docs/screenshots/08-quick-manage.png" width="49%" alt="Quick Manage modal with Play on Device and Pad toggles" />
</p>
<p align="center">
  <img src="docs/screenshots/09-discover.png" width="49%" alt="Discover catalog browser with quick presets" />
  <img src="docs/screenshots/10-settings.png" width="49%" alt="Settings with Large Text mode, Swap A/B, and ROM scanner" />
</p>
<p align="center">
  <img src="docs/screenshots/11-osk.png" width="49%" alt="Built-in D-pad On-Screen Keyboard" />
</p>

</details>

## Highlights

- **Built for Small 4:3 Screens**: Crisp **Large Text** mode (on by default for 3.5" 640×480 panels) with a spacious 3-column cover grid, high-contrast typography, and an optional Compact 4-column mode.
- **Zero Fragile Dependencies**: Single ~6 MB `aarch64` binary with pure-Rust 2D rendering (`tiny-skia`), embedded open-source fonts (`fontdue` + Recursive), pure-Rust JPEG/PNG/WebP cover decoding, and pure-Rust TLS (`rustls` + `webpki-roots`). Dynamically links **only** ROCKNIX's system `libSDL2-2.0.so.0` and `glibc`.
- **In-Game Screenshots & Artwork Gallery**: Fetches IGDB screenshots and artwork from `/api/games/{id}/media`, renders a live 3-thumbnail preview strip on Game Detail, and opens a fullscreen 640×480 lightbox (`A` or `R1`) with instant `L/R` flipping and on-disk caching.
- **Full Game List Sync**: Syncs the complete 6-item Pad (`Bookmarked`, `Queued`, `Playing`, `In Library`, `Played`, `Finished`), custom collections, ratings (`0–10`), start/finish dates, home pins, and personal reviews via the [Game List HTTP API](https://gamelist.thoughtbubble.dev/api-docs/index.html) (`Authorization: Bearer glk_...`).
- **Offline-Ready Cache**: Caches your last synced library and cover art on your SD card (`gamelist/cache/`) so browsing stays instant without Wi-Fi.
- **On-Device Game Discovery & Auto-Import**: Press **SELECT** from Home or Lists (or open **Settings → Discover Device Games**) to scan every system under `/storage/roms/*`, deduplicate multi-region/multi-disc files, verify matches strictly by **title AND console platform**, and bulk-import verified games into any existing or new list via `POST /api/imports`. Enable **Auto-Import Device** to automatically import newly added SD card ROMs on boot/rescan, while **duplicate titles and platform mismatches** (like *Disney's Aladdin* SNES vs. Genesis) are never guessed — they are flagged `? REVIEW` so you can pick the exact release or skip them.
- **In-App GitHub Releases Auto-Updater**: Checks [GitHub Releases](https://github.com/briansunter/gamelist-handheld/releases) in the background on launch, shows an **`Up vX.Y.Z`** badge when a newer release is available, and lets you download, SHA-256 verify, and restart cleanly right from **Settings → App Update** (or enable **Auto-Update on Boot** for hands-free updates; preserves `config.toml` and `cache/`).
- **Direct ROM & Port Launching**: Parses ROCKNIX's `es_systems.cfg`, scans `/storage/roms/*` (including PortMaster `.sh` ports), marks playable games with `▶ GBA` / `▶ SNES` / `▶ PORT` badges, and hands off cleanly to `/usr/bin/runemu.sh` — returning right back to Game List when you exit the game.
- **Built-in Demo Showcase**: Explore the full UI immediately before adding an API key.

## Related Game List Links

- **Game List Web App**: <https://gamelist.thoughtbubble.dev>
- **Interactive REST API Docs**: <https://gamelist.thoughtbubble.dev/api-docs/index.html>
- **OpenAPI 3.1 Specification**: <https://gamelist.thoughtbubble.dev/openapi.json>
- **Privacy Policy**: <https://gamelist.thoughtbubble.dev/privacy.html>
- **ROCKNIX**: <https://rocknix.org/>

## Quick Start

Get up and running on your ROCKNIX handheld in 2 minutes:

### 1. Install on ROCKNIX
1. Download `gamelist-handheld-rocknix-aarch64.zip` from **[Releases](https://github.com/briansunter/gamelist-handheld/releases/latest)** (or build it yourself — see [docs/BUILDING.md](docs/BUILDING.md)).
2. Extract `GameList.sh` and the `gamelist/` folder into `/storage/roms/ports/` on your ROCKNIX SD card (via SMB, SFTP, or SD card reader):
   ```text
   /storage/roms/ports/
   ├── GameList.sh
   └── gamelist/
       ├── gamelist-rocknix
       └── config.example.toml
   ```

### 2. Connect Your Game List Account
1. Open **[Game List](https://gamelist.thoughtbubble.dev) → Account → API Keys** and create a key (**`write`** scope to edit lists, import ROMs, and rate games; **`read`** for browse-only).
2. Copy `gamelist/config.example.toml` to `gamelist/config.toml` and paste your key:
   ```toml
   server_url = "https://gamelist.thoughtbubble.dev"
   api_key = "glk_your_api_key_here"
   swap_ab = false
   large_text = true
   demo_mode = false
   grid_view = true
   auto_import_list_id = ""
   auto_check_updates = true
   auto_install_updates = false
   ```
   *(Or skip editing files — launch the app in Demo Mode and enter your API key in **Settings** with the built-in on-screen keyboard.)*
3. On your handheld, open **Start → Game Settings → Update Gamelists**, then launch **Ports → GameList**.

### 3. Discover & Auto-Import Games on Your Device
1. Press **`SELECT`** from **Home** or **Lists** (or open **Settings → Discover Device Games**).
2. Game List scans `/storage/roms/*`, deduplicates multi-region/multi-disc files, and verifies matches strictly by **title + platform**.
3. Any duplicate titles or platform mismatches (like *Disney's Aladdin* SNES vs. Genesis) are flagged **`? REVIEW`** — press **`A`** to choose the exact release or skip it.
4. Press **`START`** to bulk-import all checked games into any existing or new list (and leave **Auto-Import Future ROMs: ON** to automatically sync new SD card games on boot).

### 4. Launch Games & Stay Updated
- **Play directly:** Games with a local ROM show a `▶ GBA` / `▶ SNES` / `▶ PORT` badge — press **`START`** on Game Detail (or **`X` → Play**) to launch via ROCKNIX and return to Game List when you exit.
- **In-app updates:** When a new GitHub Release ships, an **`Up vX.Y.Z`** pill appears in the top bar — open **Settings → App Update (GitHub)** and choose **Download & Restart** (SHA-256 verified; preserves `config.toml` and `cache/`).

## Controls (RG35XXSP / ROCKNIX)

| Button | Action |
|---|---|
| **D-Pad / Left Stick** | Navigate (with smooth console auto-repeat) |
| **A** | Confirm / Open / Toggle / Launch |
| **B** | Back / Cancel / Clear filter |
| **X** | Quick Manage game / Manage list / Backspace in OSK |
| **Y** | Search catalog / Toggle Grid ↔ Split View / New list / Space in OSK |
| **L1 / R1** | Switch tabs (`Home`, `Lists`, `Discover`, `Settings`) / Fast page-jump in lists / OSK case |
| **L2 / R2** | Cycle sort order / Switch Discover preset |
| **START** | Sync library / Launch ROM picker (on Game Detail) / Import checked ROMs (on Device screen) / Submit in OSK |
| **SELECT** | Open On-Device ROM Discovery (Home/Lists) / Filter inside list or Device screen / Clear search |
| **SELECT + START** (or **MENU**) | Quit cleanly back to EmulationStation |

Need A and B swapped for a different handheld? Toggle **Settings → Swap A / B Buttons** (or set `swap_ab = true` in `config.toml`).

## How Local ROM Launching Works

1. On startup, Game List reads ROCKNIX's `/usr/config/emulationstation/es_systems.cfg` (plus `/storage/.config/emulationstation/es_systems.cfg` overrides) in a background thread and indexes ROMs and PortMaster `.sh` launchers under `/storage/roms/`.
2. Titles are normalized (stripping region tags like `(USA)`, `(Rev 1)`, `[!]`, articles, punctuation, and Roman numerals) and scored with platform bonuses so games like *Advance Wars* or *Slay the Spire* automatically light up with `▶ GBA` / `▶ PORT`.
3. Selecting **Play** opens the **Launch Picker** (including a manual **Search All Local ROMs on SD Card…** option for custom filenames or ROM hacks).
4. Launching writes `/tmp/gamelist_launch.sh` and cleanly closes SDL2 so [rocknix/GameList.sh](rocknix/GameList.sh) invokes `/usr/bin/runemu.sh` (honoring all your ROCKNIX cores, shaders, bezels, and saves) or the PortMaster script — then restarts Game List when you exit the game.

## Building & Contributing

- **Build from source, cross-compile for ROCKNIX, deploy via SSH, and preview on macOS/Linux**: see **[docs/BUILDING.md](docs/BUILDING.md)**.
- **Contributing guidelines**: see **[CONTRIBUTING.md](CONTRIBUTING.md)**.

## License

- Application source code: [MIT License](LICENSE).
- Bundled UI fonts: [Recursive](https://github.com/arrowtype/recursive) under the SIL Open Font License 1.1 ([assets/fonts/OFL.txt](assets/fonts/OFL.txt)).
