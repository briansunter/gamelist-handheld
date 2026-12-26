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
            let mut score =
                score_title_match(&query_norm, &query_tokens, &rom.norm_name, &rom.tokens);
            if score < 58 {
                continue;
            }
            if target_systems.contains(&rom.system) {
                score += 14;
            }
            if rom.is_preferred_region {
                score += 3;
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

        // Never offer GameList.sh itself as a launchable game
        if sys.name == "ports" && name.eq_ignore_ascii_case("GameList.sh") {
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
        "saturn" => "SAT".into(),
        "dreamcast" => "DC".into(),
        "arcade" | "mame" | "fbneo" => "ARC".into(),
        "ports" => "PORT".into(),
        "pico-8" | "pico" => "PICO-8".into(),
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
        } else if p.contains("nintendo entertainment system") || p == "nes" || p.contains("famicom")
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
        } else if p.contains("turbografx") || p.contains("pc engine") {
            set.insert("pcengine".into());
            set.insert("pce".into());
        } else if p.contains("arcade") || p.contains("neo geo") {
            set.insert("arcade".into());
            set.insert("fbneo".into());
            set.insert("mame".into());
            set.insert("neogeo".into());
        } else if p.contains("pc")
            || p.contains("linux")
            || p.contains("portmaster")
            || p.contains("switch")
        {
            set.insert("ports".into());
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
    let trimmed = out.trim().replace('_', " ");
    if let Some(prefix) = trimmed.strip_suffix(", The") {
        return format!("The {}", prefix.trim());
    }
    if let Some(prefix) = trimmed.strip_suffix(", A") {
        return format!("A {}", prefix.trim());
    }
    trimmed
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
    // Check substring / prefix containment on meaningful titles
    if q_norm.len() >= 5 && r_norm.len() >= 5 {
        if r_norm.starts_with(q_norm) || q_norm.starts_with(r_norm) {
            let ratio =
                (q_norm.len().min(r_norm.len()) as f32) / (q_norm.len().max(r_norm.len()) as f32);
            return (74.0 + ratio * 22.0) as i32;
        }
        if r_norm.contains(q_norm) || q_norm.contains(r_norm) {
            let ratio =
                (q_norm.len().min(r_norm.len()) as f32) / (q_norm.len().max(r_norm.len()) as f32);
            return (64.0 + ratio * 24.0) as i32;
        }
    }

    // Token Dice similarity with strict sequel-number guard (so "Advance Wars" doesn't falsely match "Advance Wars 2" at 95%)
    let q_set: HashSet<&str> = q_toks.iter().map(|s| s.as_str()).collect();
    let r_set: HashSet<&str> = r_toks.iter().map(|s| s.as_str()).collect();
    let shared = q_set.intersection(&r_set).count();
    if shared == 0 {
        return 0;
    }

    // Penalize conflicting numbers (e.g. "2" vs "3" or "2" vs none)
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

    let dice = (2.0 * shared as f32) / ((q_set.len() + r_set.len()) as f32);
    let mut score = (dice * 92.0) as i32;
    if q_nums != r_nums {
        score -= 18;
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
}
