use anyhow::{anyhow, Context, Result};
use reqwest::{Client, RequestBuilder};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::process::Command;

#[cfg(target_os = "windows")]
fn hide_console(cmd: &mut Command) {
    cmd.creation_flags(0x0800_0000);
}

#[cfg(not(target_os = "windows"))]
fn hide_console(_cmd: &mut Command) {}

#[derive(Debug, Clone, Default)]
pub struct GoogleAuth {
    pub cookies_path: PathBuf,
    pub cookie_header: Option<String>,
    pub sapisid: Option<String>,
    pub account_name: Option<String>,
    pub account_handle: Option<String>,
}

impl GoogleAuth {
    pub fn load(data_dir: &Path) -> Self {
        let cookies_path = data_dir.join("cookies.txt");
        let mut auth = Self {
            cookies_path,
            ..Default::default()
        };
        let _ = auth.reload_from_disk();
        auth
    }

    pub fn is_logged_in(&self) -> bool {
        self.sapisid.is_some() && self.cookie_header.is_some()
    }

    pub fn reload_from_disk(&mut self) -> bool {
        self.cookie_header = None;
        self.sapisid = None;
        let Ok(raw) = fs::read_to_string(&self.cookies_path) else {
            return false;
        };
        if let Some((header, sapisid)) = parse_netscape_cookies(&raw) {
            self.cookie_header = Some(header);
            self.sapisid = Some(sapisid);
            true
        } else {
            false
        }
    }

    pub fn logout(&mut self) {
        let _ = fs::remove_file(&self.cookies_path);
        self.cookie_header = None;
        self.sapisid = None;
        self.account_name = None;
        self.account_handle = None;
    }

    pub fn cookies_file_arg(&self) -> Option<PathBuf> {
        if self.is_logged_in() && self.cookies_path.exists() {
            Some(self.cookies_path.clone())
        } else {
            None
        }
    }

    pub fn display_name(&self) -> &str {
        if let Some(name) = &self.account_name {
            if !name.is_empty() {
                return name.as_str();
            }
        }
        if let Some(handle) = &self.account_handle {
            if !handle.is_empty() {
                return handle.as_str();
            }
        }
        "Compte Google"
    }

    pub fn apply_auth_headers(&self, req: RequestBuilder) -> RequestBuilder {
        let (Some(cookie), Some(sapisid)) = (&self.cookie_header, &self.sapisid) else {
            return req;
        };
        let auth_header = compute_sapisidhash(sapisid, "https://www.youtube.com");
        req.header("Cookie", cookie)
            .header("Authorization", auth_header)
            .header("X-Origin", "https://www.youtube.com")
            .header("X-Goog-AuthUser", "0")
    }
}

pub fn compute_sapisidhash(sapisid: &str, origin: &str) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    compute_sapisidhash_at(sapisid, origin, ts)
}

pub fn compute_sapisidhash_at(sapisid: &str, origin: &str, timestamp_secs: u64) -> String {
    let input = format!("{timestamp_secs} {sapisid} {origin}");
    let mut hasher = Sha1::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(40);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    format!("SAPISIDHASH {timestamp_secs}_{hex}")
}

/// Parse un fichier Netscape `cookies.txt` et retourne `(cookie_header, sapisid)`.
pub fn parse_netscape_cookies(content: &str) -> Option<(String, String)> {
    let mut pairs = Vec::new();
    let mut sapisid = None;
    let mut sapisid_3p = None;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || (trimmed.starts_with('#') && !trimmed.starts_with("#HttpOnly_")) {
            continue;
        }
        let clean = trimmed.strip_prefix("#HttpOnly_").unwrap_or(trimmed);
        let cols: Vec<&str> = clean.split('\t').collect();
        if cols.len() < 7 {
            continue;
        }
        let domain = cols[0].trim();
        if !domain.contains("youtube.com") && !domain.contains("google.com") {
            continue;
        }
        let name = cols[5].trim();
        let value = cols[6].trim();
        if name.is_empty() {
            continue;
        }
        if name == "SAPISID" && !value.is_empty() {
            sapisid = Some(value.to_string());
        } else if name == "__Secure-3PAPISID" && !value.is_empty() {
            sapisid_3p = Some(value.to_string());
        }
        if domain.contains("youtube.com") {
            pairs.push(format!("{name}={value}"));
        }
    }

    let chosen_sapisid = sapisid.or(sapisid_3p)?;
    if pairs.is_empty() {
        return None;
    }
    Some((pairs.join("; "), chosen_sapisid))
}

pub fn find_zen_profile_in_dir(profiles_dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(profiles_dir).ok()?;
    let mut best: Option<(SystemTime, PathBuf)> = None;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let cookies_db = path.join("cookies.sqlite");
        let Ok(meta) = fs::metadata(&cookies_db) else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 {
            continue;
        }
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        if best
            .as_ref()
            .map(|(best_t, _)| modified > *best_t)
            .unwrap_or(true)
        {
            best = Some((modified, path));
        }
    }

    best.map(|(_, p)| p)
}

fn resolve_browser_spec(browser: &str) -> Result<String> {
    if browser.eq_ignore_ascii_case("zen") {
        let mut search_dirs: Vec<PathBuf> = Vec::new();
        #[cfg(target_os = "windows")]
        {
            if let Some(appdata) = std::env::var_os("APPDATA") {
                let base = PathBuf::from(appdata);
                search_dirs.push(base.join("zen").join("Profiles"));
                search_dirs.push(base.join("Zen Browser").join("Profiles"));
            }
        }
        #[cfg(target_os = "linux")]
        {
            if let Some(home) = std::env::var_os("HOME") {
                let base = PathBuf::from(home);
                search_dirs.push(base.join(".zen"));
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(home) = std::env::var_os("HOME") {
                let base = PathBuf::from(home);
                search_dirs.push(
                    base.join("Library")
                        .join("Application Support")
                        .join("zen")
                        .join("Profiles"),
                );
            }
        }

        for dir in &search_dirs {
            if let Some(profile) = find_zen_profile_in_dir(dir) {
                return Ok(format!("firefox:{}", profile.to_string_lossy()));
            }
        }

        return Err(anyhow!(
            "Aucun profil Zen Browser contenant cookies.sqlite n'a été trouvé. Vérifiez que Zen Browser a déjà été lancé ou importez un fichier cookies.txt."
        ));
    }

    Ok(browser.to_string())
}

pub async fn extract_cookies_from_browser(
    ytdlp_path: &str,
    browser: &str,
    target_cookies_path: &Path,
) -> Result<()> {
    let browser_spec = resolve_browser_spec(browser)?;
    let bin = if ytdlp_path.trim().is_empty() {
        "yt-dlp"
    } else {
        ytdlp_path.trim()
    };
    if let Some(parent) = target_cookies_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let mut cmd = Command::new(bin);
    #[cfg(target_os = "windows")]
    cmd.args(["--compat-options", "no-certifi"]);
    cmd.args([
        "--cookies-from-browser",
        &browser_spec,
        "--cookies",
        &target_cookies_path.to_string_lossy(),
        "--skip-download",
        "--no-warnings",
        "--quiet",
        "https://www.youtube.com",
    ]);
    if let Some(ca_path) = crate::certs::ensure_system_ca_bundle() {
        cmd.env("SSL_CERT_FILE", &ca_path);
        cmd.env("REQUESTS_CA_BUNDLE", &ca_path);
    }
    hide_console(&mut cmd);

    let output = cmd
        .output()
        .await
        .with_context(|| format!("Impossible d'exécuter '{bin}'"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr
            .lines()
            .filter(|l| !l.trim().is_empty())
            .last()
            .unwrap_or("Erreur inconnue");
        let lower = msg.to_lowercase();
        if lower.contains("dpapi")
            || lower.contains("app-bound")
            || lower.contains("decrypt")
            || lower.contains("database")
            || lower.contains("copy")
        {
            return Err(anyhow!(
                "Impossible de lire les cookies de {browser} ({msg}). Fermez {browser} ou importez un fichier cookies.txt."
            ));
        }
        return Err(anyhow!("Échec extraction cookies ({browser}) : {msg}"));
    }

    let raw = fs::read_to_string(target_cookies_path)
        .map_err(|_| anyhow!("Aucun fichier cookies.txt généré pour {browser}."))?;
    if parse_netscape_cookies(&raw).is_none() {
        let _ = fs::remove_file(target_cookies_path);
        return Err(anyhow!(
            "Aucune session Google/YouTube connectée trouvée dans {browser}. Connectez-vous d'abord sur youtube.com dans {browser}."
        ));
    }
    Ok(())
}

pub fn import_cookies_file(src_path: &Path, target_cookies_path: &Path) -> Result<()> {
    let raw = fs::read_to_string(src_path)
        .with_context(|| format!("Impossible de lire {}", src_path.display()))?;
    if parse_netscape_cookies(&raw).is_none() {
        return Err(anyhow!(
            "Ce fichier ne contient pas de session YouTube valide (SAPISID / __Secure-3PAPISID introuvable)."
        ));
    }
    if let Some(parent) = target_cookies_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(target_cookies_path, raw)
        .with_context(|| format!("Impossible d'écrire {}", target_cookies_path.display()))?;
    Ok(())
}

pub async fn fetch_account_info(client: &Client, auth: &GoogleAuth) -> Result<(String, String)> {
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20250101.00.00",
                "hl": "fr",
                "gl": "FR"
            }
        }
    });
    let req = client
        .post("https://www.youtube.com/youtubei/v1/account/account_menu?prettyPrint=false")
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/")
        .json(&body);
    let resp = auth.apply_auth_headers(req).send().await?;
    if !resp.status().is_success() {
        anyhow::bail!("HTTP {}", resp.status());
    }
    let val: Value = resp.json().await?;

    let mut name = String::new();
    let mut handle = String::new();
    find_account_header(&val, &mut name, &mut handle);
    if name.is_empty() && handle.is_empty() {
        anyhow::bail!("Session Google non reconnue par YouTube (cookies expirés ?).");
    }
    Ok((name, handle))
}

fn find_account_header(val: &Value, name: &mut String, handle: &mut String) {
    match val {
        Value::Object(map) => {
            if let Some(hdr) = map.get("activeAccountHeaderRenderer") {
                if let Some(s) = hdr.pointer("/accountName/simpleText").and_then(|v| v.as_str()) {
                    *name = s.to_string();
                }
                if let Some(s) = hdr.pointer("/channelHandle/simpleText").and_then(|v| v.as_str()) {
                    *handle = s.to_string();
                } else if let Some(s) = hdr.pointer("/email/simpleText").and_then(|v| v.as_str()) {
                    *handle = s.to_string();
                }
                return;
            }
            for v in map.values() {
                find_account_header(v, name, handle);
                if !name.is_empty() || !handle.is_empty() {
                    return;
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                find_account_header(item, name, handle);
                if !name.is_empty() || !handle.is_empty() {
                    return;
                }
            }
        }
        _ => {}
    }
}

/// Récupère les chaînes abonnées du compte Google via InnerTube `FEchannels`.
pub async fn fetch_google_subscriptions(
    client: &Client,
    auth: &GoogleAuth,
) -> Result<Vec<(String, String)>> {
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20250101.00.00",
                "hl": "fr",
                "gl": "FR"
            }
        },
        "browseId": "FEchannels"
    });
    let req = client
        .post("https://www.youtube.com/youtubei/v1/browse?prettyPrint=false")
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/feed/channels")
        .json(&body);
    let resp = auth.apply_auth_headers(req).send().await?;
    if !resp.status().is_success() {
        anyhow::bail!("FEchannels HTTP {}", resp.status());
    }
    let val: Value = resp.json().await?;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    walk_channels(&val, &mut out, &mut seen);
    Ok(out)
}

fn walk_channels(val: &Value, out: &mut Vec<(String, String)>, seen: &mut HashSet<String>) {
    match val {
        Value::Object(map) => {
            for key in ["channelRenderer", "gridChannelRenderer"] {
                if let Some(ch) = map.get(key) {
                    let id = ch
                        .get("channelId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let name = ch
                        .pointer("/title/simpleText")
                        .or_else(|| ch.pointer("/title/runs/0/text"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if id.starts_with("UC") && id.len() >= 15 && !name.is_empty() && seen.insert(id.to_string()) {
                        out.push((id.to_string(), name.to_string()));
                    }
                }
            }
            for v in map.values() {
                walk_channels(v, out, seen);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                walk_channels(item, out, seen);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_netscape_cookies_and_sapisidhash() {
        let sample = "\
# Netscape HTTP Cookie File
.youtube.com\tTRUE\t/\tTRUE\t2147483647\tSID\tabcdef
#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t2147483647\tSAPISID\tmy_sapisid_value/123
.google.com\tTRUE\t/\tTRUE\t2147483647\tOTHER\tignore
";
        let (header, sapisid) = parse_netscape_cookies(sample).unwrap();
        assert_eq!(sapisid, "my_sapisid_value/123");
        assert!(header.contains("SID=abcdef"));
        assert!(header.contains("SAPISID=my_sapisid_value/123"));

        let auth = compute_sapisidhash_at(&sapisid, "https://www.youtube.com", 1700000000);
        assert!(auth.starts_with("SAPISIDHASH 1700000000_"));
        let hex_part = auth.split('_').nth(1).unwrap();
        assert_eq!(hex_part.len(), 40);
        assert!(hex_part.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn finds_latest_zen_profile_with_cookies_sqlite() {
        let base = std::env::temp_dir().join(format!(
            "rusttube_zen_test_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let empty_prof = base.join("empty.Default Profile");
        let active_prof = base.join("active.Default (release)");
        fs::create_dir_all(&empty_prof).unwrap();
        fs::create_dir_all(&active_prof).unwrap();
        fs::write(empty_prof.join("cookies.sqlite"), b"").unwrap();
        fs::write(active_prof.join("cookies.sqlite"), b"SQLite format 3\0test").unwrap();

        let found = find_zen_profile_in_dir(&base);
        assert_eq!(found, Some(active_prof));

        let _ = fs::remove_dir_all(&base);
    }
}
