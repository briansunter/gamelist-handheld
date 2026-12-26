mod api;
mod app;
mod config;
mod demo;
mod gfx;
mod images;
mod input;
mod model;
mod osk;
mod render;
mod roms;
mod theme;
mod updater;

use anyhow::{anyhow, Result};
use app::{App, Modal, OskTarget, Tab};
use gfx::Canvas;
use input::{Button, InputEvent, RepeatTracker};
use roms::{normalize_title, LocalRom, RomIndex};
use sdl2::controller::{Axis, Button as CBtn, GameController};
use sdl2::event::Event;
use sdl2::joystick::{HatState, Joystick};
use sdl2::keyboard::Keycode;
use sdl2::pixels::PixelFormatEnum;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use theme::{SCREEN_H, SCREEN_W};

struct CliArgs {
    demo: bool,
    check_sync: bool,
    check_roms: bool,
    check_update: bool,
    self_update: bool,
    import_device: Option<String>,
    dry_run: bool,
    screenshot_demo: Option<PathBuf>,
    screenshot_live: Option<PathBuf>,
    record_video: Option<PathBuf>,
    windowed: bool,
    scale: Option<u32>,
}

fn parse_args() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut cli = CliArgs {
        demo: false,
        check_sync: false,
        check_roms: false,
        check_update: false,
        self_update: false,
        import_device: None,
        dry_run: false,
        screenshot_demo: None,
        screenshot_live: None,
        record_video: None,
        windowed: false,
        scale: None,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => cli.demo = true,
            "--check-sync" => cli.check_sync = true,
            "--check-roms" => cli.check_roms = true,
            "--check-update" => cli.check_update = true,
            "--self-update" => cli.self_update = true,
            "--dry-run" => cli.dry_run = true,
            "--import-device" => {
                if let Some(name) = args.next() {
                    cli.import_device = Some(name);
                }
            }
            "--windowed" => cli.windowed = true,
            "--scale" => {
                if let Some(s) = args.next() {
                    cli.scale = s.parse().ok();
                }
            }
            "--screenshot-demo" => {
                if let Some(dir) = args.next() {
                    cli.screenshot_demo = Some(PathBuf::from(dir));
                }
            }
            "--screenshot-live" => {
                if let Some(dir) = args.next() {
                    cli.screenshot_live = Some(PathBuf::from(dir));
                }
            }
            "--record-video" => {
                if let Some(path) = args.next() {
                    cli.record_video = Some(PathBuf::from(path));
                }
            }
            "--help" | "-h" => {
                println!(
                    "gamelist-rocknix — Native ROCKNIX handheld client for Game List (640x480)\n\
                     \n\
                     OPTIONS:\n\
                       --demo                       Start with built-in retro showcase library\n\
                       --check-sync                 Verify API sync and list summary\n\
                       --check-roms                 Scan local ROMs & check library matches\n\
                       --check-update               Check GitHub Releases for a newer version\n\
                       --self-update                Download & stage latest GitHub Release (ROCKNIX)\n\
                       --import-device <list>       Discover ROMs & import verified matches to <list>\n\
                       --dry-run                    Preview --import-device without modifying server\n\
                       --windowed                   Force windowed mode (default on macOS)\n\
                       --scale <1|2|3>              Window scale factor on desktop\n\
                       --screenshot-demo <dir>      Render PNG previews of all screens headlessly\n"
                );
                std::process::exit(0);
            }
            _ => {}
        }
    }
    cli
}

fn main() -> Result<()> {
    let cli = parse_args();

    if cli.check_sync {
        let (cfg, path) = config::AppConfig::load();
        println!(
            "Config: {} ({})",
            path.display(),
            cfg.normalized_server_url()
        );
        let client = api::ApiClient::new(cfg.normalized_server_url(), cfg.api_key.clone());
        let payload = client.fetch_library()?;
        let store = model::LibraryStore::from_payload(payload);
        println!(
            "Synced OK! scope={} account={} lists={} unique_games={}",
            store.payload.scope.as_deref().unwrap_or("unknown"),
            store.payload.account.email.as_deref().unwrap_or("local"),
            store.payload.lists.len(),
            store.unique_game_count()
        );
        for l in &store.payload.lists {
            println!(
                "  - {:26} {:>4} games{}",
                l.display_name(),
                l.entries.len(),
                if l.pinned { " [pinned]" } else { "" }
            );
        }
        return Ok(());
    }

    if cli.check_roms {
        let index = roms::scan_rocknix_roms();
        println!(
            "ROM Scan OK: {} ROMs/ports across {} systems",
            index.roms.len(),
            index.systems_scanned
        );
        let (cfg, _) = config::AppConfig::load();
        let cache_dir = cfg.resolve_cache_dir();
        let payload = api::load_cached_library(&cache_dir).or_else(|| {
            let client = api::ApiClient::new(cfg.normalized_server_url(), cfg.api_key.clone());
            client.fetch_library().ok()
        });
        if let Some(p) = payload {
            let store = model::LibraryStore::from_payload(p);
            let mut matched = 0usize;
            let mut samples = Vec::new();
            for g in store.games_by_key.values() {
                if let Some(m) = index.best_match(g) {
                    matched += 1;
                    if samples.len() < 12 {
                        samples.push((g.name.clone(), m.rom.system_label, m.rom.filename, m.score));
                    }
                }
            }
            println!(
                "Matched {matched} / {} library games to local ROMs!",
                store.unique_game_count()
            );
            for (gname, sys, file, score) in samples {
                println!("  [{sys:4}] ({score:3}) {gname}  -->  {file}");
            }
        }
        return Ok(());
    }

    if cli.check_update {
        println!(
            "Current version: v{} (checking github.com/{}...)",
            updater::CURRENT_VERSION,
            updater::UPDATE_REPO
        );
        match updater::check_latest_release(updater::UPDATE_REPO)? {
            Some(rel) => {
                println!(
                    "Update available: {} ({:.1} MB) — {}",
                    rel.tag,
                    rel.size_mb(),
                    rel.asset_url
                );
            }
            None => println!("Already up to date (v{}).", updater::CURRENT_VERSION),
        }
        return Ok(());
    }

    if cli.self_update {
        if !updater::supports_in_app_install() {
            return Err(anyhow!(
                "--self-update installs the ROCKNIX aarch64 release binary (run on handheld)"
            ));
        }
        match updater::check_latest_release(updater::UPDATE_REPO)? {
            Some(rel) => {
                println!("Downloading {} ({:.1} MB)...", rel.tag, rel.size_mb());
                let app_dir = updater::current_app_dir()?;
                let handoff = updater::download_and_stage_update(&rel, &app_dir, |d, t| {
                    if t > 0 {
                        eprint!(
                            "\r  {:.1} / {:.1} MB",
                            d as f64 / 1048576.0,
                            t as f64 / 1048576.0
                        );
                    }
                })?;
                eprintln!();
                println!(
                    "Staged update handoff at {} — applying...",
                    handoff.display()
                );
                // Replace current process with bash via exec so exFAT never hits ETXTBSY on the running binary
                #[cfg(unix)]
                {
                    use std::os::unix::process::CommandExt;
                    let err = std::process::Command::new("/bin/bash")
                        .arg("-c")
                        .arg(format!(
                            "/bin/bash '{}' && rm -f '{}'",
                            handoff.display(),
                            handoff.display()
                        ))
                        .exec();
                    return Err(anyhow!("Failed to exec update handoff: {err}"));
                }
                #[cfg(not(unix))]
                {
                    let status = std::process::Command::new("/bin/bash")
                        .arg(&handoff)
                        .status()?;
                    if !status.success() {
                        return Err(anyhow!("Update script exited with {status}"));
                    }
                    let _ = std::fs::remove_file(&handoff);
                    println!("Updated cleanly to {}!", rel.tag);
                }
            }
            None => println!("Already up to date (v{}).", updater::CURRENT_VERSION),
        }
        return Ok(());
    }

    if let Some(list_name) = cli.import_device {
        return run_cli_import_device(&list_name, cli.dry_run);
    }

    if let Some(out_dir) = cli.screenshot_live {
        return render_live_showcase_screenshots(&out_dir);
    }

    if let Some(out_mp4) = cli.record_video {
        return record_live_showcase_video(&out_mp4);
    }

    if let Some(out_dir) = cli.screenshot_demo {
        return render_demo_screenshots(&out_dir);
    }

    run_sdl_app(cli)
}

/// Renders all key screens of the app headlessly to 640x480 PNGs for visual QA & docs.
fn render_demo_screenshots(out_dir: &PathBuf) -> Result<()> {
    std::fs::create_dir_all(out_dir)?;
    let mut app = App::new(true);
    app.config_path = PathBuf::from("/tmp/gamelist_showcase_config.toml");
    app.config.large_text = true;
    // Populate realistic mock local ROMs so Play badges & Launch Picker are showcased!
    let mock_roms = vec![
        mock_rom(
            "/storage/roms/snes/Chrono Trigger (USA).sfc",
            "snes",
            "SNES",
            "retroarch",
            "snes9x",
        ),
        mock_rom(
            "/storage/roms/nds/Chrono Trigger (USA) (En,Fr).nds",
            "nds",
            "NDS",
            "retroarch",
            "melonds",
        ),
        mock_rom(
            "/storage/roms/snes/Super Metroid (Japan, USA).sfc",
            "snes",
            "SNES",
            "retroarch",
            "snes9x",
        ),
        mock_rom(
            "/storage/roms/gba/Legend of Zelda, The - The Minish Cap (USA).gba",
            "gba",
            "GBA",
            "retroarch",
            "mgba",
        ),
        mock_rom(
            "/storage/roms/gba/Castlevania - Aria of Sorrow (USA).gba",
            "gba",
            "GBA",
            "retroarch",
            "mgba",
        ),
        mock_rom(
            "/storage/roms/gba/Advance Wars (USA) (No Glitch Patch).gba",
            "gba",
            "GBA",
            "retroarch",
            "mgba",
        ),
        mock_rom(
            "/storage/roms/ports/Celeste.sh",
            "ports",
            "PORT",
            "portmaster",
            "portmaster",
        ),
    ];
    app.set_rom_index(RomIndex::from_roms(mock_roms, 4));

    let mut canvas = Canvas::new();
    app.toast = None;

    // 1. Home Dashboard (Large Text)
    app.set_tab(Tab::Home);
    app.home_row = 0;
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("01-home.png"))?;

    // 2. Lists Manager
    app.set_tab(Tab::Lists);
    app.lists_selected = 4;
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("02-lists.png"))?;

    // 3. Collection Cover Grid (3-col Large Text + Play badges)
    app.config.grid_view = true;
    app.open_list("list-library".into());
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("03-collection-grid.png"))?;

    // 4. Collection Split List View
    app.config.grid_view = false;
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("04-collection-split.png"))?;

    // 5. Game Detail Screen (with Play SNES button + Screenshots Strip!)
    if let Some(game) = app.store.recent_games(1).into_iter().next() {
        app.push_game_detail(game.clone());
        render::render_app(&mut app, &mut canvas);
        canvas.save_png(&out_dir.join("05-game-detail.png"))?;

        // 6. Fullscreen Game Screenshots Lightbox
        app.open_media_gallery(game.clone(), 0);
        render::render_app(&mut app, &mut canvas);
        canvas.save_png(&out_dir.join("06-game-screenshots.png"))?;
        app.modal = None;

        // 7. Launch Picker Modal (Chrono Trigger SNES + NDS)
        app.open_launch_picker(game.clone());
        render::render_app(&mut app, &mut canvas);
        canvas.save_png(&out_dir.join("07-launch-picker.png"))?;
        app.modal = None;

        // 8. Quick Manage Modal
        app.stack.pop();
        app.config.grid_view = true;
        app.open_quick_manage(game, Some("list-gba-gems".into()));
        render::render_app(&mut app, &mut canvas);
        canvas.save_png(&out_dir.join("08-quick-manage.png"))?;
        app.modal = None;
    }

    // 9. Discover Catalog
    app.set_tab(Tab::Discover);
    app.discover_selected = 1;
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("09-discover.png"))?;

    // 10. Settings & On-Screen Keyboard
    app.set_tab(Tab::Settings);
    app.settings_selected = 1;
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("10-settings.png"))?;

    app.open_osk(
        "Search Catalog",
        "Type game title...",
        "Metroid",
        80,
        OskTarget::CatalogSearch,
    );
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("11-osk.png"))?;
    app.modal = None;

    // 12. On-Device ROM Discovery (with platform-verified matches + 1 duplicate review)
    app.open_device_games();
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("12-device-discovery.png"))?;

    println!(
        "Saved 12 Large-Text, Launcher & Device Discovery screenshots to {}",
        out_dir.display()
    );
    Ok(())
}

fn run_cli_import_device(list_name: &str, dry_run: bool) -> Result<()> {
    let (cfg, path) = config::AppConfig::load();
    println!(
        "Config: {} ({})",
        path.display(),
        cfg.normalized_server_url()
    );
    let client = api::ApiClient::new(cfg.normalized_server_url(), cfg.api_key.clone());
    let index = roms::scan_rocknix_roms();
    let unique = index.unique_roms();
    println!(
        "Scanned {} unique ROMs ({} files across {} systems)",
        unique.len(),
        index.roms.len(),
        index.systems_scanned
    );

    let payload = client.fetch_library()?;
    let store = model::LibraryStore::from_payload(payload);
    let lib_games: Vec<&model::Game> = store.games_by_key.values().collect();
    let lib_matches = roms::match_roms_against_library(&unique, &lib_games);
    let cache_dir = cfg.resolve_cache_dir();
    let cached = api::load_device_matches(&cache_dir);

    let mut confident: Vec<model::Game> = Vec::new();
    let mut seen_keys: HashSet<model::GameKey> = HashSet::new();
    let mut needs_review: Vec<(String, String)> = Vec::new();

    for rom in &unique {
        let key = rom.dedup_key();
        if let Some(g) = cached.get(&key) {
            if seen_keys.insert(g.key()) {
                confident.push(g.clone());
            }
        } else if let Some(assessment) = lib_matches.get(&key) {
            match assessment {
                roms::MatchAssessment::Confident(c) => {
                    if seen_keys.insert(c.game.key()) {
                        confident.push(c.game.clone());
                    }
                }
                roms::MatchAssessment::NeedsReview { reason, .. } => {
                    needs_review.push((
                        format!("[{}] {}", rom.system_label, rom.display_name),
                        reason.clone(),
                    ));
                }
                roms::MatchAssessment::None => {}
            }
        }
    }

    println!(
        "Platform-verified matches: {}  |  Skipped for user review (duplicates/platform): {}",
        confident.len(),
        needs_review.len()
    );
    for (label, reason) in needs_review.iter().take(12) {
        println!("  [REVIEW] {label} — {reason}");
    }
    if dry_run {
        println!("Dry run complete — no changes sent.");
        return Ok(());
    }

    let list_id = if let Some(existing) = store.payload.lists.iter().find(|l| {
        l.display_name().eq_ignore_ascii_case(list_name) || l.name.eq_ignore_ascii_case(list_name)
    }) {
        existing.id.clone()
    } else {
        println!("Creating list \"{list_name}\"...");
        client.create_list(list_name)?
    };

    let to_add: Vec<i64> = confident
        .iter()
        .filter(|g| {
            g.source == "igdb"
                && g.id > 0
                && !store.personal_for(&g.key()).list_ids.contains(&list_id)
        })
        .map(|g| g.id)
        .collect();
    if to_add.is_empty() {
        println!("All verified device games are already in \"{list_name}\".");
        return Ok(());
    }

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut added = 0usize;
    let mut already = 0usize;
    let mut failed = 0usize;
    for (idx, chunk) in to_add.chunks(100).enumerate() {
        let key = format!("rocknix-cli-{stamp}-{idx}");
        let (a, p, f) = client.bulk_import_chunk(&key, &list_id, chunk)?;
        added += a;
        already += p;
        failed += f;
    }
    println!(
        "Imported into \"{list_name}\": {added} added, {already} already present, {failed} failed."
    );
    Ok(())
}

/// Renders public-safe screenshots using REAL IGDB games, REAL cover art, and REAL gameplay screenshots!
fn render_live_showcase_screenshots(out_dir: &PathBuf) -> Result<()> {
    use model::{
        AccountInfo, Game, LibraryEntry, LibraryList, LibraryPayload, LibraryStore, SearchFilter,
    };

    std::fs::create_dir_all(out_dir)?;
    let (live_cfg, _) = config::AppConfig::load();
    let client = api::ApiClient::new(live_cfg.normalized_server_url(), live_cfg.api_key.clone());

    let titles = [
        "Chrono Trigger",
        "Super Metroid",
        "The Legend of Zelda: The Minish Cap",
        "Castlevania: Aria of Sorrow",
        "Metroid Fusion",
        "Advance Wars",
        "Celeste",
        "Hollow Knight",
        "Super Mario World",
    ];

    let mut real_games: Vec<Game> = Vec::new();
    for title in titles {
        let res = client.search_games(&SearchFilter {
            search: Some(title.into()),
            limit: Some(5),
            ..Default::default()
        })?;
        let chosen = res
            .games
            .iter()
            .find(|g| g.name.eq_ignore_ascii_case(title) && g.cover_url.is_some())
            .or_else(|| res.games.iter().find(|g| g.cover_url.is_some()))
            .cloned();
        if let Some(g) = chosen {
            println!("Fetched real game: {} (id={})", g.name, g.id);
            real_games.push(g);
        }
    }
    if real_games.len() < 6 {
        return Err(anyhow!("Expected at least 6 real IGDB games for showcase"));
    }

    let mut app = App::new(true);
    // Keep Settings 100% sanitized for public repo (no personal email or API key!)
    app.config.api_key.clear();
    app.config.demo_mode = false;
    app.config.large_text = true;
    app.conn = app::ConnectionState::Online;
    app.toast = None;

    let entry = |g: &Game,
                 added: &str,
                 started: Option<&str>,
                 completed: Option<&str>,
                 finished: bool,
                 rating: Option<i32>,
                 review: Option<&str>| LibraryEntry {
        source: g.source.clone(),
        game_id: g.id,
        added_at: added.into(),
        started_on: started.map(str::to_string),
        completed_on: completed.map(str::to_string),
        finished,
        personal_rating: rating,
        review_text: review.map(str::to_string),
        game: Some(g.clone()),
    };

    let payload = LibraryPayload {
        account: AccountInfo {
            id: "showcase".into(),
            email: Some("player@rocknix.local".into()),
        },
        scope: Some("write".into()),
        lists: vec![
            LibraryList {
                id: "list-bookmarked".into(),
                name: "Bookmarked".into(),
                pinned: false,
                built_in: true,
                entries: vec![
                    entry(&real_games[7], "2026-12-22T18:00:00Z", None, None, false, None, None),
                    entry(&real_games[8], "2026-12-21T18:00:00Z", None, None, false, None, None),
                ],
            },
            LibraryList {
                id: "list-backlog".into(),
                name: "Backlog".into(),
                pinned: false,
                built_in: true,
                entries: vec![
                    entry(&real_games[5], "2026-12-20T18:00:00Z", None, None, false, None, None),
                    entry(&real_games[8], "2026-12-18T18:00:00Z", None, None, false, None, None),
                ],
            },
            LibraryList {
                id: "list-playing".into(),
                name: "Playing".into(),
                pinned: false,
                built_in: true,
                entries: vec![entry(
                    &real_games[2],
                    "2026-12-23T18:00:00Z",
                    Some("2026-12-20"),
                    None,
                    false,
                    None,
                    None,
                )],
            },
            LibraryList {
                id: "list-library".into(),
                name: "In Library".into(),
                pinned: false,
                built_in: true,
                entries: real_games
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        entry(
                            g,
                            &format!("2026-12-{:02}T12:00:00Z", 24 - i),
                            if i <= 4 { Some("2026-10-01") } else { None },
                            if i <= 1 || i == 3 {
                                Some("2026-11-18")
                            } else {
                                None
                            },
                            i <= 1 || i == 3,
                            None,
                            None,
                        )
                    })
                    .collect(),
            },
            LibraryList {
                id: "list-played".into(),
                name: "Played".into(),
                pinned: false,
                built_in: true,
                entries: vec![
                    entry(
                        &real_games[0],
                        "2026-12-24T12:00:00Z",
                        Some("2026-11-01"),
                        Some("2026-11-18"),
                        true,
                        Some(10),
                        Some("Still the gold standard for JRPG pacing. Looks razor-sharp on the RG35XXSP 4:3 IPS screen."),
                    ),
                    entry(
                        &real_games[1],
                        "2026-12-23T12:00:00Z",
                        Some("2026-10-05"),
                        Some("2026-10-12"),
                        true,
                        Some(10),
                        Some("Unmatched atmosphere and level design."),
                    ),
                    entry(
                        &real_games[3],
                        "2026-12-22T12:00:00Z",
                        Some("2026-09-02"),
                        Some("2026-09-14"),
                        true,
                        Some(9),
                        Some("Best GBA Castlevania."),
                    ),
                    entry(
                        &real_games[4],
                        "2026-12-21T12:00:00Z",
                        Some("2026-08-10"),
                        Some("2026-08-15"),
                        true,
                        Some(9),
                        None,
                    ),
                    entry(
                        &real_games[6],
                        "2026-12-20T12:00:00Z",
                        Some("2026-07-01"),
                        Some("2026-07-22"),
                        true,
                        Some(9),
                        None,
                    ),
                ],
            },
            LibraryList {
                id: "list-finished".into(),
                name: "Finished".into(),
                pinned: false,
                built_in: true,
                entries: vec![
                    entry(&real_games[0], "2026-11-18T12:00:00Z", Some("2026-11-01"), Some("2026-11-18"), true, None, None),
                    entry(&real_games[1], "2026-10-12T12:00:00Z", Some("2026-10-05"), Some("2026-10-12"), true, None, None),
                    entry(&real_games[3], "2026-09-14T12:00:00Z", Some("2026-09-02"), Some("2026-09-14"), true, None, None),
                    entry(&real_games[6], "2026-07-22T12:00:00Z", Some("2026-07-01"), Some("2026-07-22"), true, None, None),
                ],
            },
            LibraryList {
                id: "list-rgsp".into(),
                name: "RG35XXSP Gems".into(),
                pinned: true,
                built_in: false,
                entries: vec![
                    entry(&real_games[2], "2026-12-20T12:00:00Z", Some("2026-12-20"), None, false, None, None),
                    entry(&real_games[3], "2026-12-19T12:00:00Z", None, None, true, None, None),
                    entry(&real_games[4], "2026-12-18T12:00:00Z", None, None, true, None, None),
                    entry(&real_games[5], "2026-12-17T12:00:00Z", None, None, false, None, None),
                ],
            },
            LibraryList {
                id: "list-flights".into(),
                name: "Flight Picks".into(),
                pinned: true,
                built_in: false,
                entries: vec![
                    entry(&real_games[0], "2026-12-16T12:00:00Z", None, None, true, None, None),
                    entry(&real_games[6], "2026-12-15T12:00:00Z", None, None, true, None, None),
                ],
            },
        ],
    };

    app.store = LibraryStore::from_payload(payload);
    app.discover_results = real_games.clone();
    app.discover_total = real_games.len();

    // Fetch real IGDB screenshots for featured game (Chrono Trigger)
    let featured = real_games[0].clone();
    let media = client.fetch_game_media(featured.id, &featured.source)?;
    println!(
        "Fetched {} real IGDB screenshots/artworks for {}",
        media.len(),
        featured.name
    );
    app.media_cache.insert(featured.key(), media.clone());

    // Populate realistic mock local ROMs so Play badges & Launch Picker show up!
    let mock_roms = vec![
        mock_rom(
            "/storage/roms/snes/Chrono Trigger (USA).sfc",
            "snes",
            "SNES",
            "retroarch",
            "snes9x",
        ),
        mock_rom(
            "/storage/roms/nds/Chrono Trigger (USA) (En,Fr).nds",
            "nds",
            "NDS",
            "retroarch",
            "melonds",
        ),
        mock_rom(
            "/storage/roms/snes/Super Metroid (Japan, USA).sfc",
            "snes",
            "SNES",
            "retroarch",
            "snes9x",
        ),
        mock_rom(
            "/storage/roms/gba/The Legend of Zelda - The Minish Cap (USA).gba",
            "gba",
            "GBA",
            "retroarch",
            "mgba",
        ),
        mock_rom(
            "/storage/roms/gba/Castlevania - Aria of Sorrow (USA).gba",
            "gba",
            "GBA",
            "retroarch",
            "mgba",
        ),
        mock_rom(
            "/storage/roms/gba/Metroid Fusion (USA).gba",
            "gba",
            "GBA",
            "retroarch",
            "mgba",
        ),
        mock_rom(
            "/storage/roms/gba/Advance Wars (USA).gba",
            "gba",
            "GBA",
            "retroarch",
            "mgba",
        ),
        mock_rom(
            "/storage/roms/ports/Celeste.sh",
            "ports",
            "PORT",
            "portmaster",
            "portmaster",
        ),
    ];
    app.set_rom_index(RomIndex::from_roms(mock_roms, 4));

    // Pre-fetch ALL real IGDB covers and gameplay screenshots before rendering PNGs
    for g in &real_games {
        if let Some(u) = app.cover_url_for(g) {
            let _ = app.images.get(&u);
        }
    }
    for m in media.iter().take(4) {
        if let Some(u) = m.thumb_url() {
            let _ = app.images.get_media(&u);
        }
        if let Some(u) = m.full_url() {
            let _ = app.images.get_media(&u);
        }
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while app.images.has_pending() && Instant::now() < deadline {
        app.images.poll();
        std::thread::sleep(Duration::from_millis(40));
    }
    app.images.poll();

    let mut canvas = Canvas::new();

    // 1. Home
    app.set_tab(Tab::Home);
    app.home_row = 0;
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("01-home.png"))?;

    // 2. Lists
    app.set_tab(Tab::Lists);
    app.lists_selected = 6;
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("02-lists.png"))?;

    // 3. Collection Cover Grid (3-col Large Text + Real Box Art + Play Badges)
    app.config.grid_view = true;
    app.open_list("list-library".into());
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("03-collection-grid.png"))?;

    // 4. Collection Split List View
    app.config.grid_view = false;
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("04-collection-split.png"))?;

    // 5. Game Detail Screen with Real Cover + Real Screenshots Strip!
    app.push_game_detail(featured.clone());
    if let Some(app::Screen::GameDetail { section, .. }) = app.stack.last_mut() {
        *section = 3; // highlight the real IGDB screenshot strip!
    }
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("05-game-detail.png"))?;

    // 6. Fullscreen Real IGDB Screenshot Lightbox!
    app.open_media_gallery(featured.clone(), 0);
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("06-game-screenshots.png"))?;
    app.modal = None;

    // 7. Launch Picker Modal
    app.open_launch_picker(featured.clone());
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("07-launch-picker.png"))?;
    app.modal = None;

    // 8. Quick Manage Modal
    app.stack.pop();
    app.config.grid_view = true;
    app.open_quick_manage(featured, Some("list-rgsp".into()));
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("08-quick-manage.png"))?;
    app.modal = None;

    // 9. Discover Catalog
    app.set_tab(Tab::Discover);
    app.discover_selected = 1;
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("09-discover.png"))?;

    // 10. Settings (Clean, zero personal API key!)
    app.set_tab(Tab::Settings);
    app.settings_selected = 1;
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("10-settings.png"))?;

    // 11. On-Screen Keyboard
    app.open_osk(
        "Search Catalog",
        "Type game title...",
        "Metroid",
        80,
        OskTarget::CatalogSearch,
    );
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("11-osk.png"))?;
    app.modal = None;

    // 12. On-Device ROM Discovery with real games + a real duplicate-platform review item (Disney's Aladdin SNES vs Genesis!)
    let mut aladdin_candidates: Vec<roms::CandidateMatch> = Vec::new();
    let aladdin_rom = mock_rom(
        "/storage/roms/snes/Disney's Aladdin (USA).sfc",
        "snes",
        "SNES",
        "retroarch",
        "snes9x",
    );
    if let Ok(sr) = client.search_games(&SearchFilter {
        search: Some("Disney's Aladdin".into()),
        limit: Some(8),
        ..Default::default()
    }) {
        aladdin_candidates = roms::rank_candidates_for_rom(&aladdin_rom, &sr.games);
        aladdin_candidates.truncate(4);
        for c in &aladdin_candidates {
            if let Some(u) = app.cover_url_for(&c.game) {
                let _ = app.images.get(&u);
            }
        }
        let dl = Instant::now() + Duration::from_secs(8);
        while app.images.has_pending() && Instant::now() < dl {
            app.images.poll();
            std::thread::sleep(Duration::from_millis(30));
        }
        app.images.poll();
    }
    let mut all_roms = app.rom_index.roms.clone();
    all_roms.push(aladdin_rom.clone());
    app.rom_index = RomIndex::from_roms(all_roms, 4);
    app.config.auto_import_list_id = "list-rgsp".into();
    app.open_device_games();
    app.stop_device_catalog_match();
    if let Some(entry) = app
        .device_entries
        .iter_mut()
        .find(|e| e.key == aladdin_rom.dedup_key())
    {
        entry.status = app::DeviceMatchStatus::NeedsReview {
            reason: "2 similar SNES/Genesis matches".into(),
            candidates: aladdin_candidates.clone(),
        };
        entry.checked = false;
    }
    app.device_selected = app
        .device_visible_indices()
        .iter()
        .position(|&i| app.device_entries[i].key == aladdin_rom.dedup_key())
        .unwrap_or(1);
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("12-device-discovery.png"))?;

    // 13. Duplicate / Platform Advice Picker Modal
    if !aladdin_candidates.is_empty() {
        app.modal = Some(Modal::RomMatchPicker {
            rom_key: aladdin_rom.dedup_key(),
            rom: aladdin_rom,
            reason: "Multiple Disney's Aladdin releases found — verify SNES platform".into(),
            candidates: aladdin_candidates,
            loading: false,
            selected: 0,
            custom_query: None,
        });
        render::render_app(&mut app, &mut canvas);
        canvas.save_png(&out_dir.join("13-duplicate-review.png"))?;
        app.modal = None;
    }

    println!("Saved 13 real-art screenshots to {}", out_dir.display());
    Ok(())
}

/// Records a silky-smooth 60fps 1280x960 H.264 walkthrough video using real IGDB games, covers,
/// gameplay screenshots, and real interactive UI animations (piped directly into ffmpeg).
fn record_live_showcase_video(out_mp4: &PathBuf) -> Result<()> {
    use model::{
        AccountInfo, Game, LibraryEntry, LibraryList, LibraryPayload, LibraryStore, SearchFilter,
    };
    use std::io::Write;
    use std::process::{Command, Stdio};

    if let Some(parent) = out_mp4.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let (live_cfg, _) = config::AppConfig::load();
    let client = api::ApiClient::new(live_cfg.normalized_server_url(), live_cfg.api_key.clone());

    let titles = [
        "Chrono Trigger",
        "Super Metroid",
        "The Legend of Zelda: The Minish Cap",
        "Castlevania: Aria of Sorrow",
        "Metroid Fusion",
        "Advance Wars",
        "Celeste",
        "Hollow Knight",
        "Super Mario World",
    ];
    let mut real_games: Vec<Game> = Vec::new();
    for title in titles {
        let res = client.search_games(&SearchFilter {
            search: Some(title.into()),
            limit: Some(5),
            ..Default::default()
        })?;
        let chosen = res
            .games
            .iter()
            .find(|g| g.name.eq_ignore_ascii_case(title) && g.cover_url.is_some())
            .or_else(|| res.games.iter().find(|g| g.cover_url.is_some()))
            .cloned();
        if let Some(g) = chosen {
            real_games.push(g);
        }
    }
    if real_games.len() < 7 {
        return Err(anyhow!(
            "Need at least 7 real IGDB games to record showcase video"
        ));
    }

    let mut app = App::new(true);
    app.config_path = PathBuf::from("/tmp/gamelist_showcase_config.toml");
    app.config.large_text = true;
    app.config.grid_view = true;
    app.config.api_key.clear();
    app.config.server_url = "https://gamelist.thoughtbubble.dev".into();
    app.config.auto_import_list_id = "list-rgsp".into();
    app.conn = app::ConnectionState::Online;
    app.toast = None;

    let entry = |g: &Game,
                 added: &str,
                 started: Option<&str>,
                 completed: Option<&str>,
                 finished: bool,
                 rating: Option<i32>,
                 review: Option<&str>| LibraryEntry {
        source: g.source.clone(),
        game_id: g.id,
        game: Some(g.clone()),
        added_at: added.into(),
        started_on: started.map(|s| s.into()),
        completed_on: completed.map(|s| s.into()),
        finished,
        personal_rating: rating,
        review_text: review.map(|s| s.into()),
    };

    let payload = LibraryPayload {
        scope: Some("write".into()),
        account: AccountInfo {
            id: "rocknix-demo".into(),
            email: Some("player@rocknix.local".into()),
        },
        lists: vec![
            LibraryList {
                id: "list-bookmarked".into(),
                name: "Bookmarked".into(),
                pinned: false,
                built_in: true,
                entries: vec![entry(&real_games[7], "2026-12-24T12:00:00Z", None, None, false, None, None)],
            },
            LibraryList {
                id: "list-queued".into(),
                name: "Backlog".into(),
                pinned: true,
                built_in: true,
                entries: vec![entry(&real_games[5], "2026-12-23T12:00:00Z", None, None, false, None, None)],
            },
            LibraryList {
                id: "list-playing".into(),
                name: "Playing".into(),
                pinned: false,
                built_in: true,
                entries: vec![entry(
                    &real_games[2],
                    "2026-12-25T10:00:00Z",
                    Some("2026-12-20"),
                    None,
                    false,
                    None,
                    Some("Gorgeous pixel art and tight dungeon design on the RG35XXSP."),
                )],
            },
            LibraryList {
                id: "list-library".into(),
                name: "In Library".into(),
                pinned: false,
                built_in: true,
                entries: real_games
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        entry(
                            g,
                            &format!("2026-12-{:02}T12:00:00Z", 25 - i),
                            None,
                            None,
                            false,
                            if i == 0 { Some(10) } else { Some(9) },
                            if i == 0 {
                                Some("Timeless RPG perfection — plays like a dream at 4:3 on the RG35XXSP.")
                            } else {
                                None
                            },
                        )
                    })
                    .collect(),
            },
            LibraryList {
                id: "list-played".into(),
                name: "Played".into(),
                pinned: false,
                built_in: true,
                entries: vec![
                    entry(
                        &real_games[0],
                        "2026-12-24T12:00:00Z",
                        Some("2026-11-01"),
                        Some("2026-11-18"),
                        true,
                        Some(10),
                        Some("Timeless RPG perfection — plays like a dream at 4:3 on the RG35XXSP."),
                    ),
                    entry(&real_games[1], "2026-12-23T12:00:00Z", Some("2026-10-05"), Some("2026-10-12"), true, Some(10), None),
                    entry(&real_games[3], "2026-12-22T12:00:00Z", Some("2026-09-02"), Some("2026-09-14"), true, Some(9), None),
                ],
            },
            LibraryList {
                id: "list-finished".into(),
                name: "Finished".into(),
                pinned: false,
                built_in: true,
                entries: vec![
                    entry(&real_games[0], "2026-11-18T12:00:00Z", Some("2026-11-01"), Some("2026-11-18"), true, None, None),
                    entry(&real_games[1], "2026-10-12T12:00:00Z", Some("2026-10-05"), Some("2026-10-12"), true, None, None),
                ],
            },
            LibraryList {
                id: "list-rgsp".into(),
                name: "RG35XXSP Gems".into(),
                pinned: true,
                built_in: false,
                entries: vec![
                    entry(&real_games[2], "2026-12-20T12:00:00Z", Some("2026-12-20"), None, false, None, None),
                    entry(&real_games[3], "2026-12-19T12:00:00Z", None, None, true, None, None),
                    entry(&real_games[4], "2026-12-18T12:00:00Z", None, None, true, None, None),
                    entry(&real_games[5], "2026-12-17T12:00:00Z", None, None, false, None, None),
                ],
            },
        ],
    };
    app.store = LibraryStore::from_payload(payload);
    app.discover_results = real_games.clone();
    app.discover_total = real_games.len();

    let featured = real_games[0].clone();
    let media = client.fetch_game_media(featured.id, &featured.source)?;
    app.media_cache.insert(featured.key(), media.clone());

    let aladdin_rom = mock_rom(
        "/storage/roms/snes/Disney's Aladdin (USA).sfc",
        "snes",
        "SNES",
        "retroarch",
        "snes9x",
    );
    let mut aladdin_candidates: Vec<roms::CandidateMatch> = Vec::new();
    if let Ok(sr) = client.search_games(&SearchFilter {
        search: Some("Disney's Aladdin".into()),
        limit: Some(8),
        ..Default::default()
    }) {
        aladdin_candidates = roms::rank_candidates_for_rom(&aladdin_rom, &sr.games);
        aladdin_candidates.truncate(4);
    }

    let mock_roms = vec![
        mock_rom(
            "/storage/roms/snes/Chrono Trigger (USA).sfc",
            "snes",
            "SNES",
            "retroarch",
            "snes9x",
        ),
        mock_rom(
            "/storage/roms/nds/Chrono Trigger (USA) (En,Fr).nds",
            "nds",
            "NDS",
            "retroarch",
            "melonds",
        ),
        mock_rom(
            "/storage/roms/snes/Super Metroid (Japan, USA).sfc",
            "snes",
            "SNES",
            "retroarch",
            "snes9x",
        ),
        mock_rom(
            "/storage/roms/gba/The Legend of Zelda - The Minish Cap (USA).gba",
            "gba",
            "GBA",
            "retroarch",
            "mgba",
        ),
        mock_rom(
            "/storage/roms/gba/Castlevania - Aria of Sorrow (USA).gba",
            "gba",
            "GBA",
            "retroarch",
            "mgba",
        ),
        mock_rom(
            "/storage/roms/gba/Metroid Fusion (USA).gba",
            "gba",
            "GBA",
            "retroarch",
            "mgba",
        ),
        mock_rom(
            "/storage/roms/gba/Advance Wars (USA).gba",
            "gba",
            "GBA",
            "retroarch",
            "mgba",
        ),
        mock_rom(
            "/storage/roms/ports/Celeste.sh",
            "ports",
            "PORT",
            "portmaster",
            "portmaster",
        ),
        aladdin_rom.clone(),
    ];
    app.set_rom_index(RomIndex::from_roms(mock_roms, 4));

    // Preload ALL covers & screenshots before recording so every frame renders crisp with zero blank placeholders
    for g in &real_games {
        if let Some(u) = app.cover_url_for(g) {
            let _ = app.images.get(&u);
        }
    }
    for c in &aladdin_candidates {
        if let Some(u) = app.cover_url_for(&c.game) {
            let _ = app.images.get(&u);
        }
    }
    for m in media.iter().take(4) {
        if let Some(u) = m.thumb_url() {
            let _ = app.images.get_media(&u);
        }
        if let Some(u) = m.full_url() {
            let _ = app.images.get_media(&u);
        }
    }
    let dl = Instant::now() + Duration::from_secs(20);
    while app.images.has_pending() && Instant::now() < dl {
        app.images.poll();
        std::thread::sleep(Duration::from_millis(30));
    }
    app.images.poll();

    let mut ffmpeg = Command::new("ffmpeg")
        .args([
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            "640x480",
            "-r",
            "60",
            "-i",
            "-",
            "-vf",
            "scale=1280:960:flags=lanczos",
            "-c:v",
            "libx264",
            "-preset",
            "slow",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
        ])
        .arg(out_mp4)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| anyhow!("Failed to launch ffmpeg: {e}"))?;

    let mut stdin = ffmpeg.stdin.take().expect("ffmpeg stdin");
    let mut canvas = Canvas::new();
    let mut frame_count = 0usize;

    let mut render_frames = |app: &mut App, n: usize| -> Result<()> {
        for _ in 0..n {
            app.update_tick();
            app.conn = app::ConnectionState::Online;
            render::render_app(app, &mut canvas);
            stdin.write_all(canvas.pixmap.data())?;
            frame_count += 1;
        }
        Ok(())
    };
    let press = |app: &mut App, btn: Button| {
        app.handle_event(InputEvent::Press(btn));
    };

    // Scene 1: Home Dashboard -> 6-item Pad -> open In Library
    app.set_tab(Tab::Home);
    app.home_row = 0;
    app.home_col = 0;
    app.home_scroll_y = 0.0;
    app.home_target_scroll_y = 0.0;
    render_frames(&mut app, 65)?;
    press(&mut app, Button::Down); // Pad row 1
    render_frames(&mut app, 22)?;
    press(&mut app, Button::Right); // Queued
    render_frames(&mut app, 18)?;
    press(&mut app, Button::Right); // Playing
    render_frames(&mut app, 22)?;
    press(&mut app, Button::Down); // Pad row 2 (Finished)
    render_frames(&mut app, 18)?;
    press(&mut app, Button::Left); // Played
    render_frames(&mut app, 16)?;
    press(&mut app, Button::Left); // In Library
    render_frames(&mut app, 28)?;
    press(&mut app, Button::A); // Open In Library

    // Scene 2: Cover Grid + Split List Toggle + Open Chrono Trigger
    render_frames(&mut app, 45)?;
    press(&mut app, Button::Right); // Super Metroid
    render_frames(&mut app, 24)?;
    press(&mut app, Button::Right); // Minish Cap
    render_frames(&mut app, 24)?;
    press(&mut app, Button::Y); // Split List View
    render_frames(&mut app, 58)?;
    press(&mut app, Button::Y); // Back to Cover Grid
    render_frames(&mut app, 24)?;
    press(&mut app, Button::Left);
    render_frames(&mut app, 14)?;
    press(&mut app, Button::Left); // Chrono Trigger
    render_frames(&mut app, 28)?;
    press(&mut app, Button::A); // Open Game Detail

    // Scene 3: Game Detail + Real IGDB Screenshots Lightbox
    render_frames(&mut app, 55)?;
    press(&mut app, Button::Down); // Pad row 2 (In Library / Played / Finished)
    render_frames(&mut app, 14)?;
    press(&mut app, Button::Down); // Rating
    render_frames(&mut app, 14)?;
    press(&mut app, Button::Down); // Actions (Play SNES / Shots)
    render_frames(&mut app, 18)?;
    press(&mut app, Button::Down); // Screenshots strip
    render_frames(&mut app, 32)?;
    press(&mut app, Button::A); // Fullscreen IGDB Screenshots Lightbox
    render_frames(&mut app, 68)?;
    press(&mut app, Button::Right); // Screenshot 2
    render_frames(&mut app, 65)?;
    press(&mut app, Button::Right); // Screenshot 3
    render_frames(&mut app, 65)?;
    press(&mut app, Button::B); // Close lightbox
    render_frames(&mut app, 18)?;

    // Scene 4: Direct Local ROM Launch Picker
    press(&mut app, Button::Start); // Open Launch Picker (SNES + NDS)
    render_frames(&mut app, 48)?;
    press(&mut app, Button::Down); // NDS
    render_frames(&mut app, 38)?;
    press(&mut app, Button::Up); // SNES
    render_frames(&mut app, 32)?;
    press(&mut app, Button::B); // Close Launch Picker
    render_frames(&mut app, 16)?;

    // Scene 5: On-Device ROM Discovery & Duplicate Platform Advice
    press(&mut app, Button::B); // Back to ListDetail
    press(&mut app, Button::B); // Back to Home
    press(&mut app, Button::R1); // Lists tab
    render_frames(&mut app, 38)?;
    app.open_device_games();
    app.stop_device_catalog_match();
    if let Some(entry) = app
        .device_entries
        .iter_mut()
        .find(|e| e.key == aladdin_rom.dedup_key())
    {
        entry.status = app::DeviceMatchStatus::NeedsReview {
            reason: "2 similar SNES/Genesis matches".into(),
            candidates: aladdin_candidates.clone(),
        };
        entry.checked = false;
    }
    render_frames(&mut app, 45)?;
    let target_pos = app
        .device_visible_indices()
        .iter()
        .position(|&i| app.device_entries[i].key == aladdin_rom.dedup_key())
        .unwrap_or(4);
    for _ in 0..target_pos {
        press(&mut app, Button::Down);
        render_frames(&mut app, 14)?;
    }
    render_frames(&mut app, 36)?;
    press(&mut app, Button::A); // Open Duplicate/Platform Review Modal!
    render_frames(&mut app, 54)?;
    press(&mut app, Button::Down); // Highlight Genesis (! DIFF PLAT)
    render_frames(&mut app, 40)?;
    press(&mut app, Button::Up); // Back to Capcom SNES (✓ SNES)
    render_frames(&mut app, 36)?;
    press(&mut app, Button::A); // Confirm SNES match -> turns VERIFIED!
    render_frames(&mut app, 75)?;

    // Scene 6: Settings & Dismissible Update Available Popup
    press(&mut app, Button::B); // Back to Lists
    press(&mut app, Button::R1); // Discover
    press(&mut app, Button::R1); // Settings
    app.settings_selected = 3;
    render_frames(&mut app, 48)?;
    let fake_release = updater::ReleaseInfo {
        tag: "v0.5.0".into(),
        notes: "Includes platform-verified On-Device ROM Discovery & Auto-Import, duplicate platform review (SNES vs Genesis), IGDB screenshots gallery, and SHA-256 verified GitHub Releases updates.".into(),
        asset_url: "https://github.com/briansunter/gamelist-handheld/releases".into(),
        asset_name: updater::ROCKNIX_ASSET_NAME.into(),
        asset_size: 3_135_242,
        checksums_url: None,
    };
    app.update_state = app::UpdateState::Available(fake_release.clone());
    app.modal = Some(Modal::UpdatePrompt {
        release: fake_release,
        selected: 0,
    });
    render_frames(&mut app, 65)?;
    press(&mut app, Button::Right); // Later
    render_frames(&mut app, 26)?;
    press(&mut app, Button::Right); // Skip v0.5.0
    render_frames(&mut app, 26)?;
    press(&mut app, Button::Left); // Later
    render_frames(&mut app, 20)?;
    press(&mut app, Button::Left); // Download & Restart
    render_frames(&mut app, 55)?;

    drop(stdin);
    let status = ffmpeg.wait()?;
    if !status.success() {
        return Err(anyhow!("ffmpeg exited with {status}"));
    }
    println!(
        "Recorded {frame_count} frames ({:.1}s @ 60fps) to {}",
        frame_count as f64 / 60.0,
        out_mp4.display()
    );
    Ok(())
}

fn mock_rom(path: &str, sys: &str, label: &str, emu: &str, core: &str) -> LocalRom {
    let pb = PathBuf::from(path);
    let filename = pb.file_name().unwrap().to_string_lossy().to_string();
    let stem = pb.file_stem().unwrap().to_string_lossy().to_string();
    let norm = normalize_title(&stem);
    let tokens = norm.split_whitespace().map(|s| s.to_string()).collect();
    LocalRom {
        path: pb,
        filename,
        system: sys.into(),
        system_label: label.into(),
        display_name: stem.split('(').next().unwrap_or(&stem).trim().to_string(),
        norm_name: norm,
        tokens,
        emulator: emu.into(),
        core: core.into(),
        is_preferred_region: true,
    }
}

fn run_sdl_app(cli: CliArgs) -> Result<()> {
    sdl2::hint::set("SDL_RENDER_SCALE_QUALITY", "1");
    sdl2::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "0");

    let sdl = sdl2::init().map_err(|e| anyhow!("SDL init failed: {e}"))?;
    let video = sdl
        .video()
        .map_err(|e| anyhow!("SDL video init failed: {e}"))?;
    let controller_sys = sdl.game_controller().ok();
    let joystick_sys = sdl.joystick().ok();

    let mut app = App::new(cli.demo);

    let is_handheld_fullscreen = !cfg!(target_os = "macos") && !cli.windowed;
    let scale = cli.scale.unwrap_or(app.config.window_scale).clamp(1, 3);
    let win_w = if is_handheld_fullscreen {
        SCREEN_W
    } else {
        SCREEN_W * scale
    };
    let win_h = if is_handheld_fullscreen {
        SCREEN_H
    } else {
        SCREEN_H * scale
    };

    let mut win_builder = video.window("Game List — ROCKNIX", win_w, win_h);
    if is_handheld_fullscreen {
        win_builder.fullscreen_desktop();
    } else {
        win_builder.position_centered().resizable();
    }
    let window = win_builder
        .build()
        .map_err(|e| anyhow!("SDL window failed: {e}"))?;

    sdl.mouse().show_cursor(false);

    let mut sdl_canvas = window
        .into_canvas()
        .accelerated()
        .present_vsync()
        .build()
        .or_else(|_| {
            let w = video
                .window("Game List — ROCKNIX", win_w, win_h)
                .position_centered()
                .build()?;
            w.into_canvas()
                .software()
                .build()
                .map_err(|e| anyhow!("{e}"))
        })
        .map_err(|e| anyhow!("SDL canvas failed: {e}"))?;

    let _ = sdl_canvas.set_logical_size(SCREEN_W, SCREEN_H);
    let texture_creator = sdl_canvas.texture_creator();
    let mut texture = texture_creator
        .create_texture_streaming(PixelFormatEnum::ARGB8888, SCREEN_W, SCREEN_H)
        .map_err(|e| anyhow!("SDL texture failed: {e}"))?;

    let mut controllers: Vec<GameController> = Vec::new();
    let mut controller_ids: HashSet<u32> = HashSet::new();
    let mut joysticks: Vec<Joystick> = Vec::new();

    if let Some(ref js) = joystick_sys {
        let count = js.num_joysticks().unwrap_or(0);
        for id in 0..count {
            let opened_as_gc = controller_sys
                .as_ref()
                .map(|cs| cs.is_game_controller(id))
                .unwrap_or(false);
            if opened_as_gc {
                if let Some(ref cs) = controller_sys {
                    if let Ok(gc) = cs.open(id) {
                        controller_ids.insert(gc.instance_id());
                        controllers.push(gc);
                        continue;
                    }
                }
            }
            if let Ok(j) = js.open(id) {
                joysticks.push(j);
            }
        }
    }

    let mut event_pump = sdl
        .event_pump()
        .map_err(|e| anyhow!("SDL events failed: {e}"))?;
    let mut canvas = Canvas::new();
    let mut repeater = RepeatTracker::new();
    let mut held_select = false;
    let mut held_start = false;
    let mut prev_hat = HatState::Centered;
    let mut l2_down = false;
    let mut r2_down = false;
    let mut axis_x_dir: i8 = 0;
    let mut axis_y_dir: i8 = 0;

    let frame_budget = Duration::from_millis(16);

    while !app.should_quit {
        let frame_start = Instant::now();
        let osk_open = matches!(app.modal, Some(Modal::Osk { .. }));
        let swap_ab = app.config.swap_ab;

        let mut events: Vec<InputEvent> = Vec::new();

        for ev in event_pump.poll_iter() {
            match ev {
                Event::Quit { .. } => events.push(InputEvent::Quit),
                Event::ControllerDeviceAdded { which, .. } => {
                    if let Some(ref cs) = controller_sys {
                        if let Ok(gc) = cs.open(which) {
                            controller_ids.insert(gc.instance_id());
                            controllers.push(gc);
                        }
                    }
                }
                Event::ControllerButtonDown { button, .. } => {
                    if let Some(b) = map_controller_btn(button, swap_ab) {
                        if b == Button::Select {
                            held_select = true;
                        }
                        if b == Button::Start {
                            held_start = true;
                        }
                        if held_select && held_start {
                            events.push(InputEvent::Quit);
                        } else if repeater.on_down(b) {
                            events.push(InputEvent::Press(b));
                        }
                    }
                }
                Event::ControllerButtonUp { button, .. } => {
                    if let Some(b) = map_controller_btn(button, swap_ab) {
                        if b == Button::Select {
                            held_select = false;
                        }
                        if b == Button::Start {
                            held_start = false;
                        }
                        repeater.on_up(b);
                    }
                }
                Event::ControllerAxisMotion { axis, value, .. } => match axis {
                    Axis::TriggerLeft => {
                        let down = value > 12000;
                        if down && !l2_down {
                            events.push(InputEvent::Press(Button::L2));
                        }
                        l2_down = down;
                    }
                    Axis::TriggerRight => {
                        let down = value > 12000;
                        if down && !r2_down {
                            events.push(InputEvent::Press(Button::R2));
                        }
                        r2_down = down;
                    }
                    Axis::LeftX => {
                        let dir = if value < -16000 {
                            -1
                        } else if value > 16000 {
                            1
                        } else {
                            0
                        };
                        if dir != axis_x_dir {
                            if axis_x_dir == -1 {
                                repeater.on_up(Button::Left);
                            } else if axis_x_dir == 1 {
                                repeater.on_up(Button::Right);
                            }
                            if dir == -1 && repeater.on_down(Button::Left) {
                                events.push(InputEvent::Press(Button::Left));
                            } else if dir == 1 && repeater.on_down(Button::Right) {
                                events.push(InputEvent::Press(Button::Right));
                            }
                            axis_x_dir = dir;
                        }
                    }
                    Axis::LeftY => {
                        let dir = if value < -16000 {
                            -1
                        } else if value > 16000 {
                            1
                        } else {
                            0
                        };
                        if dir != axis_y_dir {
                            if axis_y_dir == -1 {
                                repeater.on_up(Button::Up);
                            } else if axis_y_dir == 1 {
                                repeater.on_up(Button::Down);
                            }
                            if dir == -1 && repeater.on_down(Button::Up) {
                                events.push(InputEvent::Press(Button::Up));
                            } else if dir == 1 && repeater.on_down(Button::Down) {
                                events.push(InputEvent::Press(Button::Down));
                            }
                            axis_y_dir = dir;
                        }
                    }
                    _ => {}
                },
                Event::JoyHatMotion { which, state, .. } if !controller_ids.contains(&which) => {
                    let hat_dirs = [
                        (HatState::Up, Button::Up),
                        (HatState::Down, Button::Down),
                        (HatState::Left, Button::Left),
                        (HatState::Right, Button::Right),
                    ];
                    let has = |hs: HatState, d: HatState| -> bool {
                        match d {
                            HatState::Up => {
                                matches!(hs, HatState::Up | HatState::LeftUp | HatState::RightUp)
                            }
                            HatState::Down => matches!(
                                hs,
                                HatState::Down | HatState::LeftDown | HatState::RightDown
                            ),
                            HatState::Left => {
                                matches!(hs, HatState::Left | HatState::LeftUp | HatState::LeftDown)
                            }
                            HatState::Right => matches!(
                                hs,
                                HatState::Right | HatState::RightUp | HatState::RightDown
                            ),
                            _ => false,
                        }
                    };
                    for (flag, btn) in hat_dirs {
                        let was = has(prev_hat, flag);
                        let now = has(state, flag);
                        if now && !was && repeater.on_down(btn) {
                            events.push(InputEvent::Press(btn));
                        } else if !now && was {
                            repeater.on_up(btn);
                        }
                    }
                    prev_hat = state;
                }
                Event::JoyButtonDown {
                    which, button_idx, ..
                } if !controller_ids.contains(&which) => {
                    if let Some(b) = map_raw_joy_btn(button_idx, swap_ab) {
                        if b == Button::Select {
                            held_select = true;
                        }
                        if b == Button::Start {
                            held_start = true;
                        }
                        if held_select && held_start {
                            events.push(InputEvent::Quit);
                        } else if repeater.on_down(b) {
                            events.push(InputEvent::Press(b));
                        }
                    }
                }
                Event::JoyButtonUp {
                    which, button_idx, ..
                } if !controller_ids.contains(&which) => {
                    if let Some(b) = map_raw_joy_btn(button_idx, swap_ab) {
                        if b == Button::Select {
                            held_select = false;
                        }
                        if b == Button::Start {
                            held_start = false;
                        }
                        repeater.on_up(b);
                    }
                }
                Event::TextInput { text, .. } if osk_open => {
                    for ch in text.chars() {
                        events.push(InputEvent::TextChar(ch));
                    }
                }
                Event::KeyDown {
                    keycode: Some(kc),
                    repeat: false,
                    ..
                } => {
                    if osk_open {
                        match kc {
                            Keycode::Backspace => events.push(InputEvent::Backspace),
                            Keycode::Return => events.push(InputEvent::Press(Button::Start)),
                            Keycode::Escape => events.push(InputEvent::Press(Button::B)),
                            Keycode::Up => events.push(InputEvent::Press(Button::Up)),
                            Keycode::Down => events.push(InputEvent::Press(Button::Down)),
                            Keycode::Left => events.push(InputEvent::Press(Button::Left)),
                            Keycode::Right => events.push(InputEvent::Press(Button::Right)),
                            _ => {}
                        }
                    } else if let Some(b) = map_keyboard(kc) {
                        if repeater.on_down(b) {
                            events.push(InputEvent::Press(b));
                        }
                    }
                }
                Event::KeyUp {
                    keycode: Some(kc), ..
                } => {
                    if let Some(b) = map_keyboard(kc) {
                        repeater.on_up(b);
                    }
                }
                _ => {}
            }
        }

        for rep in repeater.poll_repeats() {
            events.push(InputEvent::Press(rep));
        }

        for ev in events {
            app.handle_event(ev);
        }

        app.update_tick();
        render::render_app(&mut app, &mut canvas);

        texture
            .with_lock(None, |buf, _pitch| {
                canvas.copy_to_argb8888(buf);
            })
            .map_err(|e| anyhow!("SDL texture lock failed: {e}"))?;

        sdl_canvas.clear();
        sdl_canvas
            .copy(&texture, None, None)
            .map_err(|e| anyhow!("SDL copy failed: {e}"))?;
        sdl_canvas.present();

        let elapsed = frame_start.elapsed();
        if elapsed < frame_budget {
            std::thread::sleep(frame_budget - elapsed);
        }
    }

    drop(controllers);
    drop(joysticks);
    Ok(())
}

/// Maps SDL GameController buttons.
/// On ROCKNIX RG35XXSP (`H700 Gamepad`), SDL's `A` is already physical A (East) and `B` is physical B (South).
/// `swap_ab = false` keeps A=Confirm, B=Back; `swap_ab = true` swaps A and B.
fn map_controller_btn(btn: CBtn, swap_ab: bool) -> Option<Button> {
    match btn {
        CBtn::DPadUp => Some(Button::Up),
        CBtn::DPadDown => Some(Button::Down),
        CBtn::DPadLeft => Some(Button::Left),
        CBtn::DPadRight => Some(Button::Right),
        CBtn::A => Some(if swap_ab { Button::B } else { Button::A }),
        CBtn::B => Some(if swap_ab { Button::A } else { Button::B }),
        CBtn::X => Some(Button::X),
        CBtn::Y => Some(Button::Y),
        CBtn::LeftShoulder => Some(Button::L1),
        CBtn::RightShoulder => Some(Button::R1),
        CBtn::Start => Some(Button::Start),
        CBtn::Back => Some(Button::Select),
        CBtn::Guide => Some(Button::Menu),
        _ => None,
    }
}

fn map_raw_joy_btn(idx: u8, swap_ab: bool) -> Option<Button> {
    // Matches H700 Gamepad raw mapping: a:b1, b:b0, y:b2, x:b3
    match idx {
        0 => Some(if swap_ab { Button::A } else { Button::B }),
        1 => Some(if swap_ab { Button::B } else { Button::A }),
        2 => Some(Button::Y),
        3 => Some(Button::X),
        4 => Some(Button::L1),
        5 => Some(Button::R1),
        6 => Some(Button::L2),
        7 => Some(Button::R2),
        8 => Some(Button::Select),
        9 => Some(Button::Start),
        10 => Some(Button::Menu),
        _ => None,
    }
}

fn map_keyboard(kc: Keycode) -> Option<Button> {
    match kc {
        Keycode::Up | Keycode::W => Some(Button::Up),
        Keycode::Down | Keycode::S => Some(Button::Down),
        Keycode::Left | Keycode::A => Some(Button::Left),
        Keycode::Right | Keycode::D => Some(Button::Right),
        Keycode::Return | Keycode::Space | Keycode::Z => Some(Button::A),
        Keycode::Escape | Keycode::Backspace | Keycode::X => Some(Button::B),
        Keycode::C | Keycode::Tab => Some(Button::X),
        Keycode::V | Keycode::F => Some(Button::Y),
        Keycode::Q | Keycode::LeftBracket => Some(Button::L1),
        Keycode::E | Keycode::RightBracket => Some(Button::R1),
        Keycode::Num1 | Keycode::PageUp => Some(Button::L2),
        Keycode::Num2 | Keycode::PageDown => Some(Button::R2),
        Keycode::R | Keycode::F5 => Some(Button::Start),
        Keycode::Slash => Some(Button::Select),
        _ => None,
    }
}
