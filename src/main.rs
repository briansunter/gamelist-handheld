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
    screenshot_demo: Option<PathBuf>,
    windowed: bool,
    scale: Option<u32>,
}

fn parse_args() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut cli = CliArgs {
        demo: false,
        check_sync: false,
        check_roms: false,
        screenshot_demo: None,
        windowed: false,
        scale: None,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => cli.demo = true,
            "--check-sync" => cli.check_sync = true,
            "--check-roms" => cli.check_roms = true,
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
            "--help" | "-h" => {
                println!(
                    "gamelist-rocknix — Native ROCKNIX handheld client for Game List (640x480)\n\
                     \n\
                     OPTIONS:\n\
                       --demo                     Start with built-in retro showcase library\n\
                       --check-sync               Verify API sync and list summary\n\
                       --check-roms               Scan local ROMs & check library matches\n\
                       --windowed                 Force windowed mode (default on macOS)\n\
                       --scale <1|2|3>            Window scale factor on desktop\n\
                       --screenshot-demo <dir>    Render PNG previews of all screens headlessly\n"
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

    if let Some(out_dir) = cli.screenshot_demo {
        return render_demo_screenshots(&out_dir);
    }

    run_sdl_app(cli)
}

/// Renders all key screens of the app headlessly to 640x480 PNGs for visual QA & docs.
fn render_demo_screenshots(out_dir: &PathBuf) -> Result<()> {
    std::fs::create_dir_all(out_dir)?;
    let mut app = App::new(true);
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
    app.rom_index = RomIndex::from_roms(mock_roms, 4);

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

    // 5. Game Detail Screen (with Play SNES button!)
    if let Some(game) = app.store.recent_games(1).into_iter().next() {
        app.push_game_detail(game.clone());
        render::render_app(&mut app, &mut canvas);
        canvas.save_png(&out_dir.join("05-game-detail.png"))?;

        // 6. Launch Picker Modal (Chrono Trigger SNES + NDS)
        app.open_launch_picker(game.clone());
        render::render_app(&mut app, &mut canvas);
        canvas.save_png(&out_dir.join("06-launch-picker.png"))?;
        app.modal = None;

        // 7. Quick Manage Modal
        app.stack.pop();
        app.config.grid_view = true;
        app.open_quick_manage(game, Some("list-gba-gems".into()));
        render::render_app(&mut app, &mut canvas);
        canvas.save_png(&out_dir.join("07-quick-manage.png"))?;
        app.modal = None;
    }

    // 8. Settings (Text Size, Swap A/B, Local ROMs)
    app.set_tab(Tab::Settings);
    app.settings_selected = 1;
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("08-settings.png"))?;

    // 9. Discover Catalog
    app.set_tab(Tab::Discover);
    app.discover_selected = 1;
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("09-discover.png"))?;

    // 10. Built-in On-Screen Keyboard
    app.open_osk(
        "Search Catalog",
        "Type game title...",
        "Metroid",
        80,
        OskTarget::CatalogSearch,
    );
    render::render_app(&mut app, &mut canvas);
    canvas.save_png(&out_dir.join("10-osk.png"))?;
    app.modal = None;

    println!(
        "Saved 10 Large-Text & Launcher screenshots to {}",
        out_dir.display()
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
