use chrono::{DateTime, Datelike, Local};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PadTone {
    Bookmarked,
    Queued,
    Playing,
    Owned,
    Played,
    Finished,
}

impl PadTone {
    pub const ALL: [PadTone; 6] = [
        PadTone::Bookmarked,
        PadTone::Queued,
        PadTone::Playing,
        PadTone::Owned,
        PadTone::Played,
        PadTone::Finished,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            PadTone::Bookmarked => "Bookmarked",
            PadTone::Queued => "Queued",
            PadTone::Playing => "Playing",
            PadTone::Owned => "In Library",
            PadTone::Played => "Played",
            PadTone::Finished => "Finished",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            PadTone::Bookmarked => "SAVED",
            PadTone::Queued => "QUEUED",
            PadTone::Playing => "PLAYING",
            PadTone::Owned => "LIBRARY",
            PadTone::Played => "PLAYED",
            PadTone::Finished => "FINISHED",
        }
    }

    #[allow(dead_code)]
    pub fn server_name(self) -> &'static str {
        match self {
            PadTone::Bookmarked => "Bookmarked",
            PadTone::Queued => "Backlog",
            PadTone::Playing => "Playing",
            PadTone::Owned => "In Library",
            PadTone::Played => "Played",
            PadTone::Finished => "Finished",
        }
    }

    pub fn from_list(name: &str, built_in: bool) -> Option<Self> {
        if !built_in {
            return None;
        }
        match name {
            "Bookmarked" => Some(PadTone::Bookmarked),
            "Backlog" | "Queued" => Some(PadTone::Queued),
            "Playing" => Some(PadTone::Playing),
            "In Library" => Some(PadTone::Owned),
            "Played" => Some(PadTone::Played),
            "Finished" => Some(PadTone::Finished),
            _ => None,
        }
    }

    pub fn order(self) -> usize {
        match self {
            PadTone::Bookmarked => 0,
            PadTone::Queued => 1,
            PadTone::Playing => 2,
            PadTone::Owned => 3,
            PadTone::Played => 4,
            PadTone::Finished => 5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GameMediaItem {
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub label: String,
}

impl GameMediaItem {
    pub fn is_image(&self) -> bool {
        (self.kind == "screenshot" || self.kind == "artwork") && self.has_valid_id()
    }

    fn has_valid_id(&self) -> bool {
        if self.id.starts_with("demo-shot://") {
            return true;
        }
        !self.id.is_empty()
            && self.id.len() <= 64
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    }

    pub fn thumb_url(&self) -> Option<String> {
        if !self.is_image() {
            return None;
        }
        if self.id.starts_with("demo-shot://") {
            return Some(self.id.clone());
        }
        Some(format!(
            "https://images.igdb.com/igdb/image/upload/t_screenshot_med/{}.jpg",
            self.id
        ))
    }

    pub fn full_url(&self) -> Option<String> {
        if !self.is_image() {
            return None;
        }
        if self.id.starts_with("demo-shot://") {
            return Some(self.id.clone());
        }
        Some(format!(
            "https://images.igdb.com/igdb/image/upload/t_screenshot_huge/{}.jpg",
            self.id
        ))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Series {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub provider_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Game {
    #[serde(default = "default_source")]
    pub source: String,
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub artwork_url: Option<String>,
    #[serde(default)]
    pub platforms: Vec<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub themes: Vec<String>,
    #[serde(default)]
    pub series: Option<Vec<Series>>,
    #[serde(default)]
    pub developer: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub release_date: Option<i64>,
    #[serde(default)]
    pub user_rating: Option<f64>,
    #[serde(default)]
    pub user_rating_count: Option<i64>,
    #[serde(default)]
    pub critic_rating: Option<f64>,
    #[serde(default)]
    pub critic_rating_count: Option<i64>,
    #[serde(default)]
    pub added_at: Option<String>,
    #[serde(default)]
    pub started_on: Option<String>,
    #[serde(default)]
    pub completed_on: Option<String>,
    #[serde(default)]
    pub finished: Option<bool>,
}

fn default_source() -> String {
    "igdb".to_string()
}

impl Game {
    pub fn key(&self) -> GameKey {
        GameKey {
            source: self.source.clone(),
            id: self.id,
        }
    }

    pub fn release_year(&self) -> Option<i32> {
        let ts = self.release_date?;
        DateTime::from_timestamp(ts, 0).map(|dt| dt.year())
    }

    pub fn primary_platform(&self) -> Option<&str> {
        self.platforms.first().map(|s| s.as_str())
    }

    pub fn best_score(&self) -> Option<i32> {
        self.critic_rating
            .or(self.user_rating)
            .map(|v| v.round() as i32)
    }

    pub fn resolved_cover_url(&self, server_base: &str) -> Option<String> {
        let raw = self.cover_url.as_deref()?.trim();
        if raw.is_empty() {
            return None;
        }
        if raw.starts_with("demo://") || raw.starts_with("http://") || raw.starts_with("https://") {
            return Some(raw.to_string());
        }
        if raw.starts_with("//") {
            return Some(format!("https:{raw}"));
        }
        if raw.starts_with('/') {
            return Some(format!("{}{}", server_base.trim_end_matches('/'), raw));
        }
        Some(raw.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GameKey {
    pub source: String,
    pub id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryEntry {
    pub source: String,
    pub game_id: i64,
    #[serde(default)]
    pub added_at: String,
    #[serde(default)]
    pub started_on: Option<String>,
    #[serde(default)]
    pub completed_on: Option<String>,
    #[serde(default)]
    pub finished: bool,
    #[serde(default)]
    pub personal_rating: Option<i32>,
    #[serde(default)]
    pub review_text: Option<String>,
    #[serde(default)]
    pub game: Option<Game>,
}

impl LibraryEntry {
    pub fn key(&self) -> GameKey {
        GameKey {
            source: self.source.clone(),
            id: self.game_id,
        }
    }

    pub fn resolved_game(&self) -> Game {
        if let Some(mut g) = self.game.clone() {
            if g.added_at.is_none() && !self.added_at.is_empty() {
                g.added_at = Some(self.added_at.clone());
            }
            if g.started_on.is_none() {
                g.started_on = self.started_on.clone();
            }
            if g.completed_on.is_none() {
                g.completed_on = self.completed_on.clone();
            }
            if g.finished.is_none() {
                g.finished = Some(self.finished);
            }
            g
        } else {
            Game {
                source: self.source.clone(),
                id: self.game_id,
                name: format!("Game #{}", self.game_id),
                added_at: Some(self.added_at.clone()),
                started_on: self.started_on.clone(),
                completed_on: self.completed_on.clone(),
                finished: Some(self.finished),
                ..Default::default()
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryList {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub built_in: bool,
    #[serde(default)]
    pub entries: Vec<LibraryEntry>,
}

impl LibraryList {
    pub fn display_name(&self) -> String {
        if self.built_in && self.name == "Backlog" {
            "Queued".to_string()
        } else if !self.built_in && self.name == "Queued" {
            "Queued (custom)".to_string()
        } else {
            self.name.clone()
        }
    }

    pub fn pad_tone(&self) -> Option<PadTone> {
        PadTone::from_list(&self.name, self.built_in)
    }

    pub fn is_played(&self) -> bool {
        self.built_in && self.name == "Played"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AccountInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LibraryPayload {
    #[serde(default)]
    pub account: AccountInfo,
    #[serde(default)]
    pub lists: Vec<LibraryList>,
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StatusPayload {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchFilter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub descending: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platforms: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub genres: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_after: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_before: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_user_rating: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_user_votes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchResult {
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub games: Vec<Game>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProgressResponse {
    #[serde(default)]
    pub started_on: Option<String>,
    #[serde(default)]
    pub completed_on: Option<String>,
    #[serde(default)]
    pub finished: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSort {
    AddedDesc,
    TitleAsc,
    MyRatingDesc,
    ScoreDesc,
    ReleaseDesc,
}

impl ListSort {
    pub fn next(self) -> Self {
        match self {
            ListSort::AddedDesc => ListSort::TitleAsc,
            ListSort::TitleAsc => ListSort::MyRatingDesc,
            ListSort::MyRatingDesc => ListSort::ScoreDesc,
            ListSort::ScoreDesc => ListSort::ReleaseDesc,
            ListSort::ReleaseDesc => ListSort::AddedDesc,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ListSort::AddedDesc => "Recent",
            ListSort::TitleAsc => "A-Z",
            ListSort::MyRatingDesc => "My Rating",
            ListSort::ScoreDesc => "Top Score",
            ListSort::ReleaseDesc => "Newest",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct GamePersonalState {
    pub list_ids: HashSet<String>,
    pub pad_tones: HashSet<PadTone>,
    pub rating: Option<i32>,
    pub started_on: Option<String>,
    pub completed_on: Option<String>,
    pub finished: bool,
    pub review_text: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct LibraryStore {
    pub payload: LibraryPayload,
    pub personal: HashMap<GameKey, GamePersonalState>,
    pub games_by_key: HashMap<GameKey, Game>,
    pub pad_list_ids: HashMap<PadTone, String>,
    pub last_synced: Option<String>,
    pub revision: u64,
}

impl LibraryStore {
    pub fn from_payload(mut payload: LibraryPayload) -> Self {
        // Order built-in lists in Pad order, then custom lists alphabetically
        payload.lists.sort_by(|a, b| {
            let ao = a.pad_tone().map(|t| t.order()).unwrap_or(100);
            let bo = b.pad_tone().map(|t| t.order()).unwrap_or(100);
            ao.cmp(&bo).then_with(|| {
                a.display_name()
                    .to_lowercase()
                    .cmp(&b.display_name().to_lowercase())
            })
        });

        let mut store = Self {
            payload,
            personal: HashMap::new(),
            games_by_key: HashMap::new(),
            pad_list_ids: HashMap::new(),
            last_synced: Some(Local::now().format("%H:%M").to_string()),
            revision: 1,
        };
        store.rebuild_indices();
        store
    }

    pub fn rebuild_indices(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.personal.clear();
        self.games_by_key.clear();
        self.pad_list_ids.clear();

        for list in &self.payload.lists {
            if let Some(tone) = list.pad_tone() {
                self.pad_list_ids.insert(tone, list.id.clone());
            }
            for entry in &list.entries {
                let key = entry.key();
                let game = entry.resolved_game();
                self.games_by_key.entry(key.clone()).or_insert(game);

                let st = self.personal.entry(key).or_default();
                st.list_ids.insert(list.id.clone());
                if let Some(tone) = list.pad_tone() {
                    st.pad_tones.insert(tone);
                }
                if list.is_played() {
                    if entry.personal_rating.is_some() {
                        st.rating = entry.personal_rating;
                    }
                    if entry.review_text.is_some() {
                        st.review_text = entry.review_text.clone();
                    }
                }
                if entry.started_on.is_some() {
                    st.started_on = entry.started_on.clone();
                }
                if entry.completed_on.is_some() {
                    st.completed_on = entry.completed_on.clone();
                }
                if entry.finished {
                    st.finished = true;
                }
            }
        }
    }

    pub fn can_write(&self) -> bool {
        self.payload.scope.as_deref() != Some("read")
    }

    pub fn list_by_id(&self, id: &str) -> Option<&LibraryList> {
        self.payload.lists.iter().find(|l| l.id == id)
    }

    pub fn list_by_tone(&self, tone: PadTone) -> Option<&LibraryList> {
        self.pad_list_ids
            .get(&tone)
            .and_then(|id| self.list_by_id(id))
    }

    pub fn custom_lists(&self) -> Vec<&LibraryList> {
        self.payload.lists.iter().filter(|l| !l.built_in).collect()
    }

    /// Non-Pad collections prioritized for Home: pinned first, then largest collections (e.g. RGSP).
    pub fn home_collections(&self) -> Vec<&LibraryList> {
        let mut lists: Vec<&LibraryList> = self
            .payload
            .lists
            .iter()
            .filter(|l| l.pad_tone().is_none())
            .collect();
        lists.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.entries.len().cmp(&a.entries.len()))
                .then_with(|| a.display_name().cmp(&b.display_name()))
        });
        lists
    }

    #[allow(dead_code)]
    pub fn pinned_lists(&self) -> Vec<&LibraryList> {
        self.payload
            .lists
            .iter()
            .filter(|l| l.pinned && !l.built_in)
            .collect()
    }

    pub fn personal_for(&self, key: &GameKey) -> GamePersonalState {
        self.personal.get(key).cloned().unwrap_or_default()
    }

    pub fn unique_game_count(&self) -> usize {
        self.games_by_key.len()
    }

    /// Games currently in progress (Playing list, or started and not finished), falling back to Queued or Played highlights.
    pub fn hero_game(&self) -> Option<(Game, &'static str)> {
        // 0. Built-in Playing list (latest Game List 6-item Pad)
        if let Some(p) = self.list_by_tone(PadTone::Playing) {
            if let Some(e) = p.entries.first() {
                return Some((e.resolved_game(), "NOW PLAYING"));
            }
        }
        // 1. Currently playing (started_on set & !finished)
        let mut playing: Vec<&Game> = self
            .games_by_key
            .iter()
            .filter_map(|(k, g)| {
                let st = self.personal.get(k)?;
                if st.started_on.is_some() && !st.finished {
                    Some(g)
                } else {
                    None
                }
            })
            .collect();
        playing.sort_by(|a, b| b.started_on.cmp(&a.started_on));
        if let Some(g) = playing.first() {
            return Some(((*g).clone(), "NOW PLAYING"));
        }
        // 2. Top of Queued
        if let Some(q) = self.list_by_tone(PadTone::Queued) {
            if let Some(e) = q.entries.first() {
                return Some((e.resolved_game(), "UP NEXT"));
            }
        }
        // 3. Top rated in Played
        if let Some(p) = self.list_by_tone(PadTone::Played) {
            if let Some(best) = p
                .entries
                .iter()
                .max_by_key(|e| e.personal_rating.unwrap_or(-1))
            {
                return Some((best.resolved_game(), "FAVORITE PLAY"));
            }
        }
        self.games_by_key
            .values()
            .next()
            .map(|g| (g.clone(), "IN YOUR LIBRARY"))
    }

    pub fn recent_games(&self, limit: usize) -> Vec<Game> {
        let mut seen = HashSet::new();
        let mut items: Vec<(String, Game)> = Vec::new();
        for list in &self.payload.lists {
            for e in &list.entries {
                let k = e.key();
                if seen.insert(k) {
                    items.push((e.added_at.clone(), e.resolved_game()));
                }
            }
        }
        items.sort_by(|a, b| b.0.cmp(&a.0));
        items.into_iter().take(limit).map(|(_, g)| g).collect()
    }

    pub fn sorted_games_for_list(&self, list_id: &str, sort: ListSort, query: &str) -> Vec<Game> {
        let Some(list) = self.list_by_id(list_id) else {
            return Vec::new();
        };
        let q = query.trim().to_lowercase();
        let mut games: Vec<Game> = list
            .entries
            .iter()
            .map(|e| e.resolved_game())
            .filter(|g| {
                q.is_empty()
                    || g.name.to_lowercase().contains(&q)
                    || g.developer.to_lowercase().contains(&q)
                    || g.platforms.iter().any(|p| p.to_lowercase().contains(&q))
                    || g.genres.iter().any(|p| p.to_lowercase().contains(&q))
            })
            .collect();

        match sort {
            ListSort::AddedDesc => {
                // Server already sends newest-first for sync
                games.sort_by(|a, b| b.added_at.cmp(&a.added_at));
            }
            ListSort::TitleAsc => {
                games.sort_by_key(|g| g.name.to_lowercase());
            }
            ListSort::MyRatingDesc => {
                games.sort_by(|a, b| {
                    let ra = self
                        .personal
                        .get(&a.key())
                        .and_then(|s| s.rating)
                        .unwrap_or(-1);
                    let rb = self
                        .personal
                        .get(&b.key())
                        .and_then(|s| s.rating)
                        .unwrap_or(-1);
                    rb.cmp(&ra).then_with(|| a.name.cmp(&b.name))
                });
            }
            ListSort::ScoreDesc => {
                games.sort_by(|a, b| {
                    let sa = a.best_score().unwrap_or(-1);
                    let sb = b.best_score().unwrap_or(-1);
                    sb.cmp(&sa).then_with(|| a.name.cmp(&b.name))
                });
            }
            ListSort::ReleaseDesc => {
                games.sort_by(|a, b| {
                    let da = a.release_date.unwrap_or(i64::MIN);
                    let db = b.release_date.unwrap_or(i64::MIN);
                    db.cmp(&da).then_with(|| a.name.cmp(&b.name))
                });
            }
        }
        games
    }

    // Optimistic local mutations so the UI responds immediately (and demo mode works completely!)

    pub fn local_add_to_list(&mut self, list_id: &str, game: &Game) {
        let key = game.key();
        if let Some(list) = self.payload.lists.iter_mut().find(|l| l.id == list_id) {
            if !list.entries.iter().any(|e| e.key() == key) {
                let st = self.personal.get(&key).cloned().unwrap_or_default();
                let is_finished_list = list.pad_tone() == Some(PadTone::Finished);
                list.entries.insert(
                    0,
                    LibraryEntry {
                        source: game.source.clone(),
                        game_id: game.id,
                        added_at: Local::now().to_rfc3339(),
                        started_on: st.started_on,
                        completed_on: st.completed_on,
                        finished: st.finished || is_finished_list,
                        personal_rating: if list.is_played() { st.rating } else { None },
                        review_text: if list.is_played() {
                            st.review_text
                        } else {
                            None
                        },
                        game: Some(game.clone()),
                    },
                );
            }
        }
        self.rebuild_indices();
    }

    pub fn local_remove_from_list(&mut self, list_id: &str, key: &GameKey) {
        let mut removed_finished = false;
        if let Some(list) = self.payload.lists.iter_mut().find(|l| l.id == list_id) {
            if list.pad_tone() == Some(PadTone::Finished) {
                removed_finished = true;
            }
            list.entries.retain(|e| e.key() != *key);
        }
        if removed_finished {
            for list in &mut self.payload.lists {
                for e in &mut list.entries {
                    if e.key() == *key {
                        e.completed_on = None;
                        e.finished = false;
                    }
                }
            }
        }
        self.rebuild_indices();
    }

    pub fn local_set_rating(&mut self, game: &Game, rating: Option<i32>, finish: bool) {
        let key = game.key();
        if rating.is_some() {
            if let Some(played_id) = self.pad_list_ids.get(&PadTone::Played).cloned() {
                self.local_add_to_list(&played_id, game);
            }
            if finish {
                if let Some(fin_id) = self.pad_list_ids.get(&PadTone::Finished).cloned() {
                    self.local_add_to_list(&fin_id, game);
                }
            }
        }
        for list in &mut self.payload.lists {
            if list.is_played() {
                for e in &mut list.entries {
                    if e.key() == key {
                        e.personal_rating = rating;
                    }
                }
            }
        }
        self.rebuild_indices();
    }

    pub fn local_set_progress(
        &mut self,
        game: &Game,
        started_on: Option<Option<String>>,
        completed_on: Option<Option<String>>,
        finished: Option<bool>,
    ) {
        let key = game.key();
        if finished == Some(true) {
            if let Some(fin_id) = self.pad_list_ids.get(&PadTone::Finished).cloned() {
                self.local_add_to_list(&fin_id, game);
            }
        } else if finished == Some(false) {
            if let Some(fin_id) = self.pad_list_ids.get(&PadTone::Finished).cloned() {
                self.local_remove_from_list(&fin_id, &key);
            }
        }
        for list in &mut self.payload.lists {
            for e in &mut list.entries {
                if e.key() == key {
                    if let Some(ref s) = started_on {
                        e.started_on = s.clone();
                    }
                    if let Some(ref c) = completed_on {
                        e.completed_on = c.clone();
                    }
                    if let Some(f) = finished {
                        e.finished = f;
                        if !f {
                            e.completed_on = None;
                        }
                    }
                }
            }
        }
        self.rebuild_indices();
    }

    pub fn local_set_review(&mut self, game: &Game, text: Option<String>) {
        let key = game.key();
        if text.is_some() {
            if let Some(played_id) = self.pad_list_ids.get(&PadTone::Played).cloned() {
                self.local_add_to_list(&played_id, game);
            }
        }
        for list in &mut self.payload.lists {
            if list.is_played() {
                for e in &mut list.entries {
                    if e.key() == key {
                        e.review_text = text.clone();
                    }
                }
            }
        }
        self.rebuild_indices();
    }

    pub fn local_create_list(&mut self, id: String, name: String) {
        if !self.payload.lists.iter().any(|l| l.id == id) {
            self.payload.lists.push(LibraryList {
                id,
                name,
                pinned: false,
                built_in: false,
                entries: Vec::new(),
            });
            let payload = self.payload.clone();
            *self = Self::from_payload(payload);
        }
    }

    pub fn local_rename_list(&mut self, id: &str, name: String) {
        if let Some(list) = self.payload.lists.iter_mut().find(|l| l.id == id) {
            list.name = name;
        }
        let payload = self.payload.clone();
        *self = Self::from_payload(payload);
    }

    pub fn local_delete_list(&mut self, id: &str) {
        self.payload.lists.retain(|l| l.id != id);
        self.rebuild_indices();
    }

    pub fn local_set_pin(&mut self, id: &str, pinned: bool) {
        if let Some(list) = self.payload.lists.iter_mut().find(|l| l.id == id) {
            list.pinned = pinned;
        }
    }
}

pub fn today_iso() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::demo_library_payload;

    #[test]
    fn library_store_orders_pad_and_mutates_cleanly() {
        let mut store = LibraryStore::from_payload(demo_library_payload());
        assert_eq!(store.payload.lists[0].display_name(), "Bookmarked");
        assert_eq!(store.payload.lists[1].display_name(), "Queued");
        assert_eq!(store.payload.lists[2].display_name(), "Playing");
        assert_eq!(store.payload.lists[3].display_name(), "In Library");
        assert_eq!(store.payload.lists[4].display_name(), "Played");
        assert_eq!(store.payload.lists[5].display_name(), "Finished");

        let chrono = store
            .games_by_key
            .get(&GameKey {
                source: "igdb".into(),
                id: 1001,
            })
            .cloned()
            .expect("Chrono Trigger present");
        assert_eq!(store.personal_for(&chrono.key()).rating, Some(10));

        // Rating update and custom list creation
        store.local_set_rating(&chrono, Some(9), true);
        assert_eq!(store.personal_for(&chrono.key()).rating, Some(9));

        store.local_create_list("c-1".into(), "Cozy Handhelds".into());
        store.local_add_to_list("c-1", &chrono);
        assert!(store.personal_for(&chrono.key()).list_ids.contains("c-1"));

        let sorted = store.sorted_games_for_list("list-library", ListSort::TitleAsc, "metroid");
        assert_eq!(sorted.len(), 2);
        assert_eq!(sorted[0].name, "Metroid Fusion");
        assert_eq!(sorted[1].name, "Super Metroid");
    }
}
