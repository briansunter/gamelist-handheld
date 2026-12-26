use crate::model::{
    today_iso, Game, GameKey, GameMediaItem, LibraryPayload, ProgressResponse, SearchFilter,
    SearchResult, StatusPayload,
};
use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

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
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_path_segments() {
        assert_eq!(encode_seg("abc-123_4"), "abc-123_4");
        assert_eq!(encode_seg("a/b c"), "a%2Fb%20c");
    }
}
