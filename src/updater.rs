use anyhow::{anyhow, Context, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const UPDATE_REPO: &str = "briansunter/gamelist-handheld";
pub const ROCKNIX_ASSET_NAME: &str = "gamelist-handheld-rocknix-aarch64.zip";
pub const CHECKSUMS_ASSET_NAME: &str = "SHA256SUMS.txt";
const UPDATE_WORK_DIR: &str = "/tmp/gamelist_update";

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag: String,
    pub notes: String,
    pub asset_url: String,
    pub asset_name: String,
    pub asset_size: u64,
    pub checksums_url: Option<String>,
}

impl ReleaseInfo {
    pub fn size_mb(&self) -> f64 {
        self.asset_size as f64 / (1024.0 * 1024.0)
    }
}

/// Returns true if this binary is running on a ROCKNIX-compatible `aarch64` Linux target
/// where replacing the binary with the GitHub release asset is valid.
pub fn supports_in_app_install() -> bool {
    cfg!(all(target_os = "linux", target_arch = "aarch64"))
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

pub fn parse_sha256sums(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name == filename && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Checks ELF magic and `EM_AARCH64` (`183` / `0x00b7`) header on a staged binary.
pub fn validate_aarch64_elf(bytes: &[u8]) -> Result<()> {
    if bytes.len() < 20 {
        return Err(anyhow!("Binary too small to be a valid ELF executable"));
    }
    if &bytes[0..4] != b"\x7fELF" {
        return Err(anyhow!("Downloaded binary is not an ELF executable"));
    }
    // ELF64 little-endian: EI_CLASS=2 (64-bit), EI_DATA=1 (little-endian), e_machine at 18..20 = 183 (EM_AARCH64)
    if bytes[4] != 2 || bytes[5] != 1 {
        return Err(anyhow!("Downloaded binary is not 64-bit little-endian ELF"));
    }
    let e_machine = u16::from_le_bytes([bytes[18], bytes[19]]);
    if e_machine != 183 {
        return Err(anyhow!(
            "Unexpected ELF architecture (e_machine={e_machine}, expected 183/aarch64)"
        ));
    }
    Ok(())
}

fn github_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(45))
        .user_agent(&format!("gamelist-rocknix/{CURRENT_VERSION}"))
        .build()
}

/// Checks GitHub Releases for a newer release than `CURRENT_VERSION`.
/// Returns `Ok(Some(info))` if a newer release with a ROCKNIX aarch64 asset exists,
/// or `Ok(None)` if already up to date.
pub fn check_latest_release(repo: &str) -> Result<Option<ReleaseInfo>> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let agent = github_agent();
    let resp = agent
        .get(&url)
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(|e| anyhow!("GitHub release check failed: {e}"))?;
    let val: Value = resp
        .into_json()
        .context("parsing GitHub latest release JSON")?;

    let tag = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("Release JSON missing tag_name"))?
        .to_string();

    if !is_newer_version(&tag, CURRENT_VERSION) {
        return Ok(None);
    }

    let assets = val
        .get("assets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("Release {tag} has no assets yet"))?;

    let mut asset_url = None;
    let mut asset_name = None;
    let mut asset_size = 0u64;
    let mut checksums_url = None;

    for a in assets {
        let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let dl = a
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if dl.is_empty() {
            continue;
        }
        if name == ROCKNIX_ASSET_NAME
            || (asset_url.is_none() && name.contains("rocknix-aarch64") && name.ends_with(".zip"))
        {
            asset_url = Some(dl.to_string());
            asset_name = Some(name.to_string());
            asset_size = a.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
        } else if name == CHECKSUMS_ASSET_NAME {
            checksums_url = Some(dl.to_string());
        }
    }

    let asset_url =
        asset_url.ok_or_else(|| anyhow!("Release {tag} is missing {ROCKNIX_ASSET_NAME}"))?;
    let asset_name = asset_name.unwrap_or_else(|| ROCKNIX_ASSET_NAME.to_string());
    let notes = val
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    Ok(Some(ReleaseInfo {
        tag,
        notes,
        asset_url,
        asset_name,
        asset_size,
        checksums_url,
    }))
}

/// Resolves the directory containing the currently running `gamelist-rocknix` binary.
pub fn current_app_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("locating current executable")?;
    let dir = exe
        .parent()
        .ok_or_else(|| anyhow!("Cannot determine executable parent directory"))?;
    Ok(dir.to_path_buf())
}

/// Downloads the release archive, verifies its SHA-256 checksum against `SHA256SUMS.txt`,
/// extracts & validates the `aarch64` ELF binary, and writes the ROCKNIX launcher handoff
/// script (`/tmp/gamelist_launch.sh`) so `GameList.sh` swaps the binary cleanly after SDL2
/// exits and immediately restarts into the updated version (preserving `config.toml` & `cache/`).
pub fn download_and_stage_update<F>(
    release: &ReleaseInfo,
    app_dir: &Path,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, u64),
{
    let work_dir = PathBuf::from(UPDATE_WORK_DIR);
    let stage_dir = work_dir.join("stage");
    let _ = fs::remove_dir_all(&work_dir);
    fs::create_dir_all(&stage_dir).context("creating update staging directory")?;

    let agent = github_agent();
    let zip_path = work_dir.join(&release.asset_name);

    // 1. Stream download + SHA-256 hash
    let resp = agent
        .get(&release.asset_url)
        .call()
        .map_err(|e| anyhow!("Failed downloading {}: {e}", release.asset_name))?;
    let total_bytes = resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(release.asset_size);

    let mut reader = resp.into_reader();
    let mut file = File::create(&zip_path).context("creating temp zip file")?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    let mut downloaded = 0u64;
    let mut last_report = 0u64;

    loop {
        let n = reader.read(&mut buf).context("reading release archive")?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).context("writing temp zip file")?;
        hasher.update(&buf[..n]);
        downloaded += n as u64;
        if downloaded.saturating_sub(last_report) >= 64 * 1024 || downloaded == total_bytes {
            on_progress(downloaded, total_bytes);
            last_report = downloaded;
        }
    }
    file.flush()?;
    drop(file);

    let actual_sha = hex::encode(hasher.finalize());

    // 2. Verify SHA-256 checksum when SHA256SUMS.txt is published
    if let Some(ref sums_url) = release.checksums_url {
        let sums_resp = agent
            .get(sums_url)
            .call()
            .map_err(|e| anyhow!("Failed downloading SHA256SUMS.txt: {e}"))?;
        let sums_text = sums_resp.into_string().context("reading SHA256SUMS.txt")?;
        let expected = parse_sha256sums(&sums_text, &release.asset_name)
            .ok_or_else(|| anyhow!("SHA256SUMS.txt missing entry for {}", release.asset_name))?;
        if actual_sha != expected {
            let _ = fs::remove_dir_all(&work_dir);
            return Err(anyhow!(
                "SHA-256 mismatch! Download may be corrupted (got {}, expected {})",
                &actual_sha[..12],
                &expected[..12]
            ));
        }
    }

    // 3. Extract zip into staging folder
    let status = Command::new("unzip")
        .arg("-oq")
        .arg(&zip_path)
        .arg("-d")
        .arg(&stage_dir)
        .status()
        .context("running unzip to extract update archive")?;
    if !status.success() {
        let _ = fs::remove_dir_all(&work_dir);
        return Err(anyhow!(
            "Failed to extract update archive (unzip exit {status})"
        ));
    }

    // 4. Verify extracted binary is a valid aarch64 Linux ELF executable
    let staged_bin = stage_dir.join("gamelist").join("gamelist-rocknix");
    let meta = fs::metadata(&staged_bin).with_context(|| {
        format!(
            "missing gamelist/gamelist-rocknix in {}",
            release.asset_name
        )
    })?;
    if meta.len() < 500_000 {
        let _ = fs::remove_dir_all(&work_dir);
        return Err(anyhow!(
            "Extracted binary is unexpectedly small ({} bytes)",
            meta.len()
        ));
    }
    let mut header = [0u8; 64];
    {
        let mut f = File::open(&staged_bin)?;
        f.read_exact(&mut header)?;
    }
    validate_aarch64_elf(&header)?;

    // 5. Write atomic handoff script to `/tmp/gamelist_launch.sh`
    //    `GameList.sh` runs this AFTER `gamelist-rocknix` exits, then loops and launches the new binary!
    let handoff_path = PathBuf::from(crate::roms::LAUNCH_HANDOFF_PATH);
    let ports_dir = app_dir.parent().unwrap_or(app_dir);
    let q_stage = shell_quote(&stage_dir.to_string_lossy());
    let q_app = shell_quote(&app_dir.to_string_lossy());
    let q_ports = shell_quote(&ports_dir.to_string_lossy());
    let q_work = shell_quote(&work_dir.to_string_lossy());

    let script = format!(
        "#!/bin/bash\n\
         # Auto-update handoff generated by gamelist-rocknix ({tag})\n\
         set -e\n\
         STAGE={q_stage}\n\
         APP_DIR={q_app}\n\
         PORTS_DIR={q_ports}\n\
         cp \"$STAGE/gamelist/gamelist-rocknix\" \"$APP_DIR/gamelist-rocknix.new\"\n\
         chmod +x \"$APP_DIR/gamelist-rocknix.new\" || true\n\
         mv -f \"$APP_DIR/gamelist-rocknix.new\" \"$APP_DIR/gamelist-rocknix\"\n\
         for f in config.example.toml README.md LICENSE; do\n\
           if [ -f \"$STAGE/gamelist/$f\" ]; then\n\
             cp \"$STAGE/gamelist/$f\" \"$APP_DIR/$f\"\n\
           fi\n\
         done\n\
         if [ -f \"$STAGE/GameList.sh\" ] && [ -d \"$PORTS_DIR\" ]; then\n\
           cp \"$STAGE/GameList.sh\" \"$PORTS_DIR/GameList.sh.new\"\n\
           chmod +x \"$PORTS_DIR/GameList.sh.new\" || true\n\
           mv -f \"$PORTS_DIR/GameList.sh.new\" \"$PORTS_DIR/GameList.sh\"\n\
         fi\n\
         sync || true\n\
         rm -rf {q_work}\n\
         echo \"[GameList] Updated cleanly to {tag}\"\n",
        tag = release.tag
    );

    fs::write(&handoff_path, script).context("writing update handoff script")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&handoff_path, fs::Permissions::from_mode(0o755));
    }

    Ok(handoff_path)
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_compares_semver() {
        assert_eq!(parse_semver("v0.3.0"), Some((0, 3, 0)));
        assert_eq!(parse_semver("1.12.4-rc1"), Some((1, 12, 4)));
        assert!(is_newer_version("v0.4.0", "0.3.0"));
        assert!(is_newer_version("v1.0.0", "0.9.9"));
        assert!(!is_newer_version("v0.3.0", "0.3.0"));
        assert!(!is_newer_version("v0.2.9", "0.3.0"));
    }

    #[test]
    fn parses_sha256sums_correctly() {
        let sample = "e0a6bae06d94a7529452954c0123456789abcdef0123456789abcdef01234567  gamelist-handheld-rocknix-aarch64.zip\n";
        assert_eq!(
            parse_sha256sums(sample, ROCKNIX_ASSET_NAME).as_deref(),
            Some("e0a6bae06d94a7529452954c0123456789abcdef0123456789abcdef01234567")
        );
        assert_eq!(parse_sha256sums(sample, "other.zip"), None);
    }

    #[test]
    fn validates_aarch64_elf_header() {
        let mut good = [0u8; 64];
        good[0..4].copy_from_slice(b"\x7fELF");
        good[4] = 2; // ELF64
        good[5] = 1; // little-endian
        good[18..20].copy_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
        assert!(validate_aarch64_elf(&good).is_ok());

        let mut x86 = good;
        x86[18..20].copy_from_slice(&62u16.to_le_bytes()); // EM_X86_64
        assert!(validate_aarch64_elf(&x86).is_err());

        assert!(validate_aarch64_elf(b"not an elf binary at all").is_err());
    }
}
