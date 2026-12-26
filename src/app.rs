use crate::api::{
    load_cached_library, load_device_matches, save_device_matches, ApiCommand, ApiEvent, ApiWorker,
};
use crate::config::AppConfig;
use crate::demo::{demo_library_payload, demo_media_for, demo_search};
use crate::images::ImageCache;
use crate::input::{Button, InputEvent};
use crate::model::{
    today_iso, Game, GameKey, GameMediaItem, LibraryStore, ListSort, PadTone, SearchFilter,
    StatusPayload,
};
use crate::osk::{OnScreenKeyboard, OskAction};
use crate::roms::{
    assess_rom_candidates, match_roms_against_library, rank_candidates_for_rom,
    write_launch_handoff, CandidateMatch, LocalRom, MatchAssessment, RomIndex, RomMatch,
    SystemBucket,
};
use crate::updater::{supports_in_app_install, ReleaseInfo, CURRENT_VERSION};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceFilter {
    All,
    Matched,
    NeedsReview,
    Unmatched,
    Selected,
}

impl DeviceFilter {
    pub fn label(self) -> &'static str {
        match self {
            DeviceFilter::All => "All",
            DeviceFilter::Matched => "Matched",
            DeviceFilter::NeedsReview => "Review",
            DeviceFilter::Unmatched => "Unmatched",
            DeviceFilter::Selected => "Selected",
        }
    }

    pub fn next(self) -> Self {
        match self {
            DeviceFilter::All => DeviceFilter::Matched,
            DeviceFilter::Matched => DeviceFilter::NeedsReview,
            DeviceFilter::NeedsReview => DeviceFilter::Unmatched,
            DeviceFilter::Unmatched => DeviceFilter::Selected,
            DeviceFilter::Selected => DeviceFilter::All,
        }
    }
}

#[derive(Debug, Clone)]
pub enum DeviceMatchStatus {
    /// Platform-verified unique match (or user-verified) safe for auto-selection & auto-import.
    Confident {
        game: Box<Game>,
        platform_matched: bool,
        from_library: bool,
        user_verified: bool,
    },
    /// Multiple duplicate candidates, platform mismatch, or fuzzy title — asks user for advice.
    NeedsReview {
        reason: String,
        candidates: Vec<CandidateMatch>,
    },
    /// Explicitly skipped by user.
    Skipped,
    /// Not yet matched.
    Unmatched,
}

#[derive(Debug, Clone)]
pub struct DeviceRomEntry {
    pub rom: LocalRom,
    pub key: String,
    pub status: DeviceMatchStatus,
    pub checked: bool,
}

impl DeviceRomEntry {
    pub fn matched_game(&self) -> Option<&Game> {
        match &self.status {
            DeviceMatchStatus::Confident { game, .. } => Some(game.as_ref()),
            _ => None,
        }
    }

    pub fn needs_review(&self) -> bool {
        matches!(self.status, DeviceMatchStatus::NeedsReview { .. })
    }

    pub fn is_unmatched(&self) -> bool {
        matches!(self.status, DeviceMatchStatus::Unmatched)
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
    DeviceGames,
}

#[derive(Debug, Clone)]
pub enum OskTarget {
    CatalogSearch,
    ListFilter,
    CreateList,
    CreateListAndImport {
        games: Vec<Game>,
        set_auto_import: bool,
    },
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
    DeviceRomManualSearch {
        rom: LocalRom,
    },
    ServerUrl,
    ApiKey,
}

#[derive(Debug, Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Downloading {
        release: ReleaseInfo,
        downloaded: u64,
        total: u64,
    },
    Error,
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
    PickTargetList {
        games: Vec<Game>,
        selected: usize,
        set_auto_import: bool,
        auto_import_only: bool,
    },
    DeviceRomActions {
        rom_key: String,
        selected: usize,
    },
    RomMatchPicker {
        rom_key: String,
        rom: LocalRom,
        reason: String,
        candidates: Vec<CandidateMatch>,
        loading: bool,
        selected: usize,
        custom_query: Option<String>,
    },
    UpdatePrompt {
        release: ReleaseInfo,
        selected: usize, // 0=Download & Restart, 1=Later (dismiss), 2=Skip this version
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

    // On-device ROM discovery & auto-import state
    pub cache_dir: PathBuf,
    pub device_match_cache: HashMap<String, Game>,
    pub device_skipped: HashSet<String>,
    pub device_entries: Vec<DeviceRomEntry>,
    pub device_buckets: Vec<SystemBucket>,
    pub device_system_idx: usize,
    pub device_filter: DeviceFilter,
    pub device_selected: usize,
    pub device_scroll_y: f32,
    pub device_target_scroll_y: f32,
    pub device_matching: bool,
    pub device_match_job_id: u64,
    pub device_match_done: usize,
    pub device_match_total: usize,
    pub device_import_in_flight: bool,
    pub device_import_done: usize,
    pub device_import_total: usize,
    pub device_import_list_name: String,
    auto_import_ran_for_scan: bool,
    pending_auto_import_list_name: Option<String>,
    auto_import_match_buffer: Vec<Game>,

    // GitHub Releases self-update state
    pub update_state: UpdateState,
    pending_update_popup: Option<ReleaseInfo>,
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

        let device_match_cache = load_device_matches(&cache_dir);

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
            cache_dir,
            device_match_cache,
            device_skipped: HashSet::new(),
            device_entries: Vec::new(),
            device_buckets: Vec::new(),
            device_system_idx: 0,
            device_filter: DeviceFilter::All,
            device_selected: 0,
            device_scroll_y: 0.0,
            device_target_scroll_y: 0.0,
            device_matching: false,
            device_match_job_id: 0,
            device_match_done: 0,
            device_match_total: 0,
            device_import_in_flight: false,
            device_import_done: 0,
            device_import_total: 0,
            device_import_list_name: String::new(),
            auto_import_ran_for_scan: false,
            pending_auto_import_list_name: None,
            auto_import_match_buffer: Vec::new(),
            update_state: UpdateState::Idle,
            pending_update_popup: None,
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
            if app.config.auto_check_updates {
                app.trigger_update_check(false);
            }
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
        self.auto_import_ran_for_scan = false;
        self.rom_scan_rx = Some(RomIndex::spawn_scan());
        self.notify("Scanning /storage/roms...", false);
    }

    pub fn set_rom_index(&mut self, index: RomIndex) {
        self.rom_scan_rx = None;
        self.rom_index = index;
    }

    pub fn update_tick(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        self.images.poll();

        if let Some(ref rx) = self.rom_scan_rx {
            if let Ok(idx) = rx.try_recv() {
                let n = idx.roms.len();
                self.rom_index = idx;
                self.rom_scan_rx = None;
                self.refresh_device_entries();
                if n > 0 && self.tick > 15 {
                    self.notify(format!("Indexed {n} local ROMs & ports"), false);
                }
                self.maybe_run_auto_import();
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
        lerp(&mut self.device_scroll_y, self.device_target_scroll_y);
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

        if self.modal.is_none() {
            if let Some(release) = self.pending_update_popup.take() {
                self.modal = Some(Modal::UpdatePrompt {
                    release,
                    selected: 0,
                });
            }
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
                        if self.rom_index.ready {
                            self.refresh_device_entries();
                            self.maybe_run_auto_import();
                        }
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
                self.store.local_create_list(id.clone(), name.clone());
                if self.pending_auto_import_list_name.as_deref() == Some(name.as_str()) {
                    self.pending_auto_import_list_name = None;
                    self.config.auto_import_list_id = id;
                    self.save_config_quiet();
                }
                self.notify(format!("Created list \"{name}\""), false);
                if !self.config.demo_mode && !self.device_import_in_flight {
                    self.trigger_sync();
                }
            }
            ApiEvent::DeviceRomMatched {
                job_id,
                rom_key,
                assessment,
                done,
                total,
            } => {
                if job_id != self.device_match_job_id {
                    return;
                }
                self.device_match_done = done;
                self.device_match_total = total;
                match assessment {
                    MatchAssessment::Confident(cand) => {
                        let best = cand.game;
                        self.device_match_cache
                            .insert(rom_key.clone(), best.clone());
                        if let Some(entry) =
                            self.device_entries.iter_mut().find(|e| e.key == rom_key)
                        {
                            entry.status = DeviceMatchStatus::Confident {
                                game: Box::new(best.clone()),
                                platform_matched: cand.platform_matched,
                                from_library: false,
                                user_verified: false,
                            };
                            entry.checked = true;
                        }
                        // Only auto-import confident, platform-verified matches!
                        let auto_id = self.config.auto_import_list_id.clone();
                        if !auto_id.is_empty() && !self.game_is_in_list(&best.key(), &auto_id) {
                            self.auto_import_match_buffer.push(best);
                        }
                    }
                    MatchAssessment::NeedsReview { reason, candidates } => {
                        // Never auto-check or auto-import ambiguous/duplicate/wrong-platform ROMs!
                        if let Some(entry) =
                            self.device_entries.iter_mut().find(|e| e.key == rom_key)
                        {
                            entry.status = DeviceMatchStatus::NeedsReview { reason, candidates };
                            entry.checked = false;
                        }
                    }
                    MatchAssessment::None => {}
                }
            }
            ApiEvent::DeviceMatchFinished {
                job_id,
                matched,
                needs_review,
                checked,
                cancelled,
            } => {
                if job_id != self.device_match_job_id {
                    return;
                }
                self.device_matching = false;
                let _ = save_device_matches(&self.cache_dir, &self.device_match_cache);
                let buffered = std::mem::take(&mut self.auto_import_match_buffer);
                if !buffered.is_empty() && !self.config.auto_import_list_id.is_empty() {
                    let auto_id = self.config.auto_import_list_id.clone();
                    if self.store.list_by_id(&auto_id).is_some() {
                        self.execute_bulk_import_to_list(auto_id, buffered, true);
                        if needs_review > 0 {
                            self.notify(
                                format!(
                                    "Auto-imported new matches • {needs_review} duplicates need review"
                                ),
                                false,
                            );
                        }
                        return;
                    }
                }
                if cancelled {
                    self.notify(
                        format!("Stopped matching ({matched}/{checked} found)"),
                        false,
                    );
                } else if matched > 0 && needs_review > 0 {
                    self.notify(
                        format!("Matched {matched} • {needs_review} duplicates need your review"),
                        false,
                    );
                } else if matched > 0 {
                    self.notify(
                        format!("Matched {matched} of {checked} ROMs in catalog"),
                        false,
                    );
                } else if needs_review > 0 {
                    self.notify(
                        format!(
                            "{needs_review} ROMs have duplicate/platform matches — press A to pick"
                        ),
                        false,
                    );
                } else if checked > 0 {
                    self.notify(format!("Checked {checked} ROMs — no new matches"), false);
                }
            }
            ApiEvent::SingleRomLookupDone {
                rom_key,
                rom,
                candidates,
                error,
            } => {
                if let Some(err) = error {
                    self.notify(format!("Catalog lookup failed: {err}"), true);
                }
                if let Some(Modal::RomMatchPicker {
                    rom_key: active_key,
                    candidates: active_cands,
                    loading,
                    selected,
                    ..
                }) = self.modal.as_mut()
                {
                    if *active_key == rom_key {
                        *active_cands = candidates;
                        *loading = false;
                        *selected = 0;
                    }
                } else {
                    self.modal = Some(Modal::RomMatchPicker {
                        rom_key,
                        rom,
                        reason: "Pick the matching game".into(),
                        candidates,
                        loading: false,
                        selected: 0,
                        custom_query: None,
                    });
                }
            }
            ApiEvent::BulkImportProgress {
                list_name,
                done,
                total,
            } => {
                self.device_import_in_flight = true;
                self.device_import_done = done;
                self.device_import_total = total;
                self.device_import_list_name = list_name;
            }
            ApiEvent::BulkImportDone {
                list_name,
                added,
                already_present,
                failed,
            } => {
                self.device_import_in_flight = false;
                self.device_import_done = 0;
                self.device_import_total = 0;
                let msg = if failed > 0 {
                    format!(
                        "Imported {added} to \"{list_name}\" ({already_present} already in, {failed} failed)"
                    )
                } else if already_present > 0 {
                    format!("Imported {added} to \"{list_name}\" ({already_present} already in)")
                } else {
                    format!("Imported {added} games to \"{list_name}\"")
                };
                self.notify(msg, failed > 0 && added == 0);
                if !self.config.demo_mode {
                    self.trigger_sync();
                }
            }
            ApiEvent::UpdateChecked { manual, result } => match result {
                Ok(Some(release)) => {
                    let tag = release.tag.clone();
                    self.update_state = UpdateState::Available(release.clone());
                    if manual {
                        self.modal = Some(Modal::UpdatePrompt {
                            release,
                            selected: 0,
                        });
                    } else if self.config.auto_install_updates && supports_in_app_install() {
                        self.start_update_download(release);
                    } else if self.config.dismissed_update_tag != tag {
                        // Show Update Available popup automatically (or queue until any active modal closes)
                        if self.modal.is_none() {
                            self.modal = Some(Modal::UpdatePrompt {
                                release,
                                selected: 0,
                            });
                        } else {
                            self.pending_update_popup = Some(release);
                        }
                    }
                }
                Ok(None) => {
                    self.update_state = UpdateState::UpToDate;
                    if manual {
                        self.notify(format!("Up to date (v{CURRENT_VERSION})"), false);
                    }
                }
                Err(e) => {
                    self.update_state = UpdateState::Error;
                    if manual {
                        self.notify(format!("Update check failed: {e}"), true);
                    }
                }
            },
            ApiEvent::UpdateDownloadProgress { downloaded, total } => {
                if let UpdateState::Downloading {
                    downloaded: d,
                    total: t,
                    ..
                } = &mut self.update_state
                {
                    *d = downloaded;
                    if total > 0 {
                        *t = total;
                    }
                }
            }
            ApiEvent::UpdateStaged { tag } => {
                self.notify(format!("Updated to {tag} — restarting…"), false);
                self.should_quit = true;
            }
            ApiEvent::UpdateFailed(e) => {
                self.update_state = UpdateState::Error;
                self.notify(format!("Update failed: {e}"), true);
            }
        }
    }

    pub fn trigger_update_check(&mut self, manual: bool) {
        if matches!(
            self.update_state,
            UpdateState::Checking | UpdateState::Downloading { .. }
        ) {
            return;
        }
        self.update_state = UpdateState::Checking;
        if manual {
            self.notify("Checking GitHub Releases for updates…", false);
        }
        self.worker.send(ApiCommand::CheckAppUpdate { manual });
    }

    pub fn start_update_download(&mut self, release: ReleaseInfo) {
        if !supports_in_app_install() {
            self.notify(
                format!(
                    "{} is a ROCKNIX aarch64 release — install from handheld or git pull",
                    release.tag
                ),
                false,
            );
            return;
        }
        let total = release.asset_size;
        let tag = release.tag.clone();
        self.update_state = UpdateState::Downloading {
            release: release.clone(),
            downloaded: 0,
            total,
        };
        self.notify(format!("Downloading {tag} (SHA-256 verified)…"), false);
        self.worker.send(ApiCommand::DownloadAppUpdate { release });
    }

    pub fn available_update_tag(&self) -> Option<&str> {
        match &self.update_state {
            UpdateState::Available(r) | UpdateState::Downloading { release: r, .. } => {
                Some(r.tag.as_str())
            }
            _ => None,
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
            Modal::PickTargetList {
                games,
                selected,
                set_auto_import,
                auto_import_only,
            } => {
                // Ordered lists: In Library first, then other built-in, then custom lists
                let lists = self.ordered_target_lists();
                // Rows:
                //   if !auto_import_only:
                //     0 = + New List & Import
                //     1 = Auto-Import Future ROMs: ON/OFF
                //     2.. = lists
                //   if auto_import_only (from Settings):
                //     0 = Turn Auto-Import OFF
                //     1 = + Create New Auto-Import List
                //     2.. = lists
                let total = lists.len() + 2;
                match btn {
                    Button::Up => *selected = (*selected + total - 1) % total,
                    Button::Down => *selected = (*selected + 1) % total,
                    Button::B => return,
                    Button::Left | Button::Right if !*auto_import_only && *selected == 1 => {
                        *set_auto_import = !*set_auto_import;
                    }
                    Button::A => {
                        if *auto_import_only {
                            if *selected == 0 {
                                self.config.auto_import_list_id.clear();
                                self.save_config_quiet();
                                self.notify("Auto-Import turned OFF", false);
                                return;
                            } else if *selected == 1 {
                                let g = games.clone();
                                self.open_osk(
                                    "New Auto-Import List",
                                    "e.g. On RG35XXSP, Handheld ROMs",
                                    "On RG35XXSP",
                                    48,
                                    OskTarget::CreateListAndImport {
                                        games: g,
                                        set_auto_import: true,
                                    },
                                );
                                return;
                            } else if let Some((lid, lname)) = lists.get(*selected - 2).cloned() {
                                self.config.auto_import_list_id = lid.clone();
                                self.save_config_quiet();
                                self.auto_import_ran_for_scan = false;
                                if !games.is_empty() {
                                    self.execute_bulk_import_to_list(lid, games.clone(), true);
                                } else {
                                    self.notify(format!("Auto-Import set to \"{lname}\""), false);
                                    self.maybe_run_auto_import();
                                }
                                return;
                            }
                        } else if *selected == 0 {
                            let g = games.clone();
                            let auto = *set_auto_import;
                            self.open_osk(
                                "New List for Device Games",
                                "e.g. On RG35XXSP, GBA Collection",
                                "On RG35XXSP",
                                48,
                                OskTarget::CreateListAndImport {
                                    games: g,
                                    set_auto_import: auto,
                                },
                            );
                            return;
                        } else if *selected == 1 {
                            *set_auto_import = !*set_auto_import;
                        } else if let Some((lid, _)) = lists.get(*selected - 2).cloned() {
                            self.execute_bulk_import_to_list(lid, games.clone(), *set_auto_import);
                            return;
                        }
                    }
                    _ => {}
                }
                self.modal = Some(modal);
            }
            Modal::DeviceRomActions { rom_key, selected } => {
                let has_match = self
                    .device_entries
                    .iter()
                    .find(|e| e.key == *rom_key)
                    .and_then(|e| e.matched_game())
                    .is_some();
                let total = 6;
                match btn {
                    Button::Up => *selected = (*selected + total - 1) % total,
                    Button::Down => *selected = (*selected + 1) % total,
                    Button::B | Button::X => return,
                    Button::A => {
                        let entry = self
                            .device_entries
                            .iter()
                            .find(|e| e.key == *rom_key)
                            .cloned();
                        match *selected {
                            0 => {
                                if let Some(ref e) = entry {
                                    if let Some(g) = e.matched_game().cloned() {
                                        self.push_game_detail(g);
                                        return;
                                    } else {
                                        self.open_rom_match_picker(e.rom.clone(), None);
                                        return;
                                    }
                                }
                            }
                            1 => {
                                if let Some(ref e) = entry {
                                    self.open_rom_match_picker(e.rom.clone(), None);
                                    return;
                                }
                            }
                            2 => {
                                if let Some(ref e) = entry {
                                    self.launch_local_rom(&e.rom);
                                    return;
                                }
                            }
                            3 => {
                                let indices = self.device_visible_indices();
                                let mut n = 0usize;
                                for idx in indices {
                                    if self.device_entries[idx].matched_game().is_some() {
                                        self.device_entries[idx].checked = true;
                                        n += 1;
                                    }
                                }
                                self.notify(format!("Selected {n} matched games"), false);
                                return;
                            }
                            4 => {
                                let indices = self.device_visible_indices();
                                for idx in indices {
                                    self.device_entries[idx].checked = false;
                                }
                                self.notify("Cleared selection in this view", false);
                                return;
                            }
                            5 => {
                                self.rescan_roms();
                                return;
                            }
                            _ => {}
                        }
                        if !has_match && *selected == 0 {
                            return;
                        }
                    }
                    _ => {}
                }
                self.modal = Some(modal);
            }
            Modal::RomMatchPicker {
                rom_key,
                rom,
                candidates,
                loading,
                selected,
                ..
            } => {
                // Rows: 0..candidates.len() = candidates, len = Manual Search, len+1 = Skip this ROM
                let total = candidates.len() + 2;
                match btn {
                    Button::Up if !*loading => *selected = (*selected + total - 1) % total,
                    Button::Down if !*loading => *selected = (*selected + 1) % total,
                    Button::B => return,
                    Button::Y => {
                        let r = rom.clone();
                        self.open_osk(
                            format!("Search Catalog: {}", r.display_name),
                            "Type exact game title...",
                            r.display_name.clone(),
                            80,
                            OskTarget::DeviceRomManualSearch { rom: r },
                        );
                        return;
                    }
                    Button::A if !*loading => {
                        if *selected < candidates.len() {
                            let chosen = candidates[*selected].clone();
                            let game = chosen.game.clone();
                            self.device_skipped.remove(rom_key.as_str());
                            self.device_match_cache
                                .insert(rom_key.clone(), game.clone());
                            let _ = save_device_matches(&self.cache_dir, &self.device_match_cache);
                            if let Some(entry) =
                                self.device_entries.iter_mut().find(|e| e.key == *rom_key)
                            {
                                entry.status = DeviceMatchStatus::Confident {
                                    game: Box::new(game.clone()),
                                    platform_matched: chosen.platform_matched,
                                    from_library: false,
                                    user_verified: true,
                                };
                                entry.checked = true;
                            }
                            // If auto-import is enabled, immediately import user-confirmed match!
                            let auto_id = self.config.auto_import_list_id.clone();
                            if !auto_id.is_empty()
                                && self.store.list_by_id(&auto_id).is_some()
                                && !self.game_is_in_list(&game.key(), &auto_id)
                            {
                                self.mutate_add_to_list(auto_id, game.clone());
                            } else {
                                self.notify(
                                    format!("Matched {} → {}", rom.display_name, game.name),
                                    false,
                                );
                            }
                            return;
                        } else if *selected == candidates.len() {
                            let r = rom.clone();
                            self.open_osk(
                                format!("Search Catalog: {}", r.display_name),
                                "Type exact game title...",
                                r.display_name.clone(),
                                80,
                                OskTarget::DeviceRomManualSearch { rom: r },
                            );
                            return;
                        } else {
                            // Skip this ROM
                            self.device_skipped.insert(rom_key.clone());
                            if let Some(entry) =
                                self.device_entries.iter_mut().find(|e| e.key == *rom_key)
                            {
                                entry.status = DeviceMatchStatus::Skipped;
                                entry.checked = false;
                            }
                            self.notify(format!("Skipped {}", rom.display_name), false);
                            return;
                        }
                    }
                    _ => {}
                }
                self.modal = Some(modal);
            }
            Modal::UpdatePrompt { release, selected } => {
                let downloading = matches!(self.update_state, UpdateState::Downloading { .. });
                if downloading {
                    // Allow dismissing modal to keep browsing while download finishes
                    if btn == Button::B {
                        return;
                    }
                    self.modal = Some(modal);
                    return;
                }
                match btn {
                    Button::Left | Button::Up => {
                        *selected = (*selected + 2) % 3;
                        self.modal = Some(modal);
                    }
                    Button::Right | Button::Down => {
                        *selected = (*selected + 1) % 3;
                        self.modal = Some(modal);
                    }
                    Button::B => {
                        self.notify(
                            format!("Dismissed — download {} anytime in Settings", release.tag),
                            false,
                        );
                    }
                    Button::A => match *selected {
                        0 => {
                            let rel = release.clone();
                            self.start_update_download(rel);
                            if matches!(self.update_state, UpdateState::Downloading { .. }) {
                                self.modal = Some(modal);
                            }
                        }
                        1 => {
                            self.notify(
                                format!("Dismissed — download {} anytime in Settings", release.tag),
                                false,
                            );
                        }
                        _ => {
                            let tag = release.tag.clone();
                            self.config.dismissed_update_tag = tag.clone();
                            self.save_config_quiet();
                            self.notify(
                                format!("Skipped {tag} (still available in Settings)"),
                                false,
                            );
                        }
                    },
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
            OskTarget::CreateListAndImport {
                games,
                set_auto_import,
            } => {
                if trimmed.is_empty() {
                    self.notify("List name cannot be empty", true);
                    return;
                }
                if !self.require_writable() {
                    return;
                }
                if self.config.demo_mode {
                    let id = format!("custom-{}", self.tick);
                    self.store.local_create_list(id.clone(), trimmed.clone());
                    for g in &games {
                        self.store.local_add_to_list(&id, g);
                    }
                    if set_auto_import {
                        self.config.auto_import_list_id = id;
                        self.save_config_quiet();
                    }
                    self.notify(
                        format!("Created \"{trimmed}\" & added {} games", games.len()),
                        false,
                    );
                } else {
                    if set_auto_import {
                        self.pending_auto_import_list_name = Some(trimmed.clone());
                    }
                    self.device_import_in_flight = true;
                    self.device_import_done = 0;
                    self.device_import_total = games.len();
                    self.device_import_list_name = trimmed.clone();
                    self.worker.send(ApiCommand::CreateListAndBulkAdd {
                        list_name: trimmed.clone(),
                        games,
                    });
                    self.notify(format!("Creating \"{trimmed}\" & importing..."), false);
                }
            }
            OskTarget::DeviceRomManualSearch { rom } => {
                let q = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                };
                self.open_rom_match_picker(rom, q);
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
            Screen::DeviceGames => self.handle_device_games_button(btn),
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
            Button::Select => {
                self.open_device_games();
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
            Button::Select => {
                self.open_device_games();
                return;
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
        const TOTAL: usize = 15;
        match btn {
            Button::Up => self.settings_selected = (self.settings_selected + TOTAL - 1) % TOTAL,
            Button::Down => self.settings_selected = (self.settings_selected + 1) % TOTAL,
            Button::A => match self.settings_selected {
                0 => self.trigger_sync(),
                1 => self.open_device_games(),
                2 => {
                    self.refresh_device_entries();
                    let games = self.device_confident_games();
                    self.modal = Some(Modal::PickTargetList {
                        games,
                        selected: 0,
                        set_auto_import: true,
                        auto_import_only: true,
                    });
                }
                3 => match self.update_state.clone() {
                    UpdateState::Available(release) => {
                        self.modal = Some(Modal::UpdatePrompt {
                            release,
                            selected: 0,
                        });
                    }
                    UpdateState::Downloading { release, .. } => {
                        self.modal = Some(Modal::UpdatePrompt {
                            release,
                            selected: 0,
                        });
                    }
                    _ => self.trigger_update_check(true),
                },
                4 => {
                    self.config.auto_install_updates = !self.config.auto_install_updates;
                    self.save_config_quiet();
                    let state = if self.config.auto_install_updates {
                        "ON (auto-install on boot)"
                    } else {
                        "Notify only"
                    };
                    self.notify(format!("Auto-Update: {state}"), false);
                }
                5 => {
                    self.config.large_text = !self.config.large_text;
                    self.save_config_quiet();
                    let label = if self.config.large_text {
                        "Large (RG35XXSP)"
                    } else {
                        "Compact"
                    };
                    self.notify(format!("Text size: {label}"), false);
                }
                6 => {
                    self.config.swap_ab = !self.config.swap_ab;
                    self.save_config_quiet();
                    let label = if self.config.swap_ab {
                        "Swapped (B Confirm)"
                    } else {
                        "Standard (A Confirm)"
                    };
                    self.notify(format!("A/B buttons: {label}"), false);
                }
                7 => {
                    self.config.grid_view = !self.config.grid_view;
                    self.save_config_quiet();
                    let mode = if self.config.grid_view {
                        "Cover Art Grid"
                    } else {
                        "Split List"
                    };
                    self.notify(format!("Default view: {mode}"), false);
                }
                8 => self.rescan_roms(),
                9 => {
                    if self.config.demo_mode {
                        self.notify("Running in local Demo Mode", false);
                    } else {
                        self.worker.send(ApiCommand::TestConnection);
                        self.notify("Testing server connection...", false);
                    }
                }
                10 => self.open_osk(
                    "Game List Server URL",
                    "https://gamelist.thoughtbubble.dev",
                    self.config.server_url.clone(),
                    160,
                    OskTarget::ServerUrl,
                ),
                11 => self.open_osk(
                    "API Key (glk_...)",
                    "Paste or enter write/read key",
                    self.config.api_key.clone(),
                    160,
                    OskTarget::ApiKey,
                ),
                12 => {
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
                13 => {
                    let removed = self.images.clear_disk_cache();
                    self.notify(format!("Cleared {removed} cached covers"), false);
                }
                14 => {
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

    // -----------------------------------------------------------------------
    // ON-DEVICE ROM DISCOVERY & AUTO-IMPORT
    // -----------------------------------------------------------------------

    pub fn auto_import_list_name(&self) -> Option<String> {
        let id = self.config.auto_import_list_id.trim();
        if id.is_empty() {
            return None;
        }
        self.store.list_by_id(id).map(|l| l.display_name())
    }

    /// Returns all owned lists ordered with `In Library` first, then other built-in Pad lists,
    /// then custom lists alphabetically — ideal for the device import target picker.
    pub fn ordered_target_lists(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        if let Some(owned) = self.store.list_by_tone(PadTone::Owned) {
            out.push((owned.id.clone(), owned.display_name()));
        }
        for tone in PadTone::ALL {
            if tone == PadTone::Owned {
                continue;
            }
            if let Some(l) = self.store.list_by_tone(tone) {
                out.push((l.id.clone(), l.display_name()));
            }
        }
        for l in &self.store.payload.lists {
            if !l.built_in {
                out.push((l.id.clone(), l.display_name()));
            }
        }
        out
    }

    pub fn open_device_games(&mut self) {
        self.refresh_device_entries();
        self.device_selected = 0;
        self.device_scroll_y = 0.0;
        self.device_target_scroll_y = 0.0;
        if !matches!(self.current_screen(), Screen::DeviceGames) {
            self.stack.push(Screen::DeviceGames);
        }
        // Automatically start matching unmatched ROMs in the background if online
        if !self.config.demo_mode && !self.device_matching {
            let has_unmatched = self.device_entries.iter().any(|e| e.is_unmatched());
            if has_unmatched {
                self.start_device_catalog_match(40);
            }
        }
    }

    pub fn refresh_device_entries(&mut self) {
        let unique = self.rom_index.unique_roms();
        self.device_buckets = self.rom_index.system_buckets();
        if self.device_system_idx > self.device_buckets.len() {
            self.device_system_idx = 0;
        }

        let prev_checked: HashMap<String, bool> = self
            .device_entries
            .iter()
            .map(|e| (e.key.clone(), e.checked))
            .collect();
        let prev_review: HashMap<String, DeviceMatchStatus> = self
            .device_entries
            .iter()
            .filter(|e| matches!(e.status, DeviceMatchStatus::NeedsReview { .. }))
            .map(|e| (e.key.clone(), e.status.clone()))
            .collect();

        let lib_games: Vec<&Game> = self.store.games_by_key.values().collect();
        let lib_matches = match_roms_against_library(&unique, &lib_games);

        let mut entries = Vec::with_capacity(unique.len());
        for rom in unique {
            let key = rom.dedup_key();
            let status = if self.device_skipped.contains(&key) {
                DeviceMatchStatus::Skipped
            } else if let Some(cached_game) = self.device_match_cache.get(&key) {
                DeviceMatchStatus::Confident {
                    game: Box::new(cached_game.clone()),
                    platform_matched: true,
                    from_library: false,
                    user_verified: true,
                }
            } else if let Some(assessment) = lib_matches.get(&key) {
                match assessment {
                    MatchAssessment::Confident(cand) => DeviceMatchStatus::Confident {
                        game: Box::new(cand.game.clone()),
                        platform_matched: cand.platform_matched,
                        from_library: true,
                        user_verified: false,
                    },
                    MatchAssessment::NeedsReview { reason, candidates } => {
                        DeviceMatchStatus::NeedsReview {
                            reason: reason.clone(),
                            candidates: candidates.clone(),
                        }
                    }
                    MatchAssessment::None => DeviceMatchStatus::Unmatched,
                }
            } else if let Some(prev_rev) = prev_review.get(&key) {
                prev_rev.clone()
            } else {
                DeviceMatchStatus::Unmatched
            };

            let is_confident = matches!(status, DeviceMatchStatus::Confident { .. });
            let checked = if is_confident {
                prev_checked.get(&key).copied().unwrap_or(true)
            } else {
                false
            };

            entries.push(DeviceRomEntry {
                rom,
                key,
                status,
                checked,
            });
        }

        // Order: NeedsReview (ask user!) & Confident first? Keep alphabetical within each bucket,
        // or show NeedsReview at the top when Review filter is chosen. Alphabetical is easiest to browse!
        self.device_entries = entries;
    }

    pub fn active_device_system(&self) -> Option<&str> {
        if self.device_system_idx == 0 {
            None
        } else {
            self.device_buckets
                .get(self.device_system_idx - 1)
                .map(|b| b.system.as_str())
        }
    }

    pub fn device_visible_indices(&self) -> Vec<usize> {
        let sys_filter = self.active_device_system().map(|s| s.to_string());
        self.device_entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                if let Some(ref sys) = sys_filter {
                    if e.rom.system != *sys {
                        return false;
                    }
                }
                match self.device_filter {
                    DeviceFilter::All => true,
                    DeviceFilter::Matched => e.matched_game().is_some(),
                    DeviceFilter::NeedsReview => e.needs_review(),
                    DeviceFilter::Unmatched => e.is_unmatched(),
                    DeviceFilter::Selected => e.checked && e.matched_game().is_some(),
                }
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Returns `(total_in_sys, matched_in_sys, needs_review_in_sys, selected_total)`.
    pub fn device_counts(&self) -> (usize, usize, usize, usize) {
        let sys_filter = self.active_device_system().map(|s| s.to_string());
        let mut total = 0usize;
        let mut matched = 0usize;
        let mut review = 0usize;
        let mut selected = 0usize;
        let mut seen_sel: HashSet<GameKey> = HashSet::new();
        for e in &self.device_entries {
            if e.checked {
                if let Some(g) = e.matched_game() {
                    if seen_sel.insert(g.key()) {
                        selected += 1;
                    }
                }
            }
            if let Some(ref sys) = sys_filter {
                if e.rom.system != *sys {
                    continue;
                }
            }
            total += 1;
            if e.matched_game().is_some() {
                matched += 1;
            } else if e.needs_review() {
                review += 1;
            }
        }
        (total, matched, review, selected)
    }

    pub fn device_selected_games(&self) -> Vec<Game> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for e in &self.device_entries {
            if e.checked {
                if let Some(g) = e.matched_game() {
                    if seen.insert(g.key()) {
                        out.push(g.clone());
                    }
                }
            }
        }
        out
    }

    pub fn device_confident_games(&self) -> Vec<Game> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for e in &self.device_entries {
            if let Some(g) = e.matched_game() {
                if seen.insert(g.key()) {
                    out.push(g.clone());
                }
            }
        }
        out
    }

    pub fn start_device_catalog_match(&mut self, max_batch: usize) {
        let sys_filter = self.active_device_system().map(|s| s.to_string());
        let to_match: Vec<LocalRom> = self
            .device_entries
            .iter()
            .filter(|e| {
                e.is_unmatched()
                    && sys_filter
                        .as_deref()
                        .map(|s| e.rom.system == s)
                        .unwrap_or(true)
            })
            .take(max_batch)
            .map(|e| e.rom.clone())
            .collect();

        if to_match.is_empty() {
            self.notify("All ROMs in this view are already checked", false);
            return;
        }

        if self.config.demo_mode {
            let all_demo = demo_search(&SearchFilter::default()).games;
            let mut matched = 0usize;
            let mut review = 0usize;
            for rom in &to_match {
                let key = rom.dedup_key();
                let assessment = assess_rom_candidates(rom, &all_demo);
                if let Some(entry) = self.device_entries.iter_mut().find(|e| e.key == key) {
                    match assessment {
                        MatchAssessment::Confident(c) => {
                            matched += 1;
                            entry.status = DeviceMatchStatus::Confident {
                                game: Box::new(c.game),
                                platform_matched: c.platform_matched,
                                from_library: false,
                                user_verified: false,
                            };
                            entry.checked = true;
                        }
                        MatchAssessment::NeedsReview { reason, candidates } => {
                            review += 1;
                            entry.status = DeviceMatchStatus::NeedsReview { reason, candidates };
                            entry.checked = false;
                        }
                        MatchAssessment::None => {}
                    }
                }
            }
            self.notify(
                format!("Demo match: {matched} confident, {review} need review"),
                false,
            );
            return;
        }

        self.device_match_job_id += 1;
        self.device_matching = true;
        self.device_match_done = 0;
        self.device_match_total = to_match.len();
        self.worker.send(ApiCommand::MatchDeviceRoms {
            job_id: self.device_match_job_id,
            roms: to_match,
        });
    }

    pub fn stop_device_catalog_match(&mut self) {
        if self.device_matching {
            self.device_matching = false;
            self.worker.send(ApiCommand::CancelDeviceMatch);
        }
    }

    pub fn open_rom_match_picker(&mut self, rom: LocalRom, custom_query: Option<String>) {
        let rom_key = rom.dedup_key();
        // If we already have NeedsReview candidates and no custom_query, show them immediately!
        if custom_query.is_none() {
            if let Some(entry) = self.device_entries.iter().find(|e| e.key == rom_key) {
                if let DeviceMatchStatus::NeedsReview {
                    ref reason,
                    ref candidates,
                } = entry.status
                {
                    if !candidates.is_empty() {
                        self.modal = Some(Modal::RomMatchPicker {
                            rom_key,
                            rom,
                            reason: reason.clone(),
                            candidates: candidates.clone(),
                            loading: false,
                            selected: 0,
                            custom_query: None,
                        });
                        return;
                    }
                }
            }
        }

        if self.config.demo_mode {
            let filter = SearchFilter {
                search: custom_query
                    .clone()
                    .or_else(|| Some(rom.display_name.clone())),
                ..Default::default()
            };
            let sr = demo_search(&filter);
            let candidates = rank_candidates_for_rom(&rom, &sr.games);
            self.modal = Some(Modal::RomMatchPicker {
                rom_key,
                rom,
                reason: "Pick the matching game".into(),
                candidates,
                loading: false,
                selected: 0,
                custom_query,
            });
            return;
        }

        self.modal = Some(Modal::RomMatchPicker {
            rom_key,
            rom: rom.clone(),
            reason: "Searching Game List catalog...".into(),
            candidates: Vec::new(),
            loading: true,
            selected: 0,
            custom_query: custom_query.clone(),
        });
        self.worker
            .send(ApiCommand::LookupSingleRom { rom, custom_query });
    }

    pub fn execute_bulk_import_to_list(
        &mut self,
        list_id: String,
        games: Vec<Game>,
        set_auto_import: bool,
    ) {
        if !self.require_writable() {
            return;
        }
        let list_name = self
            .store
            .list_by_id(&list_id)
            .map(|l| l.display_name())
            .unwrap_or_else(|| "List".into());

        if set_auto_import && self.config.auto_import_list_id != list_id {
            self.config.auto_import_list_id = list_id.clone();
            self.save_config_quiet();
        }

        // Only send games not already present in the target list
        let mut to_add: Vec<Game> = Vec::new();
        let mut seen: HashSet<GameKey> = HashSet::new();
        let mut already = 0usize;
        for g in games {
            let k = g.key();
            if !seen.insert(k.clone()) {
                continue;
            }
            if self.game_is_in_list(&k, &list_id) {
                already += 1;
            } else {
                to_add.push(g);
            }
        }

        if to_add.is_empty() {
            if already > 0 {
                self.notify(
                    format!("All {already} selected games are already in \"{list_name}\""),
                    false,
                );
            } else {
                self.notify("No matched games selected to import", false);
            }
            return;
        }

        if self.config.demo_mode {
            let added = to_add.len();
            for g in &to_add {
                self.store.local_add_to_list(&list_id, g);
            }
            self.notify(format!("Imported {added} games to \"{list_name}\""), false);
            return;
        }

        self.device_import_in_flight = true;
        self.device_import_done = 0;
        self.device_import_total = to_add.len();
        self.device_import_list_name = list_name.clone();
        self.notify(
            format!("Importing {} games to \"{list_name}\"...", to_add.len()),
            false,
        );
        self.worker.send(ApiCommand::BulkAddToList {
            list_id,
            list_name,
            games: to_add,
        });
    }

    /// Runs automatically once both local ROM scan and live library sync are ready when
    /// `config.auto_import_list_id` is configured. Only imports high-confidence,
    /// platform-verified matches; duplicates/mismatches are left in `Review` for user advice.
    pub fn maybe_run_auto_import(&mut self) {
        if self.auto_import_ran_for_scan
            || self.config.demo_mode
            || self.conn != ConnectionState::Online
            || !self.rom_index.ready
            || self.device_import_in_flight
        {
            return;
        }
        let target_id = self.config.auto_import_list_id.trim().to_string();
        if target_id.is_empty() || self.store.list_by_id(&target_id).is_none() {
            return;
        }
        if self.store.payload.scope.as_deref() == Some("read") {
            return;
        }

        self.auto_import_ran_for_scan = true;
        self.refresh_device_entries();

        // 1. Immediately bulk-import all confident matches not yet in the target list
        let missing_confident: Vec<Game> = self
            .device_confident_games()
            .into_iter()
            .filter(|g| !self.game_is_in_list(&g.key(), &target_id))
            .collect();
        if !missing_confident.is_empty() {
            self.execute_bulk_import_to_list(target_id, missing_confident, true);
        }

        // 2. Also match up to 35 unmatched ROMs against the IGDB catalog in the background
        //    (confident matches will auto-import when done; duplicates wait for user review)
        let has_unmatched = self.device_entries.iter().any(|e| e.is_unmatched());
        if has_unmatched && !self.device_matching {
            let prev_sys = self.device_system_idx;
            self.device_system_idx = 0;
            self.start_device_catalog_match(35);
            self.device_system_idx = prev_sys;
        }
    }

    fn handle_device_games_button(&mut self, btn: Button) {
        match btn {
            Button::B => {
                self.stop_device_catalog_match();
                self.stack.pop();
                return;
            }
            Button::L2 | Button::Left => {
                let total_sys = self.device_buckets.len() + 1;
                if total_sys > 1 {
                    self.device_system_idx = (self.device_system_idx + total_sys - 1) % total_sys;
                    self.device_selected = 0;
                    self.device_target_scroll_y = 0.0;
                }
                return;
            }
            Button::R2 | Button::Right => {
                let total_sys = self.device_buckets.len() + 1;
                if total_sys > 1 {
                    self.device_system_idx = (self.device_system_idx + 1) % total_sys;
                    self.device_selected = 0;
                    self.device_target_scroll_y = 0.0;
                }
                return;
            }
            Button::Select => {
                self.device_filter = self.device_filter.next();
                self.device_selected = 0;
                self.device_target_scroll_y = 0.0;
                return;
            }
            Button::Y => {
                if self.device_matching {
                    self.stop_device_catalog_match();
                } else {
                    self.start_device_catalog_match(50);
                }
                return;
            }
            Button::Start => {
                let games = self.device_selected_games();
                if games.is_empty() {
                    self.notify(
                        "No matched games checked — press Y to match or A on a ROM",
                        false,
                    );
                    return;
                }
                self.modal = Some(Modal::PickTargetList {
                    games,
                    selected: 0,
                    set_auto_import: true,
                    auto_import_only: false,
                });
                return;
            }
            _ => {}
        }

        let visible = self.device_visible_indices();
        if visible.is_empty() {
            return;
        }
        self.device_selected = self.device_selected.min(visible.len() - 1);

        match btn {
            Button::Up => {
                if self.device_selected > 0 {
                    self.device_selected -= 1;
                }
            }
            Button::Down => {
                if self.device_selected + 1 < visible.len() {
                    self.device_selected += 1;
                }
            }
            Button::L1 => {
                self.device_selected = self.device_selected.saturating_sub(6);
            }
            Button::R1 => {
                self.device_selected = (self.device_selected + 6).min(visible.len() - 1);
            }
            Button::A => {
                let idx = visible[self.device_selected];
                let entry = self.device_entries[idx].clone();
                match entry.status {
                    DeviceMatchStatus::Confident { .. } => {
                        self.device_entries[idx].checked = !self.device_entries[idx].checked;
                    }
                    DeviceMatchStatus::NeedsReview { .. }
                    | DeviceMatchStatus::Unmatched
                    | DeviceMatchStatus::Skipped => {
                        self.open_rom_match_picker(entry.rom, None);
                    }
                }
            }
            Button::X => {
                let idx = visible[self.device_selected];
                let rom_key = self.device_entries[idx].key.clone();
                self.modal = Some(Modal::DeviceRomActions {
                    rom_key,
                    selected: 0,
                });
            }
            _ => {}
        }

        let row_h = if self.config.large_text { 58.0 } else { 50.0 };
        let top = self.device_selected as f32 * row_h;
        let view_h = 280.0;
        if top < self.device_target_scroll_y {
            self.device_target_scroll_y = top;
        } else if top + row_h > self.device_target_scroll_y + view_h {
            self.device_target_scroll_y = (top + row_h - view_h).max(0.0);
        }
    }
}
