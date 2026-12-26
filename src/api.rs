use crate::model::{
    today_iso, Game, GameKey, GameMediaItem, LibraryPayload, ProgressResponse, SearchFilter,
    SearchResult, StatusPayload,
};
use crate::roms::{
    assess_rom_candidates, evaluate_rom_candidate, igdb_platforms_for_system,
    rank_candidates_for_rom, CandidateMatch, LocalRom, MatchAssessment,
};
use crate::updater::{
    check_latest_release, current_app_dir, download_and_stage_update, ReleaseInfo, UPDATE_REPO,
};
use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct ApiClient {
    base_url: String,
    api_key: String,
    agent: ureq::Agent,
}

impl ApiClient {
    pub fn new(base_url: String, api_key: String) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_secs(15))
            .timeout_write(Duration::from_secs(10))
            .user_agent("GameList-ROCKNIX/0.1 (RG35XXSP)")
            .build();
        Self {
            base_url: base_url.trim().trim_end_matches('/').to_string(),
            api_key: api_key.trim().to_string(),
            agent,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    fn apply_headers(&self, mut req: ureq::Request) -> ureq::Request {
        req = req.set("Accept", "application/json");
        if !self.api_key.is_empty() {
            req = req.set("Authorization", &format!("Bearer {}", self.api_key));
        } else if !self.base_url.is_empty() {
            // Local demo server requires matching Origin on browser-style writes when no API key is sent
            req = req.set("Origin", &self.base_url);
        }
        req
    }

    fn decode_error(err: ureq::Error) -> anyhow::Error {
        match err {
            ureq::Error::Status(code, resp) => {
                let text = resp.into_string().unwrap_or_default();
                if let Ok(v) = serde_json::from_str::<Value>(&text) {
                    if let Some(msg) = v.get("error").and_then(|e| e.as_str()) {
                        return anyhow!("HTTP {code}: {msg}");
                    }
                }
                if text.is_empty() {
                    anyhow!("HTTP {code}")
                } else {
                    anyhow!(
                        "HTTP {code}: {}",
                        text.chars().take(120).collect::<String>()
                    )
                }
            }
            ureq::Error::Transport(t) => {
                anyhow!("Network error: {}", t.message().unwrap_or("unreachable"))
            }
        }
    }

    pub fn fetch_status(&self) -> Result<StatusPayload> {
        let resp = self
            .apply_headers(self.agent.get(&self.url("/api/status")))
            .call()
            .map_err(Self::decode_error)?;
        resp.into_json::<StatusPayload>()
            .context("parsing /api/status")
    }

    pub fn fetch_library(&self) -> Result<LibraryPayload> {
        let resp = self
            .apply_headers(self.agent.get(&self.url("/api/library")))
            .call()
            .map_err(Self::decode_error)?;
        resp.into_json::<LibraryPayload>()
            .context("parsing /api/library")
    }

    pub fn search_games(&self, filter: &SearchFilter) -> Result<SearchResult> {
        let body = serde_json::to_value(filter)?;
        let resp = self
            .apply_headers(self.agent.post(&self.url("/api/games/search")))
            .send_json(body)
            .map_err(Self::decode_error)?;
        resp.into_json::<SearchResult>()
            .context("parsing /api/games/search")
    }

    pub fn fetch_game_media(&self, game_id: i64, source: &str) -> Result<Vec<GameMediaItem>> {
        let path = format!("/api/games/{game_id}/media?source={}", encode_seg(source));
        let resp = self
            .apply_headers(self.agent.get(&self.url(&path)))
            .call()
            .map_err(Self::decode_error)?;
        let items = resp
            .into_json::<Vec<GameMediaItem>>()
            .context("parsing /api/games/:id/media")?;
        Ok(items.into_iter().filter(|m| m.is_image()).collect())
    }

    pub fn create_list(&self, name: &str) -> Result<String> {
        let resp = self
            .apply_headers(self.agent.post(&self.url("/api/lists")))
            .send_json(json!({ "name": name }))
            .map_err(Self::decode_error)?;
        let val: Value = resp.into_json().context("parsing create list")?;
        val.get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow!("Missing list id in response"))
    }

    pub fn rename_list(&self, id: &str, name: &str) -> Result<()> {
        self.apply_headers(self.agent.request(
            "PATCH",
            &self.url(&format!("/api/lists/{}", encode_seg(id))),
        ))
        .send_json(json!({ "name": name }))
        .map_err(Self::decode_error)?;
        Ok(())
    }

    pub fn delete_list(&self, id: &str) -> Result<()> {
        self.apply_headers(
            self.agent
                .delete(&self.url(&format!("/api/lists/{}", encode_seg(id)))),
        )
        .call()
        .map_err(Self::decode_error)?;
        Ok(())
    }

    pub fn set_home_pin(&self, id: &str, pinned: bool) -> Result<()> {
        self.apply_headers(
            self.agent
                .put(&self.url(&format!("/api/lists/{}/home-pin", encode_seg(id)))),
        )
        .send_json(json!({ "pinned": pinned }))
        .map_err(Self::decode_error)?;
        Ok(())
    }

    pub fn add_game_to_list(&self, list_id: &str, game_id: i64, source: &str) -> Result<()> {
        self.apply_headers(
            self.agent
                .post(&self.url(&format!("/api/lists/{}/items", encode_seg(list_id)))),
        )
        .send_json(json!({
            "game_id": game_id,
            "expected_source": source,
            "today": today_iso()
        }))
        .map_err(Self::decode_error)?;
        Ok(())
    }

    /// Bulk-adds up to 100 IGDB games via `POST /api/imports`.
    /// Returns `(added, already_present, failed)`.
    pub fn bulk_import_chunk(
        &self,
        idempotency_key: &str,
        list_id: &str,
        game_ids: &[i64],
    ) -> Result<(usize, usize, usize)> {
        let items: Vec<Value> = game_ids
            .iter()
            .map(|gid| json!({ "list_id": list_id, "game_id": gid }))
            .collect();
        let resp = self
            .apply_headers(self.agent.post(&self.url("/api/imports")))
            .send_json(json!({
                "idempotency_key": idempotency_key,
                "items": items
            }))
            .map_err(Self::decode_error)?;
        let val: Value = resp.into_json().context("parsing /api/imports receipt")?;
        let committed = val
            .get("committed")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !committed {
            return Err(anyhow!("Import batch did not commit; retryable error"));
        }
        let mut added = 0usize;
        let mut already = 0usize;
        let mut failed = 0usize;
        if let Some(arr) = val.get("items").and_then(|v| v.as_array()) {
            for item in arr {
                match item.get("status").and_then(|s| s.as_str()) {
                    Some("added") => added += 1,
                    Some("already_present") => already += 1,
                    _ => failed += 1,
                }
            }
        }
        Ok((added, already, failed))
    }

    /// Searches the Game List catalog for a discovered local ROM, prioritizing its exact IGDB
    /// platform and falling back to an unfiltered search only if needed (still flagging platform
    /// mismatches or duplicate matches for user review).
    pub fn match_rom_in_catalog(
        &self,
        rom: &LocalRom,
        custom_query: Option<&str>,
    ) -> Result<MatchAssessment> {
        let candidates = self.search_rom_candidates(rom, custom_query)?;
        if custom_query.is_some() {
            if candidates.is_empty() {
                return Ok(MatchAssessment::None);
            }
            return Ok(MatchAssessment::NeedsReview {
                reason: "Pick the matching game".into(),
                candidates,
            });
        }
        let games: Vec<Game> = candidates.into_iter().map(|c| c.game).collect();
        Ok(assess_rom_candidates(rom, &games))
    }

    pub fn search_rom_candidates(
        &self,
        rom: &LocalRom,
        custom_query: Option<&str>,
    ) -> Result<Vec<CandidateMatch>> {
        let query = custom_query
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| rom.display_name.trim());
        if query.is_empty() {
            return Ok(Vec::new());
        }

        let plats = if custom_query.is_some() {
            Vec::new()
        } else {
            igdb_platforms_for_system(&rom.system)
        };

        let mut pool: Vec<Game> = Vec::new();
        let mut seen: HashSet<GameKey> = HashSet::new();

        if !plats.is_empty() {
            let filter = SearchFilter {
                search: Some(query.to_string()),
                platforms: Some(plats),
                limit: Some(10),
                offset: Some(0),
                sort: Some("user_rating".into()),
                descending: Some(true),
                ..Default::default()
            };
            if let Ok(sr) = self.search_games(&filter) {
                for g in sr.games {
                    if seen.insert(g.key()) {
                        pool.push(g);
                    }
                }
            }
        }

        let ranked_first = rank_candidates_for_rom(rom, &pool);
        let has_platform_match = ranked_first
            .first()
            .map(|c| c.platform_matched && c.title_score >= 86)
            .unwrap_or(false);
        if !has_platform_match || custom_query.is_some() {
            let filter = SearchFilter {
                search: Some(query.to_string()),
                limit: Some(10),
                offset: Some(0),
                sort: Some("user_rating".into()),
                descending: Some(true),
                ..Default::default()
            };
            let sr = self.search_games(&filter)?;
            for g in sr.games {
                if seen.insert(g.key()) {
                    pool.push(g);
                }
            }
        }

        if custom_query.is_some() {
            let expects_platform = !igdb_platforms_for_system(&rom.system).is_empty();
            let mut out: Vec<CandidateMatch> = pool
                .into_iter()
                .map(|g| {
                    evaluate_rom_candidate(rom, &g).unwrap_or(CandidateMatch {
                        game: g,
                        title_score: 0,
                        total_score: 0,
                        platform_matched: !expects_platform,
                    })
                })
                .collect();
            out.sort_by(|a, b| {
                b.platform_matched
                    .cmp(&a.platform_matched)
                    .then_with(|| b.total_score.cmp(&a.total_score))
            });
            out.truncate(10);
            Ok(out)
        } else {
            let mut ranked = rank_candidates_for_rom(rom, &pool);
            ranked.truncate(6);
            Ok(ranked)
        }
    }

    pub fn remove_game_from_list(&self, list_id: &str, source: &str, game_id: i64) -> Result<()> {
        self.apply_headers(self.agent.delete(&self.url(&format!(
            "/api/lists/{}/items/{}/{}",
            encode_seg(list_id),
            encode_seg(source),
            game_id
        ))))
        .call()
        .map_err(Self::decode_error)?;
        Ok(())
    }

    pub fn set_rating(
        &self,
        source: &str,
        game_id: i64,
        rating: Option<i32>,
        finish: bool,
    ) -> Result<()> {
        self.apply_headers(self.agent.put(&self.url(&format!(
            "/api/personal-ratings/{}/{}",
            encode_seg(source),
            game_id
        ))))
        .send_json(json!({
            "rating": rating,
            "finish": finish,
            "today": today_iso()
        }))
        .map_err(Self::decode_error)?;
        Ok(())
    }

    pub fn set_progress(
        &self,
        source: &str,
        game_id: i64,
        started_on: Option<Option<String>>,
        completed_on: Option<Option<String>>,
        finished: Option<bool>,
    ) -> Result<ProgressResponse> {
        let mut obj = serde_json::Map::new();
        if let Some(s) = started_on {
            obj.insert("started_on".to_string(), json!(s));
        }
        if let Some(c) = completed_on {
            obj.insert("completed_on".to_string(), json!(c));
        }
        if let Some(f) = finished {
            obj.insert("finished".to_string(), json!(f));
        }
        obj.insert("today".to_string(), json!(today_iso()));
        let resp = self
            .apply_headers(self.agent.put(&self.url(&format!(
                "/api/progress/{}/{}",
                encode_seg(source),
                game_id
            ))))
            .send_json(Value::Object(obj))
            .map_err(Self::decode_error)?;
        resp.into_json::<ProgressResponse>()
            .context("parsing progress response")
    }

    pub fn set_review_text(
        &self,
        source: &str,
        game_id: i64,
        text: Option<String>,
        expected: Option<String>,
    ) -> Result<()> {
        self.apply_headers(self.agent.put(&self.url(&format!(
            "/api/personal-reviews/{}/{}",
            encode_seg(source),
            game_id
        ))))
        .send_json(json!({
            "text": text,
            "expected": expected
        }))
        .map_err(Self::decode_error)?;
        Ok(())
    }
}

fn encode_seg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub enum ApiCommand {
    Reconfigure {
        server_url: String,
        api_key: String,
    },
    SyncLibrary,
    TestConnection,
    SearchCatalog {
        request_id: u64,
        filter: SearchFilter,
    },
    FetchGameMedia {
        game_id: i64,
        source: String,
    },
    AddGame {
        list_id: String,
        game: Game,
    },
    RemoveGame {
        list_id: String,
        source: String,
        game_id: i64,
        game_name: String,
    },
    SetRating {
        played_list_id: Option<String>,
        game: Game,
        rating: Option<i32>,
        finish: bool,
    },
    SetProgress {
        game: Game,
        started_on: Option<Option<String>>,
        completed_on: Option<Option<String>>,
        finished: Option<bool>,
    },
    SetReview {
        played_list_id: Option<String>,
        game: Game,
        text: Option<String>,
        expected: Option<String>,
    },
    CreateList {
        name: String,
    },
    RenameList {
        id: String,
        name: String,
    },
    DeleteList {
        id: String,
        name: String,
    },
    SetPin {
        id: String,
        pinned: bool,
        name: String,
    },
    MatchDeviceRoms {
        job_id: u64,
        roms: Vec<LocalRom>,
    },
    CancelDeviceMatch,
    LookupSingleRom {
        rom: LocalRom,
        custom_query: Option<String>,
    },
    BulkAddToList {
        list_id: String,
        list_name: String,
        games: Vec<Game>,
    },
    CreateListAndBulkAdd {
        list_name: String,
        games: Vec<Game>,
    },
    CheckAppUpdate {
        manual: bool,
    },
    DownloadAppUpdate {
        release: ReleaseInfo,
    },
}

#[allow(clippy::large_enum_variant)]
pub enum ApiEvent {
    LibrarySynced(Result<LibraryPayload, String>),
    ConnectionTested(Result<StatusPayload, String>),
    SearchCompleted {
        request_id: u64,
        result: Result<SearchResult, String>,
    },
    MediaLoaded {
        key: GameKey,
        items: Vec<GameMediaItem>,
    },
    MutationDone {
        message: String,
        need_resync: bool,
    },
    MutationFailed(String),
    ListCreated {
        id: String,
        name: String,
    },
    DeviceRomMatched {
        job_id: u64,
        rom_key: String,
        assessment: MatchAssessment,
        done: usize,
        total: usize,
    },
    DeviceMatchFinished {
        job_id: u64,
        matched: usize,
        needs_review: usize,
        checked: usize,
        cancelled: bool,
    },
    SingleRomLookupDone {
        rom_key: String,
        rom: LocalRom,
        candidates: Vec<CandidateMatch>,
        error: Option<String>,
    },
    BulkImportProgress {
        list_name: String,
        done: usize,
        total: usize,
    },
    BulkImportDone {
        list_name: String,
        added: usize,
        already_present: usize,
        failed: usize,
    },
    UpdateChecked {
        manual: bool,
        result: Result<Option<ReleaseInfo>, String>,
    },
    UpdateDownloadProgress {
        downloaded: u64,
        total: u64,
    },
    UpdateStaged {
        tag: String,
    },
    UpdateFailed(String),
}

pub struct ApiWorker {
    tx: Sender<ApiCommand>,
    rx: Receiver<ApiEvent>,
}

impl ApiWorker {
    pub fn spawn(server_url: String, api_key: String, cache_dir: PathBuf) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<ApiCommand>();
        let (evt_tx, evt_rx) = mpsc::channel::<ApiEvent>();

        thread::spawn(move || {
            let mut client = ApiClient::new(server_url, api_key);
            let mut active_match_cancel: Option<Arc<AtomicBool>> = None;
            while let Ok(cmd) = cmd_rx.recv() {
                match cmd {
                    ApiCommand::Reconfigure {
                        server_url,
                        api_key,
                    } => {
                        client = ApiClient::new(server_url, api_key);
                    }
                    ApiCommand::SyncLibrary => {
                        let res = client.fetch_library().map_err(|e| e.to_string());
                        if let Ok(ref payload) = res {
                            let _ = save_cached_library(&cache_dir, payload);
                        }
                        let _ = evt_tx.send(ApiEvent::LibrarySynced(res));
                    }
                    ApiCommand::TestConnection => {
                        let res = client.fetch_status().map_err(|e| e.to_string());
                        let _ = evt_tx.send(ApiEvent::ConnectionTested(res));
                    }
                    ApiCommand::SearchCatalog { request_id, filter } => {
                        let res = client.search_games(&filter).map_err(|e| e.to_string());
                        let _ = evt_tx.send(ApiEvent::SearchCompleted {
                            request_id,
                            result: res,
                        });
                    }
                    ApiCommand::FetchGameMedia { game_id, source } => {
                        let items = client
                            .fetch_game_media(game_id, &source)
                            .unwrap_or_default();
                        let _ = evt_tx.send(ApiEvent::MediaLoaded {
                            key: GameKey {
                                source,
                                id: game_id,
                            },
                            items,
                        });
                    }
                    ApiCommand::AddGame { list_id, game } => {
                        match client.add_game_to_list(&list_id, game.id, &game.source) {
                            Ok(()) => {
                                let _ = evt_tx.send(ApiEvent::MutationDone {
                                    message: format!("Added {}", game.name),
                                    need_resync: true,
                                });
                            }
                            Err(e) => {
                                let _ = evt_tx.send(ApiEvent::MutationFailed(e.to_string()));
                            }
                        }
                    }
                    ApiCommand::RemoveGame {
                        list_id,
                        source,
                        game_id,
                        game_name,
                    } => match client.remove_game_from_list(&list_id, &source, game_id) {
                        Ok(()) => {
                            let _ = evt_tx.send(ApiEvent::MutationDone {
                                message: format!("Removed {game_name}"),
                                need_resync: true,
                            });
                        }
                        Err(e) => {
                            let _ = evt_tx.send(ApiEvent::MutationFailed(e.to_string()));
                        }
                    },
                    ApiCommand::SetRating {
                        played_list_id,
                        game,
                        rating,
                        finish,
                    } => {
                        if rating.is_some() {
                            if let Some(pid) = played_list_id {
                                let _ = client.add_game_to_list(&pid, game.id, &game.source);
                            }
                        }
                        match client.set_rating(&game.source, game.id, rating, finish) {
                            Ok(()) => {
                                let msg = match rating {
                                    Some(r) => format!("Rated {} {r}/10", game.name),
                                    None => format!("Cleared rating for {}", game.name),
                                };
                                let _ = evt_tx.send(ApiEvent::MutationDone {
                                    message: msg,
                                    need_resync: true,
                                });
                            }
                            Err(e) => {
                                let _ = evt_tx.send(ApiEvent::MutationFailed(e.to_string()));
                            }
                        }
                    }
                    ApiCommand::SetProgress {
                        game,
                        started_on,
                        completed_on,
                        finished,
                    } => match client.set_progress(
                        &game.source,
                        game.id,
                        started_on,
                        completed_on,
                        finished,
                    ) {
                        Ok(_) => {
                            let _ = evt_tx.send(ApiEvent::MutationDone {
                                message: format!("Updated progress for {}", game.name),
                                need_resync: true,
                            });
                        }
                        Err(e) => {
                            let _ = evt_tx.send(ApiEvent::MutationFailed(e.to_string()));
                        }
                    },
                    ApiCommand::SetReview {
                        played_list_id,
                        game,
                        text,
                        expected,
                    } => {
                        if text.is_some() {
                            if let Some(pid) = played_list_id {
                                let _ = client.add_game_to_list(&pid, game.id, &game.source);
                            }
                        }
                        match client.set_review_text(&game.source, game.id, text.clone(), expected)
                        {
                            Ok(()) => {
                                let msg = if text.is_some() {
                                    format!("Saved review for {}", game.name)
                                } else {
                                    format!("Cleared review for {}", game.name)
                                };
                                let _ = evt_tx.send(ApiEvent::MutationDone {
                                    message: msg,
                                    need_resync: true,
                                });
                            }
                            Err(e) => {
                                let _ = evt_tx.send(ApiEvent::MutationFailed(e.to_string()));
                            }
                        }
                    }
                    ApiCommand::CreateList { name } => match client.create_list(&name) {
                        Ok(id) => {
                            let _ = evt_tx.send(ApiEvent::ListCreated { id, name });
                        }
                        Err(e) => {
                            let _ = evt_tx.send(ApiEvent::MutationFailed(e.to_string()));
                        }
                    },
                    ApiCommand::RenameList { id, name } => match client.rename_list(&id, &name) {
                        Ok(()) => {
                            let _ = evt_tx.send(ApiEvent::MutationDone {
                                message: format!("Renamed list to {name}"),
                                need_resync: true,
                            });
                        }
                        Err(e) => {
                            let _ = evt_tx.send(ApiEvent::MutationFailed(e.to_string()));
                        }
                    },
                    ApiCommand::DeleteList { id, name } => match client.delete_list(&id) {
                        Ok(()) => {
                            let _ = evt_tx.send(ApiEvent::MutationDone {
                                message: format!("Deleted {name}"),
                                need_resync: true,
                            });
                        }
                        Err(e) => {
                            let _ = evt_tx.send(ApiEvent::MutationFailed(e.to_string()));
                        }
                    },
                    ApiCommand::SetPin { id, pinned, name } => {
                        match client.set_home_pin(&id, pinned) {
                            Ok(()) => {
                                let msg = if pinned {
                                    format!("Pinned {name} to Home")
                                } else {
                                    format!("Unpinned {name}")
                                };
                                let _ = evt_tx.send(ApiEvent::MutationDone {
                                    message: msg,
                                    need_resync: false,
                                });
                            }
                            Err(e) => {
                                let _ = evt_tx.send(ApiEvent::MutationFailed(e.to_string()));
                            }
                        }
                    }
                    ApiCommand::CancelDeviceMatch => {
                        if let Some(flag) = active_match_cancel.take() {
                            flag.store(true, Ordering::Relaxed);
                        }
                    }
                    ApiCommand::MatchDeviceRoms { job_id, roms } => {
                        if let Some(prev) = active_match_cancel.take() {
                            prev.store(true, Ordering::Relaxed);
                        }
                        let cancel = Arc::new(AtomicBool::new(false));
                        active_match_cancel = Some(cancel.clone());
                        let match_client = client.clone();
                        let tx = evt_tx.clone();
                        thread::spawn(move || {
                            let total = roms.len();
                            let mut matched = 0usize;
                            let mut needs_review = 0usize;
                            let mut checked = 0usize;
                            let mut cancelled = false;
                            for rom in roms {
                                if cancel.load(Ordering::Relaxed) {
                                    cancelled = true;
                                    break;
                                }
                                checked += 1;
                                let assessment = match_client
                                    .match_rom_in_catalog(&rom, None)
                                    .unwrap_or(MatchAssessment::None);
                                match assessment {
                                    MatchAssessment::Confident(_) => matched += 1,
                                    MatchAssessment::NeedsReview { .. } => needs_review += 1,
                                    MatchAssessment::None => {}
                                }
                                let _ = tx.send(ApiEvent::DeviceRomMatched {
                                    job_id,
                                    rom_key: rom.dedup_key(),
                                    assessment,
                                    done: checked,
                                    total,
                                });
                                if checked < total && !cancel.load(Ordering::Relaxed) {
                                    thread::sleep(Duration::from_millis(90));
                                }
                            }
                            let _ = tx.send(ApiEvent::DeviceMatchFinished {
                                job_id,
                                matched,
                                needs_review,
                                checked,
                                cancelled,
                            });
                        });
                    }
                    ApiCommand::LookupSingleRom { rom, custom_query } => {
                        let lookup_client = client.clone();
                        let tx = evt_tx.clone();
                        thread::spawn(move || {
                            let rom_key = rom.dedup_key();
                            match lookup_client.search_rom_candidates(&rom, custom_query.as_deref())
                            {
                                Ok(candidates) => {
                                    let _ = tx.send(ApiEvent::SingleRomLookupDone {
                                        rom_key,
                                        rom,
                                        candidates,
                                        error: None,
                                    });
                                }
                                Err(e) => {
                                    let _ = tx.send(ApiEvent::SingleRomLookupDone {
                                        rom_key,
                                        rom,
                                        candidates: Vec::new(),
                                        error: Some(e.to_string()),
                                    });
                                }
                            }
                        });
                    }
                    ApiCommand::BulkAddToList {
                        list_id,
                        list_name,
                        games,
                    } => {
                        run_bulk_add(&client, &evt_tx, &list_id, &list_name, &games);
                    }
                    ApiCommand::CreateListAndBulkAdd { list_name, games } => {
                        match client.create_list(&list_name) {
                            Ok(id) => {
                                let _ = evt_tx.send(ApiEvent::ListCreated {
                                    id: id.clone(),
                                    name: list_name.clone(),
                                });
                                run_bulk_add(&client, &evt_tx, &id, &list_name, &games);
                            }
                            Err(e) => {
                                let _ = evt_tx.send(ApiEvent::MutationFailed(e.to_string()));
                            }
                        }
                    }
                    ApiCommand::CheckAppUpdate { manual } => {
                        let tx = evt_tx.clone();
                        thread::spawn(move || {
                            let res = check_latest_release(UPDATE_REPO).map_err(|e| e.to_string());
                            let _ = tx.send(ApiEvent::UpdateChecked {
                                manual,
                                result: res,
                            });
                        });
                    }
                    ApiCommand::DownloadAppUpdate { release } => {
                        let tx = evt_tx.clone();
                        thread::spawn(move || {
                            let app_dir = match current_app_dir() {
                                Ok(d) => d,
                                Err(e) => {
                                    let _ = tx.send(ApiEvent::UpdateFailed(e.to_string()));
                                    return;
                                }
                            };
                            let tag = release.tag.clone();
                            let tx_prog = tx.clone();
                            match download_and_stage_update(
                                &release,
                                &app_dir,
                                move |downloaded, total| {
                                    let _ = tx_prog.send(ApiEvent::UpdateDownloadProgress {
                                        downloaded,
                                        total,
                                    });
                                },
                            ) {
                                Ok(_) => {
                                    let _ = tx.send(ApiEvent::UpdateStaged { tag });
                                }
                                Err(e) => {
                                    let _ = tx.send(ApiEvent::UpdateFailed(e.to_string()));
                                }
                            }
                        });
                    }
                }
            }
        });

        Self {
            tx: cmd_tx,
            rx: evt_rx,
        }
    }

    pub fn send(&self, cmd: ApiCommand) {
        let _ = self.tx.send(cmd);
    }

    pub fn poll(&self) -> Vec<ApiEvent> {
        let mut out = Vec::new();
        while let Ok(evt) = self.rx.try_recv() {
            out.push(evt);
        }
        out
    }
}

pub fn save_cached_library(cache_dir: &Path, payload: &LibraryPayload) -> Result<()> {
    fs::create_dir_all(cache_dir)?;
    let path = cache_dir.join("library.json");
    let data = serde_json::to_vec_pretty(payload)?;
    fs::write(path, data)?;
    Ok(())
}

pub fn load_cached_library(cache_dir: &Path) -> Option<LibraryPayload> {
    let path = cache_dir.join("library.json");
    let data = fs::read(path).ok()?;
    serde_json::from_slice(&data).ok()
}

pub fn save_device_matches(cache_dir: &Path, matches: &HashMap<String, Game>) -> Result<()> {
    fs::create_dir_all(cache_dir)?;
    let path = cache_dir.join("device_matches.json");
    let data = serde_json::to_vec(matches)?;
    fs::write(path, data)?;
    Ok(())
}

pub fn load_device_matches(cache_dir: &Path) -> HashMap<String, Game> {
    let path = cache_dir.join("device_matches.json");
    let Ok(data) = fs::read(path) else {
        return HashMap::new();
    };
    serde_json::from_slice(&data).unwrap_or_default()
}

fn run_bulk_add(
    client: &ApiClient,
    evt_tx: &Sender<ApiEvent>,
    list_id: &str,
    list_name: &str,
    games: &[Game],
) {
    let total = games.len();
    if total == 0 {
        let _ = evt_tx.send(ApiEvent::BulkImportDone {
            list_name: list_name.to_string(),
            added: 0,
            already_present: 0,
            failed: 0,
        });
        return;
    }

    let mut igdb_ids: Vec<i64> = Vec::new();
    let mut other_games: Vec<&Game> = Vec::new();
    let mut seen_igdb: HashSet<i64> = HashSet::new();
    for g in games {
        if g.source == "igdb" && g.id > 0 {
            if seen_igdb.insert(g.id) {
                igdb_ids.push(g.id);
            }
        } else {
            other_games.push(g);
        }
    }

    let mut added = 0usize;
    let mut already_present = 0usize;
    let mut failed = 0usize;
    let mut done = 0usize;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    for (chunk_idx, chunk) in igdb_ids.chunks(100).enumerate() {
        let key = format!("rocknix-{stamp}-{chunk_idx}");
        match client.bulk_import_chunk(&key, list_id, chunk) {
            Ok((a, p, f)) => {
                added += a;
                already_present += p;
                failed += f;
            }
            Err(_) => {
                // Fallback to per-item add if bulk endpoint fails on a specific server/batch
                for &gid in chunk {
                    match client.add_game_to_list(list_id, gid, "igdb") {
                        Ok(()) => added += 1,
                        Err(_) => failed += 1,
                    }
                }
            }
        }
        done += chunk.len();
        let _ = evt_tx.send(ApiEvent::BulkImportProgress {
            list_name: list_name.to_string(),
            done: done.min(total),
            total,
        });
    }

    for g in other_games {
        match client.add_game_to_list(list_id, g.id, &g.source) {
            Ok(()) => added += 1,
            Err(_) => failed += 1,
        }
        done += 1;
        let _ = evt_tx.send(ApiEvent::BulkImportProgress {
            list_name: list_name.to_string(),
            done: done.min(total),
            total,
        });
    }

    let _ = evt_tx.send(ApiEvent::BulkImportDone {
        list_name: list_name.to_string(),
        added,
        already_present,
        failed,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_path_segments() {
        assert_eq!(encode_seg("abc-123_4"), "abc-123_4");
        assert_eq!(encode_seg("a/b c"), "a%2Fb%20c");
    }
}
