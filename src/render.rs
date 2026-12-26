use crate::app::{
    App, ConnectionState, DeviceFilter, DeviceMatchStatus, DiscoverPreset, Modal, Screen, Tab,
    UpdateState,
};
use crate::gfx::{draw_glow_frame, Canvas, FontKind};
use crate::model::{Game, ListSort, PadTone};
use crate::theme::{self, Rgba, BOTTOM_BAR_H, CONTENT_H, CONTENT_Y, SCREEN_H, SCREEN_W, TOP_BAR_H};
use crate::updater::CURRENT_VERSION;

pub fn render_app(app: &mut App, canvas: &mut Canvas) {
    canvas.clear_clip();
    canvas.clear(theme::BG);

    let screen = app.current_screen().clone();
    let pulse = ((app.tick as f32 * 0.09).sin() * 0.5 + 0.5).clamp(0.0, 1.0);

    match screen {
        Screen::Tabs(tab) => {
            match tab {
                Tab::Home => render_home(app, canvas, pulse),
                Tab::Lists => render_lists(app, canvas, pulse),
                Tab::Discover => render_discover(app, canvas, pulse),
                Tab::Settings => render_settings(app, canvas, pulse),
            }
            canvas.clear_clip();
            render_top_bar_tabs(app, canvas, tab);
            render_bottom_bar_tabs(canvas, tab);
        }
        Screen::ListDetail {
            list_id,
            selected,
            sort,
            filter,
            scroll_y,
            ..
        } => {
            app.ensure_list_detail_cache();
            let games = match app.current_screen() {
                Screen::ListDetail { cached_games, .. } => cached_games.clone(),
                _ => Vec::new(),
            };
            let pos_tag = if games.is_empty() {
                format!("Sort: {}", sort.label())
            } else {
                format!(
                    "{}/{} • {}",
                    (selected + 1).min(games.len()),
                    games.len(),
                    sort.label()
                )
            };
            render_list_detail(
                app, canvas, &games, selected, sort, &filter, scroll_y, pulse,
            );
            canvas.clear_clip();
            render_top_bar_subpage(app, canvas, &list_title(app, &list_id), &pos_tag);
            render_bottom_bar_list_detail(canvas, app.config.grid_view, !filter.is_empty());
        }
        Screen::GameDetail {
            game,
            section,
            pad_col,
            rating_col,
            action_col,
            media_col,
        } => {
            render_game_detail(
                app, canvas, &game, section, pad_col, rating_col, action_col, media_col, pulse,
            );
            canvas.clear_clip();
            render_top_bar_subpage(
                app,
                canvas,
                "Game Details",
                game.primary_platform().unwrap_or(""),
            );
            let media_n = app.media_for(&game.key()).len();
            render_bottom_bar_game_detail(
                canvas,
                app.rom_index.best_match(&game).is_some(),
                media_n,
            );
        }
        Screen::DeviceGames => {
            render_device_games(app, canvas, pulse);
            canvas.clear_clip();
            let (_, matched, review, selected) = app.device_counts();
            let tag = if review > 0 {
                format!("{selected} sel • {review} review")
            } else {
                format!("{selected} sel • {matched} matched")
            };
            render_top_bar_subpage(app, canvas, "On Device", &tag);
            render_bottom_bar_device_games(app, canvas);
        }
    }

    canvas.clear_clip();
    if let Some(modal) = app.modal.clone() {
        render_modal(app, canvas, &modal, pulse);
    }

    if let Some(ref toast) = app.toast {
        render_toast(canvas, &toast.message, toast.is_error);
    }
}

fn list_title(app: &App, list_id: &str) -> String {
    app.store
        .list_by_id(list_id)
        .map(|l| format!("{} ({})", l.display_name(), l.entries.len()))
        .unwrap_or_else(|| "Collection".into())
}

// ---------------------------------------------------------------------------
// TOP & BOTTOM CHROME
// ---------------------------------------------------------------------------

fn render_top_bar_tabs(app: &App, canvas: &mut Canvas, active: Tab) {
    canvas.fill_rect(
        0.0,
        0.0,
        SCREEN_W as f32,
        TOP_BAR_H,
        theme::BG_RAISED.with_alpha(248),
    );
    canvas.fill_rect(0.0, TOP_BAR_H - 1.0, SCREEN_W as f32, 1.0, theme::LINE);

    let bx = 12.0;
    let by = 12.0;
    canvas.fill_round_rect(bx, by, 7.5, 7.5, 2.0, theme::QUEUED);
    canvas.fill_round_rect(bx + 9.5, by, 7.5, 7.5, 2.0, theme::OWNED);
    canvas.fill_round_rect(bx, by + 9.5, 7.5, 7.5, 2.0, theme::PLAYED);
    canvas.fill_round_rect(bx + 9.5, by + 9.5, 7.5, 7.5, 2.0, theme::FINISHED);
    canvas.draw_text(
        FontKind::Display,
        15.5,
        36.0,
        12.0,
        "Game List",
        theme::TEXT,
    );

    let mut tx = 136.0;
    canvas.fill_round_rect(tx, 11.0, 26.0, 20.0, 5.5, theme::SURFACE_2);
    canvas.draw_text_centered(FontKind::Mono, 11.0, tx + 13.0, 14.5, "L1", theme::TEXT_2);
    tx += 31.0;

    for tab in Tab::ALL {
        let label = tab.label();
        let tw = canvas.measure_text(FontKind::SemiBold, 13.5, label);
        let pw = tw + 18.0;
        let is_active = tab == active;
        if is_active {
            canvas.fill_round_rect(tx, 7.0, pw, 28.0, 14.0, theme::ACCENT);
        }
        canvas.draw_text_centered(
            FontKind::SemiBold,
            13.5,
            tx + pw * 0.5,
            12.5,
            label,
            if is_active {
                Rgba::rgb(255, 255, 255)
            } else {
                theme::MUTED
            },
        );
        tx += pw + 5.0;
    }

    canvas.fill_round_rect(tx, 11.0, 26.0, 20.0, 5.5, theme::SURFACE_2);
    canvas.draw_text_centered(FontKind::Mono, 11.0, tx + 13.0, 14.5, "R1", theme::TEXT_2);

    let (dot_col, status_label) = if let Some(tag) = app.available_update_tag() {
        (theme::FINISHED, format!("Up {tag}"))
    } else if app.sync_in_flight {
        (theme::QUEUED, "Sync".into())
    } else {
        match app.conn {
            ConnectionState::Online => (theme::FINISHED, "Live".into()),
            ConnectionState::Demo => (theme::ACCENT_2, "Demo".into()),
            ConnectionState::Connecting => (theme::QUEUED, "Conn".into()),
            ConnectionState::Offline => (theme::LOW, "Off".into()),
        }
    };
    let sw =
        (canvas.measure_text(FontKind::SemiBold, 11.5, &status_label) + 28.0).clamp(58.0, 96.0);
    let rx = SCREEN_W as f32 - sw - 10.0;
    canvas.fill_round_rect(
        rx,
        10.0,
        sw,
        22.0,
        11.0,
        if app.available_update_tag().is_some() {
            theme::FINISHED.with_alpha(46)
        } else {
            theme::SURFACE
        },
    );
    canvas.stroke_round_rect(
        rx,
        10.0,
        sw,
        22.0,
        11.0,
        1.0,
        if app.available_update_tag().is_some() {
            theme::FINISHED
        } else {
            theme::LINE
        },
    );
    canvas.fill_circle(rx + 12.0, 21.0, 4.0, dot_col);
    canvas.draw_text(
        FontKind::SemiBold,
        11.5,
        rx + 21.0,
        14.0,
        &status_label,
        if app.available_update_tag().is_some() {
            theme::FINISHED
        } else {
            theme::TEXT
        },
    );
}

fn render_top_bar_subpage(app: &App, canvas: &mut Canvas, title: &str, right_tag: &str) {
    canvas.fill_rect(
        0.0,
        0.0,
        SCREEN_W as f32,
        TOP_BAR_H,
        theme::BG_RAISED.with_alpha(244),
    );
    canvas.fill_rect(0.0, TOP_BAR_H - 1.0, SCREEN_W as f32, 1.0, theme::LINE);

    canvas.fill_round_rect(12.0, 10.0, 52.0, 22.0, 11.0, theme::SURFACE_2);
    canvas.draw_text_centered(FontKind::Mono, 11.0, 38.0, 14.5, "B Back", theme::TEXT);

    canvas.draw_text_ellipsis(
        FontKind::Display,
        17.5,
        74.0,
        10.5,
        366.0,
        title,
        theme::TEXT,
    );

    if !right_tag.is_empty() {
        let tw = canvas.measure_text(FontKind::SemiBold, 12.0, right_tag);
        let pw = (tw + 18.0).min(182.0);
        let rx = SCREEN_W as f32 - pw - 12.0;
        canvas.fill_round_rect(rx, 10.0, pw, 22.0, 11.0, theme::SURFACE_2);
        canvas.draw_text_ellipsis(
            FontKind::SemiBold,
            12.0,
            rx + 9.0,
            13.5,
            pw - 18.0,
            right_tag,
            theme::ACCENT_2,
        );
    } else if app.sync_in_flight {
        canvas.draw_pill(
            SCREEN_W as f32 - 80.0,
            10.0,
            "Syncing",
            theme::SURFACE_2,
            theme::QUEUED,
            11.5,
        );
    }
}

fn render_bottom_bar_base(canvas: &mut Canvas) {
    let y = SCREEN_H as f32 - BOTTOM_BAR_H;
    canvas.fill_rect(
        0.0,
        y,
        SCREEN_W as f32,
        BOTTOM_BAR_H,
        theme::BG_RAISED.with_alpha(250),
    );
    canvas.fill_rect(0.0, y, SCREEN_W as f32, 1.0, theme::LINE);
}

fn render_bottom_bar_tabs(canvas: &mut Canvas, tab: Tab) {
    render_bottom_bar_base(canvas);
    let y = SCREEN_H as f32 - BOTTOM_BAR_H + 7.0;
    let mut x = 14.0;
    match tab {
        Tab::Home => {
            x += canvas.draw_button_hint(x, y, "A", "Open") + 12.0;
            x += canvas.draw_button_hint(x, y, "X", "Manage") + 12.0;
            x += canvas.draw_button_hint(x, y, "Y", "Search") + 12.0;
            x += canvas.draw_button_hint(x, y, "SEL", "Device") + 12.0;
            canvas.draw_button_hint(x, y, "START", "Sync");
        }
        Tab::Lists => {
            x += canvas.draw_button_hint(x, y, "A", "Open") + 12.0;
            x += canvas.draw_button_hint(x, y, "X", "Manage") + 12.0;
            x += canvas.draw_button_hint(x, y, "Y", "New List") + 12.0;
            x += canvas.draw_button_hint(x, y, "SEL", "On Device") + 12.0;
            canvas.draw_button_hint(x, y, "START", "Sync");
        }
        Tab::Discover => {
            x += canvas.draw_button_hint(x, y, "A", "Open") + 14.0;
            x += canvas.draw_button_hint(x, y, "X", "Manage") + 14.0;
            x += canvas.draw_button_hint(x, y, "Y", "Search") + 14.0;
            canvas.draw_button_hint(x, y, "L2/R2", "Preset");
        }
        Tab::Settings => {
            x += canvas.draw_button_hint(x, y, "A", "Toggle / Edit") + 14.0;
            x += canvas.draw_button_hint(x, y, "L1/R1", "Tabs") + 14.0;
            canvas.draw_button_hint(x, y, "START", "Sync");
        }
    }
}

fn render_bottom_bar_list_detail(canvas: &mut Canvas, grid_view: bool, filtered: bool) {
    render_bottom_bar_base(canvas);
    let y = SCREEN_H as f32 - BOTTOM_BAR_H + 7.0;
    let mut x = 12.0;
    x += canvas.draw_button_hint(x, y, "A", "Open") + 10.0;
    x += canvas.draw_button_hint(x, y, "X", "Manage") + 10.0;
    x += canvas.draw_button_hint(x, y, "Y", if grid_view { "Split" } else { "Grid" }) + 10.0;
    x += canvas.draw_button_hint(x, y, "L2/R2", "Sort") + 10.0;
    x += canvas.draw_button_hint(x, y, "SEL", "Filter") + 10.0;
    canvas.draw_button_hint(x, y, "B", if filtered { "Clear" } else { "Back" });
}

fn render_bottom_bar_game_detail(canvas: &mut Canvas, playable: bool, media_count: usize) {
    render_bottom_bar_base(canvas);
    let y = SCREEN_H as f32 - BOTTOM_BAR_H + 7.0;
    let mut x = 12.0;
    x += canvas.draw_button_hint(x, y, "A", "Select") + 10.0;
    x += canvas.draw_button_hint(x, y, "START", if playable { "Play" } else { "Find ROM" }) + 10.0;
    if media_count > 0 {
        x += canvas.draw_button_hint(x, y, "R1", "Shots") + 10.0;
    }
    x += canvas.draw_button_hint(x, y, "X", "Lists") + 10.0;
    x += canvas.draw_button_hint(x, y, "Y", "Review") + 10.0;
    canvas.draw_button_hint(x, y, "B", "Back");
}

fn render_bottom_bar_device_games(app: &App, canvas: &mut Canvas) {
    render_bottom_bar_base(canvas);
    let y = SCREEN_H as f32 - BOTTOM_BAR_H + 7.0;
    let visible = app.device_visible_indices();
    let a_label = visible
        .get(app.device_selected)
        .and_then(|&idx| app.device_entries.get(idx))
        .map(|e| match e.status {
            DeviceMatchStatus::Confident { .. } => "Check",
            DeviceMatchStatus::NeedsReview { .. } => "Review",
            DeviceMatchStatus::Unmatched | DeviceMatchStatus::Skipped => "Lookup",
        })
        .unwrap_or("Select");
    let (_, _, _, sel_count) = app.device_counts();
    let import_lbl = if sel_count > 0 {
        format!("Import ({sel_count})")
    } else {
        "Import".into()
    };
    let mut x = 10.0;
    x += canvas.draw_button_hint(x, y, "A", a_label) + 9.0;
    x += canvas.draw_button_hint(x, y, "X", "Menu") + 9.0;
    x += canvas.draw_button_hint(
        x,
        y,
        "Y",
        if app.device_matching { "Stop" } else { "Match" },
    ) + 9.0;
    x += canvas.draw_button_hint(x, y, "L/R", "Sys") + 9.0;
    x += canvas.draw_button_hint(x, y, "SEL", "Filter") + 9.0;
    canvas.draw_button_hint(x, y, "START", &import_lbl);
}

// ---------------------------------------------------------------------------
// HOME TAB
// ---------------------------------------------------------------------------

fn render_home(app: &mut App, canvas: &mut Canvas, pulse: f32) {
    canvas.set_clip(0, CONTENT_Y as i32, SCREEN_W as i32, CONTENT_H as i32);
    let lg = app.config.large_text;
    let sy = app.home_scroll_y;
    let pad = 16.0;
    let cw = SCREEN_W as f32 - pad * 2.0;

    let hero_y = CONTENT_Y + 10.0 - sy;
    let hero_h = 154.0;
    if let Some((hero, badge)) = app.store.hero_game() {
        let focused = app.home_row == 0;
        let url = app.cover_url_for(&hero);
        let st = app.store.personal_for(&hero.key());
        let rom_match = app.rom_index.best_match(&hero);

        canvas.fill_round_rect(pad, hero_y, cw, hero_h, 14.0, theme::SURFACE);

        if let Some(ref u) = url {
            if let Some(bundle) = app.images.get(u) {
                let bd = bundle.backdrop.clone();
                canvas.draw_pixmap_rounded(
                    &bd,
                    pad as i32,
                    hero_y as i32,
                    cw as i32,
                    hero_h as i32,
                    14.0,
                    0.55,
                );
            }
        }
        canvas.fill_round_gradient_v(
            pad,
            hero_y,
            cw,
            hero_h,
            14.0,
            Rgba::rgba(14, 14, 22, 118),
            Rgba::rgba(14, 14, 22, 238),
        );

        let cx = pad + 14.0;
        let cy = hero_y + 13.0;
        let cover_w = 96;
        let cover_h = 128;
        draw_cover_or_placeholder(
            app, canvas, &hero, cx as i32, cy as i32, cover_w, cover_h, 9.0, false,
        );

        let tx = cx + cover_w as f32 + 16.0;
        let tw = cw - (cover_w as f32 + 44.0);
        let badge_col = if badge == "NOW PLAYING" {
            theme::FINISHED
        } else {
            theme::QUEUED
        };
        let mut bx = tx;
        bx += canvas.draw_pill(
            bx,
            cy + 1.0,
            badge,
            badge_col.with_alpha(44),
            badge_col,
            if lg { 11.0 } else { 10.0 },
        ) + 8.0;
        if let Some(ref m) = rom_match {
            bx += canvas.draw_pill(
                bx,
                cy + 1.0,
                &format!("▶ {}", m.rom.system_label),
                theme::FINISHED,
                theme::ON_FILL,
                if lg { 11.0 } else { 10.0 },
            ) + 8.0;
        }
        if let Some(year) = hero.release_year() {
            let meta = format!("{} • {}", year, hero.primary_platform().unwrap_or("Retro"));
            canvas.draw_text_ellipsis(
                FontKind::SemiBold,
                if lg { 13.0 } else { 11.5 },
                bx,
                cy + 3.5,
                (tx + tw - bx).max(40.0),
                &meta,
                theme::TEXT_2,
            );
        }

        canvas.draw_text_ellipsis(
            FontKind::Display,
            if lg { 21.5 } else { 20.0 },
            tx,
            cy + 27.0,
            tw,
            &hero.name,
            theme::TEXT,
        );

        canvas.draw_text_wrapped(
            if lg {
                FontKind::SemiBold
            } else {
                FontKind::Regular
            },
            if lg { 13.5 } else { 12.0 },
            tx,
            cy + 55.0,
            tw,
            2,
            if lg { 18.0 } else { 16.5 },
            &hero.summary,
            theme::TEXT_2,
        );

        let mut px = tx;
        let py = cy + 100.0;
        for tone in PadTone::ALL {
            if st.pad_tones.contains(&tone) {
                let col = theme::pad_color(tone);
                let w = canvas.draw_pill(
                    px,
                    py,
                    tone.short_label(),
                    col,
                    theme::ON_FILL,
                    if lg { 10.5 } else { 9.5 },
                );
                px += w + 6.0;
            }
        }
        if let Some(r) = st.rating {
            let col = theme::rating_color(r);
            canvas.draw_pill(
                px,
                py,
                &format!("{r}/10"),
                col.with_alpha(48),
                col,
                if lg { 11.0 } else { 10.0 },
            );
        }

        if focused {
            draw_glow_frame(canvas, pad, hero_y, cw, hero_h, 14.0, theme::FOCUS, pulse);
        } else {
            canvas.stroke_round_rect(pad, hero_y, cw, hero_h, 14.0, 1.0, theme::LINE_2);
        }
    } else {
        canvas.fill_round_rect(pad, hero_y, cw, hero_h, 14.0, theme::SURFACE);
        canvas.draw_text_centered(
            FontKind::Display,
            19.0,
            SCREEN_W as f32 * 0.5,
            hero_y + 46.0,
            "Welcome to Game List",
            theme::TEXT,
        );
        canvas.draw_text_centered(
            FontKind::SemiBold,
            13.5,
            SCREEN_W as f32 * 0.5,
            hero_y + 80.0,
            "Connect your server in Settings or browse Discover.",
            theme::MUTED,
        );
    }

    // Row 1: The Pad
    let pad_section_y = hero_y + hero_h + 12.0;
    canvas.draw_text(
        FontKind::SemiBold,
        if lg { 12.5 } else { 11.5 },
        pad,
        pad_section_y,
        "QUICK LISTS",
        theme::MUTED,
    );
    let total_games = if app.rom_index.roms.is_empty() {
        format!("{} games tracked", app.store.unique_game_count())
    } else {
        format!(
            "{} tracked • {} ROMs",
            app.store.unique_game_count(),
            app.rom_index.roms.len()
        )
    };
    let tw = canvas.measure_text(
        FontKind::SemiBold,
        if lg { 12.0 } else { 11.0 },
        &total_games,
    );
    canvas.draw_text(
        FontKind::SemiBold,
        if lg { 12.0 } else { 11.0 },
        SCREEN_W as f32 - pad - tw,
        pad_section_y,
        &total_games,
        theme::TEXT_2,
    );

    let cards_y = pad_section_y + 19.0;
    let gap = 10.0;
    let pad_cols = 3usize;
    let card_w = (cw - gap * (pad_cols - 1) as f32) / pad_cols as f32;
    let card_h = 82.0;
    let row_gap = 8.0;

    for (i, tone) in PadTone::ALL.iter().enumerate() {
        let p_row = i / pad_cols;
        let p_col = i % pad_cols;
        let x = pad + p_col as f32 * (card_w + gap);
        let y = cards_y + p_row as f32 * (card_h + row_gap);
        let focused = (app.home_row == 1 + p_row) && app.home_col == p_col;
        let col = theme::pad_color(*tone);
        let count = app
            .store
            .list_by_tone(*tone)
            .map(|l| l.entries.len())
            .unwrap_or(0);

        canvas.fill_round_rect(
            x,
            y,
            card_w,
            card_h,
            12.0,
            if focused {
                theme::SURFACE_2
            } else {
                theme::SURFACE
            },
        );
        canvas.fill_round_rect(x + 11.0, y + 9.0, 30.0, 4.5, 2.25, col);

        if let Some(list) = app.store.list_by_tone(*tone) {
            let preview_games: Vec<Game> = list
                .entries
                .iter()
                .take(2)
                .map(|e| e.resolved_game())
                .collect();
            for (pi, g) in preview_games.iter().enumerate() {
                let mx = (x + card_w - 40.0 - pi as f32 * 14.0) as i32;
                let my = (y + 10.0) as i32;
                draw_mini_cover_sized(app, canvas, g, mx, my, 32, 42);
            }
        }

        canvas.draw_text(
            FontKind::Display,
            if lg { 24.0 } else { 22.0 },
            x + 11.0,
            y + 20.0,
            &count.to_string(),
            theme::TEXT,
        );
        canvas.draw_text_ellipsis(
            FontKind::Display,
            if lg { 15.0 } else { 13.5 },
            x + 11.0,
            y + 54.0,
            card_w - 22.0,
            tone.display_name(),
            col,
        );

        if focused {
            draw_glow_frame(canvas, x, y, card_w, card_h, 12.0, col, pulse);
        } else {
            canvas.stroke_round_rect(x, y, card_w, card_h, 12.0, 1.0, theme::LINE);
        }
    }

    // Row 3: Collections
    let cust_title_y = cards_y + 2.0 * card_h + row_gap + 14.0;
    canvas.draw_text(
        FontKind::SemiBold,
        if lg { 12.5 } else { 11.5 },
        pad,
        cust_title_y,
        "YOUR COLLECTIONS",
        theme::MUTED,
    );
    let cust_y = cust_title_y + 19.0;
    let cust_h = 88.0;
    let custom_lists: Vec<(String, String, usize, bool, Vec<Game>)> = app
        .store
        .home_collections()
        .into_iter()
        .take(3)
        .map(|l| {
            (
                l.id.clone(),
                l.display_name(),
                l.entries.len(),
                l.pinned,
                l.entries
                    .iter()
                    .take(2)
                    .map(|e| e.resolved_game())
                    .collect(),
            )
        })
        .collect();
    let total_tiles = (custom_lists.len() + 1).min(4);
    let tile_w = (cw - gap * 3.0) / 4.0;

    for i in 0..total_tiles {
        let x = pad + i as f32 * (tile_w + gap);
        let focused = app.home_row == 3 && app.home_col == i;
        if i < custom_lists.len() {
            let (_, ref name, count, pinned, ref thumbs) = custom_lists[i];
            let col = theme::custom_list_color(name);
            canvas.fill_round_rect(
                x,
                cust_y,
                tile_w,
                cust_h,
                12.0,
                if focused {
                    theme::SURFACE_2
                } else {
                    theme::SURFACE
                },
            );
            canvas.fill_round_rect(x + 10.0, cust_y + 9.0, 24.0, 4.0, 2.0, col);
            for (pi, g) in thumbs.iter().enumerate() {
                draw_mini_cover_sized(
                    app,
                    canvas,
                    g,
                    (x + tile_w - 34.0 - pi as f32 * 13.0) as i32,
                    (cust_y + 8.0) as i32,
                    28,
                    36,
                );
            }
            canvas.draw_text_ellipsis(
                FontKind::SemiBold,
                if lg { 14.0 } else { 12.5 },
                x + 10.0,
                cust_y + 47.0,
                tile_w - 18.0,
                name,
                theme::TEXT,
            );
            let sub = if pinned {
                format!("{count} • Pinned")
            } else {
                format!("{count} games")
            };
            canvas.draw_text_ellipsis(
                FontKind::SemiBold,
                if lg { 11.5 } else { 10.5 },
                x + 10.0,
                cust_y + 66.0,
                tile_w - 18.0,
                &sub,
                theme::MUTED,
            );
            if focused {
                draw_glow_frame(canvas, x, cust_y, tile_w, cust_h, 12.0, col, pulse);
            } else {
                canvas.stroke_round_rect(x, cust_y, tile_w, cust_h, 12.0, 1.0, theme::LINE);
            }
        } else {
            canvas.fill_round_rect(
                x,
                cust_y,
                tile_w,
                cust_h,
                12.0,
                if focused {
                    theme::SURFACE_2
                } else {
                    theme::BG_RAISED
                },
            );
            canvas.draw_text_centered(
                FontKind::Display,
                26.0,
                x + tile_w * 0.5,
                cust_y + 18.0,
                "+",
                theme::ACCENT_2,
            );
            canvas.draw_text_centered(
                FontKind::SemiBold,
                if lg { 14.0 } else { 12.5 },
                x + tile_w * 0.5,
                cust_y + 52.0,
                "New List",
                theme::TEXT,
            );
            if focused {
                draw_glow_frame(canvas, x, cust_y, tile_w, cust_h, 12.0, theme::FOCUS, pulse);
            } else {
                canvas.stroke_round_rect(x, cust_y, tile_w, cust_h, 12.0, 1.0, theme::LINE_2);
            }
        }
    }

    // Row 3: Recently Added Games shelf
    let cols = app.grid_cols();
    let recent = app.store.recent_games(cols);
    if !recent.is_empty() {
        let rec_title_y = cust_y + cust_h + 14.0;
        canvas.draw_text(
            FontKind::SemiBold,
            if lg { 12.5 } else { 11.5 },
            pad,
            rec_title_y,
            "RECENTLY ADDED",
            theme::MUTED,
        );
        let rec_y = rec_title_y + 19.0;
        let card_w = (cw - gap * (cols - 1) as f32) / cols as f32;
        let card_h = if lg { 190.0 } else { 174.0 };
        for (i, game) in recent.iter().enumerate() {
            let x = pad + i as f32 * (card_w + gap);
            let focused = app.home_row == 4 && app.home_col == i;
            draw_game_grid_card(app, canvas, game, x, rec_y, card_w, card_h, focused, pulse);
        }
    }
}

// ---------------------------------------------------------------------------
// LISTS TAB
// ---------------------------------------------------------------------------

fn render_lists(app: &mut App, canvas: &mut Canvas, pulse: f32) {
    let lg = app.config.large_text;
    let pad = 16.0;
    let cw = SCREEN_W as f32 - pad * 2.0;

    canvas.draw_text(
        FontKind::Display,
        if lg { 19.0 } else { 17.0 },
        pad,
        CONTENT_Y + 10.0,
        "Your Lists",
        theme::TEXT,
    );
    let summary = format!(
        "{} collections • {} unique games",
        app.store.payload.lists.len(),
        app.store.unique_game_count()
    );
    canvas.draw_text(
        FontKind::SemiBold,
        if lg { 13.0 } else { 11.5 },
        pad,
        CONTENT_Y + 34.0,
        &summary,
        theme::MUTED,
    );
    canvas.draw_pill(
        SCREEN_W as f32 - pad - 236.0,
        CONTENT_Y + 13.0,
        "SEL  On Device",
        theme::PLAYING.with_alpha(48),
        theme::PLAYING,
        if lg { 12.0 } else { 11.0 },
    );
    canvas.draw_pill(
        SCREEN_W as f32 - pad - 114.0,
        CONTENT_Y + 13.0,
        "Y  + New List",
        theme::ACCENT.with_alpha(58),
        theme::ACCENT_2,
        if lg { 12.0 } else { 11.0 },
    );

    let list_top = CONTENT_Y + 58.0;
    let view_h = CONTENT_H - 60.0;
    canvas.set_clip(0, list_top as i32, SCREEN_W as i32, view_h as i32);

    #[allow(clippy::type_complexity)]
    let lists: Vec<(
        String,
        String,
        usize,
        bool,
        bool,
        Option<PadTone>,
        Vec<Game>,
    )> = app
        .store
        .payload
        .lists
        .iter()
        .map(|l| {
            (
                l.id.clone(),
                l.display_name(),
                l.entries.len(),
                l.built_in,
                l.pinned,
                l.pad_tone(),
                l.entries
                    .iter()
                    .take(3)
                    .map(|e| e.resolved_game())
                    .collect(),
            )
        })
        .collect();

    let gap_x = 12.0;
    let gap_y = 10.0;
    let card_w = (cw - gap_x) / 2.0;
    let card_h = if lg { 94.0 } else { 86.0 };

    for (idx, (_, name, count, built_in, pinned, pad_tone, thumbs)) in lists.iter().enumerate() {
        let col = idx % 2;
        let row = idx / 2;
        let x = pad + col as f32 * (card_w + gap_x);
        let y = list_top + row as f32 * (card_h + gap_y) - app.lists_scroll_y;
        if y + card_h < list_top - 10.0 || y > list_top + view_h + 10.0 {
            continue;
        }
        let focused = idx == app.lists_selected;
        let accent = pad_tone
            .map(theme::pad_color)
            .unwrap_or_else(|| theme::custom_list_color(name));

        canvas.fill_round_rect(
            x,
            y,
            card_w,
            card_h,
            12.0,
            if focused {
                theme::SURFACE_2
            } else {
                theme::SURFACE
            },
        );
        canvas.fill_round_rect(x + 6.0, y + 12.0, 4.5, card_h - 24.0, 2.25, accent);

        let tx = x + 19.0;
        let text_max = card_w - 114.0;
        canvas.draw_text_ellipsis(
            FontKind::Display,
            if lg { 17.5 } else { 16.0 },
            tx,
            y + 13.0,
            text_max,
            name,
            theme::TEXT,
        );

        let kind_label = if *built_in { "Built-in" } else { "Custom" };
        let sub = format!("{count} games • {kind_label}");
        canvas.draw_text_ellipsis(
            FontKind::SemiBold,
            if lg { 13.0 } else { 11.5 },
            tx,
            y + 38.0,
            text_max,
            &sub,
            theme::MUTED,
        );

        let mut bx = tx;
        let by = y + if lg { 61.0 } else { 57.0 };
        if *pinned {
            bx += canvas.draw_pill(
                bx,
                by,
                "PINNED",
                theme::QUEUED.with_alpha(44),
                theme::QUEUED,
                if lg { 10.5 } else { 9.5 },
            ) + 6.0;
        }
        if let Some(t) = pad_tone {
            canvas.draw_pill(
                bx,
                by,
                t.short_label(),
                accent.with_alpha(42),
                accent,
                if lg { 10.5 } else { 9.5 },
            );
        }

        for (ti, g) in thumbs.iter().enumerate().rev() {
            let mx = (x + card_w - 48.0 - ti as f32 * 16.0) as i32;
            let my = (y + (card_h - 46.0) * 0.5) as i32;
            draw_mini_cover(app, canvas, g, mx, my);
        }

        if focused {
            draw_glow_frame(canvas, x, y, card_w, card_h, 12.0, accent, pulse);
        } else {
            canvas.stroke_round_rect(x, y, card_w, card_h, 12.0, 1.0, theme::LINE);
        }
    }
}

// ---------------------------------------------------------------------------
// LIST DETAIL (GRID + SPLIT LIST)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn render_list_detail(
    app: &mut App,
    canvas: &mut Canvas,
    games: &[Game],
    selected: usize,
    sort: ListSort,
    filter: &str,
    scroll_y: f32,
    pulse: f32,
) {
    let lg = app.config.large_text;
    let pad = 16.0;
    let cw = SCREEN_W as f32 - pad * 2.0;

    let bar_y = CONTENT_Y + 7.0;
    let view_label = if app.config.grid_view {
        "COVER GRID"
    } else {
        "SPLIT LIST"
    };
    let pill_sz = if lg { 11.0 } else { 10.0 };
    let mut hx = pad;
    hx += canvas.draw_pill(
        hx,
        bar_y,
        view_label,
        theme::SURFACE_2,
        theme::ACCENT_2,
        pill_sz,
    ) + 8.0;
    hx += canvas.draw_pill(
        hx,
        bar_y,
        &format!("SORT: {}", sort.label().to_uppercase()),
        theme::SURFACE_2,
        theme::TEXT,
        pill_sz,
    ) + 8.0;
    if !filter.is_empty() {
        canvas.draw_pill(
            hx,
            bar_y,
            &format!("FILTER: \"{filter}\""),
            theme::QUEUED.with_alpha(44),
            theme::QUEUED,
            pill_sz,
        );
    }

    let body_y = CONTENT_Y + 34.0;
    let body_h = CONTENT_H - 36.0;

    if games.is_empty() {
        canvas.draw_text_centered(
            FontKind::Display,
            19.0,
            SCREEN_W as f32 * 0.5,
            body_y + 115.0,
            if filter.is_empty() {
                "This list is empty"
            } else {
                "No matching games"
            },
            theme::TEXT,
        );
        canvas.draw_text_centered(
            FontKind::SemiBold,
            14.0,
            SCREEN_W as f32 * 0.5,
            body_y + 148.0,
            if filter.is_empty() {
                "Open Discover to add games to this list."
            } else {
                "Press B to clear your filter."
            },
            theme::MUTED,
        );
        return;
    }

    let sel = selected.min(games.len() - 1);
    canvas.set_clip(0, body_y as i32, SCREEN_W as i32, body_h as i32);

    if app.config.grid_view {
        let cols = app.grid_cols();
        let gap = 10.0;
        let card_w = (cw - gap * (cols - 1) as f32) / cols as f32;
        let card_h = if lg { 192.0 } else { 178.0 };
        let row_stride = card_h + 10.0;

        for (i, game) in games.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let x = pad + col as f32 * (card_w + gap);
            let y = body_y + 4.0 + row as f32 * row_stride - scroll_y;
            if y + card_h < body_y - 10.0 || y > body_y + body_h + 10.0 {
                continue;
            }
            draw_game_grid_card(app, canvas, game, x, y, card_w, card_h, i == sel, pulse);
        }
    } else {
        let left_w = 348.0;
        let row_h = if lg { 58.0 } else { 50.0 };
        let row_stride = row_h + 6.0;
        for (i, game) in games.iter().enumerate() {
            let y = body_y + 4.0 + i as f32 * row_stride - scroll_y;
            if y + row_h < body_y - 10.0 || y > body_y + body_h + 10.0 {
                continue;
            }
            let focused = i == sel;
            let st = app.store.personal_for(&game.key());
            let has_rom = app.rom_index.best_match(game).is_some();
            canvas.fill_round_rect(
                pad,
                y,
                left_w,
                row_h,
                10.0,
                if focused {
                    theme::SURFACE_2
                } else {
                    theme::SURFACE
                },
            );
            draw_mini_cover(
                app,
                canvas,
                game,
                (pad + 7.0) as i32,
                (y + (row_h - 46.0) * 0.5) as i32,
            );
            let tx = pad + 52.0;
            canvas.draw_text_ellipsis(
                FontKind::SemiBold,
                if lg { 15.0 } else { 13.0 },
                tx,
                y + 8.0,
                left_w - 114.0,
                &game.name,
                if focused {
                    Rgba::rgb(255, 255, 255)
                } else {
                    theme::TEXT
                },
            );
            let sub = format!(
                "{} • {}",
                game.release_year()
                    .map(|y| y.to_string())
                    .unwrap_or_else(|| "—".into()),
                game.primary_platform().unwrap_or("Unknown")
            );
            canvas.draw_text_ellipsis(
                if lg {
                    FontKind::SemiBold
                } else {
                    FontKind::Regular
                },
                if lg { 12.5 } else { 11.0 },
                tx,
                y + if lg { 32.0 } else { 27.0 },
                left_w - 122.0,
                &sub,
                theme::MUTED,
            );

            if let Some(r) = st.rating {
                let col = theme::rating_color(r);
                canvas.draw_pill(
                    pad + left_w - 52.0,
                    y + 7.0,
                    &format!("{r}/10"),
                    col.with_alpha(48),
                    col,
                    if lg { 11.0 } else { 10.0 },
                );
            } else if has_rom {
                canvas.draw_pill(
                    pad + left_w - 48.0,
                    y + 7.0,
                    "▶",
                    theme::FINISHED,
                    theme::ON_FILL,
                    10.5,
                );
            }
            let mut dx = pad + left_w - 14.0;
            for tone in PadTone::ALL.iter().rev() {
                if st.pad_tones.contains(tone) {
                    canvas.fill_circle(dx, y + row_h - 14.0, 4.2, theme::pad_color(*tone));
                    dx -= 11.5;
                }
            }
            if focused {
                draw_glow_frame(canvas, pad, y, left_w, row_h, 10.0, theme::FOCUS, pulse);
            } else {
                canvas.stroke_round_rect(pad, y, left_w, row_h, 10.0, 1.0, theme::LINE);
            }
        }

        // Right inspector panel
        canvas.clear_clip();
        let rx = pad + left_w + 12.0;
        let rw = SCREEN_W as f32 - rx - pad;
        let rh = body_h - 6.0;
        let g = &games[sel];
        let st = app.store.personal_for(&g.key());
        let rom_match = app.rom_index.best_match(g);
        canvas.fill_round_rect(rx, body_y + 4.0, rw, rh, 14.0, theme::SURFACE);
        canvas.stroke_round_rect(rx, body_y + 4.0, rw, rh, 14.0, 1.0, theme::LINE_2);

        let cover_w = 128;
        let cover_h = 170;
        let cx = rx + (rw - cover_w as f32) * 0.5;
        let cy = body_y + 14.0;
        draw_cover_or_placeholder(
            app, canvas, g, cx as i32, cy as i32, cover_w, cover_h, 10.0, true,
        );

        let ty = cy + cover_h as f32 + 10.0;
        canvas.draw_text_ellipsis(
            FontKind::Display,
            if lg { 16.0 } else { 14.5 },
            rx + 12.0,
            ty,
            rw - 24.0,
            &g.name,
            theme::TEXT,
        );
        let meta = format!(
            "{} • {}",
            g.developer,
            g.release_year().map(|y| y.to_string()).unwrap_or_default()
        );
        canvas.draw_text_ellipsis(
            FontKind::SemiBold,
            if lg { 12.5 } else { 11.0 },
            rx + 12.0,
            ty + 22.0,
            rw - 24.0,
            &meta,
            theme::MUTED,
        );

        let mut px = rx + 12.0;
        let py = ty + 43.0;
        if let Some(ref m) = rom_match {
            px += canvas.draw_pill(
                px,
                py,
                &format!("▶ {}", m.rom.system_label),
                theme::FINISHED,
                theme::ON_FILL,
                11.0,
            ) + 6.0;
        }
        if let Some(r) = st.rating {
            let c = theme::rating_color(r);
            px += canvas.draw_pill(px, py, &format!("{r}/10"), c.with_alpha(48), c, 11.0) + 6.0;
        }
        if let Some(score) = g.best_score() {
            let c = theme::critic_color(score);
            canvas.draw_pill(px, py, &format!("IGDB {score}"), c.with_alpha(42), c, 11.0);
        }

        let blurb = st.review_text.as_deref().unwrap_or(&g.summary);
        canvas.draw_text_wrapped(
            FontKind::Regular,
            if lg { 13.0 } else { 11.0 },
            rx + 12.0,
            py + 28.0,
            rw - 24.0,
            4,
            if lg { 16.5 } else { 14.5 },
            blurb,
            theme::TEXT_2,
        );
    }
}

// ---------------------------------------------------------------------------
// DISCOVER TAB
// ---------------------------------------------------------------------------

fn render_discover(app: &mut App, canvas: &mut Canvas, pulse: f32) {
    let lg = app.config.large_text;
    let pad = 16.0;
    let cw = SCREEN_W as f32 - pad * 2.0;

    let sy = CONTENT_Y + 9.0;
    let bar_focused = app.discover_focus_bar;
    canvas.fill_round_rect(pad, sy, cw, 36.0, 10.0, theme::SURFACE);
    canvas.stroke_round_rect(
        pad,
        sy,
        cw,
        36.0,
        10.0,
        if bar_focused { 2.0 } else { 1.0 },
        if bar_focused {
            theme::FOCUS
        } else {
            theme::LINE_2
        },
    );
    let prompt = if app.discover_query.is_empty() {
        "Press Y to search catalog..."
    } else {
        &app.discover_query
    };
    canvas.draw_text_ellipsis(
        FontKind::SemiBold,
        if lg { 14.0 } else { 12.5 },
        pad + 12.0,
        sy + 9.5,
        cw - 118.0,
        prompt,
        if app.discover_query.is_empty() {
            theme::MUTED
        } else {
            theme::TEXT
        },
    );
    let count_str = if app.discover_loading {
        "Searching...".to_string()
    } else {
        format!("{} found", app.discover_total)
    };
    let cw_txt = canvas.measure_text(FontKind::SemiBold, if lg { 12.0 } else { 10.5 }, &count_str);
    canvas.draw_text(
        FontKind::SemiBold,
        if lg { 12.0 } else { 10.5 },
        pad + cw - cw_txt - 12.0,
        sy + 11.0,
        &count_str,
        theme::ACCENT_2,
    );

    let py = sy + 44.0;
    let mut px = pad;
    for (i, preset) in DiscoverPreset::ALL.iter().enumerate() {
        let active = i == app.discover_preset;
        let bg = if active {
            if bar_focused {
                theme::ACCENT
            } else {
                theme::ACCENT.with_alpha(68)
            }
        } else {
            theme::SURFACE
        };
        let fg = if active {
            if bar_focused {
                Rgba::rgb(255, 255, 255)
            } else {
                theme::ACCENT_2
            }
        } else {
            theme::TEXT_2
        };
        let w = canvas.draw_pill(px, py, preset.label(), bg, fg, if lg { 11.5 } else { 10.5 });
        px += w + 7.0;
    }

    let grid_y = py + 30.0;
    let grid_h = CONTENT_H - (grid_y - CONTENT_Y) - 2.0;
    canvas.set_clip(0, grid_y as i32, SCREEN_W as i32, grid_h as i32);

    if app.discover_results.is_empty() {
        canvas.draw_text_centered(
            FontKind::Display,
            17.5,
            SCREEN_W as f32 * 0.5,
            grid_y + 100.0,
            if app.discover_loading {
                "Searching catalog..."
            } else {
                "No games matched"
            },
            theme::TEXT,
        );
        return;
    }

    let results = app.discover_results.clone();
    let cols = app.grid_cols();
    let gap = 10.0;
    let card_w = (cw - gap * (cols - 1) as f32) / cols as f32;
    let card_h = if lg { 192.0 } else { 176.0 };
    let row_stride = card_h + 10.0;

    for (i, game) in results.iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        let x = pad + col as f32 * (card_w + gap);
        let y = grid_y + 4.0 + row as f32 * row_stride - app.discover_scroll_y;
        if y + card_h < grid_y - 10.0 || y > grid_y + grid_h + 10.0 {
            continue;
        }
        let focused = !app.discover_focus_bar && i == app.discover_selected;
        draw_game_grid_card(app, canvas, game, x, y, card_w, card_h, focused, pulse);
    }
}

// ---------------------------------------------------------------------------
// GAME DETAIL SCREEN
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn render_game_detail(
    app: &mut App,
    canvas: &mut Canvas,
    game: &Game,
    section: usize,
    pad_col: usize,
    rating_col: usize,
    action_col: usize,
    media_col: usize,
    pulse: f32,
) {
    let lg = app.config.large_text;

    if let Some(url) = app.cover_url_for(game) {
        if let Some(bundle) = app.images.get(&url) {
            let bd = bundle.backdrop.clone();
            canvas.draw_backdrop(
                &bd,
                0,
                CONTENT_Y as i32,
                SCREEN_W as i32,
                CONTENT_H as i32,
                0.72,
            );
        }
    }
    canvas.fill_gradient_v(
        0.0,
        CONTENT_Y,
        SCREEN_W as f32,
        CONTENT_H,
        Rgba::rgba(11, 11, 16, 140),
        Rgba::rgba(11, 11, 16, 250),
    );

    let st = app.store.personal_for(&game.key());
    let rom_match = app.rom_index.best_match(game);
    let pad = 16.0;
    let top = CONTENT_Y + 12.0;

    // Left Column: Crisp Cover Art + Score Card + Dates Card
    let cover_w = 148;
    let cover_h = 196;
    draw_cover_or_placeholder(
        app, canvas, game, pad as i32, top as i32, cover_w, cover_h, 12.0, true,
    );
    canvas.stroke_round_rect(
        pad,
        top,
        cover_w as f32,
        cover_h as f32,
        12.0,
        1.5,
        Rgba::rgba(255, 255, 255, 38),
    );

    // Score card
    let mut sy = top + cover_h as f32 + 10.0;
    canvas.fill_round_rect(
        pad,
        sy,
        cover_w as f32,
        56.0,
        10.0,
        theme::SURFACE.with_alpha(238),
    );
    canvas.stroke_round_rect(pad, sy, cover_w as f32, 56.0, 10.0, 1.0, theme::LINE);
    let my_rating_str = st
        .rating
        .map(|r| format!("{r}/10"))
        .unwrap_or_else(|| "—".into());
    let my_col = st.rating.map(theme::rating_color).unwrap_or(theme::MUTED);
    canvas.draw_text(
        FontKind::SemiBold,
        if lg { 10.5 } else { 9.5 },
        pad + 10.0,
        sy + 7.0,
        "MY SCORE",
        theme::MUTED,
    );
    canvas.draw_text(
        FontKind::Display,
        19.0,
        pad + 10.0,
        sy + 24.0,
        &my_rating_str,
        my_col,
    );

    let igdb_str = game
        .best_score()
        .map(|s| format!("{s}"))
        .unwrap_or_else(|| "—".into());
    let igdb_col = game
        .best_score()
        .map(theme::critic_color)
        .unwrap_or(theme::MUTED);
    canvas.draw_text(
        FontKind::SemiBold,
        if lg { 10.5 } else { 9.5 },
        pad + 90.0,
        sy + 7.0,
        "IGDB",
        theme::MUTED,
    );
    canvas.draw_text(
        FontKind::Display,
        19.0,
        pad + 90.0,
        sy + 24.0,
        &igdb_str,
        igdb_col,
    );

    // Dates / ROM status card
    sy += 64.0;
    canvas.fill_round_rect(
        pad,
        sy,
        cover_w as f32,
        66.0,
        10.0,
        theme::SURFACE.with_alpha(232),
    );
    canvas.stroke_round_rect(pad, sy, cover_w as f32, 66.0, 10.0, 1.0, theme::LINE);
    let started = st.started_on.as_deref().unwrap_or("Not started");
    let finished_str = if let Some(ref d) = st.completed_on {
        d.as_str()
    } else if st.finished {
        "Finished"
    } else {
        "In progress"
    };
    canvas.draw_text(
        FontKind::SemiBold,
        10.5,
        pad + 10.0,
        sy + 7.0,
        "STARTED",
        theme::MUTED,
    );
    canvas.draw_text_ellipsis(
        FontKind::Mono,
        12.0,
        pad + 10.0,
        sy + 20.0,
        cover_w as f32 - 20.0,
        started,
        theme::TEXT,
    );
    canvas.draw_text(
        FontKind::SemiBold,
        10.5,
        pad + 10.0,
        sy + 36.0,
        "FINISHED",
        theme::MUTED,
    );
    canvas.draw_text_ellipsis(
        FontKind::Mono,
        12.0,
        pad + 10.0,
        sy + 49.0,
        cover_w as f32 - 20.0,
        finished_str,
        if st.finished {
            theme::FINISHED
        } else {
            theme::MUTED
        },
    );

    // Right Column
    let rx = pad + cover_w as f32 + 16.0;
    let rw = SCREEN_W as f32 - rx - pad;

    let title_sz = if lg { 21.0 } else { 19.0 };
    let lines = canvas.draw_text_wrapped(
        FontKind::Display,
        title_sz,
        rx,
        top,
        rw,
        2,
        23.0,
        &game.name,
        theme::TEXT,
    );
    let meta_y = top + lines as f32 * 23.0 + 2.0;
    let meta = format!(
        "{} • {} • {}",
        game.release_year()
            .map(|y| y.to_string())
            .unwrap_or_else(|| "TBA".into()),
        if game.developer.is_empty() {
            "Unknown"
        } else {
            &game.developer
        },
        game.platforms
            .iter()
            .take(2)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    );
    canvas.draw_text_ellipsis(
        FontKind::SemiBold,
        if lg { 13.0 } else { 11.5 },
        rx,
        meta_y,
        rw,
        &meta,
        theme::TEXT_2,
    );

    // Genre & Local ROM pills
    let mut gx = rx;
    let gy = meta_y + 20.0;
    if let Some(ref m) = rom_match {
        let w = canvas.draw_pill(
            gx,
            gy,
            &format!("▶ ON DEVICE ({})", m.rom.system_label),
            theme::FINISHED,
            theme::ON_FILL,
            10.5,
        );
        gx += w + 6.0;
    }
    for g in game.genres.iter().take(3) {
        if gx > rx + rw - 65.0 {
            break;
        }
        let w = canvas.draw_pill(
            gx,
            gy,
            g,
            theme::SURFACE_2.with_alpha(235),
            theme::TEXT_2,
            10.5,
        );
        gx += w + 6.0;
    }

    // Section 0: THE PAD (6-item 3x2 grid)
    let pad_y = gy + 24.0;
    canvas.draw_text(
        FontKind::SemiBold,
        if lg { 11.0 } else { 10.0 },
        rx,
        pad_y,
        "THE PAD",
        if section == 0 {
            theme::ACCENT_2
        } else {
            theme::MUTED
        },
    );
    let btn_y = pad_y + 14.0;
    let gap = 6.0;
    let bw = (rw - gap * 2.0) / 3.0;
    let bh = 28.0;
    let p_row_gap = 5.0;
    for (i, tone) in PadTone::ALL.iter().enumerate() {
        let pr = i / 3;
        let pc = i % 3;
        let bx = rx + pc as f32 * (bw + gap);
        let by = btn_y + pr as f32 * (bh + p_row_gap);
        let active = st.pad_tones.contains(tone);
        let focused = section == 0 && pad_col == i;
        let col = theme::pad_color(*tone);
        let bg = if active {
            col
        } else {
            theme::SURFACE_2.with_alpha(240)
        };
        let fg = if active { theme::ON_FILL } else { theme::TEXT };
        canvas.fill_round_rect(bx, by, bw, bh, 8.0, bg);
        let label = if active {
            format!("✓ {}", tone.display_name())
        } else {
            tone.display_name().to_string()
        };
        canvas.draw_text_centered(
            FontKind::SemiBold,
            if lg { 12.0 } else { 11.0 },
            bx + bw * 0.5,
            by + 7.0,
            &label,
            fg,
        );
        if focused {
            draw_glow_frame(
                canvas,
                bx,
                by,
                bw,
                bh,
                8.0,
                if active {
                    Rgba::rgb(255, 255, 255)
                } else {
                    col
                },
                pulse,
            );
        } else {
            canvas.stroke_round_rect(
                bx,
                by,
                bw,
                bh,
                8.0,
                1.0,
                if active { col } else { theme::LINE_2 },
            );
        }
    }

    // Section 1: PERSONAL SCORE
    let rate_y = btn_y + bh * 2.0 + p_row_gap + 8.0;
    canvas.draw_text(
        FontKind::SemiBold,
        if lg { 11.0 } else { 10.0 },
        rx,
        rate_y,
        "MY SCORE  (LEFT/RIGHT, A SAVE)",
        if section == 1 {
            theme::ACCENT_2
        } else {
            theme::MUTED
        },
    );
    let rby = rate_y + 14.0;
    let r_gap = 3.5;
    let r_w = (rw - r_gap * 11.0) / 12.0;
    let r_h = 27.0;
    for i in 0..12 {
        let bx = rx + i as f32 * (r_w + r_gap);
        let focused = section == 1 && rating_col == i;
        let is_saved = match (i, st.rating) {
            (0, None) => true,
            (n, Some(r)) if n > 0 && (n - 1) as i32 == r => true,
            _ => false,
        };
        let label = if i == 0 {
            "×".to_string()
        } else {
            format!("{}", i - 1)
        };
        let accent = if i == 0 {
            theme::MUTED
        } else {
            theme::rating_color((i - 1) as i32)
        };
        let bg = if is_saved {
            accent
        } else if focused {
            theme::SURFACE_3
        } else {
            theme::SURFACE.with_alpha(235)
        };
        let fg = if is_saved {
            theme::ON_FILL
        } else {
            theme::TEXT
        };
        canvas.fill_round_rect(bx, rby, r_w, r_h, 6.5, bg);
        canvas.draw_text_centered(
            FontKind::Mono,
            if lg { 12.5 } else { 11.5 },
            bx + r_w * 0.5,
            rby + 6.5,
            &label,
            fg,
        );
        if focused {
            draw_glow_frame(canvas, bx, rby, r_w, r_h, 6.5, theme::FOCUS, pulse);
        } else {
            canvas.stroke_round_rect(bx, rby, r_w, r_h, 6.5, 1.0, theme::LINE);
        }
    }

    // Section 2: PLAY & ACTIONS ROW
    let media_items = app.media_for(&game.key()).to_vec();
    let media_loading = app.media_loading.contains(&game.key());
    let act_y = rby + r_h + 8.0;
    canvas.draw_text(
        FontKind::SemiBold,
        if lg { 11.0 } else { 10.0 },
        rx,
        act_y,
        "LAUNCH & MANAGE",
        if section == 2 {
            theme::ACCENT_2
        } else {
            theme::MUTED
        },
    );
    let aby = act_y + 14.0;
    let custom_memberships = app
        .store
        .custom_lists()
        .iter()
        .filter(|l| st.list_ids.contains(&l.id))
        .count();
    let play_label = match &rom_match {
        Some(m) => format!("▶ Play {}", m.rom.system_label),
        None => "Find ROM".to_string(),
    };
    let second_label = if !media_items.is_empty() {
        format!("Shots ({})", media_items.len())
    } else if st.finished {
        "Undo Fin".into()
    } else if st.started_on.is_some() {
        "Finish".into()
    } else {
        "Start".into()
    };
    let actions = [
        play_label,
        second_label,
        format!("Lists ({custom_memberships})"),
        if st.review_text.is_some() {
            "Review ✓".into()
        } else {
            "About".into()
        },
    ];
    let abw = (rw - gap * 3.0) / 4.0;
    let abh = 31.0;
    for (i, label) in actions.iter().enumerate() {
        let bx = rx + i as f32 * (abw + gap);
        let focused = section == 2 && action_col == i;
        let is_play_ready = i == 0 && rom_match.is_some();
        let bg = if is_play_ready {
            theme::FINISHED
        } else if focused {
            theme::ACCENT
        } else {
            theme::SURFACE_2.with_alpha(240)
        };
        let fg = if is_play_ready {
            theme::ON_FILL
        } else if focused {
            Rgba::rgb(255, 255, 255)
        } else {
            theme::TEXT
        };
        canvas.fill_round_rect(bx, aby, abw, abh, 8.0, bg);
        canvas.draw_text_centered(
            FontKind::SemiBold,
            if lg { 12.0 } else { 11.0 },
            bx + abw * 0.5,
            aby + 8.5,
            label,
            fg,
        );
        if focused {
            draw_glow_frame(
                canvas,
                bx,
                aby,
                abw,
                abh,
                8.0,
                if is_play_ready {
                    Rgba::rgb(255, 255, 255)
                } else {
                    theme::ACCENT_2
                },
                pulse,
            );
        } else {
            canvas.stroke_round_rect(
                bx,
                aby,
                abw,
                abh,
                8.0,
                1.0,
                if is_play_ready {
                    theme::FINISHED
                } else {
                    theme::LINE_2
                },
            );
        }
    }

    // Section 3: IGDB Game Screenshots Strip (or About / Review fallback)
    let card_y = aby + abh + 8.0;
    let card_h = (CONTENT_Y + CONTENT_H - 8.0 - card_y).max(74.0);
    let focused = section == 3;
    canvas.fill_round_rect(rx, card_y, rw, card_h, 11.0, theme::SURFACE.with_alpha(238));

    if !media_items.is_empty() {
        let header = format!("GAME SCREENSHOTS ({})  •  A TO EXPAND", media_items.len());
        canvas.draw_text(
            FontKind::SemiBold,
            if lg { 11.0 } else { 10.0 },
            rx + 10.0,
            card_y + 6.0,
            &header,
            if focused {
                theme::ACCENT_2
            } else {
                theme::MUTED
            },
        );
        let strip_y = card_y + 22.0;
        let strip_h = (card_h - 29.0).clamp(44.0, 82.0);
        let t_gap = 8.0;
        let visible = media_items.len().min(3);
        let tw = (rw - 20.0 - t_gap * 2.0) / 3.0;

        for (i, item) in media_items.iter().take(visible).enumerate() {
            let tx = rx + 10.0 + i as f32 * (tw + t_gap);
            let thumb_focused = focused && media_col == i;
            canvas.fill_round_rect(tx, strip_y, tw, strip_h, 7.0, theme::BG_RAISED);
            if let Some(url) = item.thumb_url() {
                if let Some(mb) = app.images.get_media(&url) {
                    let pm = mb.thumb.clone();
                    canvas.draw_pixmap_rounded(
                        &pm,
                        tx as i32,
                        strip_y as i32,
                        tw as i32,
                        strip_h as i32,
                        7.0,
                        1.0,
                    );
                } else {
                    canvas.draw_text_centered(
                        FontKind::SemiBold,
                        10.5,
                        tx + tw * 0.5,
                        strip_y + strip_h * 0.4,
                        "Loading...",
                        theme::MUTED,
                    );
                }
            }
            if i == 2 && media_items.len() > 3 {
                let extra = format!("+{}", media_items.len() - 3);
                canvas.draw_pill(
                    tx + tw - 36.0,
                    strip_y + strip_h - 21.0,
                    &extra,
                    Rgba::rgba(11, 11, 16, 220),
                    theme::TEXT,
                    10.0,
                );
            }
            if thumb_focused {
                draw_glow_frame(canvas, tx, strip_y, tw, strip_h, 7.0, theme::FOCUS, pulse);
            } else {
                canvas.stroke_round_rect(tx, strip_y, tw, strip_h, 7.0, 1.0, theme::LINE_2);
            }
        }
        if focused {
            canvas.stroke_round_rect(rx, card_y, rw, card_h, 11.0, 1.5, theme::ACCENT_2);
        } else {
            canvas.stroke_round_rect(rx, card_y, rw, card_h, 11.0, 1.0, theme::LINE);
        }
    } else if let Some(ref rev) = st.review_text {
        canvas.draw_text(
            FontKind::SemiBold,
            if lg { 11.0 } else { 10.0 },
            rx + 12.0,
            card_y + 7.0,
            "YOUR REVIEW  (A TO READ)",
            theme::PLAYED,
        );
        canvas.draw_text_wrapped(
            FontKind::Regular,
            if lg { 13.0 } else { 11.5 },
            rx + 12.0,
            card_y + 23.0,
            rw - 24.0,
            3,
            if lg { 16.5 } else { 15.0 },
            rev,
            theme::TEXT,
        );
        if focused {
            draw_glow_frame(canvas, rx, card_y, rw, card_h, 11.0, theme::FOCUS, pulse);
        } else {
            canvas.stroke_round_rect(rx, card_y, rw, card_h, 11.0, 1.0, theme::LINE);
        }
    } else {
        let lbl = if media_loading {
            "LOADING SCREENSHOTS..."
        } else {
            "ABOUT  (A TO READ MORE)"
        };
        canvas.draw_text(
            FontKind::SemiBold,
            if lg { 11.0 } else { 10.0 },
            rx + 12.0,
            card_y + 7.0,
            lbl,
            theme::MUTED,
        );
        let text = if game.summary.is_empty() {
            "No summary available."
        } else {
            &game.summary
        };
        canvas.draw_text_wrapped(
            FontKind::Regular,
            if lg { 13.0 } else { 11.5 },
            rx + 12.0,
            card_y + 23.0,
            rw - 24.0,
            3,
            if lg { 16.5 } else { 15.0 },
            text,
            theme::TEXT_2,
        );
        if focused {
            draw_glow_frame(canvas, rx, card_y, rw, card_h, 11.0, theme::FOCUS, pulse);
        } else {
            canvas.stroke_round_rect(rx, card_y, rw, card_h, 11.0, 1.0, theme::LINE);
        }
    }
}

// ---------------------------------------------------------------------------
// SETTINGS TAB
// ---------------------------------------------------------------------------

fn render_settings(app: &mut App, canvas: &mut Canvas, pulse: f32) {
    let lg = app.config.large_text;
    let pad = 16.0;
    let top = CONTENT_Y + 12.0;
    let left_w = 228.0;
    let right_x = pad + left_w + 14.0;
    let right_w = SCREEN_W as f32 - right_x - pad;
    let panel_h = CONTENT_H - 24.0;

    // Left: Connection & Device Card
    canvas.fill_round_rect(pad, top, left_w, panel_h, 14.0, theme::SURFACE);
    canvas.stroke_round_rect(pad, top, left_w, panel_h, 14.0, 1.0, theme::LINE_2);

    canvas.draw_text(
        FontKind::Display,
        17.5,
        pad + 14.0,
        top + 12.0,
        "Game List",
        theme::TEXT,
    );
    let ver_line = format!("ROCKNIX • RG35XXSP • v{CURRENT_VERSION}");
    canvas.draw_text(
        FontKind::Mono,
        10.5,
        pad + 14.0,
        top + 34.0,
        &ver_line,
        theme::ACCENT_2,
    );

    let (status_col, status_txt) = match app.conn {
        ConnectionState::Online => (theme::FINISHED, "Connected Live"),
        ConnectionState::Demo => (theme::ACCENT_2, "Demo Showcase"),
        ConnectionState::Connecting => (theme::QUEUED, "Connecting..."),
        ConnectionState::Offline => (theme::LOW, "Offline (Cached)"),
    };
    canvas.draw_pill(
        pad + 14.0,
        top + 54.0,
        status_txt,
        status_col.with_alpha(44),
        status_col,
        11.5,
    );

    let (cover_files, cover_bytes) = app.images.disk_cache_stats();
    let cache_mb = cover_bytes as f64 / (1024.0 * 1024.0);
    let rom_summary = if app.rom_index.ready {
        format!(
            "{} ROMs ({} sys)",
            app.rom_index.roms.len(),
            app.rom_index.systems_scanned
        )
    } else {
        "Scanning...".into()
    };
    let info_rows = [
        ("SERVER", app.config.normalized_server_url()),
        ("API KEY", app.config.masked_api_key()),
        (
            "ACCOUNT",
            app.store
                .payload
                .account
                .email
                .clone()
                .unwrap_or_else(|| "Local / Demo".into()),
        ),
        (
            "LIBRARY",
            format!(
                "{} lists • {} games",
                app.store.payload.lists.len(),
                app.store.unique_game_count()
            ),
        ),
        ("LOCAL ROMS", rom_summary.clone()),
        ("COVERS", format!("{cover_files} ({cache_mb:.1} MB)")),
    ];

    let mut iy = top + 88.0;
    for (k, v) in info_rows {
        canvas.draw_text(FontKind::SemiBold, 10.5, pad + 14.0, iy, k, theme::FAINT);
        canvas.draw_text_ellipsis(
            FontKind::Mono,
            12.0,
            pad + 14.0,
            iy + 14.0,
            left_w - 28.0,
            &v,
            theme::TEXT,
        );
        iy += 38.0;
    }

    canvas.draw_text_wrapped(
        FontKind::Regular,
        11.0,
        pad + 14.0,
        top + panel_h - 46.0,
        left_w - 28.0,
        2,
        15.0,
        "SELECT + START exits cleanly back to EmulationStation.",
        theme::MUTED,
    );

    // Right: Scrollable Settings List
    let auto_list = app.auto_import_list_name().unwrap_or_else(|| "OFF".into());
    let auto_col = if app.auto_import_list_name().is_some() {
        theme::FINISHED
    } else {
        theme::MUTED
    };
    let (update_val, update_col) = match &app.update_state {
        UpdateState::Idle => (format!("Check (v{CURRENT_VERSION})"), theme::ACCENT_2),
        UpdateState::Checking => ("Checking GitHub…".into(), theme::QUEUED),
        UpdateState::UpToDate => (format!("Up to date (v{CURRENT_VERSION})"), theme::FINISHED),
        UpdateState::Available(r) => (format!("Download {}!", r.tag), theme::FINISHED),
        UpdateState::Downloading {
            downloaded, total, ..
        } => {
            if *total > 0 {
                let pct = ((*downloaded as f64 / *total as f64) * 100.0).min(100.0) as u32;
                (format!("Downloading {pct}%"), theme::PLAYING)
            } else {
                ("Downloading…".into(), theme::PLAYING)
            }
        }
        UpdateState::Error => ("Retry check".into(), theme::LOW),
    };
    let items: [(&str, String, Rgba); 15] = [
        (
            "Sync Library Now",
            app.store
                .last_synced
                .clone()
                .unwrap_or_else(|| "Never".into()),
            theme::FINISHED,
        ),
        (
            "Discover Device Games",
            format!("{} ROMs • Import", app.rom_index.roms.len()),
            theme::PLAYING,
        ),
        ("Auto-Import Device", auto_list, auto_col),
        ("App Update (GitHub)", update_val, update_col),
        (
            "Auto-Update on Boot",
            if app.config.auto_install_updates {
                "ON (Auto-Install)".into()
            } else {
                "Notify Only".into()
            },
            if app.config.auto_install_updates {
                theme::FINISHED
            } else {
                theme::MUTED
            },
        ),
        (
            "Text Size",
            if app.config.large_text {
                "Large (RG35XXSP)".into()
            } else {
                "Compact".into()
            },
            theme::QUEUED,
        ),
        (
            "Swap A / B Buttons",
            if app.config.swap_ab {
                "Swapped (B Confirm)".into()
            } else {
                "Standard (A Confirm)".into()
            },
            theme::ACCENT_2,
        ),
        (
            "Collection View",
            if app.config.grid_view {
                "Cover Art Grid".into()
            } else {
                "Split List".into()
            },
            theme::ACCENT_2,
        ),
        ("Rescan Local ROMs", rom_summary, theme::FINISHED),
        ("Test Connection", "Ping /api/status".into(), theme::OWNED),
        (
            "Server URL",
            app.config.normalized_server_url(),
            theme::TEXT_2,
        ),
        (
            "API Key (glk_...)",
            app.config.masked_api_key(),
            theme::TEXT_2,
        ),
        (
            "Demo Mode",
            if app.config.demo_mode {
                "ON".into()
            } else {
                "OFF".into()
            },
            if app.config.demo_mode {
                theme::QUEUED
            } else {
                theme::MUTED
            },
        ),
        (
            "Clear Cover Cache",
            format!("{cover_files} files"),
            theme::MUTED,
        ),
        ("Quit to ROCKNIX", "Exit".into(), theme::LOW),
    ];

    canvas.set_clip(
        right_x as i32 - 4,
        top as i32 - 2,
        right_w as i32 + 8,
        panel_h as i32 + 4,
    );
    let row_h = if lg { 41.0 } else { 36.0 };
    let gap = 5.0;
    for (i, (label, val, val_col)) in items.iter().enumerate() {
        let y = top + i as f32 * (row_h + gap) - app.settings_scroll_y;
        if y + row_h < top - 10.0 || y > top + panel_h + 10.0 {
            continue;
        }
        let focused = i == app.settings_selected;
        canvas.fill_round_rect(
            right_x,
            y,
            right_w,
            row_h,
            10.0,
            if focused {
                theme::SURFACE_2
            } else {
                theme::SURFACE
            },
        );
        canvas.draw_text(
            FontKind::SemiBold,
            if lg { 14.0 } else { 12.5 },
            right_x + 12.0,
            y + (row_h - if lg { 14.0 } else { 12.5 }) * 0.45,
            label,
            if i == 14 { theme::LOW } else { theme::TEXT },
        );
        let vsz = if lg { 12.0 } else { 11.0 };
        let vw = canvas.measure_text(FontKind::Mono, vsz, val).min(168.0);
        canvas.draw_text_ellipsis(
            FontKind::Mono,
            vsz,
            right_x + right_w - vw - 12.0,
            y + (row_h - vsz) * 0.48,
            168.0,
            val,
            *val_col,
        );
        if focused {
            draw_glow_frame(
                canvas,
                right_x,
                y,
                right_w,
                row_h,
                10.0,
                if i == 14 { theme::LOW } else { theme::FOCUS },
                pulse,
            );
        } else {
            canvas.stroke_round_rect(right_x, y, right_w, row_h, 10.0, 1.0, theme::LINE);
        }
    }
    canvas.clear_clip();
}

// ---------------------------------------------------------------------------
// ON-DEVICE ROM DISCOVERY & IMPORT SCREEN
// ---------------------------------------------------------------------------

fn render_device_games(app: &mut App, canvas: &mut Canvas, pulse: f32) {
    let lg = app.config.large_text;
    let pad = 14.0;
    let cw = SCREEN_W as f32 - pad * 2.0;

    // 1. System filter pills row + Filter badge on right
    let strip_y = CONTENT_Y + 8.0;
    let filter_label = match app.device_filter {
        DeviceFilter::NeedsReview => {
            let (_, _, rev, _) = app.device_counts();
            format!("SEL: Review ({rev})")
        }
        other => format!("SEL: {}", other.label()),
    };
    let filter_col = match app.device_filter {
        DeviceFilter::NeedsReview => theme::QUEUED,
        DeviceFilter::Selected | DeviceFilter::Matched => theme::FINISHED,
        _ => theme::ACCENT_2,
    };
    let fw = canvas.measure_text(FontKind::SemiBold, 11.5, &filter_label) + 18.0;
    let fx = SCREEN_W as f32 - pad - fw;
    canvas.fill_round_rect(fx, strip_y, fw, 24.0, 12.0, filter_col.with_alpha(44));
    canvas.stroke_round_rect(fx, strip_y, fw, 24.0, 12.0, 1.0, filter_col);
    canvas.draw_text_centered(
        FontKind::SemiBold,
        11.5,
        fx + fw * 0.5,
        strip_y + 5.5,
        &filter_label,
        filter_col,
    );

    // Horizontal system chips (All + each discovered system bucket)
    let sys_area_w = (fx - pad - 8.0).max(120.0);
    canvas.set_clip(pad as i32, strip_y as i32 - 2, sys_area_w as i32, 28);
    let mut sx = pad;
    let all_label = format!("All ({})", app.device_entries.len());
    let total_chips = app.device_buckets.len() + 1;
    // Keep active chip scrolled into view
    let start_chip = app.device_system_idx.saturating_sub(2);
    for chip_idx in start_chip..total_chips {
        let label = if chip_idx == 0 {
            all_label.clone()
        } else {
            let b = &app.device_buckets[chip_idx - 1];
            format!("{} ({})", b.label, b.count)
        };
        let active = chip_idx == app.device_system_idx;
        let pw = canvas.measure_text(FontKind::SemiBold, 11.5, &label) + 16.0;
        if sx + pw > pad + sys_area_w + 40.0 {
            break;
        }
        canvas.fill_round_rect(
            sx,
            strip_y,
            pw,
            24.0,
            12.0,
            if active {
                theme::PLAYING
            } else {
                theme::SURFACE_2
            },
        );
        canvas.draw_text_centered(
            FontKind::SemiBold,
            11.5,
            sx + pw * 0.5,
            strip_y + 5.5,
            &label,
            if active {
                theme::ON_FILL
            } else {
                theme::TEXT_2
            },
        );
        sx += pw + 6.0;
    }
    canvas.clear_clip();

    // 2. Status / Progress / Auto-Import bar
    let bar_y = strip_y + 30.0;
    let bar_h = 28.0;
    canvas.fill_round_rect(pad, bar_y, cw, bar_h, 8.0, theme::SURFACE);
    canvas.stroke_round_rect(pad, bar_y, cw, bar_h, 8.0, 1.0, theme::LINE);

    if app.device_import_in_flight {
        let frac = if app.device_import_total > 0 {
            (app.device_import_done as f32 / app.device_import_total as f32).clamp(0.0, 1.0)
        } else {
            0.25
        };
        canvas.fill_round_rect(
            pad + 2.0,
            bar_y + 2.0,
            (cw - 4.0) * frac.max(0.06),
            bar_h - 4.0,
            6.0,
            theme::FINISHED.with_alpha(64),
        );
        let msg = format!(
            "Importing to \"{}\"… {}/{}",
            app.device_import_list_name, app.device_import_done, app.device_import_total
        );
        canvas.draw_text_ellipsis(
            FontKind::SemiBold,
            12.0,
            pad + 10.0,
            bar_y + 7.0,
            cw - 20.0,
            &msg,
            theme::FINISHED,
        );
    } else if app.device_matching {
        let frac = if app.device_match_total > 0 {
            (app.device_match_done as f32 / app.device_match_total as f32).clamp(0.0, 1.0)
        } else {
            0.1
        };
        canvas.fill_round_rect(
            pad + 2.0,
            bar_y + 2.0,
            (cw - 4.0) * frac.max(0.06),
            bar_h - 4.0,
            6.0,
            theme::PLAYING.with_alpha(58),
        );
        let msg = format!(
            "Matching ROMs (platform-verified)… {}/{}  (Y to stop)",
            app.device_match_done, app.device_match_total
        );
        canvas.draw_text_ellipsis(
            FontKind::SemiBold,
            12.0,
            pad + 10.0,
            bar_y + 7.0,
            cw - 20.0,
            &msg,
            theme::PLAYING,
        );
    } else {
        let (total_sys, matched_sys, review_sys, sel_total) = app.device_counts();
        let mut bx = pad + 10.0;
        let summary = format!("{total_sys} ROMs • {matched_sys} verified");
        canvas.draw_text(
            FontKind::SemiBold,
            12.0,
            bx,
            bar_y + 7.0,
            &summary,
            theme::TEXT,
        );
        bx += canvas.measure_text(FontKind::SemiBold, 12.0, &summary) + 10.0;
        if review_sys > 0 {
            let rtxt = format!("? {review_sys} duplicates/review");
            canvas.draw_pill(
                bx,
                bar_y + 4.0,
                &rtxt,
                theme::QUEUED.with_alpha(48),
                theme::QUEUED,
                10.5,
            );
        }
        if let Some(auto_name) = app.auto_import_list_name() {
            let atxt = format!("AUTO → {auto_name}");
            let aw = (canvas.measure_text(FontKind::SemiBold, 10.5, &atxt) + 16.0).min(190.0);
            let ax = pad + cw - aw - 6.0;
            canvas.fill_round_rect(
                ax,
                bar_y + 4.0,
                aw,
                20.0,
                10.0,
                theme::FINISHED.with_alpha(44),
            );
            canvas.draw_text_ellipsis(
                FontKind::SemiBold,
                10.5,
                ax + 8.0,
                bar_y + 7.5,
                aw - 16.0,
                &atxt,
                theme::FINISHED,
            );
        } else {
            let hint = format!("START: Add {sel_total} to List");
            let hw = canvas.measure_text(FontKind::SemiBold, 11.0, &hint);
            canvas.draw_text(
                FontKind::SemiBold,
                11.0,
                pad + cw - hw - 10.0,
                bar_y + 7.5,
                &hint,
                theme::ACCENT_2,
            );
        }
    }

    // 3. Scrollable ROM rows
    let list_top = bar_y + bar_h + 8.0;
    let view_h = (SCREEN_H as f32 - BOTTOM_BAR_H) - list_top - 4.0;
    canvas.set_clip(0, list_top as i32, SCREEN_W as i32, view_h as i32);

    let visible = app.device_visible_indices();
    if visible.is_empty() {
        let msg = if !app.rom_index.ready {
            "Scanning /storage/roms…"
        } else if app.device_entries.is_empty() {
            "No local ROMs found in /storage/roms"
        } else {
            "No ROMs match this filter — press SEL to switch filter"
        };
        canvas.draw_text_centered(
            FontKind::Display,
            16.5,
            SCREEN_W as f32 * 0.5,
            list_top + 96.0,
            msg,
            theme::MUTED,
        );
        canvas.clear_clip();
        return;
    }

    let auto_list_id = app.config.auto_import_list_id.clone();
    let row_h = if lg { 54.0 } else { 46.0 };
    let gap = 4.0;
    let step = row_h + gap;

    for (vis_idx, &entry_idx) in visible.iter().enumerate() {
        let y = list_top + vis_idx as f32 * step - app.device_scroll_y;
        if y + row_h < list_top - 8.0 || y > list_top + view_h + 8.0 {
            continue;
        }
        let focused = vis_idx == app.device_selected;
        let entry = app.device_entries[entry_idx].clone();

        let (accent, badge_text, badge_bg, badge_fg) = match &entry.status {
            DeviceMatchStatus::Confident {
                game,
                user_verified,
                from_library,
                ..
            } => {
                let in_auto =
                    !auto_list_id.is_empty() && app.game_is_in_list(&game.key(), &auto_list_id);
                if in_auto {
                    (
                        theme::FINISHED,
                        "IN LIST".to_string(),
                        theme::FINISHED.with_alpha(44),
                        theme::FINISHED,
                    )
                } else if *user_verified {
                    (
                        theme::FINISHED,
                        "VERIFIED".to_string(),
                        theme::FINISHED.with_alpha(44),
                        theme::FINISHED,
                    )
                } else if *from_library {
                    (
                        theme::OWNED,
                        "LIBRARY".to_string(),
                        theme::OWNED.with_alpha(44),
                        theme::OWNED,
                    )
                } else {
                    (
                        theme::PLAYING,
                        "MATCHED".to_string(),
                        theme::PLAYING.with_alpha(44),
                        theme::PLAYING,
                    )
                }
            }
            DeviceMatchStatus::NeedsReview { .. } => (
                theme::QUEUED,
                "? REVIEW".to_string(),
                theme::QUEUED.with_alpha(54),
                theme::QUEUED,
            ),
            DeviceMatchStatus::Skipped => (
                theme::MUTED,
                "SKIPPED".to_string(),
                theme::SURFACE_2,
                theme::MUTED,
            ),
            DeviceMatchStatus::Unmatched => (
                theme::LINE_2,
                "UNMATCHED".to_string(),
                theme::SURFACE_2,
                theme::MUTED,
            ),
        };

        canvas.fill_round_rect(
            pad,
            y,
            cw,
            row_h,
            10.0,
            if focused {
                theme::SURFACE_2
            } else {
                theme::SURFACE
            },
        );

        // Checkbox / status square on left
        let cb_x = pad + 10.0;
        let cb_y = y + (row_h - 22.0) * 0.5;
        match &entry.status {
            DeviceMatchStatus::Confident { .. } => {
                if entry.checked {
                    canvas.fill_round_rect(cb_x, cb_y, 22.0, 22.0, 6.0, theme::FINISHED);
                    canvas.draw_text_centered(
                        FontKind::Display,
                        13.0,
                        cb_x + 11.0,
                        cb_y + 3.5,
                        "✓",
                        theme::ON_FILL,
                    );
                } else {
                    canvas.stroke_round_rect(cb_x, cb_y, 22.0, 22.0, 6.0, 1.5, theme::LINE_2);
                }
            }
            DeviceMatchStatus::NeedsReview { .. } => {
                canvas.fill_round_rect(cb_x, cb_y, 22.0, 22.0, 6.0, theme::QUEUED);
                canvas.draw_text_centered(
                    FontKind::Display,
                    13.5,
                    cb_x + 11.0,
                    cb_y + 3.0,
                    "?",
                    theme::ON_FILL,
                );
            }
            DeviceMatchStatus::Skipped => {
                canvas.fill_round_rect(cb_x, cb_y, 22.0, 22.0, 6.0, theme::SURFACE_2);
                canvas.draw_text_centered(
                    FontKind::Display,
                    13.0,
                    cb_x + 11.0,
                    cb_y + 3.0,
                    "—",
                    theme::MUTED,
                );
            }
            DeviceMatchStatus::Unmatched => {
                canvas.stroke_round_rect(cb_x, cb_y, 22.0, 22.0, 6.0, 1.2, theme::LINE);
                canvas.fill_circle(cb_x + 11.0, cb_y + 11.0, 3.0, theme::MUTED);
            }
        }

        // Mini cover (if matched or review has top candidate)
        let cover_x = cb_x + 30.0;
        let preview_game = match &entry.status {
            DeviceMatchStatus::Confident { game, .. } => Some(game.as_ref()),
            DeviceMatchStatus::NeedsReview { candidates, .. } => {
                candidates.first().map(|c| &c.game)
            }
            _ => None,
        };
        let tx = if let Some(g) = preview_game {
            draw_mini_cover(
                app,
                canvas,
                g,
                cover_x as i32,
                (y + (row_h - 42.0) * 0.5) as i32,
            );
            cover_x + 42.0
        } else {
            cover_x
        };

        // System pill
        let sys_w = canvas.draw_pill(
            tx,
            y + 7.0,
            &entry.rom.system_label,
            theme::BG_RAISED,
            theme::PLAYING,
            10.5,
        );

        // Right status badge
        let bw = canvas.measure_text(FontKind::SemiBold, 10.0, &badge_text) + 14.0;
        let bx = pad + cw - bw - 10.0;
        canvas.fill_round_rect(bx, y + (row_h - 20.0) * 0.5, bw, 20.0, 10.0, badge_bg);
        canvas.draw_text_centered(
            FontKind::SemiBold,
            10.0,
            bx + bw * 0.5,
            y + (row_h - 20.0) * 0.5 + 4.5,
            &badge_text,
            badge_fg,
        );

        let title_x = tx + sys_w + 8.0;
        let title_max = (bx - title_x - 8.0).max(80.0);
        let top_title = match &entry.status {
            DeviceMatchStatus::Confident { game, .. } => game.name.as_str(),
            _ => entry.rom.display_name.as_str(),
        };
        canvas.draw_text_ellipsis(
            FontKind::SemiBold,
            if lg { 14.5 } else { 13.0 },
            title_x,
            y + 7.0,
            title_max,
            top_title,
            theme::TEXT,
        );

        // Subtitle line
        let sub_max = (bx - tx - 10.0).max(100.0);
        let (sub_text, sub_col) = match &entry.status {
            DeviceMatchStatus::Confident {
                game,
                platform_matched,
                ..
            } => {
                let yr = game
                    .release_year()
                    .map(|y| format!(" ({y})"))
                    .unwrap_or_default();
                let plat_ok = if *platform_matched {
                    format!("✓ {}", entry.rom.system_label)
                } else {
                    "Verified".into()
                };
                (
                    format!("{plat_ok}{yr} • {}", entry.rom.filename),
                    theme::MUTED,
                )
            }
            DeviceMatchStatus::NeedsReview { reason, .. } => (
                format!("Advice needed: {reason} — press A to choose"),
                theme::QUEUED,
            ),
            DeviceMatchStatus::Skipped => (
                format!("{} — press A to match manually", entry.rom.filename),
                theme::FAINT,
            ),
            DeviceMatchStatus::Unmatched => (
                format!("{} — press A to look up", entry.rom.filename),
                theme::MUTED,
            ),
        };
        canvas.draw_text_ellipsis(
            FontKind::Regular,
            if lg { 11.5 } else { 10.5 },
            tx,
            y + row_h - if lg { 20.0 } else { 18.0 },
            sub_max,
            &sub_text,
            sub_col,
        );

        if focused {
            draw_glow_frame(canvas, pad, y, cw, row_h, 10.0, accent, pulse);
        } else {
            canvas.stroke_round_rect(pad, y, cw, row_h, 10.0, 1.0, theme::LINE);
        }
    }
    canvas.clear_clip();
}

// ---------------------------------------------------------------------------
// REUSABLE COVER CARDS
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_game_grid_card(
    app: &mut App,
    canvas: &mut Canvas,
    game: &Game,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    focused: bool,
    pulse: f32,
) {
    let lg = app.config.large_text;
    let st = app.store.personal_for(&game.key());
    let rom_match = app.rom_index.best_match(game);
    let footer_h = if lg { 42.0 } else { 34.0 };
    let art_h = h - footer_h;
    canvas.fill_round_rect(
        x,
        y,
        w,
        h,
        11.0,
        if focused {
            theme::SURFACE_2
        } else {
            theme::SURFACE
        },
    );

    draw_cover_or_placeholder(
        app,
        canvas,
        game,
        (x + 3.0) as i32,
        (y + 3.0) as i32,
        (w - 6.0) as i32,
        (art_h - 2.0) as i32,
        9.0,
        false,
    );

    canvas.fill_gradient_v(
        x + 3.0,
        y + art_h - 28.0,
        w - 6.0,
        29.0,
        Rgba::rgba(11, 11, 16, 0),
        Rgba::rgba(11, 11, 16, 210),
    );

    // Top-left playable ROM badge if installed on SD card!
    if let Some(ref m) = rom_match {
        let lbl = format!("▶ {}", m.rom.system_label);
        canvas.draw_pill(
            x + 7.0,
            y + 7.0,
            &lbl,
            theme::FINISHED,
            theme::ON_FILL,
            if lg { 10.5 } else { 9.5 },
        );
    }

    // Top-right rating chip
    let badge_sz = if lg { 11.0 } else { 10.0 };
    if let Some(r) = st.rating {
        let col = theme::rating_color(r);
        let txt = format!("{r}/10");
        let tw = canvas.measure_text(FontKind::Mono, badge_sz, &txt) + 10.0;
        let bh = if lg { 19.0 } else { 17.0 };
        canvas.fill_round_rect(
            x + w - tw - 7.0,
            y + 7.0,
            tw,
            bh,
            6.0,
            Rgba::rgba(11, 11, 16, 222),
        );
        canvas.stroke_round_rect(x + w - tw - 7.0, y + 7.0, tw, bh, 6.0, 1.0, col);
        canvas.draw_text_centered(
            FontKind::Mono,
            badge_sz,
            x + w - tw * 0.5 - 7.0,
            y + 9.5,
            &txt,
            col,
        );
    } else if let Some(score) = game.best_score() {
        let col = theme::critic_color(score);
        let txt = format!("{score}");
        let tw = canvas.measure_text(FontKind::Mono, badge_sz, &txt) + 10.0;
        let bh = if lg { 19.0 } else { 17.0 };
        canvas.fill_round_rect(
            x + w - tw - 7.0,
            y + 7.0,
            tw,
            bh,
            6.0,
            Rgba::rgba(11, 11, 16, 205),
        );
        canvas.draw_text_centered(
            FontKind::Mono,
            badge_sz,
            x + w - tw * 0.5 - 7.0,
            y + 9.5,
            &txt,
            col,
        );
    }

    // Bottom-left Pad dots
    let mut dx = x + 12.0;
    for tone in PadTone::ALL {
        if st.pad_tones.contains(&tone) {
            canvas.fill_circle(dx, y + art_h - 10.0, 4.5, theme::pad_color(tone));
            dx += 11.5;
        }
    }

    // Title & platform footer
    canvas.draw_text_ellipsis(
        FontKind::SemiBold,
        if lg { 13.5 } else { 11.5 },
        x + 8.0,
        y + art_h + 4.0,
        w - 16.0,
        &game.name,
        if focused {
            Rgba::rgb(255, 255, 255)
        } else {
            theme::TEXT
        },
    );
    let sub = format!(
        "{}{}",
        game.release_year()
            .map(|yr| yr.to_string())
            .unwrap_or_default(),
        game.primary_platform()
            .map(|p| format!(" • {p}"))
            .unwrap_or_default()
    );
    canvas.draw_text_ellipsis(
        if lg {
            FontKind::SemiBold
        } else {
            FontKind::Regular
        },
        if lg { 11.5 } else { 9.5 },
        x + 8.0,
        y + art_h + if lg { 22.0 } else { 19.0 },
        w - 16.0,
        &sub,
        theme::MUTED,
    );

    if focused {
        draw_glow_frame(canvas, x, y, w, h, 11.0, theme::FOCUS, pulse);
    } else {
        canvas.stroke_round_rect(x, y, w, h, 11.0, 1.0, theme::LINE);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_cover_or_placeholder(
    app: &mut App,
    canvas: &mut Canvas,
    game: &Game,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    radius: f32,
    high_res: bool,
) {
    if let Some(url) = app.cover_url_for(game) {
        if let Some(bundle) = app.images.get(&url) {
            let pm = if high_res {
                bundle.detail.clone()
            } else {
                bundle.card.clone()
            };
            canvas.draw_pixmap_rounded(&pm, x, y, w, h, radius, 1.0);
            return;
        }
    }
    let col = theme::custom_list_color(&game.name);
    canvas.fill_round_gradient_v(
        x as f32,
        y as f32,
        w as f32,
        h as f32,
        radius,
        col.with_alpha(95),
        theme::SURFACE_2,
    );
    let initials: String = game
        .name
        .split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    canvas.draw_text_centered(
        FontKind::Display,
        (w as f32 * 0.24).clamp(16.0, 34.0),
        x as f32 + w as f32 * 0.5,
        y as f32 + h as f32 * 0.36,
        if initials.is_empty() { "?" } else { &initials },
        theme::TEXT.with_alpha(200),
    );
}

fn draw_mini_cover(app: &mut App, canvas: &mut Canvas, game: &Game, x: i32, y: i32) {
    draw_mini_cover_sized(app, canvas, game, x, y, 36, 46);
}

fn draw_mini_cover_sized(
    app: &mut App,
    canvas: &mut Canvas,
    game: &Game,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) {
    if let Some(url) = app.cover_url_for(game) {
        if let Some(bundle) = app.images.get(&url) {
            let pm = bundle.mini.clone();
            canvas.draw_pixmap_rounded(&pm, x, y, w, h, 6.0, 1.0);
            canvas.stroke_round_rect(
                x as f32,
                y as f32,
                w as f32,
                h as f32,
                6.0,
                1.0,
                Rgba::rgba(255, 255, 255, 45),
            );
            return;
        }
    }
    let col = theme::custom_list_color(&game.name);
    canvas.fill_round_rect(
        x as f32,
        y as f32,
        w as f32,
        h as f32,
        6.0,
        col.with_alpha(120),
    );
    canvas.stroke_round_rect(
        x as f32,
        y as f32,
        w as f32,
        h as f32,
        6.0,
        1.0,
        theme::LINE_2,
    );
}

// ---------------------------------------------------------------------------
// MODALS & TOASTS
// ---------------------------------------------------------------------------

fn render_modal(app: &mut App, canvas: &mut Canvas, modal: &Modal, pulse: f32) {
    match modal {
        Modal::Osk { osk, .. } => osk.render(canvas, app.tick),
        Modal::LaunchPicker {
            game,
            matches,
            selected,
            custom_query,
        } => {
            canvas.fill_rect(
                0.0,
                0.0,
                SCREEN_W as f32,
                SCREEN_H as f32,
                Rgba::rgba(6, 6, 12, 210),
            );
            let mw = 540.0;
            let rows = (matches.len() + 1).clamp(2, 6);
            let mh = 86.0 + rows as f32 * 48.0 + 38.0;
            let mx = (SCREEN_W as f32 - mw) * 0.5;
            let my = (SCREEN_H as f32 - mh) * 0.5;

            canvas.fill_round_rect(mx, my, mw, mh, 16.0, theme::BG_RAISED);
            canvas.stroke_round_rect(mx, my, mw, mh, 16.0, 1.5, theme::FINISHED);

            draw_mini_cover(app, canvas, game, (mx + 16.0) as i32, (my + 14.0) as i32);
            canvas.draw_text_ellipsis(
                FontKind::Display,
                17.5,
                mx + 64.0,
                my + 16.0,
                mw - 82.0,
                &game.name,
                theme::TEXT,
            );
            let sub = if let Some(q) = custom_query {
                format!("Local ROM search: \"{q}\" ({} found)", matches.len())
            } else if matches.is_empty() {
                format!(
                    "No automatic ROM match in {} scanned files — search manually below",
                    app.rom_index.roms.len()
                )
            } else {
                format!(
                    "Found {} playable match(es) on device — press A to launch",
                    matches.len()
                )
            };
            canvas.draw_text_ellipsis(
                FontKind::SemiBold,
                12.5,
                mx + 64.0,
                my + 40.0,
                mw - 82.0,
                &sub,
                theme::FINISHED,
            );

            let ry0 = my + 74.0;
            let total = matches.len() + 1;
            let start = selected.saturating_sub(rows - 1);
            for slot in 0..rows {
                let idx = start + slot;
                if idx >= total {
                    break;
                }
                let y = ry0 + slot as f32 * 48.0;
                let focused = idx == *selected;
                canvas.fill_round_rect(
                    mx + 14.0,
                    y,
                    mw - 28.0,
                    42.0,
                    10.0,
                    if focused {
                        theme::SURFACE_2
                    } else {
                        theme::SURFACE
                    },
                );

                if idx < matches.len() {
                    let m = &matches[idx];
                    let pw = canvas.draw_pill(
                        mx + 24.0,
                        y + 10.0,
                        &m.rom.system_label,
                        theme::FINISHED,
                        theme::ON_FILL,
                        11.5,
                    );
                    let tx = mx + 24.0 + pw + 10.0;
                    let tw = mw - (tx - mx) - 26.0;
                    canvas.draw_text_ellipsis(
                        FontKind::SemiBold,
                        14.0,
                        tx,
                        y + 6.0,
                        tw,
                        &m.rom.display_name,
                        theme::TEXT,
                    );
                    let detail =
                        format!("{}  •  {}/{}", m.rom.filename, m.rom.emulator, m.rom.core);
                    canvas.draw_text_ellipsis(
                        FontKind::Mono,
                        11.0,
                        tx,
                        y + 24.0,
                        tw,
                        &detail,
                        theme::MUTED,
                    );
                } else {
                    canvas.draw_text(
                        FontKind::SemiBold,
                        14.0,
                        mx + 26.0,
                        y + 12.0,
                        "Search All Local ROMs on SD Card...",
                        theme::ACCENT_2,
                    );
                }

                if focused {
                    draw_glow_frame(
                        canvas,
                        mx + 14.0,
                        y,
                        mw - 28.0,
                        42.0,
                        10.0,
                        if idx < matches.len() {
                            theme::FINISHED
                        } else {
                            theme::FOCUS
                        },
                        pulse,
                    );
                }
            }

            let fy = my + mh - 30.0;
            let mut fx = mx + 16.0;
            fx += canvas.draw_button_hint(fx, fy, "A", "Launch") + 14.0;
            fx += canvas.draw_button_hint(fx, fy, "Y", "Search ROMs") + 14.0;
            canvas.draw_button_hint(fx, fy, "B", "Cancel");
        }
        Modal::QuickManage {
            game,
            from_list_id,
            selected,
        } => {
            canvas.fill_rect(
                0.0,
                0.0,
                SCREEN_W as f32,
                SCREEN_H as f32,
                Rgba::rgba(6, 6, 12, 200),
            );
            let st = app.store.personal_for(&game.key());
            let rom_match = app.rom_index.best_match(game);
            let has_remove = from_list_id
                .as_deref()
                .and_then(|id| app.store.list_by_id(id))
                .map(|l| !l.built_in)
                .unwrap_or(false);

            let mw = 428.0;
            let visible_rows = 8usize;
            let row_step = 36.0;
            let mh = 76.0 + visible_rows as f32 * row_step + 36.0;
            let mx = (SCREEN_W as f32 - mw) * 0.5;
            let my = (SCREEN_H as f32 - mh) * 0.5;

            canvas.fill_round_rect(mx, my, mw, mh, 16.0, theme::BG_RAISED);
            canvas.stroke_round_rect(mx, my, mw, mh, 16.0, 1.5, theme::LINE_2);

            draw_mini_cover(app, canvas, game, (mx + 16.0) as i32, (my + 12.0) as i32);
            canvas.draw_text_ellipsis(
                FontKind::Display,
                16.5,
                mx + 64.0,
                my + 14.0,
                mw - 80.0,
                &game.name,
                theme::TEXT,
            );
            canvas.draw_text(
                FontKind::SemiBold,
                12.0,
                mx + 64.0,
                my + 37.0,
                "Quick Manage",
                theme::ACCENT_2,
            );

            let media_n = app.media_for(&game.key()).len();
            let mut items: Vec<(String, String, Rgba)> = Vec::new();
            items.push(match rom_match {
                Some(ref m) => (
                    format!("▶ Play on Device ({})", m.rom.system_label),
                    "LAUNCH".into(),
                    theme::FINISHED,
                ),
                None => (
                    "Find ROM on Device...".into(),
                    "SEARCH".into(),
                    theme::ACCENT_2,
                ),
            });
            for tone in PadTone::ALL {
                let on = st.pad_tones.contains(&tone);
                items.push((
                    tone.display_name().to_string(),
                    if on { "IN LIST".into() } else { "OFF".into() },
                    if on {
                        theme::pad_color(tone)
                    } else {
                        theme::MUTED
                    },
                ));
            }
            let r_label = st
                .rating
                .map(|r| format!("◀  {r}/10  ▶"))
                .unwrap_or_else(|| "◀  Unrated  ▶".into());
            items.push((
                "Personal Rating".into(),
                r_label,
                st.rating.map(theme::rating_color).unwrap_or(theme::MUTED),
            ));
            items.push((
                "Game Screenshots".into(),
                if media_n > 0 {
                    format!("{media_n} imgs")
                } else {
                    "View".into()
                },
                theme::PLAYING,
            ));
            items.push(("Custom Lists...".into(), "Manage".into(), theme::ACCENT_2));
            items.push(("Open Full Details".into(), "View".into(), theme::TEXT_2));
            if has_remove {
                items.push(("Remove From This List".into(), "Remove".into(), theme::LOW));
            }

            let ry0 = my + 68.0;
            let start = selected.saturating_sub(visible_rows - 1);
            for slot in 0..visible_rows {
                let i = start + slot;
                if i >= items.len() {
                    break;
                }
                let (ref label, ref badge, col) = items[i];
                let y = ry0 + slot as f32 * row_step;
                let focused = i == *selected;
                let bg = if i == 0 && rom_match.is_some() && !focused {
                    theme::FINISHED.with_alpha(28)
                } else if focused {
                    theme::SURFACE_2
                } else {
                    theme::SURFACE
                };
                canvas.fill_round_rect(mx + 14.0, y, mw - 28.0, 32.0, 9.0, bg);
                canvas.draw_text(
                    FontKind::SemiBold,
                    13.5,
                    mx + 26.0,
                    y + 7.5,
                    label,
                    if i == 11 {
                        theme::LOW
                    } else if i == 0 && rom_match.is_some() {
                        theme::FINISHED
                    } else {
                        theme::TEXT
                    },
                );
                let bw = canvas.measure_text(FontKind::Mono, 11.5, badge);
                canvas.draw_text(
                    FontKind::Mono,
                    11.5,
                    mx + mw - bw - 26.0,
                    y + 9.0,
                    badge,
                    col,
                );
                if focused {
                    draw_glow_frame(
                        canvas,
                        mx + 14.0,
                        y,
                        mw - 28.0,
                        32.0,
                        9.0,
                        if i == 0 && rom_match.is_some() {
                            theme::FINISHED
                        } else {
                            theme::FOCUS
                        },
                        pulse,
                    );
                }
            }

            let fy = my + mh - 30.0;
            let mut fx = mx + 16.0;
            fx += canvas.draw_button_hint(fx, fy, "A", "Select") + 14.0;
            fx += canvas.draw_button_hint(fx, fy, "L/R", "Score") + 14.0;
            canvas.draw_button_hint(fx, fy, "B", "Close");
        }
        Modal::CustomLists { game, selected } => {
            canvas.fill_rect(
                0.0,
                0.0,
                SCREEN_W as f32,
                SCREEN_H as f32,
                Rgba::rgba(6, 6, 12, 200),
            );
            let st = app.store.personal_for(&game.key());
            let custom: Vec<(String, String, bool)> = app
                .store
                .custom_lists()
                .into_iter()
                .map(|l| (l.id.clone(), l.name.clone(), st.list_ids.contains(&l.id)))
                .collect();

            let mw = 420.0;
            let visible_rows = (custom.len() + 1).clamp(2, 7);
            let mh = 76.0 + visible_rows as f32 * 40.0 + 38.0;
            let mx = (SCREEN_W as f32 - mw) * 0.5;
            let my = (SCREEN_H as f32 - mh) * 0.5;

            canvas.fill_round_rect(mx, my, mw, mh, 16.0, theme::BG_RAISED);
            canvas.stroke_round_rect(mx, my, mw, mh, 16.0, 1.5, theme::LINE_2);
            canvas.draw_text_ellipsis(
                FontKind::Display,
                16.5,
                mx + 18.0,
                my + 16.0,
                mw - 36.0,
                &format!("Collections • {}", game.name),
                theme::TEXT,
            );
            canvas.draw_text(
                FontKind::SemiBold,
                12.0,
                mx + 18.0,
                my + 39.0,
                "Toggle custom lists for this game",
                theme::MUTED,
            );

            let start = selected.saturating_sub(visible_rows - 1);
            let total = custom.len() + 1;
            let ry0 = my + 66.0;
            for slot in 0..visible_rows {
                let idx = start + slot;
                if idx >= total {
                    break;
                }
                let y = ry0 + slot as f32 * 40.0;
                let focused = idx == *selected;
                canvas.fill_round_rect(
                    mx + 14.0,
                    y,
                    mw - 28.0,
                    35.0,
                    9.0,
                    if focused {
                        theme::SURFACE_2
                    } else {
                        theme::SURFACE
                    },
                );
                if idx < custom.len() {
                    let (_, ref name, checked) = custom[idx];
                    let col = theme::custom_list_color(name);
                    canvas.fill_round_rect(
                        mx + 22.0,
                        y + 8.0,
                        19.0,
                        19.0,
                        5.0,
                        if checked { col } else { theme::BG },
                    );
                    canvas.stroke_round_rect(mx + 22.0, y + 8.0, 19.0, 19.0, 5.0, 1.5, col);
                    if checked {
                        canvas.draw_text_centered(
                            FontKind::Mono,
                            13.0,
                            mx + 31.5,
                            y + 10.0,
                            "✓",
                            theme::ON_FILL,
                        );
                    }
                    canvas.draw_text_ellipsis(
                        FontKind::SemiBold,
                        14.0,
                        mx + 50.0,
                        y + 9.0,
                        mw - 86.0,
                        name,
                        theme::TEXT,
                    );
                } else {
                    canvas.draw_text(
                        FontKind::SemiBold,
                        14.0,
                        mx + 24.0,
                        y + 9.0,
                        "+ Create New Custom List",
                        theme::ACCENT_2,
                    );
                }
                if focused {
                    draw_glow_frame(
                        canvas,
                        mx + 14.0,
                        y,
                        mw - 28.0,
                        35.0,
                        9.0,
                        theme::FOCUS,
                        pulse,
                    );
                }
            }

            let fy = my + mh - 30.0;
            let mut fx = mx + 16.0;
            fx += canvas.draw_button_hint(fx, fy, "A", "Toggle") + 14.0;
            canvas.draw_button_hint(fx, fy, "B", "Done");
        }
        Modal::ListActions { list_id, selected } => {
            canvas.fill_rect(
                0.0,
                0.0,
                SCREEN_W as f32,
                SCREEN_H as f32,
                Rgba::rgba(6, 6, 12, 200),
            );
            let Some(list) = app.store.list_by_id(list_id) else {
                return;
            };
            let name = list.display_name();
            let built_in = list.built_in;
            let pinned = list.pinned;
            let actions: Vec<(&str, Rgba)> = if built_in {
                vec![
                    ("Open Collection", theme::TEXT),
                    (
                        if pinned {
                            "Unpin from Home"
                        } else {
                            "Pin to Home"
                        },
                        theme::QUEUED,
                    ),
                    ("+ Create New List", theme::ACCENT_2),
                ]
            } else {
                vec![
                    ("Open Collection", theme::TEXT),
                    (
                        if pinned {
                            "Unpin from Home"
                        } else {
                            "Pin to Home"
                        },
                        theme::QUEUED,
                    ),
                    ("Rename List", theme::TEXT),
                    ("Delete List", theme::LOW),
                    ("+ Create New List", theme::ACCENT_2),
                ]
            };

            let mw = 360.0;
            let mh = 78.0 + actions.len() as f32 * 40.0 + 38.0;
            let mx = (SCREEN_W as f32 - mw) * 0.5;
            let my = (SCREEN_H as f32 - mh) * 0.5;
            canvas.fill_round_rect(mx, my, mw, mh, 16.0, theme::BG_RAISED);
            canvas.stroke_round_rect(mx, my, mw, mh, 16.0, 1.5, theme::LINE_2);
            canvas.draw_text_ellipsis(
                FontKind::Display,
                17.5,
                mx + 18.0,
                my + 16.0,
                mw - 36.0,
                &name,
                theme::TEXT,
            );
            canvas.draw_text(
                FontKind::SemiBold,
                12.0,
                mx + 18.0,
                my + 40.0,
                "Manage Collection",
                theme::MUTED,
            );

            let ry0 = my + 66.0;
            for (i, (label, col)) in actions.iter().enumerate() {
                let y = ry0 + i as f32 * 40.0;
                let focused = i == *selected;
                canvas.fill_round_rect(
                    mx + 14.0,
                    y,
                    mw - 28.0,
                    35.0,
                    9.0,
                    if focused {
                        theme::SURFACE_2
                    } else {
                        theme::SURFACE
                    },
                );
                canvas.draw_text(FontKind::SemiBold, 14.0, mx + 26.0, y + 9.0, label, *col);
                if focused {
                    draw_glow_frame(
                        canvas,
                        mx + 14.0,
                        y,
                        mw - 28.0,
                        35.0,
                        9.0,
                        theme::FOCUS,
                        pulse,
                    );
                }
            }
            let fy = my + mh - 30.0;
            let mut fx = mx + 16.0;
            fx += canvas.draw_button_hint(fx, fy, "A", "Select") + 14.0;
            canvas.draw_button_hint(fx, fy, "B", "Cancel");
        }
        Modal::ConfirmDeleteList {
            list_name,
            confirm_focused,
            ..
        } => {
            canvas.fill_rect(
                0.0,
                0.0,
                SCREEN_W as f32,
                SCREEN_H as f32,
                Rgba::rgba(6, 6, 12, 210),
            );
            let mw = 390.0;
            let mh = 176.0;
            let mx = (SCREEN_W as f32 - mw) * 0.5;
            let my = (SCREEN_H as f32 - mh) * 0.5;
            canvas.fill_round_rect(mx, my, mw, mh, 16.0, theme::BG_RAISED);
            canvas.stroke_round_rect(mx, my, mw, mh, 16.0, 1.5, theme::LOW);
            canvas.draw_text(
                FontKind::Display,
                18.0,
                mx + 20.0,
                my + 18.0,
                "Delete Collection?",
                theme::TEXT,
            );
            canvas.draw_text_wrapped(
                FontKind::Regular,
                14.0,
                mx + 20.0,
                my + 50.0,
                mw - 40.0,
                2,
                19.0,
                &format!("Remove \"{list_name}\"? Your games stay in other lists."),
                theme::TEXT_2,
            );
            let by = my + 114.0;
            let bw = (mw - 52.0) * 0.5;
            let cancel_bg = if !*confirm_focused {
                theme::SURFACE_3
            } else {
                theme::SURFACE
            };
            let del_bg = if *confirm_focused {
                theme::DANGER
            } else {
                theme::DANGER.with_alpha(55)
            };
            canvas.fill_round_rect(mx + 20.0, by, bw, 38.0, 10.0, cancel_bg);
            canvas.draw_text_centered(
                FontKind::SemiBold,
                14.5,
                mx + 20.0 + bw * 0.5,
                by + 10.0,
                "Cancel",
                theme::TEXT,
            );
            if !*confirm_focused {
                draw_glow_frame(canvas, mx + 20.0, by, bw, 38.0, 10.0, theme::FOCUS, pulse);
            }
            canvas.fill_round_rect(mx + 32.0 + bw, by, bw, 38.0, 10.0, del_bg);
            canvas.draw_text_centered(
                FontKind::SemiBold,
                14.5,
                mx + 32.0 + bw * 1.5,
                by + 10.0,
                "Delete",
                if *confirm_focused {
                    Rgba::rgb(255, 255, 255)
                } else {
                    theme::LOW
                },
            );
            if *confirm_focused {
                draw_glow_frame(
                    canvas,
                    mx + 32.0 + bw,
                    by,
                    bw,
                    38.0,
                    10.0,
                    theme::LOW,
                    pulse,
                );
            }
        }
        Modal::ReviewViewer {
            game,
            text,
            scroll_line,
        } => {
            canvas.fill_rect(
                0.0,
                0.0,
                SCREEN_W as f32,
                SCREEN_H as f32,
                Rgba::rgba(6, 6, 12, 210),
            );
            let mw = 548.0;
            let mh = 340.0;
            let mx = (SCREEN_W as f32 - mw) * 0.5;
            let my = (SCREEN_H as f32 - mh) * 0.5;
            canvas.fill_round_rect(mx, my, mw, mh, 16.0, theme::BG_RAISED);
            canvas.stroke_round_rect(mx, my, mw, mh, 16.0, 1.5, theme::LINE_2);
            canvas.draw_text_ellipsis(
                FontKind::Display,
                18.5,
                mx + 20.0,
                my + 16.0,
                mw - 40.0,
                &game.name,
                theme::TEXT,
            );
            let words: Vec<&str> = text.split_whitespace().collect();
            let skip_words = (*scroll_line * 8).min(words.len().saturating_sub(1));
            let visible_text = if words.is_empty() {
                "No text yet. Press A to write your review.".to_string()
            } else {
                words[skip_words..].join(" ")
            };
            canvas.draw_text_wrapped(
                FontKind::Regular,
                15.0,
                mx + 20.0,
                my + 50.0,
                mw - 40.0,
                11,
                21.5,
                &visible_text,
                theme::TEXT,
            );
            let fy = my + mh - 32.0;
            let mut fx = mx + 20.0;
            fx += canvas.draw_button_hint(fx, fy, "A", "Edit Review") + 14.0;
            fx += canvas.draw_button_hint(fx, fy, "U/D", "Scroll") + 14.0;
            canvas.draw_button_hint(fx, fy, "B", "Close");
        }
        Modal::MediaGallery { game, items, index } => {
            canvas.fill_rect(
                0.0,
                0.0,
                SCREEN_W as f32,
                SCREEN_H as f32,
                Rgba::rgba(7, 7, 12, 246),
            );
            if items.is_empty() {
                return;
            }
            let idx = (*index).min(items.len() - 1);
            let cur = &items[idx];

            // Pre-warm adjacent screenshot so flipping is instant
            if items.len() > 1 {
                let next_i = (idx + 1) % items.len();
                if let Some(u) = items[next_i].full_url() {
                    let _ = app.images.get_media(&u);
                }
            }

            // Header bar
            canvas.fill_rect(0.0, 0.0, SCREEN_W as f32, 42.0, theme::BG_RAISED);
            canvas.fill_rect(0.0, 41.0, SCREEN_W as f32, 1.0, theme::LINE);
            canvas.draw_text_ellipsis(
                FontKind::Display,
                16.5,
                16.0,
                11.0,
                390.0,
                &game.name,
                theme::TEXT,
            );
            let counter = format!(
                "{}  ({}/{})",
                if cur.label.is_empty() {
                    "Screenshot"
                } else {
                    &cur.label
                },
                idx + 1,
                items.len()
            );
            let cw = canvas.measure_text(FontKind::SemiBold, 12.0, &counter) + 20.0;
            let cx = SCREEN_W as f32 - cw - 14.0;
            canvas.fill_round_rect(cx, 10.0, cw, 22.0, 11.0, theme::SURFACE_2);
            canvas.draw_text_centered(
                FontKind::SemiBold,
                12.0,
                cx + cw * 0.5,
                13.5,
                &counter,
                theme::ACCENT_2,
            );

            // Centered aspect-preserved full screenshot
            let area_y = 52.0;
            let area_h = 368.0;
            if let Some(url) = cur.full_url() {
                if let Some(mb) = app.images.get_media(&url) {
                    let pm = mb.full.clone();
                    let iw = pm.width() as f32;
                    let ih = pm.height() as f32;
                    let scale = (604.0 / iw).min(area_h / ih).min(2.0);
                    let dw = (iw * scale).round();
                    let dh = (ih * scale).round();
                    let dx = ((SCREEN_W as f32 - dw) * 0.5).round();
                    let dy = (area_y + (area_h - dh) * 0.5).round();
                    canvas.draw_pixmap_rounded(
                        &pm, dx as i32, dy as i32, dw as i32, dh as i32, 10.0, 1.0,
                    );
                    canvas.stroke_round_rect(
                        dx,
                        dy,
                        dw,
                        dh,
                        10.0,
                        1.5,
                        Rgba::rgba(255, 255, 255, 42),
                    );
                } else {
                    canvas.fill_round_rect(70.0, 120.0, 500.0, 230.0, 14.0, theme::SURFACE);
                    canvas.stroke_round_rect(70.0, 120.0, 500.0, 230.0, 14.0, 1.0, theme::LINE_2);
                    canvas.draw_text_centered(
                        FontKind::Display,
                        17.0,
                        SCREEN_W as f32 * 0.5,
                        220.0,
                        "Loading screenshot...",
                        theme::TEXT_2,
                    );
                }
            }

            // Pagination dots
            let dot_count = items.len().min(12);
            let dot_step = 13.0;
            let dots_w = (dot_count.saturating_sub(1)) as f32 * dot_step;
            let dot_x0 = (SCREEN_W as f32 - dots_w) * 0.5;
            for i in 0..dot_count {
                let active = i == (idx % dot_count);
                canvas.fill_circle(
                    dot_x0 + i as f32 * dot_step,
                    432.0,
                    if active { 4.5 } else { 2.8 },
                    if active {
                        theme::ACCENT_2
                    } else {
                        theme::LINE_2
                    },
                );
            }

            // Bottom legend bar
            render_bottom_bar_base(canvas);
            let fy = SCREEN_H as f32 - BOTTOM_BAR_H + 7.0;
            let mut fx = 16.0;
            fx += canvas.draw_button_hint(fx, fy, "L/R", "Prev / Next") + 16.0;
            fx += canvas.draw_button_hint(fx, fy, "L1/R1", "Cycle") + 16.0;
            canvas.draw_button_hint(fx, fy, "B", "Close");
        }
        Modal::PickTargetList {
            games,
            selected,
            set_auto_import,
            auto_import_only,
        } => {
            canvas.fill_rect(
                0.0,
                0.0,
                SCREEN_W as f32,
                SCREEN_H as f32,
                Rgba::rgba(6, 6, 12, 212),
            );
            let lists = app.ordered_target_lists();
            let total = lists.len() + 2;
            let visible_rows = total.clamp(4, 7);
            let mw = 510.0;
            let mh = 76.0 + visible_rows as f32 * 44.0 + 36.0;
            let mx = (SCREEN_W as f32 - mw) * 0.5;
            let my = (SCREEN_H as f32 - mh) * 0.5;

            canvas.fill_round_rect(mx, my, mw, mh, 16.0, theme::BG_RAISED);
            canvas.stroke_round_rect(mx, my, mw, mh, 16.0, 1.5, theme::PLAYING);

            let title = if *auto_import_only {
                "Auto-Import Device Games".to_string()
            } else {
                format!("Import {} Device Games to List", games.len())
            };
            canvas.draw_text_ellipsis(
                FontKind::Display,
                17.5,
                mx + 18.0,
                my + 14.0,
                mw - 36.0,
                &title,
                theme::TEXT,
            );
            let sub = if *auto_import_only {
                "Verified ROMs on your SD card will sync automatically to this list"
            } else {
                "Only platform-verified matches are imported • duplicates ask you first"
            };
            canvas.draw_text_ellipsis(
                FontKind::Regular,
                11.5,
                mx + 18.0,
                my + 39.0,
                mw - 36.0,
                sub,
                theme::MUTED,
            );

            let ry0 = my + 64.0;
            let start = selected.saturating_sub(visible_rows - 1);
            for slot in 0..visible_rows {
                let idx = start + slot;
                if idx >= total {
                    break;
                }
                let y = ry0 + slot as f32 * 44.0;
                let focused = idx == *selected;
                canvas.fill_round_rect(
                    mx + 14.0,
                    y,
                    mw - 28.0,
                    38.0,
                    10.0,
                    if focused {
                        theme::SURFACE_2
                    } else {
                        theme::SURFACE
                    },
                );

                let border_col = if *auto_import_only && idx == 0 {
                    canvas.draw_text(
                        FontKind::SemiBold,
                        13.5,
                        mx + 26.0,
                        y + 10.0,
                        "Turn Auto-Import OFF",
                        theme::LOW,
                    );
                    if app.config.auto_import_list_id.is_empty() {
                        canvas.draw_pill(
                            mx + mw - 88.0,
                            y + 9.0,
                            "ACTIVE",
                            theme::LOW.with_alpha(44),
                            theme::LOW,
                            10.0,
                        );
                    }
                    theme::LOW
                } else if (*auto_import_only && idx == 1) || (!*auto_import_only && idx == 0) {
                    canvas.draw_text(
                        FontKind::SemiBold,
                        13.5,
                        mx + 26.0,
                        y + 10.0,
                        "+ Create New List & Import…",
                        theme::FINISHED,
                    );
                    theme::FINISHED
                } else if !*auto_import_only && idx == 1 {
                    canvas.draw_text(
                        FontKind::SemiBold,
                        13.0,
                        mx + 26.0,
                        y + 10.5,
                        "Auto-Import Future ROMs to Chosen List",
                        theme::TEXT,
                    );
                    let pill_txt = if *set_auto_import { "ON" } else { "OFF" };
                    let pcol = if *set_auto_import {
                        theme::FINISHED
                    } else {
                        theme::MUTED
                    };
                    canvas.draw_pill(
                        mx + mw - 72.0,
                        y + 9.0,
                        pill_txt,
                        pcol.with_alpha(46),
                        pcol,
                        11.0,
                    );
                    theme::PLAYING
                } else {
                    let (lid, lname) = &lists[idx - 2];
                    let accent = app
                        .store
                        .list_by_id(lid)
                        .and_then(|l| l.pad_tone().map(theme::pad_color))
                        .unwrap_or_else(|| theme::custom_list_color(lname));
                    canvas.fill_round_rect(mx + 20.0, y + 7.0, 4.0, 24.0, 2.0, accent);
                    canvas.draw_text_ellipsis(
                        FontKind::SemiBold,
                        13.5,
                        mx + 32.0,
                        y + 10.0,
                        mw - 190.0,
                        lname,
                        theme::TEXT,
                    );
                    let new_count = games
                        .iter()
                        .filter(|g| !app.game_is_in_list(&g.key(), lid))
                        .count();
                    let is_auto = app.config.auto_import_list_id == *lid;
                    let right_txt = if is_auto {
                        format!("AUTO • +{new_count} new")
                    } else {
                        format!("+{new_count} new")
                    };
                    let rw = canvas.measure_text(FontKind::Mono, 11.0, &right_txt);
                    canvas.draw_text(
                        FontKind::Mono,
                        11.0,
                        mx + mw - rw - 24.0,
                        y + 12.0,
                        &right_txt,
                        if is_auto {
                            theme::FINISHED
                        } else {
                            theme::ACCENT_2
                        },
                    );
                    accent
                };

                if focused {
                    draw_glow_frame(
                        canvas,
                        mx + 14.0,
                        y,
                        mw - 28.0,
                        38.0,
                        10.0,
                        border_col,
                        pulse,
                    );
                } else {
                    canvas.stroke_round_rect(mx + 14.0, y, mw - 28.0, 38.0, 10.0, 1.0, theme::LINE);
                }
            }

            let fy = my + mh - 28.0;
            let mut fx = mx + 18.0;
            fx += canvas.draw_button_hint(fx, fy, "A", "Select") + 14.0;
            canvas.draw_button_hint(fx, fy, "B", "Cancel");
        }
        Modal::DeviceRomActions { rom_key, selected } => {
            canvas.fill_rect(
                0.0,
                0.0,
                SCREEN_W as f32,
                SCREEN_H as f32,
                Rgba::rgba(6, 6, 12, 200),
            );
            let entry = app
                .device_entries
                .iter()
                .find(|e| e.key == *rom_key)
                .cloned();
            let has_match = entry.as_ref().and_then(|e| e.matched_game()).is_some();
            let title = entry
                .as_ref()
                .map(|e| e.rom.display_name.clone())
                .unwrap_or_else(|| "Device ROM".into());
            let actions = [
                if has_match {
                    "View Game Details"
                } else {
                    "Look Up in Catalog"
                },
                "Pick / Change Catalog Match",
                "Launch ROM on ROCKNIX",
                "Select All Verified (This View)",
                "Deselect All (This View)",
                "Rescan /storage/roms",
            ];
            let mw = 390.0;
            let mh = 62.0 + actions.len() as f32 * 42.0 + 34.0;
            let mx = (SCREEN_W as f32 - mw) * 0.5;
            let my = (SCREEN_H as f32 - mh) * 0.5;
            canvas.fill_round_rect(mx, my, mw, mh, 16.0, theme::BG_RAISED);
            canvas.stroke_round_rect(mx, my, mw, mh, 16.0, 1.5, theme::ACCENT);
            canvas.draw_text_ellipsis(
                FontKind::Display,
                16.5,
                mx + 18.0,
                my + 16.0,
                mw - 36.0,
                &title,
                theme::TEXT,
            );

            for (i, label) in actions.iter().enumerate() {
                let y = my + 54.0 + i as f32 * 42.0;
                let focused = i == *selected;
                canvas.fill_round_rect(
                    mx + 14.0,
                    y,
                    mw - 28.0,
                    36.0,
                    9.0,
                    if focused {
                        theme::SURFACE_2
                    } else {
                        theme::SURFACE
                    },
                );
                canvas.draw_text(
                    FontKind::SemiBold,
                    13.0,
                    mx + 26.0,
                    y + 9.5,
                    label,
                    if i == 2 { theme::FINISHED } else { theme::TEXT },
                );
                if focused {
                    draw_glow_frame(
                        canvas,
                        mx + 14.0,
                        y,
                        mw - 28.0,
                        36.0,
                        9.0,
                        theme::FOCUS,
                        pulse,
                    );
                } else {
                    canvas.stroke_round_rect(mx + 14.0, y, mw - 28.0, 36.0, 9.0, 1.0, theme::LINE);
                }
            }
            let fy = my + mh - 28.0;
            let mut fx = mx + 18.0;
            fx += canvas.draw_button_hint(fx, fy, "A", "Confirm") + 14.0;
            canvas.draw_button_hint(fx, fy, "B", "Close");
        }
        Modal::RomMatchPicker {
            rom,
            reason,
            candidates,
            loading,
            selected,
            custom_query,
            ..
        } => {
            canvas.fill_rect(
                0.0,
                0.0,
                SCREEN_W as f32,
                SCREEN_H as f32,
                Rgba::rgba(6, 6, 12, 220),
            );
            let mw = 584.0;
            let total = candidates.len() + 2;
            let rows = if *loading { 3 } else { total.clamp(3, 6) };
            let row_h = 54.0;
            let mh = 82.0 + rows as f32 * row_h + 34.0;
            let mx = (SCREEN_W as f32 - mw) * 0.5;
            let my = (SCREEN_H as f32 - mh) * 0.5;

            canvas.fill_round_rect(mx, my, mw, mh, 16.0, theme::BG_RAISED);
            canvas.stroke_round_rect(mx, my, mw, mh, 16.0, 1.5, theme::QUEUED);

            let sys_w = canvas.draw_pill(
                mx + 16.0,
                my + 15.0,
                &rom.system_label,
                theme::PLAYING,
                theme::ON_FILL,
                11.0,
            );
            canvas.draw_text_ellipsis(
                FontKind::Display,
                16.5,
                mx + 16.0 + sys_w + 10.0,
                my + 13.0,
                mw - sys_w - 44.0,
                &rom.display_name,
                theme::TEXT,
            );
            let sub = if let Some(q) = custom_query {
                format!(
                    "Catalog search \"{q}\" • choose the exact {} game",
                    rom.system_label
                )
            } else {
                format!("{reason} • {}", rom.filename)
            };
            canvas.draw_text_ellipsis(
                FontKind::SemiBold,
                11.5,
                mx + 16.0,
                my + 42.0,
                mw - 32.0,
                &sub,
                theme::QUEUED,
            );

            let ry0 = my + 68.0;
            if *loading {
                canvas.draw_text_centered(
                    FontKind::Display,
                    15.5,
                    mx + mw * 0.5,
                    ry0 + 54.0,
                    "Checking Game List catalog for platform matches…",
                    theme::PLAYING,
                );
            } else {
                let start = selected.saturating_sub(rows - 1);
                for slot in 0..rows {
                    let idx = start + slot;
                    if idx >= total {
                        break;
                    }
                    let y = ry0 + slot as f32 * row_h;
                    let focused = idx == *selected;
                    canvas.fill_round_rect(
                        mx + 14.0,
                        y,
                        mw - 28.0,
                        48.0,
                        10.0,
                        if focused {
                            theme::SURFACE_2
                        } else {
                            theme::SURFACE
                        },
                    );

                    if idx < candidates.len() {
                        let cand = &candidates[idx];
                        draw_mini_cover(
                            app,
                            canvas,
                            &cand.game,
                            (mx + 22.0) as i32,
                            (y + 3.0) as i32,
                        );
                        let tx = mx + 64.0;
                        let yr = cand
                            .game
                            .release_year()
                            .map(|y| format!(" ({y})"))
                            .unwrap_or_default();
                        let title = format!("{}{yr}", cand.game.name);

                        let (plat_badge, plat_bg, plat_fg) = if cand.platform_matched {
                            (
                                format!("✓ {}", rom.system_label),
                                theme::FINISHED.with_alpha(48),
                                theme::FINISHED,
                            )
                        } else {
                            ("! DIFF PLAT".into(), theme::LOW.with_alpha(52), theme::LOW)
                        };
                        let bw = canvas.measure_text(FontKind::SemiBold, 10.5, &plat_badge) + 14.0;
                        let bx = mx + mw - bw - 22.0;
                        canvas.fill_round_rect(bx, y + 7.0, bw, 20.0, 10.0, plat_bg);
                        canvas.draw_text_centered(
                            FontKind::SemiBold,
                            10.5,
                            bx + bw * 0.5,
                            y + 11.0,
                            &plat_badge,
                            plat_fg,
                        );

                        canvas.draw_text_ellipsis(
                            FontKind::SemiBold,
                            13.5,
                            tx,
                            y + 7.0,
                            (bx - tx - 8.0).max(100.0),
                            &title,
                            theme::TEXT,
                        );

                        let plats_str = if cand.game.platforms.is_empty() {
                            "Unknown platform".into()
                        } else {
                            cand.game.platforms.join(", ")
                        };
                        canvas.draw_text_ellipsis(
                            FontKind::Regular,
                            11.0,
                            tx,
                            y + 27.0,
                            mw - 92.0,
                            &plats_str,
                            if cand.platform_matched {
                                theme::TEXT_2
                            } else {
                                theme::QUEUED
                            },
                        );

                        if focused {
                            draw_glow_frame(
                                canvas,
                                mx + 14.0,
                                y,
                                mw - 28.0,
                                48.0,
                                10.0,
                                if cand.platform_matched {
                                    theme::FINISHED
                                } else {
                                    theme::QUEUED
                                },
                                pulse,
                            );
                        } else {
                            canvas.stroke_round_rect(
                                mx + 14.0,
                                y,
                                mw - 28.0,
                                48.0,
                                10.0,
                                1.0,
                                theme::LINE,
                            );
                        }
                    } else if idx == candidates.len() {
                        canvas.draw_text(
                            FontKind::SemiBold,
                            13.5,
                            mx + 28.0,
                            y + 15.0,
                            "Search Game List Catalog Manually (Y)…",
                            theme::ACCENT_2,
                        );
                        if focused {
                            draw_glow_frame(
                                canvas,
                                mx + 14.0,
                                y,
                                mw - 28.0,
                                48.0,
                                10.0,
                                theme::FOCUS,
                                pulse,
                            );
                        } else {
                            canvas.stroke_round_rect(
                                mx + 14.0,
                                y,
                                mw - 28.0,
                                48.0,
                                10.0,
                                1.0,
                                theme::LINE,
                            );
                        }
                    } else {
                        canvas.draw_text(
                            FontKind::SemiBold,
                            13.5,
                            mx + 28.0,
                            y + 15.0,
                            "Skip This ROM (Don't Import)",
                            theme::MUTED,
                        );
                        if focused {
                            draw_glow_frame(
                                canvas,
                                mx + 14.0,
                                y,
                                mw - 28.0,
                                48.0,
                                10.0,
                                theme::LOW,
                                pulse,
                            );
                        } else {
                            canvas.stroke_round_rect(
                                mx + 14.0,
                                y,
                                mw - 28.0,
                                48.0,
                                10.0,
                                1.0,
                                theme::LINE,
                            );
                        }
                    }
                }
            }

            let fy = my + mh - 28.0;
            let mut fx = mx + 18.0;
            fx += canvas.draw_button_hint(fx, fy, "A", "Confirm") + 14.0;
            fx += canvas.draw_button_hint(fx, fy, "Y", "Manual Search") + 14.0;
            canvas.draw_button_hint(fx, fy, "B", "Cancel");
        }
        Modal::UpdatePrompt {
            release,
            install_focused,
        } => {
            canvas.fill_rect(
                0.0,
                0.0,
                SCREEN_W as f32,
                SCREEN_H as f32,
                Rgba::rgba(6, 6, 12, 218),
            );
            let mw = 510.0;
            let mh = 294.0;
            let mx = (SCREEN_W as f32 - mw) * 0.5;
            let my = (SCREEN_H as f32 - mh) * 0.5;

            canvas.fill_round_rect(mx, my, mw, mh, 16.0, theme::BG_RAISED);
            canvas.stroke_round_rect(mx, my, mw, mh, 16.0, 1.5, theme::FINISHED);

            canvas.draw_pill(
                mx + 18.0,
                my + 16.0,
                "GITHUB RELEASE",
                theme::FINISHED.with_alpha(48),
                theme::FINISHED,
                10.5,
            );
            let title = format!("Update Available: {}", release.tag);
            canvas.draw_text_ellipsis(
                FontKind::Display,
                18.5,
                mx + 18.0,
                my + 44.0,
                mw - 36.0,
                &title,
                theme::TEXT,
            );

            let meta = format!(
                "v{CURRENT_VERSION} → {}  •  {:.1} MB  •  SHA-256 verified",
                release.tag,
                release.size_mb()
            );
            canvas.draw_text_ellipsis(
                FontKind::Mono,
                11.5,
                mx + 18.0,
                my + 72.0,
                mw - 36.0,
                &meta,
                theme::PLAYING,
            );

            // Release notes box
            let notes_y = my + 98.0;
            let notes_h = 104.0;
            canvas.fill_round_rect(mx + 16.0, notes_y, mw - 32.0, notes_h, 10.0, theme::SURFACE);
            canvas.stroke_round_rect(
                mx + 16.0,
                notes_y,
                mw - 32.0,
                notes_h,
                10.0,
                1.0,
                theme::LINE,
            );
            let notes_text = if release.notes.is_empty() {
                "New ROCKNIX release ready to download from GitHub Releases. Your config.toml and cached covers will be preserved."
            } else {
                release.notes.as_str()
            };
            canvas.draw_text_wrapped(
                FontKind::Regular,
                12.0,
                mx + 26.0,
                notes_y + 10.0,
                mw - 52.0,
                5,
                17.0,
                notes_text,
                theme::TEXT_2,
            );

            // Progress bar OR Download / Later action buttons
            let act_y = my + 216.0;
            if let UpdateState::Downloading {
                downloaded, total, ..
            } = &app.update_state
            {
                let frac = if *total > 0 {
                    (*downloaded as f32 / *total as f32).clamp(0.0, 1.0)
                } else {
                    0.15
                };
                canvas.fill_round_rect(mx + 16.0, act_y, mw - 32.0, 38.0, 10.0, theme::SURFACE);
                canvas.fill_round_rect(
                    mx + 18.0,
                    act_y + 2.0,
                    (mw - 36.0) * frac.max(0.05),
                    34.0,
                    8.0,
                    theme::FINISHED.with_alpha(72),
                );
                canvas.stroke_round_rect(
                    mx + 16.0,
                    act_y,
                    mw - 32.0,
                    38.0,
                    10.0,
                    1.2,
                    theme::FINISHED,
                );
                let dl_mb = *downloaded as f64 / (1024.0 * 1024.0);
                let tot_mb = *total as f64 / (1024.0 * 1024.0);
                let status = if *total > 0 {
                    format!("Downloading & verifying… {dl_mb:.1} / {tot_mb:.1} MB")
                } else {
                    format!("Downloading & verifying… {dl_mb:.1} MB")
                };
                canvas.draw_text_centered(
                    FontKind::SemiBold,
                    13.0,
                    mx + mw * 0.5,
                    act_y + 11.0,
                    &status,
                    theme::TEXT,
                );
            } else {
                let bw = (mw - 44.0) * 0.5;
                let lx = mx + 16.0;
                let rx = lx + bw + 12.0;

                canvas.fill_round_rect(
                    lx,
                    act_y,
                    bw,
                    38.0,
                    10.0,
                    if *install_focused {
                        theme::FINISHED
                    } else {
                        theme::SURFACE
                    },
                );
                canvas.draw_text_centered(
                    FontKind::SemiBold,
                    13.5,
                    lx + bw * 0.5,
                    act_y + 10.5,
                    "Download & Restart",
                    if *install_focused {
                        theme::ON_FILL
                    } else {
                        theme::TEXT
                    },
                );
                if *install_focused {
                    draw_glow_frame(canvas, lx, act_y, bw, 38.0, 10.0, theme::FINISHED, pulse);
                } else {
                    canvas.stroke_round_rect(lx, act_y, bw, 38.0, 10.0, 1.0, theme::LINE);
                }

                canvas.fill_round_rect(
                    rx,
                    act_y,
                    bw,
                    38.0,
                    10.0,
                    if !*install_focused {
                        theme::SURFACE_2
                    } else {
                        theme::SURFACE
                    },
                );
                canvas.draw_text_centered(
                    FontKind::SemiBold,
                    13.5,
                    rx + bw * 0.5,
                    act_y + 10.5,
                    "Later",
                    theme::TEXT,
                );
                if !*install_focused {
                    draw_glow_frame(canvas, rx, act_y, bw, 38.0, 10.0, theme::FOCUS, pulse);
                } else {
                    canvas.stroke_round_rect(rx, act_y, bw, 38.0, 10.0, 1.0, theme::LINE);
                }
            }

            let fy = my + mh - 26.0;
            let mut fx = mx + 18.0;
            fx += canvas.draw_button_hint(fx, fy, "A", "Confirm") + 14.0;
            canvas.draw_button_hint(fx, fy, "B", "Close");
        }
    }
}

fn render_toast(canvas: &mut Canvas, message: &str, is_error: bool) {
    let accent = if is_error {
        theme::LOW
    } else {
        theme::FINISHED
    };
    let tw = canvas
        .measure_text(FontKind::SemiBold, 12.5, message)
        .min(480.0);
    let pw = tw + 30.0;
    let ph = 30.0;
    let x = SCREEN_W as f32 - pw - 14.0;
    let y = SCREEN_H as f32 - BOTTOM_BAR_H - ph - 10.0;
    canvas.fill_round_rect(x, y, pw, ph, 15.0, theme::BG_RAISED.with_alpha(248));
    canvas.stroke_round_rect(x, y, pw, ph, 15.0, 1.5, accent);
    canvas.fill_circle(x + 13.0, y + ph * 0.5, 4.0, accent);
    canvas.draw_text_ellipsis(
        FontKind::SemiBold,
        12.5,
        x + 23.0,
        y + 7.5,
        pw - 32.0,
        message,
        theme::TEXT,
    );
}
