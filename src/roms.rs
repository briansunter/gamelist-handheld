use crate::model::Game;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;

pub const LAUNCH_HANDOFF_PATH: &str = "/tmp/gamelist_launch.sh";

#[derive(Debug, Clone)]
pub struct SystemDef {
    pub name: String,
    pub fullname: String,
    pub path: PathBuf,
    pub extensions: Vec<String>,
    pub emulator: String,
    pub core: String,
}

#[derive(Debug, Clone)]
pub struct LocalRom {
    pub path: PathBuf,
    pub filename: String,
    pub system: String,
    pub system_label: String,
    pub display_name: String,
    pub norm_name: String,
    pub tokens: Vec<String>,
    pub emulator: String,
    pub core: String,
    pub is_preferred_region: bool,
}

#[derive(Debug, Clone)]
pub struct RomMatch {
    pub rom: LocalRom,
    pub score: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemBucket {
    pub system: String,
    pub label: String,
    pub count: usize,
}

#[derive(Debug, Clone)]
pub struct CandidateMatch {
    pub game: Game,
    pub title_score: i32,
    pub total_score: i32,
    pub platform_matched: bool,
}

#[derive(Debug, Clone)]
pub enum MatchAssessment {
    /// Unique, high-confidence title & platform match safe for auto-selection / auto-import.
    Confident(Box<CandidateMatch>),
    /// Duplicate candidates, platform mismatch, or fuzzy title match — ask user to choose!
    NeedsReview {
        reason: String,
        candidates: Vec<CandidateMatch>,
    },
    /// No plausible match found.
    None,
}

impl LocalRom {
    /// Stable key grouping multi-disc / multi-region copies of the same ROM on a system.
    pub fn dedup_key(&self) -> String {
        format!("{}:{}", self.system, self.norm_name)
    }
}

#[derive(Debug, Default)]
pub struct RomIndex {
    pub systems_scanned: usize,
    pub roms: Vec<LocalRom>,
    by_exact: HashMap<String, Vec<usize>>,
    by_token: HashMap<String, Vec<usize>>,
    pub ready: bool,
}

impl RomIndex {
    pub fn from_roms(roms: Vec<LocalRom>, systems_scanned: usize) -> Self {
        let mut by_exact: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_token: HashMap<String, Vec<usize>> = HashMap::new();

        for (idx, rom) in roms.iter().enumerate() {
            if !rom.norm_name.is_empty() {
                by_exact.entry(rom.norm_name.clone()).or_default().push(idx);
            }
            let mut seen_tok = HashSet::new();
            for tok in &rom.tokens {
                if tok.len() >= 2 && seen_tok.insert(tok.clone()) {
                    by_token.entry(tok.clone()).or_default().push(idx);
                }
            }
        }

        Self {
            systems_scanned,
            roms,
            by_exact,
            by_token,
            ready: true,
        }
    }

    pub fn spawn_scan() -> Receiver<RomIndex> {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let index = scan_rocknix_roms();
            let _ = tx.send(index);
        });
        rx
    }

    /// Fast check for grid/list badges (uses exact index first, then high-confidence token match).
    pub fn best_match(&self, game: &Game) -> Option<RomMatch> {
        self.find_matches(game, 1).into_iter().next()
    }

    pub fn find_matches(&self, game: &Game, limit: usize) -> Vec<RomMatch> {
        if !self.ready || self.roms.is_empty() || game.name.trim().is_empty() {
            return Vec::new();
        }
        let query_norm = normalize_title(&game.name);
        if query_norm.is_empty() {
            return Vec::new();
        }
        let query_tokens = tokenize(&query_norm);
        if query_tokens.is_empty() {
            return Vec::new();
        }

        let target_systems = game_platform_systems(game);

        // Gather candidate indices using exact + token inverted index (super fast even with 10,000 ROMs!)
        let mut candidates: HashSet<usize> = HashSet::new();
        if let Some(exact) = self.by_exact.get(&query_norm) {
            candidates.extend(exact.iter().copied());
        }
        for tok in &query_tokens {
            if is_stop_word(tok) && query_tokens.len() > 1 {
                continue;
            }
            if let Some(list) = self.by_token.get(tok) {
                if list.len() <= 600 {
                    candidates.extend(list.iter().copied());
                }
            }
        }

        let mut scored: Vec<RomMatch> = Vec::new();
        for idx in candidates {
            let rom = &self.roms[idx];
            let title_score =
                score_title_match(&query_norm, &query_tokens, &rom.norm_name, &rom.tokens);
            if title_score < 64 {
                continue;
            }
            let plat_match = target_systems.contains(&rom.system);
            // Guard against cross-platform false badges (e.g. PS5 "Marvel's Spider-Man" -> PS1 "Spider-Man")
            if !target_systems.is_empty() && !plat_match && title_score < 92 {
                continue;
            }
            let mut score = title_score;
            if plat_match {
                score += 14;
            }
            if rom.is_preferred_region {
                score += 3;
            }
            if rom.filename.to_ascii_lowercase().ends_with(".m3u") {
                score += 4;
            }
            scored.push(RomMatch {
                rom: rom.clone(),
                score,
            });
        }

        scored.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.rom.filename.len().cmp(&b.rom.filename.len()))
                .then_with(|| a.rom.filename.cmp(&b.rom.filename))
        });

        // Deduplicate by exact path
        let mut seen = HashSet::new();
        scored.retain(|m| seen.insert(m.rom.path.clone()));
        scored.truncate(limit);
        scored
    }

    pub fn search_local_roms(&self, query: &str, limit: usize) -> Vec<LocalRom> {
        let q = normalize_title(query);
        if q.is_empty() {
            return Vec::new();
        }
        let q_toks = tokenize(&q);
        let mut out: Vec<(i32, &LocalRom)> = self
            .roms
            .iter()
            .filter_map(|rom| {
                let s = score_title_match(&q, &q_toks, &rom.norm_name, &rom.tokens);
                if s >= 50 {
                    Some((s, rom))
                } else {
                    None
                }
            })
            .collect();
        out.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.display_name.cmp(&b.1.display_name))
        });
        out.into_iter()
            .take(limit)
            .map(|(_, r)| r.clone())
            .collect()
    }

    /// Returns one representative ROM per `(system, normalized title)` — collapsing
    /// multi-region and multi-disc duplicates cleanly for device discovery.
    pub fn unique_roms(&self) -> Vec<LocalRom> {
        let mut best: HashMap<String, &LocalRom> = HashMap::new();
        for rom in &self.roms {
            let key = rom.dedup_key();
            match best.get(&key) {
                None => {
                    best.insert(key, rom);
                }
                Some(prev) => {
                    let rom_m3u = rom.filename.to_ascii_lowercase().ends_with(".m3u");
                    let prev_m3u = prev.filename.to_ascii_lowercase().ends_with(".m3u");
                    let better = (
                        rom_m3u,
                        rom.is_preferred_region,
                        std::cmp::Reverse(rom.filename.len()),
                        std::cmp::Reverse(rom.filename.as_str()),
                    ) > (
                        prev_m3u,
                        prev.is_preferred_region,
                        std::cmp::Reverse(prev.filename.len()),
                        std::cmp::Reverse(prev.filename.as_str()),
                    );
                    if better {
                        best.insert(key, rom);
                    }
                }
            }
        }
        let mut out: Vec<LocalRom> = best.into_values().cloned().collect();
        out.sort_by(|a, b| {
            a.display_name
                .to_ascii_lowercase()
                .cmp(&b.display_name.to_ascii_lowercase())
                .then_with(|| a.system_label.cmp(&b.system_label))
        });
        out
    }

    /// Counts deduplicated ROMs per system, ordered by count descending.
    pub fn system_buckets(&self) -> Vec<SystemBucket> {
        let unique = self.unique_roms();
        let mut counts: HashMap<String, (String, usize)> = HashMap::new();
        for rom in &unique {
            let entry = counts
                .entry(rom.system.clone())
                .or_insert_with(|| (rom.system_label.clone(), 0));
            entry.1 += 1;
        }
        let mut buckets: Vec<SystemBucket> = counts
            .into_iter()
            .map(|(system, (label, count))| SystemBucket {
                system,
                label,
                count,
            })
            .collect();
        buckets.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.label.cmp(&b.label)));
        buckets
    }
}

/// Maps a ROCKNIX system folder name to IGDB platform filter names for `/api/games/search`.
pub fn igdb_platforms_for_system(system: &str) -> Vec<String> {
    let list: &[&str] = match system.to_ascii_lowercase().as_str() {
        "gba" => &["Game Boy Advance"],
        "gbc" => &["Game Boy Color"],
        "gb" => &["Game Boy"],
        "snes" | "sfc" => &["Super Nintendo Entertainment System", "Super Famicom"],
        "nes" | "fc" => &["Nintendo Entertainment System", "Family Computer"],
        "nds" => &["Nintendo DS"],
        "n64" => &["Nintendo 64"],
        "psx" | "ps" => &["PlayStation"],
        "psp" => &["PlayStation Portable"],
        "megadrive" | "genesis" | "md" => &["Sega Mega Drive/Genesis"],
        "segacd" | "mdcd" => &["Sega CD"],
        "mastersystem" | "sms" => &["Sega Master System/Mark III"],
        "gamegear" | "gg" => &["Sega Game Gear"],
        "pcengine" | "pce" => &["TurboGrafx-16/PC Engine"],
        "pcenginecd" | "pcecd" => &["TurboGrafx-16/PC Engine CD", "TurboGrafx-16/PC Engine"],
        "sgfx" | "supergrafx" => &["PC Engine SuperGrafx"],
        "saturn" => &["Sega Saturn"],
        "dreamcast" => &["Dreamcast"],
        "virtualboy" | "vb" => &["Virtual Boy"],
        "atari2600" => &["Atari 2600"],
        "atarilynx" | "lynx" => &["Atari Lynx"],
        "atarist" => &["Atari ST/STE"],
        "amiga" => &["Amiga"],
        "c64" => &["Commodore C64/128/MAX"],
        "zxspectrum" => &["ZX Spectrum"],
        "msx" => &["MSX"],
        "msx2" => &["MSX2", "MSX"],
        "intellivision" => &["Intellivision"],
        "amstradcpc" => &["Amstrad CPC"],
        "neogeo" => &["Neo Geo AES", "Neo Geo MVS", "Arcade"],
        "ngpc" => &["Neo Geo Pocket Color"],
        "ngp" => &["Neo Geo Pocket"],
        "wonderswan" | "ws" => &["WonderSwan"],
        "wonderswancolor" => &["WonderSwan Color"],
        "arcade" | "mame" | "fbneo" | "cps1" | "cps2" | "cps3" => &["Arcade"],
        "dos" | "pc" => &["DOS", "PC (Microsoft Windows)"],
        _ => &[],
    };
    list.iter().map(|s| (*s).to_string()).collect()
}

/// Scores how well a `Game` from Game List / IGDB matches a discovered `LocalRom`.
pub fn evaluate_rom_candidate(rom: &LocalRom, game: &Game) -> Option<CandidateMatch> {
    if rom.norm_name.is_empty() || game.name.trim().is_empty() {
        return None;
    }
    let g_norm = normalize_title(&game.name);
    if g_norm.is_empty() {
        return None;
    }
    let g_tokens = tokenize(&g_norm);
    let title_score = score_title_match(&rom.norm_name, &rom.tokens, &g_norm, &g_tokens);
    if title_score < 58 {
        return None;
    }
    let expects_platform = !igdb_platforms_for_system(&rom.system).is_empty();
    let target_systems = game_platform_systems(game);
    let platform_matched = if expects_platform {
        target_systems.contains(&rom.system)
    } else {
        true
    };
    let total_score = if !expects_platform {
        title_score
    } else if platform_matched {
        title_score + 18
    } else {
        (title_score - 24).max(1)
    };
    Some(CandidateMatch {
        game: game.clone(),
        title_score,
        total_score,
        platform_matched,
    })
}

/// Ranks catalog search candidates for a `LocalRom`, prioritizing exact platform + title matches.
pub fn rank_candidates_for_rom(rom: &LocalRom, candidates: &[Game]) -> Vec<CandidateMatch> {
    let mut scored: Vec<CandidateMatch> = candidates
        .iter()
        .filter_map(|g| evaluate_rom_candidate(rom, g))
        .collect();
    scored.sort_by(|a, b| {
        b.platform_matched
            .cmp(&a.platform_matched)
            .then_with(|| b.total_score.cmp(&a.total_score))
            .then_with(|| b.title_score.cmp(&a.title_score))
            .then_with(|| {
                let ra = a.game.critic_rating.or(a.game.user_rating).unwrap_or(0.0);
                let rb = b.game.critic_rating.or(b.game.user_rating).unwrap_or(0.0);
                rb.total_cmp(&ra)
            })
            .then_with(|| a.game.name.len().cmp(&b.game.name.len()))
    });
    // Deduplicate by GameKey
    let mut seen = HashSet::new();
    scored.retain(|c| seen.insert(c.game.key()));
    scored
}

/// Strictly assesses whether a ROM has a unique, platform-verified match or needs user advice
/// (duplicate titles on the same platform, wrong platform, or fuzzy title match).
pub fn assess_rom_candidates(rom: &LocalRom, candidates: &[Game]) -> MatchAssessment {
    let mut ranked = rank_candidates_for_rom(rom, candidates);
    ranked.truncate(6);
    let Some(top) = ranked.first().cloned() else {
        return MatchAssessment::None;
    };

    let expects_platform = !igdb_platforms_for_system(&rom.system).is_empty();

    // 1. Platform mismatch: never auto-accept a game from the wrong console/handheld!
    if expects_platform && !top.platform_matched {
        return MatchAssessment::NeedsReview {
            reason: format!("Platform mismatch (not {})", rom.system_label),
            candidates: ranked,
        };
    }

    // 2. Duplicate / ambiguous check: if another candidate on the same platform is close or also
    //    a strong title match, ask the user instead of guessing!
    if let Some(second) = ranked.get(1) {
        let both_match_platform =
            !expects_platform || (top.platform_matched && second.platform_matched);
        let duplicate_close = both_match_platform
            && (second.title_score >= 88
                || (top.total_score - second.total_score) < 12
                || (top.title_score - second.title_score) < 10);
        if duplicate_close {
            let dup_count = ranked
                .iter()
                .filter(|c| {
                    (!expects_platform || c.platform_matched)
                        && (c.title_score >= 82 || top.total_score - c.total_score < 14)
                })
                .count()
                .max(2);
            return MatchAssessment::NeedsReview {
                reason: format!("{dup_count} similar {} matches", rom.system_label),
                candidates: ranked,
            };
        }
    }

    // 3. Fuzzy title check: only auto-accept high-confidence title matches (>= 90).
    if top.title_score < 90 {
        return MatchAssessment::NeedsReview {
            reason: format!("Fuzzy title match ({}%)", top.title_score),
            candidates: ranked,
        };
    }

    MatchAssessment::Confident(Box::new(top))
}

/// Fast inverted-index reverse match: resolves all discovered `roms` against games
/// already present in the user's Game List library (instant, zero network calls),
/// checking platform accuracy and flagging duplicates for user review.
pub fn match_roms_against_library(
    roms: &[LocalRom],
    library_games: &[&Game],
) -> HashMap<String, MatchAssessment> {
    if roms.is_empty() || library_games.is_empty() {
        return HashMap::new();
    }

    let mut norm_games: Vec<(String, Vec<String>)> = Vec::with_capacity(library_games.len());
    let mut by_exact: HashMap<String, Vec<usize>> = HashMap::new();
    let mut by_token: HashMap<String, Vec<usize>> = HashMap::new();

    for (idx, game) in library_games.iter().enumerate() {
        let g_norm = normalize_title(&game.name);
        let g_toks = tokenize(&g_norm);
        if !g_norm.is_empty() {
            by_exact.entry(g_norm.clone()).or_default().push(idx);
        }
        let mut seen = HashSet::new();
        for tok in &g_toks {
            if tok.len() >= 2 && seen.insert(tok.clone()) {
                by_token.entry(tok.clone()).or_default().push(idx);
            }
        }
        norm_games.push((g_norm, g_toks));
    }

    let mut matched: HashMap<String, MatchAssessment> = HashMap::new();
    for rom in roms {
        if rom.norm_name.is_empty() || rom.tokens.is_empty() {
            continue;
        }
        let mut candidates: HashSet<usize> = HashSet::new();
        if let Some(exact) = by_exact.get(&rom.norm_name) {
            candidates.extend(exact.iter().copied());
        }
        for tok in &rom.tokens {
            if is_stop_word(tok) && rom.tokens.len() > 1 {
                continue;
            }
            if let Some(list) = by_token.get(tok) {
                if list.len() <= 500 {
                    candidates.extend(list.iter().copied());
                }
            }
        }

        let mut cand_games: Vec<Game> = Vec::new();
        for idx in candidates {
            let (ref g_norm, ref g_toks) = norm_games[idx];
            if score_title_match(&rom.norm_name, &rom.tokens, g_norm, g_toks) >= 72 {
                cand_games.push(library_games[idx].clone());
            }
        }
        if cand_games.is_empty() {
            continue;
        }
        let assessment = assess_rom_candidates(rom, &cand_games);
        match assessment {
            // Only lock in library matches when platform matches (or duplicates on the SAME platform).
            // If library only has a different-platform edition (e.g. PS2 Baldur's Gate vs GBA ROM),
            // leave unmatched here so IGDB catalog lookup can find the exact GBA/NDS/GBC release!
            MatchAssessment::Confident(_) => {
                matched.insert(rom.dedup_key(), assessment);
            }
            MatchAssessment::NeedsReview { ref candidates, .. }
                if candidates.iter().any(|c| c.platform_matched) =>
            {
                matched.insert(rom.dedup_key(), assessment);
            }
            _ => {}
        }
    }
    matched
}

/// Writes the ROCKNIX handoff script so `GameList.sh` launches the game after SDL2 exits cleanly.
pub fn write_launch_handoff(rom: &LocalRom) -> anyhow::Result<PathBuf> {
    let path = PathBuf::from(LAUNCH_HANDOFF_PATH);
    let quoted_rom = shell_quote(&rom.path.to_string_lossy());
    let script = if rom.system == "ports" {
        format!("#!/bin/bash\n# Auto-generated by gamelist-rocknix\nexec /bin/bash {quoted_rom}\n")
    } else {
        let sys = shell_quote(&rom.system);
        let core = shell_quote(&rom.core);
        let emu = shell_quote(&rom.emulator);
        format!(
            "#!/bin/bash\n# Auto-generated by gamelist-rocknix\nexec /usr/bin/runemu.sh {quoted_rom} -P{sys} --core={core} --emulator={emu}\n"
        )
    };
    fs::write(&path, script)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o755));
    }
    Ok(path)
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn scan_rocknix_roms() -> RomIndex {
    let mut systems = load_es_systems();
    if systems.is_empty() {
        // Fallback default paths if es_systems.cfg is missing (e.g. desktop dev)
        systems = fallback_systems();
    }

    let mut roms = Vec::new();
    let mut scanned = 0usize;

    for sys in &systems {
        if !sys.path.is_dir() {
            continue;
        }
        scanned += 1;
        let ext_set: HashSet<String> = sys
            .extensions
            .iter()
            .map(|e| e.to_ascii_lowercase())
            .collect();
        scan_dir_for_system(&sys.path, sys, &ext_set, 0, &mut roms);
    }

    RomIndex::from_roms(roms, scanned)
}

fn scan_dir_for_system(
    dir: &Path,
    sys: &SystemDef,
    exts: &HashSet<String>,
    depth: usize,
    out: &mut Vec<LocalRom>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            // Skip artwork/support/PortMaster folders and keep recursion shallow & fast
            let low = name.to_ascii_lowercase();
            if depth < 1
                && sys.name != "ports"
                && !matches!(
                    low.as_str(),
                    "images"
                        | "videos"
                        | "manuals"
                        | "media"
                        | "bezels"
                        | "bios"
                        | "saves"
                        | "states"
                )
            {
                scan_dir_for_system(&path, sys, exts, depth + 1, out);
            }
            continue;
        }

        // Never offer utility launchers as playable games
        if sys.name == "ports"
            && (name.eq_ignore_ascii_case("GameList.sh")
                || name.eq_ignore_ascii_case("PortMaster.sh"))
        {
            continue;
        }

        let ext = path
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy().to_ascii_lowercase()))
            .unwrap_or_default();
        if !exts.contains(&ext) {
            continue;
        }

        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| name.clone());
        let display_name = clean_display_name(&stem);
        let norm_name = normalize_title(&stem);
        if norm_name.is_empty() {
            continue;
        }
        let tokens = tokenize(&norm_name);
        let low_stem = stem.to_ascii_lowercase();
        let is_preferred_region = low_stem.contains("(usa")
            || low_stem.contains("(world")
            || low_stem.contains("(en")
            || (!low_stem.contains("(japan") && !low_stem.contains("(j)"));

        out.push(LocalRom {
            path,
            filename: name,
            system: sys.name.clone(),
            system_label: short_system_label(&sys.name, &sys.fullname),
            display_name,
            norm_name,
            tokens,
            emulator: sys.emulator.clone(),
            core: sys.core.clone(),
            is_preferred_region,
        });
    }
}

fn load_es_systems() -> Vec<SystemDef> {
    let mut map: HashMap<String, SystemDef> = HashMap::new();
    for candidate in [
        "/usr/config/emulationstation/es_systems.cfg",
        "/etc/emulationstation/es_systems.cfg",
        "/storage/.config/emulationstation/es_systems.cfg",
    ] {
        if let Ok(xml) = fs::read_to_string(candidate) {
            for sys in parse_es_systems_xml(&xml) {
                map.insert(sys.name.clone(), sys);
            }
        }
    }
    let mut out: Vec<SystemDef> = map.into_values().collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn fallback_systems() -> Vec<SystemDef> {
    let base = std::env::var("GAMELIST_ROMS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/storage/roms"));
    let specs = [
        (
            "gba",
            "Game Boy Advance",
            &[".gba", ".zip", ".7z"][..],
            "retroarch",
            "mgba",
        ),
        (
            "snes",
            "Super Nintendo",
            &[".sfc", ".smc", ".zip", ".7z"],
            "retroarch",
            "snes9x",
        ),
        (
            "nes",
            "Nintendo",
            &[".nes", ".zip", ".7z"],
            "retroarch",
            "nestopia",
        ),
        (
            "gb",
            "Game Boy",
            &[".gb", ".zip", ".7z"],
            "retroarch",
            "gambatte",
        ),
        (
            "gbc",
            "Game Boy Color",
            &[".gbc", ".zip", ".7z"],
            "retroarch",
            "gambatte",
        ),
        (
            "nds",
            "Nintendo DS",
            &[".nds", ".zip", ".7z"],
            "retroarch",
            "melonds",
        ),
        (
            "psx",
            "PlayStation",
            &[".chd", ".pbp", ".cue", ".bin", ".iso"],
            "retroarch",
            "pcsx_rearmed",
        ),
        (
            "megadrive",
            "Mega Drive",
            &[".md", ".gen", ".bin", ".zip", ".7z"],
            "retroarch",
            "genesis_plus_gx",
        ),
        (
            "genesis",
            "Sega Genesis",
            &[".md", ".gen", ".bin", ".zip", ".7z"],
            "retroarch",
            "genesis_plus_gx",
        ),
        ("ports", "Ports", &[".sh"], "portmaster", "portmaster"),
    ];
    specs
        .into_iter()
        .map(|(name, full, exts, emu, core)| SystemDef {
            name: name.into(),
            fullname: full.into(),
            path: base.join(name),
            extensions: exts.iter().map(|s| s.to_string()).collect(),
            emulator: emu.into(),
            core: core.into(),
        })
        .collect()
}

/// Lightweight zero-dependency parser for ROCKNIX's `es_systems.cfg`.
pub fn parse_es_systems_xml(xml: &str) -> Vec<SystemDef> {
    let mut systems = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<system>") {
        let after = &rest[start + 8..];
        let Some(end) = after.find("</system>") else {
            break;
        };
        let block = &after[..end];
        rest = &after[end + 9..];

        let Some(name) = extract_tag(block, "name") else {
            continue;
        };
        let Some(path_str) = extract_tag(block, "path") else {
            continue;
        };
        let Some(ext_str) = extract_tag(block, "extension") else {
            continue;
        };
        let fullname = extract_tag(block, "fullname").unwrap_or_else(|| name.clone());
        let extensions: Vec<String> = ext_str
            .split_whitespace()
            .filter(|e| e.starts_with('.'))
            .map(|e| e.to_ascii_lowercase())
            .collect();
        if extensions.is_empty() {
            continue;
        }
        let (emulator, core) = extract_default_emulator_core(block);
        if emulator.is_empty() || core.is_empty() {
            continue;
        }
        systems.push(SystemDef {
            name,
            fullname,
            path: PathBuf::from(path_str),
            extensions,
            emulator,
            core,
        });
    }
    systems
}

fn extract_tag(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let s = block.find(&open)? + open.len();
    let e = block[s..].find(&close)? + s;
    Some(block[s..e].trim().to_string())
}

fn extract_default_emulator_core(block: &str) -> (String, String) {
    let mut first_pair: Option<(String, String)> = None;
    let mut cur = block;
    while let Some(es) = cur.find("<emulator ") {
        let after = &cur[es + 10..];
        let Some(ee) = after.find("</emulator>") else {
            break;
        };
        let emu_block = &after[..ee];
        cur = &after[ee + 11..];

        let emu_name = extract_attr(emu_block, "name").unwrap_or_default();
        if emu_name.is_empty() {
            continue;
        }
        let mut c_cur = emu_block;
        while let Some(cs) = c_cur.find("<core") {
            let c_after = &c_cur[cs..];
            // Skip `<cores>` container tag; match only `<core>` or `<core ...>`
            let next_ch = c_after.as_bytes().get(5).copied();
            if !matches!(next_ch, Some(b'>') | Some(b' ') | Some(b'\t') | Some(b'\n')) {
                c_cur = &c_after[5..];
                continue;
            }
            let Some(gt) = c_after.find('>') else { break };
            let header = &c_after[..gt];
            let body_start = gt + 1;
            let Some(ce) = c_after[body_start..].find("</core>") else {
                break;
            };
            let core_name = c_after[body_start..body_start + ce].trim().to_string();
            c_cur = &c_after[body_start + ce + 7..];
            if core_name.is_empty() {
                continue;
            }
            if first_pair.is_none() {
                first_pair = Some((emu_name.clone(), core_name.clone()));
            }
            if header.contains("default=\"true\"") {
                return (emu_name, core_name);
            }
        }
    }
    first_pair.unwrap_or_default()
}

fn extract_attr(s: &str, attr: &str) -> Option<String> {
    let pat = format!("{attr}=\"");
    let start = s.find(&pat)? + pat.len();
    let end = s[start..].find('"')? + start;
    Some(s[start..end].to_string())
}

fn short_system_label(name: &str, fullname: &str) -> String {
    match name.to_ascii_lowercase().as_str() {
        "gba" => "GBA".into(),
        "gbc" => "GBC".into(),
        "gb" => "GB".into(),
        "snes" | "sfc" => "SNES".into(),
        "nes" | "fc" => "NES".into(),
        "nds" => "NDS".into(),
        "psx" | "ps" => "PS1".into(),
        "psp" => "PSP".into(),
        "n64" => "N64".into(),
        "megadrive" | "genesis" | "md" => "GEN".into(),
        "segacd" | "mdcd" => "SCD".into(),
        "mastersystem" | "sms" => "SMS".into(),
        "gamegear" | "gg" => "GG".into(),
        "pcengine" | "pce" => "PCE".into(),
        "pcenginecd" | "pcecd" => "PCECD".into(),
        "sgfx" | "supergrafx" => "SGFX".into(),
        "saturn" => "SAT".into(),
        "dreamcast" => "DC".into(),
        "virtualboy" | "vb" => "VB".into(),
        "atari2600" => "A2600".into(),
        "atarilynx" | "lynx" => "LYNX".into(),
        "atarist" => "ST".into(),
        "amiga" => "AMIGA".into(),
        "c64" => "C64".into(),
        "zxspectrum" => "ZX".into(),
        "msx" => "MSX".into(),
        "msx2" => "MSX2".into(),
        "intellivision" => "INTV".into(),
        "amstradcpc" => "CPC".into(),
        "cps1" => "CPS1".into(),
        "cps2" => "CPS2".into(),
        "cps3" => "CPS3".into(),
        "arcade" | "mame" | "fbneo" => "ARC".into(),
        "ports" => "PORT".into(),
        "pico-8" | "pico" => "PICO-8".into(),
        "tic-80" => "TIC-80".into(),
        "wasm4" => "WASM4".into(),
        "scummvm" => "SCUMM".into(),
        "easyrpg" => "RPG".into(),
        "cavestory" => "CAVE".into(),
        "dos" | "pc" => "DOS".into(),
        "neogeo" => "NEO".into(),
        "ngpc" | "ngp" => "NGP".into(),
        "wonderswan" | "wonderswancolor" | "ws" => "WS".into(),
        _ => fullname.chars().take(6).collect::<String>().to_uppercase(),
    }
}

fn game_platform_systems(game: &Game) -> HashSet<String> {
    let mut set = HashSet::new();
    for plat in &game.platforms {
        let p = plat.to_ascii_lowercase();
        if p.contains("game boy advance") || p == "gba" {
            set.insert("gba".into());
        } else if p.contains("game boy color") || p == "gbc" {
            set.insert("gbc".into());
        } else if p.contains("game boy") || p == "gb" {
            set.insert("gb".into());
        } else if p.contains("super nintendo") || p.contains("snes") || p.contains("super famicom")
        {
            set.insert("snes".into());
            set.insert("sfc".into());
        } else if p.contains("nintendo entertainment system")
            || p == "nes"
            || p.contains("famicom")
            || p.contains("family computer")
        {
            set.insert("nes".into());
            set.insert("fc".into());
        } else if p.contains("nintendo ds") || p == "nds" {
            set.insert("nds".into());
        } else if p.contains("nintendo 64") || p == "n64" {
            set.insert("n64".into());
        } else if p.contains("playstation portable") || p == "psp" {
            set.insert("psp".into());
        } else if p == "playstation" || p.contains("ps1") || p.contains("psx") {
            set.insert("psx".into());
            set.insert("ps".into());
        } else if p.contains("sega cd") || p.contains("mega-cd") {
            set.insert("segacd".into());
            set.insert("mdcd".into());
        } else if p.contains("genesis") || p.contains("mega drive") {
            set.insert("megadrive".into());
            set.insert("genesis".into());
            set.insert("md".into());
        } else if p.contains("game gear") {
            set.insert("gamegear".into());
            set.insert("gg".into());
        } else if p.contains("master system") {
            set.insert("mastersystem".into());
            set.insert("sms".into());
        } else if p.contains("dreamcast") {
            set.insert("dreamcast".into());
        } else if p.contains("saturn") {
            set.insert("saturn".into());
        } else if p.contains("supergrafx") {
            set.insert("sgfx".into());
            set.insert("supergrafx".into());
        } else if p.contains("turbografx") || p.contains("pc engine") {
            set.insert("pcengine".into());
            set.insert("pce".into());
            set.insert("pcenginecd".into());
            set.insert("pcecd".into());
        } else if p.contains("virtual boy") {
            set.insert("virtualboy".into());
            set.insert("vb".into());
        } else if p.contains("atari 2600") {
            set.insert("atari2600".into());
        } else if p.contains("atari lynx") {
            set.insert("atarilynx".into());
            set.insert("lynx".into());
        } else if p.contains("atari st") {
            set.insert("atarist".into());
        } else if p == "amiga" || p.starts_with("amiga ") {
            set.insert("amiga".into());
        } else if p.contains("commodore c64") || p == "c64" {
            set.insert("c64".into());
        } else if p.contains("zx spectrum") {
            set.insert("zxspectrum".into());
        } else if p == "msx2" {
            set.insert("msx2".into());
        } else if p == "msx" {
            set.insert("msx".into());
            set.insert("msx2".into());
        } else if p.contains("intellivision") {
            set.insert("intellivision".into());
        } else if p.contains("amstrad cpc") {
            set.insert("amstradcpc".into());
        } else if p.contains("neo geo pocket color") {
            set.insert("ngpc".into());
        } else if p.contains("neo geo pocket") {
            set.insert("ngp".into());
        } else if p.contains("wonderswan color") {
            set.insert("wonderswancolor".into());
        } else if p.contains("wonderswan") {
            set.insert("wonderswan".into());
            set.insert("ws".into());
        } else if p.contains("arcade") || p.contains("neo geo") {
            set.insert("arcade".into());
            set.insert("fbneo".into());
            set.insert("mame".into());
            set.insert("neogeo".into());
            set.insert("cps1".into());
            set.insert("cps2".into());
            set.insert("cps3".into());
        } else if p.contains("pico-8") {
            set.insert("pico-8".into());
            set.insert("pico".into());
        } else if p == "dos" {
            set.insert("dos".into());
            set.insert("pc".into());
            set.insert("scummvm".into());
        } else if p.contains("pc")
            || p.contains("linux")
            || p.contains("portmaster")
            || p.contains("switch")
        {
            set.insert("ports".into());
            set.insert("pc".into());
            set.insert("scummvm".into());
        }
    }
    set
}

fn clean_display_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    for ch in raw.chars() {
        match ch {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            _ if paren_depth == 0 && bracket_depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let mut trimmed = out.trim().replace('_', " ");
    // Convert scene-style dot-separated names (e.g. "Bishi.Bashi.Special.1") when no spaces exist
    if !trimmed.contains(' ') && trimmed.matches('.').count() >= 2 {
        trimmed = trimmed.replace('.', " ");
    }
    // Strip trailing version tags outside parens (e.g. "Bangai-O v1.001", "Game v1.2")
    let trimmed = strip_trailing_version_tag(&trimmed);
    if let Some(prefix) = trimmed.strip_suffix(", The") {
        return format!("The {}", prefix.trim());
    }
    if let Some(prefix) = trimmed.strip_suffix(", A") {
        return format!("A {}", prefix.trim());
    }
    trimmed
}

fn strip_trailing_version_tag(s: &str) -> String {
    let mut parts: Vec<&str> = s.split_whitespace().collect();
    while let Some(&last) = parts.last() {
        let low = last.to_ascii_lowercase();
        let is_ver = low.starts_with('v')
            && low.len() >= 2
            && low[1..].chars().next().is_some_and(|c| c.is_ascii_digit())
            && low[1..].chars().all(|c| c.is_ascii_digit() || c == '.');
        if is_ver && parts.len() > 1 {
            parts.pop();
        } else {
            break;
        }
    }
    parts.join(" ")
}

pub fn normalize_title(raw: &str) -> String {
    let cleaned = clean_display_name(raw);
    let mut lower = String::with_capacity(cleaned.len());
    for ch in cleaned.chars() {
        let c = match ch {
            'é' | 'è' | 'ê' | 'ë' | 'É' => 'e',
            'á' | 'à' | 'â' | 'ä' | 'Á' => 'a',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            '&' => {
                lower.push_str(" and ");
                continue;
            }
            '\'' | '’' | '`' => continue,
            _ if ch.is_ascii_alphanumeric() => ch.to_ascii_lowercase(),
            _ => ' ',
        };
        lower.push(c);
    }

    let mut words: Vec<String> = Vec::new();
    for (i, w) in lower.split_whitespace().enumerate() {
        // Drop leading article "the" / "a"
        if i == 0 && matches!(w, "the" | "a" | "an") {
            continue;
        }
        let norm_word = match w {
            "ii" => "2",
            "iii" => "3",
            "iv" => "4",
            "vi" => "6",
            "vii" => "7",
            "viii" => "8",
            "ix" => "9",
            "dx" => "dx",
            other => other,
        };
        words.push(norm_word.to_string());
    }
    words.join(" ")
}

fn tokenize(norm: &str) -> Vec<String> {
    norm.split_whitespace().map(|s| s.to_string()).collect()
}

fn is_stop_word(w: &str) -> bool {
    matches!(w, "of" | "the" | "and" | "in" | "to" | "a" | "for" | "on")
}

fn score_title_match(q_norm: &str, q_toks: &[String], r_norm: &str, r_toks: &[String]) -> i32 {
    if q_norm == r_norm {
        return 100;
    }

    let q_set: HashSet<&str> = q_toks.iter().map(|s| s.as_str()).collect();
    let r_set: HashSet<&str> = r_toks.iter().map(|s| s.as_str()).collect();
    let shared = q_set.intersection(&r_set).count();
    if shared == 0 {
        return 0;
    }

    // Sequel-number guard MUST run BEFORE prefix/substring matching so "Lumines" never
    // falsely matches "Lumines II" and "Advance Wars" never matches "Advance Wars 2"!
    let q_nums: HashSet<&str> = q_set
        .iter()
        .copied()
        .filter(|t| t.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let r_nums: HashSet<&str> = r_set
        .iter()
        .copied()
        .filter(|t| t.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let num_mismatch = q_nums != r_nums;

    // Check high-ratio prefix/substring containment only when numbers match and the
    // shorter string covers most of the longer title (so "Advance Wars" doesn't match
    // "Advance Wars Days of Ruin" at 85%).
    if !num_mismatch && q_norm.len() >= 5 && r_norm.len() >= 5 {
        let ratio =
            (q_norm.len().min(r_norm.len()) as f32) / (q_norm.len().max(r_norm.len()) as f32);
        if ratio >= 0.72 {
            if r_norm.starts_with(q_norm) || q_norm.starts_with(r_norm) {
                return (74.0 + ratio * 22.0) as i32;
            }
            if r_norm.contains(q_norm) || q_norm.contains(r_norm) {
                return (64.0 + ratio * 24.0) as i32;
            }
        }
    }

    let dice = (2.0 * shared as f32) / ((q_set.len() + r_set.len()) as f32);
    let mut score = (dice * 92.0) as i32;
    if num_mismatch {
        score -= 24;
    }
    score.max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_region_tags_and_articles() {
        assert_eq!(
            normalize_title("Advance Wars (USA) (No Glitch Patch)"),
            "advance wars"
        );
        assert_eq!(
            normalize_title("Adventures of Batman & Robin, The (USA)"),
            "adventures of batman and robin"
        );
        assert_eq!(normalize_title("Final Fantasy VI"), "final fantasy 6");
        assert_eq!(normalize_title("Pokémon Emerald"), "pokemon emerald");
        assert_eq!(normalize_title("Bangai-O v1.001"), "bangai o");
        assert_eq!(
            normalize_title("Bishi.Bashi.Special.1"),
            "bishi bashi special 1"
        );
    }

    #[test]
    fn prevents_sequel_and_subtitle_false_matches() {
        let lum_q = normalize_title("Lumines");
        let lum2 = normalize_title("Lumines II (USA)");
        assert!(score_title_match(&lum_q, &tokenize(&lum_q), &lum2, &tokenize(&lum2)) < 58);

        let aw = normalize_title("Advance Wars");
        let aw_dor = normalize_title("Advance Wars - Days of Ruin (USA)");
        assert!(score_title_match(&aw, &tokenize(&aw), &aw_dor, &tokenize(&aw_dor)) < 64);
    }

    #[test]
    fn parses_es_systems_and_matches_roms() {
        let xml = r#"
        <systemList>
          <system>
            <name>gba</name>
            <fullname>Game Boy Advance</fullname>
            <path>/storage/roms/gba</path>
            <extension>.gba .zip</extension>
            <emulators>
              <emulator name="retroarch">
                <cores>
                  <core default="true">mgba</core>
                  <core>gpsp</core>
                </cores>
              </emulator>
            </emulators>
          </system>
        </systemList>
        "#;
        let parsed = parse_es_systems_xml(xml);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "gba");
        assert_eq!(parsed[0].emulator, "retroarch");
        assert_eq!(parsed[0].core, "mgba");

        let rom = LocalRom {
            path: PathBuf::from("/storage/roms/gba/Advance Wars (USA) (No Glitch Patch).gba"),
            filename: "Advance Wars (USA) (No Glitch Patch).gba".into(),
            system: "gba".into(),
            system_label: "GBA".into(),
            display_name: "Advance Wars".into(),
            norm_name: normalize_title("Advance Wars (USA) (No Glitch Patch)"),
            tokens: tokenize(&normalize_title("Advance Wars (USA) (No Glitch Patch)")),
            emulator: "retroarch".into(),
            core: "mgba".into(),
            is_preferred_region: true,
        };
        let index = RomIndex::from_roms(vec![rom], 1);
        let game = Game {
            name: "Advance Wars".into(),
            platforms: vec!["Game Boy Advance".into()],
            ..Default::default()
        };
        let matches = index.find_matches(&game, 5);
        assert_eq!(matches.len(), 1);
        assert!(matches[0].score >= 100);
    }

    #[test]
    fn deduplicates_multi_region_and_reverse_matches_library() {
        let mk = |path: &str, sys: &str, label: &str, stem: &str, pref: bool| LocalRom {
            path: PathBuf::from(path),
            filename: format!("{stem}.gba"),
            system: sys.into(),
            system_label: label.into(),
            display_name: clean_display_name(stem),
            norm_name: normalize_title(stem),
            tokens: tokenize(&normalize_title(stem)),
            emulator: "retroarch".into(),
            core: "mgba".into(),
            is_preferred_region: pref,
        };
        let index = RomIndex::from_roms(
            vec![
                mk(
                    "/roms/gba/Advance Wars (Japan).gba",
                    "gba",
                    "GBA",
                    "Advance Wars (Japan)",
                    false,
                ),
                mk(
                    "/roms/gba/Advance Wars (USA).gba",
                    "gba",
                    "GBA",
                    "Advance Wars (USA)",
                    true,
                ),
                mk(
                    "/roms/snes/Chrono Trigger (USA).sfc",
                    "snes",
                    "SNES",
                    "Chrono Trigger (USA)",
                    true,
                ),
            ],
            2,
        );
        let unique = index.unique_roms();
        assert_eq!(unique.len(), 2);
        assert_eq!(unique[0].filename, "Advance Wars (USA).gba");

        let buckets = index.system_buckets();
        assert_eq!(buckets.len(), 2);

        let g1 = Game {
            id: 101,
            source: "igdb".into(),
            name: "Advance Wars".into(),
            platforms: vec!["Game Boy Advance".into()],
            ..Default::default()
        };
        let g2 = Game {
            id: 102,
            source: "igdb".into(),
            name: "Chrono Trigger".into(),
            platforms: vec!["Super Nintendo Entertainment System".into()],
            ..Default::default()
        };
        let matched = match_roms_against_library(&unique, &[&g1, &g2]);
        assert_eq!(matched.len(), 2);
        match matched.get("gba:advance wars").unwrap() {
            MatchAssessment::Confident(c) => {
                assert_eq!(c.game.id, 101);
                assert!(c.platform_matched);
            }
            other => panic!("expected confident GBA match, got {other:?}"),
        }
        match matched.get("snes:chrono trigger").unwrap() {
            MatchAssessment::Confident(c) => {
                assert_eq!(c.game.id, 102);
                assert!(c.platform_matched);
            }
            other => panic!("expected confident SNES match, got {other:?}"),
        }
        assert_eq!(
            igdb_platforms_for_system("gba"),
            vec!["Game Boy Advance".to_string()]
        );
    }

    #[test]
    fn guards_platform_mismatch_and_flags_duplicate_titles_for_review() {
        let snes_rom = LocalRom {
            path: PathBuf::from("/roms/snes/Aladdin (USA).sfc"),
            filename: "Aladdin (USA).sfc".into(),
            system: "snes".into(),
            system_label: "SNES".into(),
            display_name: "Aladdin".into(),
            norm_name: normalize_title("Aladdin (USA)"),
            tokens: tokenize(&normalize_title("Aladdin (USA)")),
            emulator: "retroarch".into(),
            core: "snes9x".into(),
            is_preferred_region: true,
        };

        let genesis_only = Game {
            id: 201,
            source: "igdb".into(),
            name: "Disney's Aladdin".into(),
            platforms: vec!["Sega Mega Drive/Genesis".into()],
            ..Default::default()
        };
        let aladdin_genesis = Game {
            id: 202,
            source: "igdb".into(),
            name: "Aladdin".into(),
            platforms: vec!["Sega Mega Drive/Genesis".into()],
            ..Default::default()
        };
        let aladdin_snes = Game {
            id: 203,
            source: "igdb".into(),
            name: "Aladdin".into(),
            platforms: vec!["Super Nintendo Entertainment System".into()],
            ..Default::default()
        };
        let aladdin_snes_dup = Game {
            id: 204,
            source: "igdb".into(),
            name: "Aladdin".into(),
            platforms: vec!["Super Nintendo Entertainment System".into()],
            ..Default::default()
        };

        // Wrong platform alone -> NeedsReview, NEVER auto-matched!
        match assess_rom_candidates(&snes_rom, std::slice::from_ref(&aladdin_genesis)) {
            MatchAssessment::NeedsReview { reason, candidates } => {
                assert!(reason.contains("Platform"));
                assert!(!candidates[0].platform_matched);
            }
            other => panic!("expected platform mismatch review, got {other:?}"),
        }

        // SNES + Genesis versions exist -> platform check picks SNES cleanly as Confident!
        match assess_rom_candidates(
            &snes_rom,
            &[aladdin_genesis, aladdin_snes.clone(), genesis_only],
        ) {
            MatchAssessment::Confident(c) => {
                assert_eq!(c.game.id, 203);
                assert!(c.platform_matched);
            }
            other => panic!("expected confident SNES disambiguation, got {other:?}"),
        }

        // Two distinct games with same title on the SAME platform -> NeedsReview (ask user!)
        match assess_rom_candidates(&snes_rom, &[aladdin_snes, aladdin_snes_dup]) {
            MatchAssessment::NeedsReview { reason, candidates } => {
                assert!(reason.contains("similar"));
                assert_eq!(candidates.len(), 2);
            }
            other => panic!("expected duplicate review prompt, got {other:?}"),
        }
    }
}
