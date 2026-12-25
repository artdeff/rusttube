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
    pub sapisid_1p: Option<String>,
    pub sapisid_3p: Option<String>,
    pub account_name: Option<String>,
    pub account_handle: Option<String>,
    pub account_avatar_url: Option<String>,
    pub auth_user: u8,
}

impl GoogleAuth {
    pub fn load(data_dir: &Path, auth_user: u8) -> Self {
        let cookies_path = data_dir.join("cookies.txt");
        let mut auth = Self {
            cookies_path,
            auth_user,
            ..Default::default()
        };
        let _ = auth.reload_from_disk();
        auth
    }

    pub fn is_logged_in(&self) -> bool {
        self.cookie_header.is_some()
            && (self.sapisid.is_some() || self.sapisid_1p.is_some() || self.sapisid_3p.is_some())
    }

    pub fn reload_from_disk(&mut self) -> bool {
        self.cookie_header = None;
        self.sapisid = None;
        self.sapisid_1p = None;
        self.sapisid_3p = None;
        let Ok(raw) = fs::read_to_string(&self.cookies_path) else {
            return false;
        };
        if let Some(parsed) = parse_netscape_cookies(&raw) {
            self.cookie_header = Some(parsed.cookie_header);
            self.sapisid = parsed.sapisid;
            self.sapisid_1p = parsed.sapisid_1p;
            self.sapisid_3p = parsed.sapisid_3p;
            true
        } else {
            false
        }
    }

    pub fn logout(&mut self) {
        let _ = fs::remove_file(&self.cookies_path);
        self.cookie_header = None;
        self.sapisid = None;
        self.sapisid_1p = None;
        self.sapisid_3p = None;
        self.account_name = None;
        self.account_handle = None;
        self.account_avatar_url = None;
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
        let Some(cookie) = &self.cookie_header else {
            return req;
        };
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let origin = "https://www.youtube.com";
        let mut auth_parts = Vec::new();
        if let Some(s) = &self.sapisid {
            auth_parts.push(compute_sapisidhash_labeled("SAPISIDHASH", s, origin, ts));
        }
        if let Some(s) = &self.sapisid_1p {
            auth_parts.push(compute_sapisidhash_labeled("SAPISID1PHASH", s, origin, ts));
        }
        if let Some(s) = &self.sapisid_3p {
            auth_parts.push(compute_sapisidhash_labeled("SAPISID3PHASH", s, origin, ts));
        }
        if auth_parts.is_empty() {
            return req;
        }
        req.header("Cookie", cookie)
            .header("Authorization", auth_parts.join(" "))
            .header("X-Origin", origin)
            .header("X-Goog-AuthUser", self.auth_user.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCookies {
    pub cookie_header: String,
    pub sapisid: Option<String>,
    pub sapisid_1p: Option<String>,
    pub sapisid_3p: Option<String>,
}

pub fn compute_sapisidhash_labeled(
    label: &str,
    sapisid: &str,
    origin: &str,
    timestamp_secs: u64,
) -> String {
    let input = format!("{timestamp_secs} {sapisid} {origin}");
    let mut hasher = Sha1::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(40);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    format!("{label} {timestamp_secs}_{hex}")
}

#[allow(dead_code)]
pub fn compute_sapisidhash_at(sapisid: &str, origin: &str, timestamp_secs: u64) -> String {
    compute_sapisidhash_labeled("SAPISIDHASH", sapisid, origin, timestamp_secs)
}

/// Filtre un fichier Netscape `cookies.txt` pour ne conserver que les domaines `youtube.com` et `google.com`.
pub fn filter_google_youtube_cookies(content: &str) -> String {
    let mut out = String::from("# Netscape HTTP Cookie File\n");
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
        let domain = cols[0].trim().to_lowercase();
        if domain.contains("youtube.com") || domain.contains("google.com") {
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out
}

/// Parse un fichier Netscape `cookies.txt` en exigeant une vraie session connectée sur `.youtube.com`.
pub fn parse_netscape_cookies(content: &str) -> Option<ParsedCookies> {
    let mut pairs = Vec::new();
    let mut sapisid = None;
    let mut sapisid_1p = None;
    let mut sapisid_3p = None;
    let mut has_session_marker = false;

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
        let domain = cols[0].trim().to_lowercase();
        if !domain.contains("youtube.com") {
            continue;
        }
        let name = cols[5].trim();
        let value = cols[6].trim();
        if name.is_empty() {
            continue;
        }
        match name {
            "SAPISID" if !value.is_empty() => sapisid = Some(value.to_string()),
            "__Secure-1PAPISID" if !value.is_empty() => sapisid_1p = Some(value.to_string()),
            "__Secure-3PAPISID" if !value.is_empty() => sapisid_3p = Some(value.to_string()),
            "LOGIN_INFO" | "SID" | "__Secure-1PSID" if !value.is_empty() => {
                has_session_marker = true;
            }
            _ => {}
        }
        pairs.push(format!("{name}={value}"));
    }

    let has_sapisid = sapisid.is_some() || sapisid_1p.is_some() || sapisid_3p.is_some();
    if !has_sapisid || !has_session_marker || pairs.is_empty() {
        return None;
    }

    Some(ParsedCookies {
        cookie_header: pairs.join("; "),
        sapisid,
        sapisid_1p,
        sapisid_3p,
    })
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

/// Lit les containers Firefox / Zen publics depuis `containers.json`.
pub fn list_firefox_containers(profile_dir: &Path) -> Vec<String> {
    let path = profile_dir.join("containers.json");
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(ids) = val.get("identities").and_then(|v| v.as_array()) {
        for id in ids {
            let public = id.get("public").and_then(|v| v.as_bool()).unwrap_or(false);
            if !public {
                continue;
            }
            if let Some(name) = id.get("name").and_then(|v| v.as_str()) {
                let t = name.trim();
                if !t.is_empty() && !out.iter().any(|x| x == t) {
                    out.push(t.to_string());
                }
            }
        }
    }
    out
}

fn find_default_firefox_profile() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let base = PathBuf::from(appdata).join("Mozilla").join("Firefox").join("Profiles");
            return find_zen_profile_in_dir(&base);
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let base = PathBuf::from(home).join(".mozilla").join("firefox");
            return find_zen_profile_in_dir(&base);
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let base = PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Firefox")
                .join("Profiles");
            return find_zen_profile_in_dir(&base);
        }
    }
    None
}

fn find_zen_profile() -> Option<PathBuf> {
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
            search_dirs.push(PathBuf::from(home).join(".zen"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            search_dirs.push(
                PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("zen")
                    .join("Profiles"),
            );
        }
    }

    for dir in &search_dirs {
        if let Some(profile) = find_zen_profile_in_dir(dir) {
            return Some(profile);
        }
    }
    None
}

/// Retourne la liste des boutons de connexion Zen Browser (space par défaut + chaque container public).
pub fn list_zen_login_choices() -> Vec<(String, String)> {
    let Some(profile) = find_zen_profile() else {
        return vec![("zen".to_string(), "Zen Browser".to_string())];
    };
    let mut choices = vec![("zen::none".to_string(), "Zen (Par défaut)".to_string())];
    for c in list_firefox_containers(&profile) {
        choices.push((format!("zen::{c}"), format!("Zen ({c})")));
    }
    choices
}

fn resolve_browser_specs(browser: &str) -> Result<Vec<(String, String)>> {
    if let Some(container) = browser.strip_prefix("zen::") {
        let profile = find_zen_profile().ok_or_else(|| {
            anyhow!(
                "Aucun profil Zen Browser contenant cookies.sqlite n'a été trouvé. Vérifiez que Zen Browser a déjà été lancé ou importez un fichier cookies.txt."
            )
        })?;
        let label = if container == "none" {
            "Zen (Par défaut)".to_string()
        } else {
            format!("Zen ({container})")
        };
        return Ok(vec![(
            label,
            format!("firefox:{}::{container}", profile.to_string_lossy()),
        )]);
    }

    if browser.eq_ignore_ascii_case("zen") {
        let profile = find_zen_profile().ok_or_else(|| {
            anyhow!(
                "Aucun profil Zen Browser contenant cookies.sqlite n'a été trouvé. Vérifiez que Zen Browser a déjà été lancé ou importez un fichier cookies.txt."
            )
        })?;
        let mut specs = vec![(
            "Zen (Par défaut)".to_string(),
            format!("firefox:{}::none", profile.to_string_lossy()),
        )];
        for c in list_firefox_containers(&profile) {
            specs.push((
                format!("Zen ({c})"),
                format!("firefox:{}::{c}", profile.to_string_lossy()),
            ));
        }
        return Ok(specs);
    }

    if browser.eq_ignore_ascii_case("firefox") {
        let mut specs = Vec::new();
        if let Some(profile) = find_default_firefox_profile() {
            specs.push((
                "Firefox (Par défaut)".to_string(),
                format!("firefox:{}::none", profile.to_string_lossy()),
            ));
            for c in list_firefox_containers(&profile) {
                specs.push((
                    format!("Firefox ({c})"),
                    format!("firefox:{}::{c}", profile.to_string_lossy()),
                ));
            }
        } else {
            specs.push(("Firefox (Par défaut)".to_string(), "firefox::none".to_string()));
        }
        return Ok(specs);
    }

    Ok(vec![(browser.to_string(), browser.to_string())])
}

pub async fn extract_cookies_from_browser(
    ytdlp_path: &str,
    browser: &str,
    target_cookies_path: &Path,
) -> Result<String> {
    let specs = resolve_browser_specs(browser)?;
    let bin = if ytdlp_path.trim().is_empty() {
        "yt-dlp"
    } else {
        ytdlp_path.trim()
    };
    if let Some(parent) = target_cookies_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let tmp_path = std::env::temp_dir().join(format!(
        "rusttube_ck_tmp_{}.txt",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));

    let mut last_err: Option<String> = None;

    for (label, browser_spec) in specs {
        let _ = fs::remove_file(&tmp_path);

        let mut cmd = Command::new(bin);
        #[cfg(target_os = "windows")]
        cmd.args(["--compat-options", "no-certifi"]);
        cmd.args([
            "--cookies-from-browser",
            &browser_spec,
            "--cookies",
            &tmp_path.to_string_lossy(),
            "--skip-download",
            "--no-playlist",
            "--no-warnings",
            "--quiet",
            "https://www.youtube.com/watch?v=jNQXAC9IVRw",
        ]);
        if let Some(ca_path) = crate::certs::ensure_system_ca_bundle() {
            cmd.env("SSL_CERT_FILE", &ca_path);
            cmd.env("REQUESTS_CA_BUNDLE", &ca_path);
        }
        hide_console(&mut cmd);

        let output = match cmd.output().await {
            Ok(o) => o,
            Err(e) => {
                let _ = fs::remove_file(&tmp_path);
                return Err(anyhow!("Impossible d'exécuter '{bin}' : {e}"));
            }
        };

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let msg = stderr
                .lines()
                .filter(|l| !l.trim().is_empty())
                .last()
                .unwrap_or("Erreur inconnue")
                .to_string();
            last_err = Some(msg);
            continue;
        }

        if let Ok(raw) = fs::read_to_string(&tmp_path) {
            if parse_netscape_cookies(&raw).is_some() {
                let filtered = filter_google_youtube_cookies(&raw);
                fs::write(target_cookies_path, filtered)
                    .with_context(|| format!("Impossible d'écrire {}", target_cookies_path.display()))?;
                let _ = fs::remove_file(&tmp_path);
                return Ok(label);
            }
        }
    }

    let _ = fs::remove_file(&tmp_path);
    if let Some(msg) = last_err {
        let lower = msg.to_lowercase();
        if lower.contains("could not copy chrome cookie database") {
            return Err(anyhow!(
                "{browser} verrouille sa base de cookies tant qu'il est ouvert sur Windows (et utilise le chiffrement App-Bound). Utilisez Zen (Par défaut) sans fermer votre navigateur, ou importez un fichier cookies.txt."
            ));
        }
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

    Err(anyhow!(
        "Aucune session Google/YouTube connectée trouvée dans {browser} (ni dans ses containers). Connectez-vous d'abord sur youtube.com dans {browser}."
    ))
}

pub fn import_cookies_file(src_path: &Path, target_cookies_path: &Path) -> Result<()> {
    let raw = fs::read_to_string(src_path)
        .with_context(|| format!("Impossible de lire {}", src_path.display()))?;
    if parse_netscape_cookies(&raw).is_none() {
        return Err(anyhow!(
            "Ce fichier ne contient pas de session YouTube connectée valide (cookies youtube.com requis : LOGIN_INFO/SID + SAPISID)."
        ));
    }
    if let Some(parent) = target_cookies_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let filtered = filter_google_youtube_cookies(&raw);
    fs::write(target_cookies_path, filtered)
        .with_context(|| format!("Impossible d'écrire {}", target_cookies_path.display()))?;
    Ok(())
}

pub async fn fetch_account_info(
    client: &Client,
    auth: &GoogleAuth,
) -> Result<(String, String, String)> {
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20261222.00.00",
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
    let mut avatar_url = String::new();
    find_account_header(&val, &mut name, &mut handle, &mut avatar_url);
    if name.is_empty() && handle.is_empty() {
        anyhow::bail!("Session Google non reconnue par YouTube (cookies expirés ou container non connecté).");
    }
    Ok((name, handle, avatar_url))
}

fn find_account_header(val: &Value, name: &mut String, handle: &mut String, avatar_url: &mut String) {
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
                if let Some(url) = hdr
                    .pointer("/accountPhoto/thumbnails")
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.last())
                    .and_then(|t| t.get("url"))
                    .and_then(|u| u.as_str())
                {
                    *avatar_url = url.to_string();
                }
                return;
            }
            for v in map.values() {
                find_account_header(v, name, handle, avatar_url);
                if !name.is_empty() || !handle.is_empty() {
                    return;
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                find_account_header(item, name, handle, avatar_url);
                if !name.is_empty() || !handle.is_empty() {
                    return;
                }
            }
        }
        _ => {}
    }
}

/// Récupère les chaînes abonnées du compte Google via InnerTube `FEchannels`, avec repli sur `/guide`.
pub async fn fetch_google_subscriptions(
    client: &Client,
    auth: &GoogleAuth,
) -> Result<Vec<(String, String)>> {
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20261222.00.00",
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
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Ok(resp) = auth.apply_auth_headers(req).send().await {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                walk_channels(&val, &mut out, &mut seen);
            }
        }
    }

    if !out.is_empty() {
        return Ok(out);
    }

    // Repli : /youtubei/v1/guide (authentifié) qui liste toutes les chaînes abonnées dans la barre latérale
    let guide_body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20261222.00.00",
                "hl": "fr",
                "gl": "FR"
            }
        }
    });
    let greq = client
        .post("https://www.youtube.com/youtubei/v1/guide?prettyPrint=false")
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/")
        .json(&guide_body);
    let gresp = auth.apply_auth_headers(greq).send().await?;
    if !gresp.status().is_success() {
        anyhow::bail!("guide HTTP {}", gresp.status());
    }
    let gval: Value = gresp.json().await?;
    walk_guide_channels(&gval, &mut out, &mut seen);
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
                    if id.starts_with("UC")
                        && id.len() >= 15
                        && !name.is_empty()
                        && seen.insert(id.to_string())
                    {
                        out.push((id.to_string(), name.to_string()));
                    }
                }
            }
            if let Some(lockup) = map.get("lockupViewModel") {
                let id = lockup
                    .pointer("/rendererContext/commandContext/onTap/innertubeCommand/browseEndpoint/browseId")
                    .or_else(|| lockup.get("contentId"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let name = lockup
                    .pointer("/metadata/lockupMetadataViewModel/title/content")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if id.starts_with("UC")
                    && id.len() >= 15
                    && !name.is_empty()
                    && seen.insert(id.to_string())
                {
                    out.push((id.to_string(), name.to_string()));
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

pub fn walk_guide_channels(val: &Value, out: &mut Vec<(String, String)>, seen: &mut HashSet<String>) {
    match val {
        Value::Object(map) => {
            if let Some(entry) = map.get("guideEntryRenderer") {
                let id = entry
                    .pointer("/navigationEndpoint/browseEndpoint/browseId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let name = entry
                    .pointer("/formattedTitle/simpleText")
                    .or_else(|| entry.pointer("/formattedTitle/runs/0/text"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if id.starts_with("UC")
                    && id.len() >= 15
                    && !name.is_empty()
                    && seen.insert(id.to_string())
                {
                    out.push((id.to_string(), name.to_string()));
                }
            }
            for v in map.values() {
                walk_guide_channels(v, out, seen);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                walk_guide_channels(item, out, seen);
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
        let parsed = parse_netscape_cookies(sample).unwrap();
        assert_eq!(parsed.sapisid.as_deref(), Some("my_sapisid_value/123"));
        assert!(parsed.cookie_header.contains("SID=abcdef"));
        assert!(parsed.cookie_header.contains("SAPISID=my_sapisid_value/123"));

        let auth = compute_sapisidhash_at("my_sapisid_value/123", "https://www.youtube.com", 1700000000);
        assert!(auth.starts_with("SAPISIDHASH 1700000000_"));
        let hex_part = auth.split('_').nth(1).unwrap();
        assert_eq!(hex_part.len(), 40);
        assert!(hex_part.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn rejects_non_youtube_session_and_filters_domains() {
        let only_google = "\
.google.com\tTRUE\t/\tTRUE\t2147483647\tSAPISID\tgoogle_only
.google.com\tTRUE\t/\tTRUE\t2147483647\tSID\tsid_google
.youtube.com\tTRUE\t/\tTRUE\t2147483647\t__Secure-3PAPISID\ttracking_only
.example.com\tTRUE\t/\tTRUE\t2147483647\tSECRET\tshould_strip
";
        assert!(parse_netscape_cookies(only_google).is_none());

        let filtered = filter_google_youtube_cookies(only_google);
        assert!(filtered.contains(".youtube.com"));
        assert!(filtered.contains(".google.com"));
        assert!(!filtered.contains("example.com"));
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

    #[test]
    fn parses_guide_subscriptions() {
        let val: Value = serde_json::json!({
            "items": [
                {
                    "guideEntryRenderer": {
                        "navigationEndpoint": {
                            "browseEndpoint": { "browseId": "UC_x5XG1OV2P6uZZ5FSM9Ttw" }
                        },
                        "formattedTitle": { "simpleText": "Google for Developers" }
                    }
                },
                {
                    "guideEntryRenderer": {
                        "navigationEndpoint": {
                            "browseEndpoint": { "browseId": "FEwhat_to_watch" }
                        },
                        "formattedTitle": { "simpleText": "Accueil" }
                    }
                }
            ]
        });
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        walk_guide_channels(&val, &mut out, &mut seen);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, "UC_x5XG1OV2P6uZZ5FSM9Ttw");
        assert_eq!(out[0].1, "Google for Developers");
    }

    #[test]
    fn resolves_explicit_zen_default_and_container_specs() {
        if find_zen_profile().is_some() {
            let def_specs = resolve_browser_specs("zen::none").unwrap();
            assert_eq!(def_specs.len(), 1);
            assert!(def_specs[0].1.ends_with("::none"));

            let work_specs = resolve_browser_specs("zen::work").unwrap();
            assert_eq!(work_specs.len(), 1);
            assert!(work_specs[0].1.ends_with("::work"));

            let all_specs = resolve_browser_specs("zen").unwrap();
            assert!(all_specs[0].1.ends_with("::none"));
        }
    }
}
