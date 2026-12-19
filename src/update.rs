//! Self-update from GitHub releases. The app asks once per start for the latest
//! release; only when the player clicks "Update" does it download `craftbench.exe`
//! and its minisign signature into memory. Only bytes whose signature checks out
//! against the embedded key and names that exact release are written to disk, to a
//! fresh file that is then swapped in.

use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Duration;

/// minisign public key the release exe is signed with.
pub const PUBLIC_KEY: &str = "RWTPhRjhMJc68ioD6MXTuYiQPgmnwGAzG1OWjN8Cr9smm7hqQy2afXz/";
const LATEST: &str = "https://api.github.com/repos/nullhex-io/craftbench/releases/latest";
/// Larger downloads are refused.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// The newest release: its tag ("v1.5.1") and the two asset URLs.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub tag: String,
    pub exe_url: String,
    pub sig_url: String,
}

/// "v1.5.1" or "1.5.1" -> (1, 5, 1); anything else (pre-release tags too) -> None.
fn version(s: &str) -> Option<(u64, u64, u64)> {
    let mut p = s.strip_prefix('v').unwrap_or(s).split('.').map(|x| x.parse::<u64>().ok());
    let v = (p.next()??, p.next()??, p.next()??);
    p.next().is_none().then_some(v)
}

/// Is release tag `tag` ("vX.Y.Z") newer than this build's `current` ("X.Y.Z")?
pub fn newer(tag: &str, current: &str) -> bool {
    tag.starts_with('v') && matches!((version(tag), version(current)), (Some(t), Some(c)) if t > c)
}

/// The release from GitHub's releases/latest reply; both assets must be attached.
pub fn parse_latest(body: &str) -> Result<Release, String> {
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        browser_download_url: String,
    }
    #[derive(Deserialize)]
    struct Latest {
        tag_name: String,
        assets: Vec<Asset>,
    }
    let l: Latest = serde_json::from_str(body).map_err(|e| format!("unexpected GitHub reply: {e}"))?;
    let url = |n: &str| l.assets.iter().find(|a| a.name == n).map(|a| a.browser_download_url.clone()).ok_or(format!("{} has no {n}", l.tag_name));
    Ok(Release { exe_url: url("craftbench.exe")?, sig_url: url("craftbench.exe.minisig")?, tag: l.tag_name.clone() })
}

/// Check `exe` against the minisign signature `sig` and `key`. The signature's trusted
/// comment must be exactly "craftbench <tag>", so an older signed exe cannot be passed
/// off as this release.
pub fn verify(key: &str, exe: &[u8], sig: &str, tag: &str) -> Result<(), String> {
    let pk = PublicKey::from_base64(key).map_err(|e| format!("bad public key: {e}"))?;
    let s = Signature::decode(sig).map_err(|e| format!("bad signature file: {e}"))?;
    pk.verify(exe, &s, false).map_err(|e| format!("the signature does not match: {e}"))?;
    // Compared only now: verify() has authenticated the trusted comment (global signature).
    let want = format!("craftbench {tag}");
    if s.trusted_comment() != want {
        return Err(format!("the signature is for \"{}\", not \"{want}\"", s.trusted_comment()));
    }
    Ok(())
}

/// Ask GitHub for the latest release.
pub fn latest(agent: &ureq::Agent) -> Result<Release, String> {
    let body = agent.get(LATEST).call().map_err(|e| e.to_string())?.into_string().map_err(|e| e.to_string())?;
    parse_latest(&body)
}

/// Download the release into memory and verify it; only then write the verified bytes
/// to a new, uniquely named file in %APPDATA%\craftbench\update\ and return its path.
pub fn download(agent: &ureq::Agent, r: &Release) -> Result<PathBuf, String> {
    let exe = fetch(agent, &r.exe_url)?;
    let sig = fetch(agent, &r.sig_url)?;
    verify(PUBLIC_KEY, &exe, &String::from_utf8_lossy(&sig), &r.tag)?;
    let dir = dirs::config_dir().ok_or("no %APPDATA% folder")?.join("craftbench").join("update");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tag: String = r.tag.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.').collect();
    let random = std::collections::hash_map::RandomState::new().build_hasher().finish();
    let path = dir.join(format!("craftbench-{tag}-{}-{random:016x}.exe", std::process::id()));
    // create_new: never reuse or follow a file that is already there.
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
    if let Err(e) = f.write_all(&exe).and_then(|_| f.sync_all()) {
        drop(f);
        discard(&path);
        return Err(e.to_string());
    }
    Ok(path)
}

/// Delete a verified exe written by `download`.
pub fn discard(exe_path: &std::path::Path) {
    let _ = std::fs::remove_file(exe_path);
}

/// One asset (redirects followed), refused above 64 MB.
fn fetch(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    let resp = agent.get(url).timeout(Duration::from_secs(600)).call().map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    resp.into_reader().take(MAX_BYTES + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    if buf.len() as u64 > MAX_BYTES {
        return Err("the download is larger than 64 MB".into());
    }
    Ok(buf)
}

/// A file `self_replace` leaves beside the exe: the old exe renamed away, or the helper that deletes it.
pub fn is_update_leftover(name: &str) -> bool {
    name.starts_with(".craftbench.") && (name.ends_with(".__relocated__.exe") || name.ends_with(".__selfdelete__.exe"))
}

/// Best-effort delete of earlier updates' leftovers in the exe's folder. A file still in use stays until next time.
#[cfg(windows)]
pub fn sweep_leftovers() {
    let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        if e.file_name().to_str().is_some_and(is_update_leftover) && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Swap the running exe for the verified `new_exe`, call `before_start` (which frees
/// F6 for the new instance), start the new exe, and exit. Returns only on failure.
#[cfg(windows)]
pub fn install(new_exe: &std::path::Path, before_start: &mut dyn FnMut()) -> String {
    // The path before the swap: afterwards it holds the new exe.
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => return format!("could not find the running exe: {e}"),
    };
    if let Err(e) = self_replace::self_replace(new_exe) {
        discard(new_exe);
        return format!("could not install the update: {e}");
    }
    discard(new_exe);
    before_start();
    match std::process::Command::new(exe).arg("--after-update").spawn() {
        Ok(_) => std::process::exit(0),
        Err(e) => format!("installed, but could not start it ({e}): restart Craftbench"),
    }
}

#[cfg(not(windows))]
pub fn install(new_exe: &std::path::Path, _before_start: &mut dyn FnMut()) -> String {
    discard(new_exe);
    "self-update only runs on Windows".into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn leftover_names_match_only_the_self_replace_pattern() {
        assert!(super::is_update_leftover(".craftbench.ab12.__relocated__.exe"));
        assert!(super::is_update_leftover(".craftbench.ab12.__selfdelete__.exe"));
        assert!(!super::is_update_leftover("craftbench.exe"));
        assert!(!super::is_update_leftover(".craftbench.ab12.exe"));
        assert!(!super::is_update_leftover("craftbench.__relocated__.exe"));
    }
}
