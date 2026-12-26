use crate::api::{load_cached_library, ApiCommand, ApiEvent, ApiWorker};
use crate::config::AppConfig;
use crate::demo::{demo_library_payload, demo_media_for, demo_search};
use crate::images::ImageCache;
use crate::input::{Button, InputEvent};
use crate::model::{
    today_iso, Game, GameKey, GameMediaItem, LibraryStore, ListSort, PadTone, SearchFilter,
    StatusPayload,
};
use crate::osk::{OnScreenKeyboard, OskAction};
use crate::roms::{write_launch_handoff, LocalRom, RomIndex, RomMatch};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Lists,
    Discover,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Home, Tab::Lists, Tab::Discover, Tab::Settings];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Lists => "Lists",
            Tab::Discover => "Discover",
            Tab::Settings => "Settings",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Tab::Home => Tab::Lists,
            Tab::Lists => Tab::Discover,
            Tab::Discover => Tab::Settings,
            Tab::Settings => Tab::Home,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Tab::Home => Tab::Settings,
            Tab::Lists => Tab::Home,
            Tab::Discover => Tab::Lists,
            Tab::Settings => Tab::Discover,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoverPreset {
    TopRated,
    RetroClassics,
    Handhelds,
    Rpgs,
    Recent,
}

impl DiscoverPreset {
    pub const ALL: [DiscoverPreset; 5] = [
        DiscoverPreset::TopRated,
        DiscoverPreset::RetroClassics,
        DiscoverPreset::Handhelds,
        DiscoverPreset::Rpgs,
        DiscoverPreset::Recent,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DiscoverPreset::TopRated => "Top Rated",
            DiscoverPreset::RetroClassics => "Retro <=2005",
            DiscoverPreset::Handhelds => "Handhelds",
            DiscoverPreset::Rpgs => "RPGs",
            DiscoverPreset::Recent => "Recent",
        }
    }

    pub fn to_filter(self, query: &str) -> SearchFilter {
        let search = if query.trim().is_empty() {
            None
        } else {
            Some(query.trim().to_string())
        };
        let mut f = SearchFilter {
            search,
            limit: Some(24),
            offset: Some(0),
            descending: Some(true),
            ..Default::default()
        };
        match self {
            DiscoverPreset::TopRated => {
                f.sort = Some("critic_rating".into());
            }
            DiscoverPreset::RetroClassics => {
                f.release_before = Some(1136073600);
                f.sort = Some("user_rating".into());
            }
            DiscoverPreset::Handhelds => {
                f.platforms = Some(vec![
                    "Game Boy Advance".into(),
                    "Game Boy Color".into(),
                    "Game Boy".into(),
                    "Nintendo DS".into(),
                    "PlayStation Portable".into(),
                ]);
                f.sort = Some("user_rating".into());
            }
            DiscoverPreset::Rpgs => {
                f.genres = Some(vec!["Role-playing (RPG)".into(), "RPG".into()]);
                f.sort = Some("user_rating".into());
            }
            DiscoverPreset::Recent => {
                f.sort = Some("release_date".into());
            }
        }
        f
    }
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum Screen {
    Tabs(Tab),
    ListDetail {
        list_id: String,
        selected: usize,
        sort: ListSort,
        filter: String,
        scroll_y: f32,
        target_scroll_y: f32,
        cached_games: Vec<Game>,
        cached_rev: u64,
    },
    GameDetail {
        game: Game,
        section: usize, // 0=Pad(6), 1=Rating, 2=Actions (Play/Shots/Lists/Review), 3=MediaStrip/About
        pad_col: usize, // 0..6
        rating_col: usize, // 0=Clear, 1..=11 -> rating 0..=10
        action_col: usize, // 0=Play/Find ROM, 1=Screenshots/Progress, 2=Custom Lists, 3=Review
        media_col: usize, // selected screenshot thumbnail index
    },
}

#[derive(Debug, Clone)]
pub enum OskTarget {
    CatalogSearch,
    ListFilter,
    CreateList,
    RenameList {
        id: String,
    },
    EditReview {
        game: Game,
        expected: Option<String>,
    },
    RomSearch {
        game: Game,
    },
    ServerUrl,
    ApiKey,
}

#[derive(Debug, Clone)]
pub enum Modal {
    Osk {
        osk: OnScreenKeyboard,
        target: OskTarget,
    },
    QuickManage {
        game: Game,
        from_list_id: Option<String>,
        selected: usize,
    },
    LaunchPicker {
        game: Game,
        matches: Vec<RomMatch>,
        selected: usize,
        custom_query: Option<String>,
    },
    CustomLists {
        game: Game,
        selected: usize,
    },
    ListActions {
        list_id: String,
        selected: usize,
    },
    ConfirmDeleteList {
        list_id: String,
        list_name: String,
        confirm_focused: bool,
    },
    ReviewViewer {
        game: Game,
        text: String,
        scroll_line: usize,
    },
    MediaGallery {
        game: Game,
        items: Vec<GameMediaItem>,
        index: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Demo,
    Connecting,
    Online,
    Offline,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub is_error: bool,
    pub expires_at: Instant,
}

pub struct App {
    pub config: AppConfig,
    pub config_path: PathBuf,
    pub store: LibraryStore,
    pub images: ImageCache,
    pub worker: ApiWorker,
    pub rom_index: RomIndex,
    rom_scan_rx: Option<Receiver<RomIndex>>,
    pub media_cache: HashMap<GameKey, Vec<GameMediaItem>>,
    pub media_loading: HashSet<GameKey>,
    pub conn: ConnectionState,
    pub status: Option<StatusPayload>,
    pub sync_in_flight: bool,
    pub last_error: Option<String>,

    pub stack: Vec<Screen>,
    pub modal: Option<Modal>,
    pub toast: Option<Toast>,
    pub should_quit: bool,
    pub tick: u64,

    // Home tab focus
    pub home_row: usize, // 0=Hero, 1=Pad(4), 2=Custom Lists, 3=Recent Games
    pub home_col: usize,
    pub home_scroll_y: f32,
    pub home_target_scroll_y: f32,

    // Lists tab focus
    pub lists_selected: usize,
    pub lists_scroll_y: f32,
    pub lists_target_scroll_y: f32,

    // Discover tab state
    pub discover_query: String,
    pub discover_preset: usize,
    pub discover_focus_bar: bool,
    pub discover_selected: usize,
    pub discover_results: Vec<Game>,
    pub discover_total: usize,
    pub discover_loading: bool,
    pub discover_req_id: u64,
    pub discover_scroll_y: f32,
    pub discover_target_scroll_y: f32,

    // Settings tab focus
    pub settings_selected: usize,
    pub settings_scroll_y: f32,
    pub settings_target_scroll_y: f32,
}

impl App {
    pub fn new(force_demo: bool) -> Self {
        let (mut config, config_path) = AppConfig::load();
        if force_demo {
            config.demo_mode = true;
        }
        let cache_dir = config.resolve_cache_dir();
        let images = ImageCache::new(cache_dir.clone());
        let worker = ApiWorker::spawn(
            config.normalized_server_url(),
            config.api_key.clone(),
            cache_dir.clone(),
        );
        let rom_scan_rx = Some(RomIndex::spawn_scan());

        let (store, conn) = if config.demo_mode {
            (
                LibraryStore::from_payload(demo_library_payload()),
                ConnectionState::Demo,
            )
        } else if let Some(cached) = load_cached_library(&cache_dir) {
            (
                LibraryStore::from_payload(cached),
                ConnectionState::Connecting,
            )
        } else if !config.has_api_key()
            && config
                .normalized_server_url()
                .contains("gamelist.thoughtbubble.dev")
        {
            config.demo_mode = true;
            (
                LibraryStore::from_payload(demo_library_payload()),
                ConnectionState::Demo,
            )
        } else {
            (LibraryStore::default(), ConnectionState::Connecting)
        };

        let mut app = Self {
            config,
            config_path,
            store,
            images,
            worker,
            rom_index: RomIndex::default(),
            rom_scan_rx,
            media_cache: HashMap::new(),
            media_loading: HashSet::new(),
            conn,
            status: None,
            sync_in_flight: false,
            last_error: None,
            stack: vec![Screen::Tabs(Tab::Home)],
            modal: None,
            toast: None,
            should_quit: false,
            tick: 0,
            home_row: 1,
            home_col: 0,
            home_scroll_y: 0.0,
            home_target_scroll_y: 0.0,
            lists_selected: 0,
            lists_scroll_y: 0.0,
            lists_target_scroll_y: 0.0,
            discover_query: String::new(),
            discover_preset: 0,
            discover_focus_bar: false,
            discover_selected: 0,
            discover_results: Vec::new(),
            discover_total: 0,
            discover_loading: false,
            discover_req_id: 0,
            discover_scroll_y: 0.0,
            discover_target_scroll_y: 0.0,
            settings_selected: 0,
            settings_scroll_y: 0.0,
            settings_target_scroll_y: 0.0,
        };

        if app.config.demo_mode {
            let sr = demo_search(&DiscoverPreset::ALL[0].to_filter(""));
            app.discover_results = sr.games;
            app.discover_total = sr.total;
            app.notify(
                "Demo mode active — add API key in Settings to sync live",
                false,
            );
        } else {
            app.trigger_sync();
            app.trigger_discover();
        }
        app
    }

    pub fn grid_cols(&self) -> usize {
        if self.config.large_text {
            3
        } else {
            4
        }
    }

    pub fn notify(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toast = Some(Toast {
            message: msg.into(),
            is_error,
            expires_at: Instant::now() + Duration::from_secs(if is_error { 4 } else { 3 }),
        });
    }

    pub fn current_screen(&self) -> &Screen {
        self.stack.last().expect("non-empty screen stack")
    }

    #[allow(dead_code)]
    pub fn current_tab(&self) -> Option<Tab> {
        match self.current_screen() {
            Screen::Tabs(t) => Some(*t),
            _ => None,
        }
    }

    pub fn rescan_roms(&mut self) {
        self.rom_scan_rx = Some(RomIndex::spawn_scan());
        self.notify("Scanning /storage/roms...", false);
    }

    pub fn update_tick(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        self.images.poll();

        if let Some(ref rx) = self.rom_scan_rx {
            if let Ok(idx) = rx.try_recv() {
                let n = idx.roms.len();
                self.rom_index = idx;
                self.rom_scan_rx = None;
                if n > 0 && self.tick > 15 {
                    self.notify(format!("Indexed {n} local ROMs & ports"), false);
                }
            }
        }

        let lerp = |cur: &mut f32, target: f32| {
            let diff = target - *cur;
            if diff.abs() < 0.35 {
                *cur = target;
            } else {
                *cur += diff * 0.24;
            }
        };
        lerp(&mut self.home_scroll_y, self.home_target_scroll_y);
        lerp(&mut self.lists_scroll_y, self.lists_target_scroll_y);
        lerp(&mut self.discover_scroll_y, self.discover_target_scroll_y);
        lerp(&mut self.settings_scroll_y, self.settings_target_scroll_y);
        if let Some(Screen::ListDetail {
            scroll_y,
            target_scroll_y,
            ..
        }) = self.stack.last_mut()
        {
            lerp(scroll_y, *target_scroll_y);
        }

        if let Some(ref t) = self.toast {
            if Instant::now() >= t.expires_at {
                self.toast = None;
            }
        }

        let events = self.worker.poll();
        for evt in events {
            self.handle_api_event(evt);
        }
    }

    fn handle_api_event(&mut self, evt: ApiEvent) {
        match evt {
            ApiEvent::LibrarySynced(res) => {
                self.sync_in_flight = false;
                match res {
                    Ok(payload) => {
                        let count = payload.lists.len();
                        let prev_rev = self.store.revision;
                        self.store = LibraryStore::from_payload(payload);
                        self.store.revision = prev_rev.wrapping_add(1);
                        self.conn = ConnectionState::Online;
                        self.last_error = None;
                        self.notify(format!("Synced {count} lists"), false);
                    }
                    Err(e) => {
                        self.conn = ConnectionState::Offline;
                        self.last_error = Some(e.clone());
                        self.notify(e, true);
                    }
                }
            }
            ApiEvent::ConnectionTested(res) => match res {
                Ok(st) => {
                    self.status = Some(st.clone());
                    self.notify(format!("Server OK ({} / {})", st.provider, st.mode), false);
                }
                Err(e) => {
                    self.last_error = Some(e.clone());
                    self.notify(e, true);
                }
            },
            ApiEvent::SearchCompleted { request_id, result } => {
                if request_id != self.discover_req_id {
                    return;
                }
                self.discover_loading = false;
                match result {
                    Ok(sr) => {
                        self.discover_total = sr.total;
                        self.discover_results = sr.games;
                        self.discover_selected = 0;
                        self.discover_target_scroll_y = 0.0;
                    }
                    Err(e) => {
                        self.notify(format!("Search failed: {e}"), true);
                    }
                }
            }
            ApiEvent::MediaLoaded { key, items } => {
                self.media_loading.remove(&key);
                self.media_cache.insert(key, items);
            }
            ApiEvent::MutationDone {
                message,
                need_resync,
            } => {
                self.notify(message, false);
                if need_resync && !self.config.demo_mode {
                    self.trigger_sync();
                }
            }
            ApiEvent::MutationFailed(e) => {
                self.notify(e, true);
                if !self.config.demo_mode {
                    self.trigger_sync();
                }
            }
            ApiEvent::ListCreated { id, name } => {
                self.store.local_create_list(id, name.clone());
                self.notify(format!("Created list \"{name}\""), false);
                if !self.config.demo_mode {
                    self.trigger_sync();
                }
            }
        }
    }

    pub fn trigger_sync(&mut self) {
        if self.config.demo_mode {
            self.conn = ConnectionState::Demo;
            self.notify("Demo library refreshed", false);
            return;
        }
        self.sync_in_flight = true;
        if self.conn == ConnectionState::Offline {
            self.conn = ConnectionState::Connecting;
        }
        self.worker.send(ApiCommand::SyncLibrary);
    }

    pub fn trigger_discover(&mut self) {
        let preset = DiscoverPreset::ALL[self.discover_preset];
        let filter = preset.to_filter(&self.discover_query);
        if self.config.demo_mode {
            let sr = demo_search(&filter);
            self.discover_total = sr.total;
            self.discover_results = sr.games;
            self.discover_selected = 0;
            self.discover_target_scroll_y = 0.0;
            self.discover_loading = false;
            return;
        }
        self.discover_req_id += 1;
        self.discover_loading = true;
        self.worker.send(ApiCommand::SearchCatalog {
            request_id: self.discover_req_id,
            filter,
        });
    }

    pub fn ensure_media_loaded(&mut self, game: &Game) {
        let key = game.key();
        if self.media_cache.contains_key(&key) || self.media_loading.contains(&key) {
            return;
        }
        if self.config.demo_mode {
            self.media_cache.insert(key, demo_media_for(game));
            return;
        }
        self.media_loading.insert(key);
        self.worker.send(ApiCommand::FetchGameMedia {
            game_id: game.id,
            source: game.source.clone(),
        });
    }

    pub fn media_for(&self, key: &GameKey) -> &[GameMediaItem] {
        self.media_cache
            .get(key)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    pub fn open_media_gallery(&mut self, game: Game, start_idx: usize) {
        self.ensure_media_loaded(&game);
        let items = self.media_for(&game.key()).to_vec();
        if items.is_empty() {
            if self.media_loading.contains(&game.key()) {
                self.notify("Loading screenshots...", false);
            } else {
                self.notify("No screenshots available for this game", false);
            }
            return;
        }
        let idx = start_idx.min(items.len() - 1);
        self.modal = Some(Modal::MediaGallery {
            game,
            items,
            index: idx,
        });
    }

    pub fn open_launch_picker(&mut self, game: Game) {
        let matches = self.rom_index.find_matches(&game, 6);
        self.modal = Some(Modal::LaunchPicker {
            game,
            matches,
            selected: 0,
            custom_query: None,
        });
    }

    pub fn launch_local_rom(&mut self, rom: &LocalRom) {
        // On ROCKNIX, /usr/bin/runemu.sh exists (or ports/*.sh). Write handoff and exit SDL cleanly!
        let has_rocknix = std::path::Path::new("/usr/bin/runemu.sh").exists()
            || (rom.system == "ports" && rom.path.exists());
        if !has_rocknix {
            self.notify(
                format!(
                    "Preview launch: {} [{} / {}]",
                    rom.display_name, rom.system_label, rom.core
                ),
                false,
            );
            return;
        }
        match write_launch_handoff(rom) {
            Ok(_) => {
                self.should_quit = true;
            }
            Err(e) => {
                self.notify(format!("Launch failed: {e}"), true);
            }
        }
    }

    pub fn handle_event(&mut self, event: InputEvent) {
        match event {
            InputEvent::Quit => {
                self.should_quit = true;
            }
            InputEvent::TextChar(ch) => {
                if let Some(Modal::Osk { osk, .. }) = self.modal.as_mut() {
                    let mut buf = [0u8; 4];
                    osk.push_str(ch.encode_utf8(&mut buf));
                }
            }
            InputEvent::Backspace => {
                if let Some(Modal::Osk { osk, .. }) = self.modal.as_mut() {
                    osk.backspace();
                }
            }
            InputEvent::Press(btn) => {
                if self.modal.is_some() {
                    self.handle_modal_button(btn);
                } else {
                    self.handle_screen_button(btn);
                }
            }
        }
    }

    fn handle_modal_button(&mut self, btn: Button) {
        let modal = self.modal.take();
        let Some(mut modal) = modal else { return };

        match &mut modal {
            Modal::Osk { osk, target } => {
                match btn {
                    Button::Up => osk.move_up(),
                    Button::Down => osk.move_down(),
                    Button::Left => osk.move_left(),
                    Button::Right => osk.move_right(),
                    Button::L1 | Button::R1 => osk.cycle_layer(),
                    Button::X => osk.backspace(),
                    Button::Y => osk.space(),
                    Button::B => return,
                    Button::Start => {
                        let val = osk.value.clone();
                        let t = target.clone();
                        self.apply_osk_submit(t, val);
                        return;
                    }
                    Button::A => match osk.press_confirm() {
                        OskAction::None => {}
                        OskAction::Cancel => return,
                        OskAction::Submit(val) => {
                            let t = target.clone();
                            self.apply_osk_submit(t, val);
                            return;
                        }
                    },
                    _ => {}
                }
                self.modal = Some(modal);
            }
            Modal::LaunchPicker {
                game,
                matches,
                selected,
                ..
            } => {
                let total = matches.len() + 1; // last row = Search All Local ROMs
                match btn {
                    Button::Up => *selected = (*selected + total - 1) % total,
                    Button::Down => *selected = (*selected + 1) % total,
                    Button::B => return,
                    Button::Y => {
                        let g = game.clone();
                        self.open_osk(
                            "Find Local ROM",
                            "Type part of ROM filename...",
                            g.name.clone(),
                            64,
                            OskTarget::RomSearch { game: g },
                        );
                        return;
                    }
                    Button::A => {
                        if *selected < matches.len() {
                            let rom = matches[*selected].rom.clone();
                            self.launch_local_rom(&rom);
                            return;
                        } else {
                            let g = game.clone();
                            self.open_osk(
                                "Find Local ROM",
                                "Type part of ROM filename...",
                                "",
                                64,
                                OskTarget::RomSearch { game: g },
                            );
                            return;
                        }
                    }
                    _ => {}
                }
                self.modal = Some(modal);
            }
            Modal::QuickManage {
                game,
                from_list_id,
                selected,
            } => {
                // 0=Play/Find ROM, 1..=6 Pad toggles (6-item Pad), 7=Rating, 8=Screenshots, 9=Custom Lists, 10=Details, 11=(optional Remove)
                let has_remove = from_list_id
                    .as_deref()
                    .and_then(|id| self.store.list_by_id(id))
                    .map(|l| !l.built_in)
                    .unwrap_or(false);
                let total = if has_remove { 12 } else { 11 };

                match btn {
                    Button::Up => *selected = (*selected + total - 1) % total,
                    Button::Down => *selected = (*selected + 1) % total,
                    Button::B | Button::X => return,
                    Button::Left if *selected == 7 => {
                        let cur = self.store.personal_for(&game.key()).rating;
                        let next = match cur {
                            None => Some(10),
                            Some(0) => None,
                            Some(r) => Some(r - 1),
                        };
                        self.mutate_rating(game.clone(), next);
                    }
                    Button::Right if *selected == 7 => {
                        let cur = self.store.personal_for(&game.key()).rating;
                        let next = match cur {
                            None => Some(7),
                            Some(10) => None,
                            Some(r) => Some(r + 1),
                        };
                        self.mutate_rating(game.clone(), next);
                    }
                    Button::A => match *selected {
                        0 => {
                            self.open_launch_picker(game.clone());
                            return;
                        }
                        1..=6 => {
                            let tone = PadTone::ALL[*selected - 1];
                            self.toggle_pad(game.clone(), tone);
                        }
                        7 => {
                            let cur = self.store.personal_for(&game.key()).rating;
                            let next = match cur {
                                None => Some(8),
                                Some(10) => None,
                                Some(r) => Some(r + 1),
                            };
                            self.mutate_rating(game.clone(), next);
                        }
                        8 => {
                            self.open_media_gallery(game.clone(), 0);
                            return;
                        }
                        9 => {
                            self.modal = Some(Modal::CustomLists {
                                game: game.clone(),
                                selected: 0,
                            });
                            return;
                        }
                        10 => {
                            self.push_game_detail(game.clone());
                            return;
                        }
                        11 if has_remove => {
                            if let Some(lid) = from_list_id.clone() {
                                self.mutate_remove_from_list(lid, game.clone());
                            }
                            return;
                        }
                        _ => {}
                    },
                    _ => {}
                }
                self.modal = Some(modal);
            }
            Modal::CustomLists { game, selected } => {
                let custom: Vec<(String, String)> = self
                    .store
                    .custom_lists()
                    .into_iter()
                    .map(|l| (l.id.clone(), l.name.clone()))
                    .collect();
                let total = custom.len() + 1;
                match btn {
                    Button::Up => *selected = (*selected + total - 1) % total,
                    Button::Down => *selected = (*selected + 1) % total,
                    Button::B => return,
                    Button::A => {
                        if *selected < custom.len() {
                            let (lid, _) = custom[*selected].clone();
                            let in_list =
                                self.store.personal_for(&game.key()).list_ids.contains(&lid);
                            if in_list {
                                self.mutate_remove_from_list(lid, game.clone());
                            } else {
                                self.mutate_add_to_list(lid, game.clone());
                            }
                        } else {
                            self.open_osk(
                                "New Custom List",
                                "e.g. Cozy JRPGs, GBA Gems",
                                "",
                                48,
                                OskTarget::CreateList,
                            );
                            return;
                        }
                    }
                    _ => {}
                }
                self.modal = Some(modal);
            }
            Modal::ListActions { list_id, selected } => {
                let list_info = self
                    .store
                    .list_by_id(list_id)
                    .map(|l| (l.display_name(), l.built_in, l.pinned));
                let Some((name, built_in, pinned)) = list_info else {
                    return;
                };
                let total = if built_in { 3 } else { 5 };
                match btn {
                    Button::Up => *selected = (*selected + total - 1) % total,
                    Button::Down => *selected = (*selected + 1) % total,
                    Button::B | Button::X => return,
                    Button::A => {
                        let lid = list_id.clone();
                        match (*selected, built_in) {
                            (0, _) => {
                                self.open_list(lid);
                                return;
                            }
                            (1, _) => {
                                self.mutate_pin(lid, !pinned, name);
                                return;
                            }
                            (2, true) | (4, false) => {
                                self.open_osk(
                                    "New Custom List",
                                    "Enter list name",
                                    "",
                                    48,
                                    OskTarget::CreateList,
                                );
                                return;
                            }
                            (2, false) => {
                                self.open_osk(
                                    "Rename List",
                                    "Enter new name",
                                    name,
                                    48,
                                    OskTarget::RenameList { id: lid },
                                );
                                return;
                            }
                            (3, false) => {
                                self.modal = Some(Modal::ConfirmDeleteList {
                                    list_id: lid,
                                    list_name: name,
                                    confirm_focused: false,
                                });
                                return;
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
                self.modal = Some(modal);
            }
            Modal::ConfirmDeleteList {
                list_id,
                list_name,
                confirm_focused,
            } => {
                match btn {
                    Button::Left | Button::Right => *confirm_focused = !*confirm_focused,
                    Button::B => return,
                    Button::A => {
                        if *confirm_focused {
                            self.mutate_delete_list(list_id.clone(), list_name.clone());
                        }
                        return;
                    }
                    _ => {}
                }
                self.modal = Some(modal);
            }
            Modal::ReviewViewer {
                game,
                text,
                scroll_line,
            } => match btn {
                Button::Up => {
                    *scroll_line = scroll_line.saturating_sub(1);
                    self.modal = Some(modal);
                }
                Button::Down => {
                    *scroll_line = scroll_line.saturating_add(1);
                    self.modal = Some(modal);
                }
                Button::B => {}
                Button::A | Button::X => {
                    let g = game.clone();
                    let cur = text.clone();
                    let expected = self.store.personal_for(&g.key()).review_text;
                    self.open_osk(
                        format!("Review: {}", g.name),
                        "Write your thoughts...",
                        cur,
                        280,
                        OskTarget::EditReview { game: g, expected },
                    );
                }
                _ => {
                    self.modal = Some(modal);
                }
            },
            Modal::MediaGallery { items, index, .. } => {
                if items.is_empty() {
                    return;
                }
                let n = items.len();
                match btn {
                    Button::Left | Button::L1 | Button::L2 => {
                        *index = (*index + n - 1) % n;
                        self.modal = Some(modal);
                    }
                    Button::Right | Button::R1 | Button::R2 => {
                        *index = (*index + 1) % n;
                        self.modal = Some(modal);
                    }
                    Button::B | Button::A => {}
                    _ => {
                        self.modal = Some(modal);
                    }
                }
            }
        }
    }

    fn apply_osk_submit(&mut self, target: OskTarget, value: String) {
        let trimmed = value.trim().to_string();
        match target {
            OskTarget::CatalogSearch => {
                self.discover_query = trimmed;
                self.discover_focus_bar = false;
                self.trigger_discover();
            }
            OskTarget::ListFilter => {
                if let Some(Screen::ListDetail {
                    filter,
                    selected,
                    target_scroll_y,
                    cached_rev,
                    ..
                }) = self.stack.last_mut()
                {
                    *filter = trimmed;
                    *selected = 0;
                    *target_scroll_y = 0.0;
                    *cached_rev = 0;
                }
            }
            OskTarget::RomSearch { game } => {
                let roms = self.rom_index.search_local_roms(&trimmed, 6);
                let matches = roms
                    .into_iter()
                    .map(|rom| RomMatch { rom, score: 90 })
                    .collect();
                self.modal = Some(Modal::LaunchPicker {
                    game,
                    matches,
                    selected: 0,
                    custom_query: if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed)
                    },
                });
            }
            OskTarget::CreateList => {
                if trimmed.is_empty() {
                    self.notify("List name cannot be empty", true);
                    return;
                }
                if self.config.demo_mode {
                    let id = format!("custom-{}", self.tick);
                    self.store.local_create_list(id, trimmed.clone());
                    self.notify(format!("Created \"{trimmed}\""), false);
                } else {
                    self.worker.send(ApiCommand::CreateList { name: trimmed });
                }
            }
            OskTarget::RenameList { id } => {
                if trimmed.is_empty() {
                    self.notify("List name cannot be empty", true);
                    return;
                }
                self.store.local_rename_list(&id, trimmed.clone());
                if self.config.demo_mode {
                    self.notify(format!("Renamed to \"{trimmed}\""), false);
                } else {
                    self.worker
                        .send(ApiCommand::RenameList { id, name: trimmed });
                }
            }
            OskTarget::EditReview { game, expected } => {
                let next = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                };
                self.mutate_review(game, next, expected);
            }
            OskTarget::ServerUrl => {
                if !trimmed.is_empty() {
                    self.config.server_url = trimmed;
                    self.save_config_quiet();
                    self.reconfigure_worker();
                    self.notify("Saved Server URL", false);
                }
            }
            OskTarget::ApiKey => {
                self.config.api_key = trimmed;
                if self.config.has_api_key() {
                    self.config.demo_mode = false;
                }
                self.save_config_quiet();
                self.reconfigure_worker();
                if !self.config.demo_mode {
                    self.trigger_sync();
                    self.trigger_discover();
                }
                self.notify("Saved API Key", false);
            }
        }
    }

    pub fn open_osk(
        &mut self,
        title: impl Into<String>,
        hint: impl Into<String>,
        initial: impl Into<String>,
        max_len: usize,
        target: OskTarget,
    ) {
        self.modal = Some(Modal::Osk {
            osk: OnScreenKeyboard::new(title, hint, initial, max_len),
            target,
        });
    }

    fn handle_screen_button(&mut self, btn: Button) {
        if btn == Button::Menu {
            self.should_quit = true;
            return;
        }
        let screen = self.current_screen().clone();
        match screen {
            Screen::Tabs(tab) => {
                match btn {
                    Button::L1 => {
                        self.set_tab(tab.prev());
                        return;
                    }
                    Button::R1 => {
                        self.set_tab(tab.next());
                        return;
                    }
                    Button::Start => {
                        self.trigger_sync();
                        return;
                    }
                    _ => {}
                }
                match tab {
                    Tab::Home => self.handle_home_button(btn),
                    Tab::Lists => self.handle_lists_button(btn),
                    Tab::Discover => self.handle_discover_button(btn),
                    Tab::Settings => self.handle_settings_button(btn),
                }
            }
            Screen::ListDetail { .. } => self.handle_list_detail_button(btn),
            Screen::GameDetail { .. } => self.handle_game_detail_button(btn),
        }
    }

    pub fn set_tab(&mut self, tab: Tab) {
        self.stack.clear();
        self.stack.push(Screen::Tabs(tab));
    }

    fn handle_home_button(&mut self, btn: Button) {
        let custom_count = self.store.home_collections().len();
        let recent_cols = self.grid_cols();
        let recent_count = self.store.recent_games(recent_cols).len();
        let row3_cols = (custom_count.min(3) + 1).min(4);
        let row4_cols = recent_count.min(recent_cols);

        // Home rows: 0=Hero, 1=Pad row 1 (Bookmarked/Queued/Playing), 2=Pad row 2 (In Library/Played/Finished), 3=Collections, 4=Recent
        let cols_for_row = |r: usize| -> usize {
            match r {
                0 => 1,
                1 | 2 => 3,
                3 => row3_cols.max(1),
                _ => row4_cols.max(1),
            }
        };
        let max_row = if recent_count > 0 { 4 } else { 3 };

        match btn {
            Button::Up => {
                if self.home_row > 0 {
                    self.home_row -= 1;
                    self.home_col = self.home_col.min(cols_for_row(self.home_row) - 1);
                }
                self.update_home_scroll();
            }
            Button::Down => {
                if self.home_row < max_row {
                    self.home_row += 1;
                    self.home_col = self.home_col.min(cols_for_row(self.home_row) - 1);
                }
                self.update_home_scroll();
            }
            Button::Left => {
                let cols = cols_for_row(self.home_row);
                if cols > 1 {
                    self.home_col = (self.home_col + cols - 1) % cols;
                }
            }
            Button::Right => {
                let cols = cols_for_row(self.home_row);
                if cols > 1 {
                    self.home_col = (self.home_col + 1) % cols;
                }
            }
            Button::Y => {
                self.set_tab(Tab::Discover);
                self.open_osk(
                    "Search Catalog",
                    "Search games by title...",
                    self.discover_query.clone(),
                    80,
                    OskTarget::CatalogSearch,
                );
            }
            Button::X => match self.home_row {
                0 => {
                    if let Some((game, _)) = self.store.hero_game() {
                        self.open_quick_manage(game, None);
                    }
                }
                4 => {
                    let recent = self.store.recent_games(recent_cols);
                    if let Some(game) = recent.get(self.home_col).cloned() {
                        self.open_quick_manage(game, None);
                    }
                }
                _ => {
                    self.open_osk(
                        "New Custom List",
                        "Enter list name",
                        "",
                        48,
                        OskTarget::CreateList,
                    );
                }
            },
            Button::A => match self.home_row {
                0 => {
                    if let Some((game, _)) = self.store.hero_game() {
                        self.push_game_detail(game);
                    }
                }
                1 => {
                    let tone = PadTone::ALL[self.home_col.min(2)];
                    if let Some(list) = self.store.list_by_tone(tone) {
                        self.open_list(list.id.clone());
                    }
                }
                2 => {
                    let tone = PadTone::ALL[3 + self.home_col.min(2)];
                    if let Some(list) = self.store.list_by_tone(tone) {
                        self.open_list(list.id.clone());
                    }
                }
                3 => {
                    let custom = self.store.home_collections();
                    if self.home_col < custom.len().min(3) {
                        let id = custom[self.home_col].id.clone();
                        self.open_list(id);
                    } else {
                        self.open_osk(
                            "New Custom List",
                            "Enter list name",
                            "",
                            48,
                            OskTarget::CreateList,
                        );
                    }
                }
                4 => {
                    let recent = self.store.recent_games(recent_cols);
                    if let Some(game) = recent.get(self.home_col).cloned() {
                        self.push_game_detail(game);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn update_home_scroll(&mut self) {
        self.home_target_scroll_y = match self.home_row {
            0 | 1 => 0.0,
            2 => 68.0,
            3 => 176.0,
            _ => 320.0,
        };
    }

    fn handle_lists_button(&mut self, btn: Button) {
        let total = self.store.payload.lists.len();
        if total == 0 {
            if btn == Button::Y || btn == Button::A {
                self.open_osk(
                    "New Custom List",
                    "Enter list name",
                    "",
                    48,
                    OskTarget::CreateList,
                );
            }
            return;
        }
        self.lists_selected = self.lists_selected.min(total - 1);

        match btn {
            Button::Up => {
                if self.lists_selected >= 2 {
                    self.lists_selected -= 2;
                }
            }
            Button::Down => {
                if self.lists_selected + 2 < total {
                    self.lists_selected += 2;
                } else if self.lists_selected + 1 < total && self.lists_selected.is_multiple_of(2) {
                    self.lists_selected += 1;
                }
            }
            Button::Left => {
                if self.lists_selected > 0 {
                    self.lists_selected -= 1;
                }
            }
            Button::Right => {
                if self.lists_selected + 1 < total {
                    self.lists_selected += 1;
                }
            }
            Button::A => {
                let id = self.store.payload.lists[self.lists_selected].id.clone();
                self.open_list(id);
            }
            Button::X => {
                let id = self.store.payload.lists[self.lists_selected].id.clone();
                self.modal = Some(Modal::ListActions {
                    list_id: id,
                    selected: 0,
                });
            }
            Button::Y => {
                self.open_osk(
                    "New Custom List",
                    "e.g. Top 20 SNES, Cozy Games",
                    "",
                    48,
                    OskTarget::CreateList,
                );
            }
            _ => {}
        }

        let row = self.lists_selected / 2;
        let row_h = if self.config.large_text { 104.0 } else { 96.0 };
        let item_top = row as f32 * row_h;
        let view_h = 330.0;
        if item_top < self.lists_target_scroll_y {
            self.lists_target_scroll_y = item_top;
        } else if item_top + row_h > self.lists_target_scroll_y + view_h {
            self.lists_target_scroll_y = (item_top + row_h - view_h).max(0.0);
        }
    }

    fn handle_discover_button(&mut self, btn: Button) {
        match btn {
            Button::Y => {
                self.open_osk(
                    "Search Catalog",
                    "Type title, e.g. Metroid, Zelda...",
                    self.discover_query.clone(),
                    80,
                    OskTarget::CatalogSearch,
                );
                return;
            }
            Button::Select => {
                if !self.discover_query.is_empty() {
                    self.discover_query.clear();
                    self.trigger_discover();
                } else {
                    self.discover_preset = (self.discover_preset + 1) % DiscoverPreset::ALL.len();
                    self.trigger_discover();
                }
                return;
            }
            _ => {}
        }

        if self.discover_focus_bar {
            match btn {
                Button::Left => {
                    self.discover_preset = (self.discover_preset + DiscoverPreset::ALL.len() - 1)
                        % DiscoverPreset::ALL.len();
                    self.trigger_discover();
                }
                Button::Right => {
                    self.discover_preset = (self.discover_preset + 1) % DiscoverPreset::ALL.len();
                    self.trigger_discover();
                }
                Button::Down => {
                    if !self.discover_results.is_empty() {
                        self.discover_focus_bar = false;
                    }
                }
                Button::A => {
                    self.open_osk(
                        "Search Catalog",
                        "Type title, e.g. Metroid, Zelda...",
                        self.discover_query.clone(),
                        80,
                        OskTarget::CatalogSearch,
                    );
                }
                _ => {}
            }
            return;
        }

        let total = self.discover_results.len();
        if total == 0 {
            if btn == Button::Up || btn == Button::A {
                self.discover_focus_bar = true;
            }
            return;
        }
        self.discover_selected = self.discover_selected.min(total - 1);
        let cols = self.grid_cols();

        match btn {
            Button::Up => {
                if self.discover_selected < cols {
                    self.discover_focus_bar = true;
                } else {
                    self.discover_selected -= cols;
                }
            }
            Button::Down => {
                if self.discover_selected + cols < total {
                    self.discover_selected += cols;
                } else if self.discover_selected + 1 < total {
                    self.discover_selected = total - 1;
                }
            }
            Button::Left => {
                if self.discover_selected > 0 {
                    self.discover_selected -= 1;
                }
            }
            Button::Right => {
                if self.discover_selected + 1 < total {
                    self.discover_selected += 1;
                }
            }
            Button::L2 => {
                self.discover_preset = (self.discover_preset + DiscoverPreset::ALL.len() - 1)
                    % DiscoverPreset::ALL.len();
                self.trigger_discover();
            }
            Button::R2 => {
                self.discover_preset = (self.discover_preset + 1) % DiscoverPreset::ALL.len();
                self.trigger_discover();
            }
            Button::A => {
                let game = self.discover_results[self.discover_selected].clone();
                self.push_game_detail(game);
            }
            Button::X => {
                let game = self.discover_results[self.discover_selected].clone();
                self.open_quick_manage(game, None);
            }
            _ => {}
        }

        let row = self.discover_selected / cols;
        let row_h = if self.config.large_text { 202.0 } else { 186.0 };
        let item_top = row as f32 * row_h;
        let view_h = 304.0;
        if item_top < self.discover_target_scroll_y {
            self.discover_target_scroll_y = item_top;
        } else if item_top + row_h > self.discover_target_scroll_y + view_h {
            self.discover_target_scroll_y = (item_top + row_h - view_h).max(0.0);
        }
    }

    fn handle_settings_button(&mut self, btn: Button) {
        const TOTAL: usize = 11;
        match btn {
            Button::Up => self.settings_selected = (self.settings_selected + TOTAL - 1) % TOTAL,
            Button::Down => self.settings_selected = (self.settings_selected + 1) % TOTAL,
            Button::A => match self.settings_selected {
                0 => self.trigger_sync(),
                1 => {
                    self.config.large_text = !self.config.large_text;
                    self.save_config_quiet();
                    let label = if self.config.large_text {
                        "Large (RG35XXSP)"
                    } else {
                        "Compact"
                    };
                    self.notify(format!("Text size: {label}"), false);
                }
                2 => {
                    self.config.swap_ab = !self.config.swap_ab;
                    self.save_config_quiet();
                    let label = if self.config.swap_ab {
                        "Swapped (B Confirm)"
                    } else {
                        "Standard (A Confirm)"
                    };
                    self.notify(format!("A/B buttons: {label}"), false);
                }
                3 => {
                    self.config.grid_view = !self.config.grid_view;
                    self.save_config_quiet();
                    let mode = if self.config.grid_view {
                        "Cover Art Grid"
                    } else {
                        "Split List"
                    };
                    self.notify(format!("Default view: {mode}"), false);
                }
                4 => self.rescan_roms(),
                5 => {
                    if self.config.demo_mode {
                        self.notify("Running in local Demo Mode", false);
                    } else {
                        self.worker.send(ApiCommand::TestConnection);
                        self.notify("Testing server connection...", false);
                    }
                }
                6 => self.open_osk(
                    "Game List Server URL",
                    "https://gamelist.thoughtbubble.dev",
                    self.config.server_url.clone(),
                    160,
                    OskTarget::ServerUrl,
                ),
                7 => self.open_osk(
                    "API Key (glk_...)",
                    "Paste or enter write/read key",
                    self.config.api_key.clone(),
                    160,
                    OskTarget::ApiKey,
                ),
                8 => {
                    self.config.demo_mode = !self.config.demo_mode;
                    self.save_config_quiet();
                    if self.config.demo_mode {
                        self.store = LibraryStore::from_payload(demo_library_payload());
                        self.conn = ConnectionState::Demo;
                        self.trigger_discover();
                        self.notify("Switched to Demo Mode", false);
                    } else {
                        self.conn = ConnectionState::Connecting;
                        self.reconfigure_worker();
                        self.trigger_sync();
                        self.trigger_discover();
                    }
                }
                9 => {
                    let removed = self.images.clear_disk_cache();
                    self.notify(format!("Cleared {removed} cached covers"), false);
                }
                10 => {
                    self.should_quit = true;
                }
                _ => {}
            },
            _ => {}
        }

        let row_h = if self.config.large_text { 46.0 } else { 40.0 };
        let view_h = 376.0;
        let top = self.settings_selected as f32 * row_h;
        if top < self.settings_target_scroll_y {
            self.settings_target_scroll_y = top;
        } else if top + row_h > self.settings_target_scroll_y + view_h {
            self.settings_target_scroll_y = (top + row_h - view_h).max(0.0);
        }
    }

    fn handle_list_detail_button(&mut self, btn: Button) {
        let (list_id, mut selected, mut sort, filter, mut target_scroll_y) =
            match self.current_screen() {
                Screen::ListDetail {
                    list_id,
                    selected,
                    sort,
                    filter,
                    target_scroll_y,
                    ..
                } => (
                    list_id.clone(),
                    *selected,
                    *sort,
                    filter.clone(),
                    *target_scroll_y,
                ),
                _ => return,
            };

        if btn == Button::B {
            if !filter.is_empty() {
                if let Some(Screen::ListDetail {
                    filter,
                    selected,
                    target_scroll_y,
                    cached_rev,
                    ..
                }) = self.stack.last_mut()
                {
                    filter.clear();
                    *selected = 0;
                    *target_scroll_y = 0.0;
                    *cached_rev = 0;
                }
            } else {
                self.stack.pop();
            }
            return;
        }
        if btn == Button::Start {
            self.trigger_sync();
            return;
        }
        if btn == Button::Y {
            self.config.grid_view = !self.config.grid_view;
            self.save_config_quiet();
            return;
        }
        if btn == Button::Select {
            self.open_osk(
                "Filter List",
                "Filter by title, genre, platform...",
                filter,
                48,
                OskTarget::ListFilter,
            );
            return;
        }
        if btn == Button::L2 || btn == Button::R2 {
            sort = sort.next();
            if let Some(Screen::ListDetail {
                sort: s,
                selected: sel,
                target_scroll_y: sy,
                cached_rev,
                ..
            }) = self.stack.last_mut()
            {
                *s = sort;
                *sel = 0;
                *sy = 0.0;
                *cached_rev = 0;
            }
            self.notify(format!("Sort: {}", sort.label()), false);
            return;
        }

        self.ensure_list_detail_cache();
        let games = match self.current_screen() {
            Screen::ListDetail { cached_games, .. } => cached_games.clone(),
            _ => return,
        };
        if games.is_empty() {
            return;
        }
        selected = selected.min(games.len() - 1);
        let grid = self.config.grid_view;
        let cols = if grid { self.grid_cols() } else { 1 };

        match btn {
            Button::Up => {
                if selected >= cols {
                    selected -= cols;
                }
            }
            Button::Down => {
                if selected + cols < games.len() {
                    selected += cols;
                } else if selected + 1 < games.len() {
                    selected = games.len() - 1;
                }
            }
            Button::Left if grid => {
                selected = selected.saturating_sub(1);
            }
            Button::Right if grid => {
                if selected + 1 < games.len() {
                    selected += 1;
                }
            }
            Button::L1 => {
                selected = selected.saturating_sub(if grid { cols * 4 } else { 8 });
            }
            Button::R1 => {
                selected = (selected + if grid { cols * 4 } else { 8 }).min(games.len() - 1);
            }
            Button::A => {
                let g = games[selected].clone();
                self.push_game_detail(g);
                return;
            }
            Button::X => {
                let g = games[selected].clone();
                self.open_quick_manage(g, Some(list_id));
                return;
            }
            _ => {}
        }

        let row = selected / cols;
        let row_h = if grid {
            if self.config.large_text {
                202.0
            } else {
                188.0
            }
        } else if self.config.large_text {
            64.0
        } else {
            54.0
        };
        let view_h = 336.0;
        let top = row as f32 * row_h;
        if top < target_scroll_y {
            target_scroll_y = top;
        } else if top + row_h > target_scroll_y + view_h {
            target_scroll_y = (top + row_h - view_h).max(0.0);
        }

        if let Some(Screen::ListDetail {
            selected: sel,
            target_scroll_y: sy,
            ..
        }) = self.stack.last_mut()
        {
            *sel = selected;
            *sy = target_scroll_y;
        }
    }

    fn handle_game_detail_button(&mut self, btn: Button) {
        let (game, mut section, mut pad_col, mut rating_col, mut action_col, mut media_col) =
            match self.current_screen() {
                Screen::GameDetail {
                    game,
                    section,
                    pad_col,
                    rating_col,
                    action_col,
                    media_col,
                } => (
                    game.clone(),
                    *section,
                    *pad_col,
                    *rating_col,
                    *action_col,
                    *media_col,
                ),
                _ => return,
            };

        let media_count = self.media_for(&game.key()).len();

        match btn {
            Button::B => {
                self.stack.pop();
                return;
            }
            Button::Start => {
                self.open_launch_picker(game);
                return;
            }
            Button::L1 | Button::R1 => {
                self.open_media_gallery(game, media_col);
                return;
            }
            Button::X => {
                self.modal = Some(Modal::CustomLists { game, selected: 0 });
                return;
            }
            Button::Y => {
                let st = self.store.personal_for(&game.key());
                let cur = st.review_text.clone().unwrap_or_default();
                self.open_osk(
                    format!("Review: {}", game.name),
                    "Write your thoughts...",
                    cur,
                    280,
                    OskTarget::EditReview {
                        game,
                        expected: st.review_text,
                    },
                );
                return;
            }
            Button::Up => {
                if section == 0 && pad_col >= 3 {
                    pad_col -= 3;
                } else {
                    section = section.saturating_sub(1);
                }
            }
            Button::Down => {
                if section == 0 && pad_col < 3 {
                    pad_col += 3;
                } else {
                    section = (section + 1).min(3);
                }
            }
            Button::Left => match section {
                0 => pad_col = (pad_col + 5) % 6,
                1 => rating_col = (rating_col + 11) % 12,
                2 => action_col = (action_col + 3) % 4,
                3 if media_count > 0 => {
                    let visible = media_count.min(3);
                    media_col = (media_col + visible - 1) % visible;
                }
                _ => {}
            },
            Button::Right => match section {
                0 => pad_col = (pad_col + 1) % 6,
                1 => rating_col = (rating_col + 1) % 12,
                2 => action_col = (action_col + 1) % 4,
                3 if media_count > 0 => {
                    let visible = media_count.min(3);
                    media_col = (media_col + 1) % visible;
                }
                _ => {}
            },
            Button::A => match section {
                0 => {
                    let tone = PadTone::ALL[pad_col.min(5)];
                    self.toggle_pad(game, tone);
                }
                1 => {
                    let next = if rating_col == 0 {
                        None
                    } else {
                        Some((rating_col - 1) as i32)
                    };
                    self.mutate_rating(game, next);
                }
                2 => {
                    let st = self.store.personal_for(&game.key());
                    match action_col {
                        0 => {
                            self.open_launch_picker(game);
                            return;
                        }
                        1 => {
                            if media_count > 0 {
                                self.open_media_gallery(game, media_col);
                                return;
                            } else if st.finished {
                                self.mutate_progress(game, None, None, Some(false));
                            } else if st.started_on.is_some() {
                                self.mutate_progress(
                                    game,
                                    None,
                                    Some(Some(today_iso())),
                                    Some(true),
                                );
                            } else {
                                self.mutate_progress(game, Some(Some(today_iso())), None, None);
                            }
                        }
                        2 => {
                            self.modal = Some(Modal::CustomLists { game, selected: 0 });
                            return;
                        }
                        _ => {
                            let text = st
                                .review_text
                                .clone()
                                .unwrap_or_else(|| game.summary.clone());
                            self.modal = Some(Modal::ReviewViewer {
                                game,
                                text,
                                scroll_line: 0,
                            });
                            return;
                        }
                    }
                }
                3 => {
                    if media_count > 0 {
                        self.open_media_gallery(game, media_col);
                        return;
                    } else {
                        let st = self.store.personal_for(&game.key());
                        let text = st
                            .review_text
                            .clone()
                            .unwrap_or_else(|| game.summary.clone());
                        self.modal = Some(Modal::ReviewViewer {
                            game,
                            text,
                            scroll_line: 0,
                        });
                        return;
                    }
                }
                _ => {}
            },
            _ => {}
        }

        if let Some(Screen::GameDetail {
            section: s,
            pad_col: pc,
            rating_col: rc,
            action_col: ac,
            media_col: mc,
            ..
        }) = self.stack.last_mut()
        {
            *s = section;
            *pc = pad_col;
            *rc = rating_col;
            *ac = action_col;
            *mc = media_col;
        }
    }

    pub fn open_list(&mut self, list_id: String) {
        let games = self
            .store
            .sorted_games_for_list(&list_id, ListSort::AddedDesc, "");
        let rev = self.store.revision;
        self.stack.push(Screen::ListDetail {
            list_id,
            selected: 0,
            sort: ListSort::AddedDesc,
            filter: String::new(),
            scroll_y: 0.0,
            target_scroll_y: 0.0,
            cached_games: games,
            cached_rev: rev,
        });
    }

    pub fn ensure_list_detail_cache(&mut self) {
        let rev = self.store.revision;
        let rebuild = match self.stack.last() {
            Some(Screen::ListDetail {
                list_id,
                sort,
                filter,
                cached_rev,
                ..
            }) if *cached_rev != rev => Some((list_id.clone(), *sort, filter.clone())),
            _ => None,
        };
        if let Some((list_id, sort, filter)) = rebuild {
            let games = self.store.sorted_games_for_list(&list_id, sort, &filter);
            if let Some(Screen::ListDetail {
                cached_games,
                cached_rev,
                selected,
                ..
            }) = self.stack.last_mut()
            {
                *cached_games = games;
                *cached_rev = rev;
                if !cached_games.is_empty() {
                    *selected = (*selected).min(cached_games.len() - 1);
                } else {
                    *selected = 0;
                }
            }
        }
    }

    pub fn push_game_detail(&mut self, game: Game) {
        self.ensure_media_loaded(&game);
        let st = self.store.personal_for(&game.key());
        let rating_col = match st.rating {
            Some(r) => (r.clamp(0, 10) + 1) as usize,
            None => 9,
        };
        let has_rom = self.rom_index.best_match(&game).is_some();
        self.stack.push(Screen::GameDetail {
            game,
            section: if has_rom { 2 } else { 0 },
            pad_col: 0,
            rating_col,
            action_col: 0,
            media_col: 0,
        });
    }

    pub fn open_quick_manage(&mut self, game: Game, from_list_id: Option<String>) {
        self.ensure_media_loaded(&game);
        self.modal = Some(Modal::QuickManage {
            game,
            from_list_id,
            selected: 0,
        });
    }

    fn require_writable(&mut self) -> bool {
        if !self.config.demo_mode && !self.store.can_write() {
            self.notify("API key is read-only — use a write key to edit", true);
            return false;
        }
        true
    }

    pub fn toggle_pad(&mut self, game: Game, tone: PadTone) {
        if !self.require_writable() {
            return;
        }
        let Some(list_id) = self.store.pad_list_ids.get(&tone).cloned() else {
            self.notify(format!("{} list unavailable", tone.display_name()), true);
            return;
        };
        let in_list = self
            .store
            .personal_for(&game.key())
            .pad_tones
            .contains(&tone);
        if in_list {
            self.mutate_remove_from_list(list_id, game);
        } else {
            self.mutate_add_to_list(list_id, game);
        }
    }

    pub fn mutate_add_to_list(&mut self, list_id: String, game: Game) {
        if !self.require_writable() {
            return;
        }
        let list_name = self
            .store
            .list_by_id(&list_id)
            .map(|l| l.display_name())
            .unwrap_or_else(|| "List".into());
        self.store.local_add_to_list(&list_id, &game);
        if self.config.demo_mode {
            self.notify(format!("Added {} to {list_name}", game.name), false);
        } else {
            self.worker.send(ApiCommand::AddGame { list_id, game });
        }
    }

    pub fn mutate_remove_from_list(&mut self, list_id: String, game: Game) {
        if !self.require_writable() {
            return;
        }
        let list_name = self
            .store
            .list_by_id(&list_id)
            .map(|l| l.display_name())
            .unwrap_or_else(|| "List".into());
        let key = game.key();
        self.store.local_remove_from_list(&list_id, &key);
        if self.config.demo_mode {
            self.notify(format!("Removed {} from {list_name}", game.name), false);
        } else {
            self.worker.send(ApiCommand::RemoveGame {
                list_id,
                source: game.source,
                game_id: game.id,
                game_name: game.name,
            });
        }
    }

    pub fn mutate_rating(&mut self, game: Game, rating: Option<i32>) {
        if !self.require_writable() {
            return;
        }
        let played_id = self.store.pad_list_ids.get(&PadTone::Played).cloned();
        let finish = rating.is_some();
        self.store.local_set_rating(&game, rating, finish);
        if self.config.demo_mode {
            let msg = match rating {
                Some(r) => format!("Rated {} {r}/10", game.name),
                None => format!("Cleared rating for {}", game.name),
            };
            self.notify(msg, false);
        } else {
            self.worker.send(ApiCommand::SetRating {
                played_list_id: played_id,
                game,
                rating,
                finish,
            });
        }
    }

    pub fn mutate_progress(
        &mut self,
        game: Game,
        started_on: Option<Option<String>>,
        completed_on: Option<Option<String>>,
        finished: Option<bool>,
    ) {
        if !self.require_writable() {
            return;
        }
        if self.store.personal_for(&game.key()).list_ids.is_empty() {
            if let Some(pid) = self.store.pad_list_ids.get(&PadTone::Played).cloned() {
                self.mutate_add_to_list(pid, game.clone());
            }
        }
        self.store
            .local_set_progress(&game, started_on.clone(), completed_on.clone(), finished);
        if self.config.demo_mode {
            self.notify(format!("Updated progress for {}", game.name), false);
        } else {
            self.worker.send(ApiCommand::SetProgress {
                game,
                started_on,
                completed_on,
                finished,
            });
        }
    }

    pub fn mutate_review(&mut self, game: Game, text: Option<String>, expected: Option<String>) {
        if !self.require_writable() {
            return;
        }
        let played_id = self.store.pad_list_ids.get(&PadTone::Played).cloned();
        self.store.local_set_review(&game, text.clone());
        if self.config.demo_mode {
            self.notify(
                if text.is_some() {
                    format!("Saved review for {}", game.name)
                } else {
                    format!("Cleared review for {}", game.name)
                },
                false,
            );
        } else {
            self.worker.send(ApiCommand::SetReview {
                played_list_id: played_id,
                game,
                text,
                expected,
            });
        }
    }

    pub fn mutate_pin(&mut self, id: String, pinned: bool, name: String) {
        if !self.require_writable() {
            return;
        }
        self.store.local_set_pin(&id, pinned);
        if self.config.demo_mode {
            self.notify(
                if pinned {
                    format!("Pinned {name}")
                } else {
                    format!("Unpinned {name}")
                },
                false,
            );
        } else {
            self.worker.send(ApiCommand::SetPin { id, pinned, name });
        }
    }

    pub fn mutate_delete_list(&mut self, id: String, name: String) {
        if !self.require_writable() {
            return;
        }
        self.store.local_delete_list(&id);
        if self.config.demo_mode {
            self.notify(format!("Deleted \"{name}\""), false);
        } else {
            self.worker.send(ApiCommand::DeleteList { id, name });
        }
    }

    fn save_config_quiet(&self) {
        let _ = self.config.save(&self.config_path);
    }

    fn reconfigure_worker(&self) {
        self.worker.send(ApiCommand::Reconfigure {
            server_url: self.config.normalized_server_url(),
            api_key: self.config.api_key.clone(),
        });
    }

    pub fn cover_url_for(&self, game: &Game) -> Option<String> {
        game.resolved_cover_url(&self.config.normalized_server_url())
    }

    #[allow(dead_code)]
    pub fn game_is_in_list(&self, key: &GameKey, list_id: &str) -> bool {
        self.store.personal_for(key).list_ids.contains(list_id)
    }
}
