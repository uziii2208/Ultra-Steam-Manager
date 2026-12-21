//! Local Steam discovery on Linux: install path lookup, `loginusers.vdf`
//! parsing, process detection, and Steam Community profile XML lookup.
//!
//! Ports the Linux-relevant parts of `backend/Services/LocalSteamService.cs`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use quick_xml::escape::resolve_xml_entity;
use quick_xml::events::Event;
use quick_xml::Reader;

use crate::models::LocalSteamAccountCandidate;
use crate::services::http::HttpClient;
use crate::services::vdf::{parse_file, VdfNode};

/// Smallest valid individual SteamID64 (`76561197960265728`).
const STEAM_ID64_BASE: u64 = 76_561_197_960_265_728;
const INSTALL_PATH_CACHE_TTL: Duration = Duration::from_secs(30);
const RUNNING_CACHE_TTL: Duration = Duration::from_secs(6);
const PROFILE_XML_TIMEOUT: Duration = Duration::from_secs(4);

/// Home-relative Steam install directories, checked in order.
const HOME_STEAM_CANDIDATES: [&str; 5] = [
    ".steam/steam",
    ".steam/root",
    ".local/share/Steam",
    ".var/app/com.valvesoftware.Steam/.local/share/Steam",
    "snap/steam/common/.local/share/Steam",
];

/// Resolves the Steam install directory.
///
/// `USM_STEAM_PATH`, then `STEAM_PATH`, then `STEAM_HOME` win when they point
/// to an existing directory; otherwise the first existing home-relative
/// candidate is returned.
pub fn resolve_steam_install_path_with(
    get_env: impl Fn(&str) -> Option<String>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    for key in ["USM_STEAM_PATH", "STEAM_PATH", "STEAM_HOME"] {
        if let Some(raw) = get_env(key) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                let path = PathBuf::from(trimmed);
                if path.is_dir() {
                    return Some(path);
                }
            }
        }
    }

    let home = home?;
    HOME_STEAM_CANDIDATES
        .iter()
        .map(|relative| home.join(relative))
        .find(|candidate| candidate.is_dir())
}

/// Returns `true` when any numeric `/proc/<pid>/comm` entry equals `steam`.
pub fn is_steam_running_in_proc(proc_root: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(proc_root) else {
        return false;
    };

    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let Ok(comm) = std::fs::read_to_string(entry.path().join("comm")) else {
            continue;
        };
        if comm.trim() == "steam" {
            return true;
        }
    }
    false
}

/// Parses `loginusers.vdf` contents into account candidates, sorted by
/// `MostRecent` first and then `Timestamp`, both descending.
pub fn parse_login_users(root: &VdfNode) -> Vec<LocalSteamAccountCandidate> {
    let users_node = root.get("users").unwrap_or(root);
    let mut users = Vec::new();

    for (steam_id_key, user_node) in users_node.children() {
        let steam_id = steam_id_key.trim();
        let Ok(steam_id64) = steam_id.parse::<u64>() else {
            continue;
        };
        if steam_id64 < STEAM_ID64_BASE {
            continue;
        }

        let account_name = user_node
            .get_string("AccountName")
            .unwrap_or("")
            .to_string();
        let persona_name = match user_node.get_string("PersonaName") {
            Some(raw) if !raw.trim().is_empty() => raw.to_string(),
            _ => account_name.clone(),
        };

        users.push(LocalSteamAccountCandidate {
            steam_id: steam_id.to_string(),
            account_name,
            persona_name,
            avatar_url: None,
            most_recent: user_node.get_bool("MostRecent", false),
            timestamp: user_node.get_i64("Timestamp", 0),
        });
    }

    users.sort_by(|left, right| {
        right
            .most_recent
            .cmp(&left.most_recent)
            .then_with(|| right.timestamp.cmp(&left.timestamp))
    });
    users
}

/// Parses a Steam Community profile XML document into
/// `(persona_name, avatar_url)`. Missing/blank fields become `None`, and any
/// parse error yields `(None, None)`.
pub fn parse_profile_xml(xml: &str) -> (Option<String>, Option<String>) {
    parse_profile_xml_inner(xml).unwrap_or_default()
}

#[derive(Clone, Copy)]
enum ProfileField {
    SteamId,
    AvatarFull,
    AvatarMedium,
}

fn field_for_tag(name: &str) -> Option<ProfileField> {
    match name {
        "steamID" => Some(ProfileField::SteamId),
        "avatarFull" => Some(ProfileField::AvatarFull),
        "avatarMedium" => Some(ProfileField::AvatarMedium),
        _ => None,
    }
}

fn parse_profile_xml_inner(xml: &str) -> Result<(Option<String>, Option<String>), ()> {
    let trimmed_bom = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut reader = Reader::from_str(trimmed_bom);
    reader.config_mut().trim_text(false);

    let mut stack: Vec<Option<ProfileField>> = Vec::new();
    let mut persona = String::new();
    let mut avatar_full = String::new();
    let mut avatar_medium = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                stack.push(field_for_tag(element.name().as_ref()));
            }
            Ok(Event::Empty(_)) => {}
            Ok(Event::End(_)) => {
                stack.pop();
            }
            Ok(Event::Text(text)) => {
                append_profile_text(
                    stack.last().copied().flatten(),
                    text.xml10_content().as_ref(),
                    &mut persona,
                    &mut avatar_full,
                    &mut avatar_medium,
                );
            }
            Ok(Event::CData(text)) => {
                append_profile_text(
                    stack.last().copied().flatten(),
                    text.into_inner().as_ref(),
                    &mut persona,
                    &mut avatar_full,
                    &mut avatar_medium,
                );
            }
            Ok(Event::GeneralRef(reference)) => {
                let resolved = match reference.resolve_char_ref() {
                    Ok(Some(ch)) => ch.to_string(),
                    Ok(None) => resolve_xml_entity(&reference).ok_or(())?.to_string(),
                    Err(_) => return Err(()),
                };
                append_profile_text(
                    stack.last().copied().flatten(),
                    &resolved,
                    &mut persona,
                    &mut avatar_full,
                    &mut avatar_medium,
                );
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => return Err(()),
        }
    }

    let persona = trimmed_optional(persona);
    let avatar = trimmed_optional(avatar_full).or_else(|| trimmed_optional(avatar_medium));
    Ok((persona, avatar))
}

fn append_profile_text(
    field: Option<ProfileField>,
    text: &str,
    persona: &mut String,
    avatar_full: &mut String,
    avatar_medium: &mut String,
) {
    match field {
        Some(ProfileField::SteamId) => persona.push_str(text),
        Some(ProfileField::AvatarFull) => avatar_full.push_str(text),
        Some(ProfileField::AvatarMedium) => avatar_medium.push_str(text),
        None => {}
    }
}

fn trimmed_optional(value: String) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

type ProfileXmlResult = (Option<String>, Option<String>);

/// Local Steam integration with short-lived caches for install-path and
/// process probes plus an in-memory profile XML cache.
pub struct LocalSteam {
    http: HttpClient,
    install_path_cache: Mutex<Option<(Instant, Option<PathBuf>)>>,
    running_cache: Mutex<Option<(Instant, bool)>>,
    profile_cache: Mutex<HashMap<String, ProfileXmlResult>>,
}

impl LocalSteam {
    pub fn new(http: HttpClient) -> Self {
        Self {
            http,
            install_path_cache: Mutex::new(None),
            running_cache: Mutex::new(None),
            profile_cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn steam_install_path(&self) -> Option<PathBuf> {
        {
            let cache = self
                .install_path_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some((checked_at, cached)) = cache.as_ref() {
                if checked_at.elapsed() < INSTALL_PATH_CACHE_TTL {
                    return cached.clone();
                }
            }
        }

        let home = dirs::home_dir();
        let resolved =
            resolve_steam_install_path_with(|key| std::env::var(key).ok(), home.as_deref());

        let mut cache = self
            .install_path_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *cache = Some((Instant::now(), resolved.clone()));
        resolved
    }

    pub fn is_steam_installed(&self) -> bool {
        self.steam_install_path().is_some()
    }

    pub fn is_steam_running(&self) -> bool {
        {
            let cache = self
                .running_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some((checked_at, cached)) = cache.as_ref() {
                if checked_at.elapsed() < RUNNING_CACHE_TTL {
                    return *cached;
                }
            }
        }

        let running = is_steam_running_in_proc(Path::new("/proc"));

        let mut cache = self
            .running_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *cache = Some((Instant::now(), running));
        running
    }

    pub fn local_account_candidates(&self) -> Vec<LocalSteamAccountCandidate> {
        let Some(steam_path) = self.steam_install_path() else {
            return Vec::new();
        };
        let login_users_path = steam_path.join("config").join("loginusers.vdf");
        if !login_users_path.is_file() {
            return Vec::new();
        }
        let root = parse_file(&login_users_path);
        parse_login_users(&root)
    }

    pub async fn fetch_community_profile_xml(
        &self,
        steam_id: &str,
    ) -> (Option<String>, Option<String>) {
        if steam_id.trim().is_empty() {
            return (None, None);
        }

        {
            let cache = self
                .profile_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some((persona, avatar)) = cache.get(steam_id) {
                if avatar.is_some() {
                    return (persona.clone(), avatar.clone());
                }
            }
        }

        let url = format!("https://steamcommunity.com/profiles/{steam_id}/?xml=1");
        let xml = match self.http.get_text(&url, PROFILE_XML_TIMEOUT).await {
            Ok(xml) => xml,
            Err(_) => return (None, None),
        };
        let result = parse_profile_xml(&xml);

        if result.0.is_some() || result.1.is_some() {
            let mut cache = self
                .profile_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cache.insert(steam_id.to_string(), result.clone());
        }

        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_users_sorted_and_filtered() {
        let vdf = r#""users" {
            "76561198000000001" { "AccountName" "old" "PersonaName" "Old" "MostRecent" "0" "Timestamp" "100" }
            "76561198000000002" { "AccountName" "recent" "PersonaName" "Recent" "MostRecent" "1" "Timestamp" "50" }
            "not-a-steamid" { "AccountName" "junk" }
        }"#;
        let root = crate::services::vdf::parse(vdf);
        let users = parse_login_users(&root);
        assert_eq!(users.len(), 2);
        assert_eq!(users[0].steam_id, "76561198000000002");
        assert!(users[0].most_recent);
        assert_eq!(users[1].account_name, "old");
    }

    #[test]
    fn profile_xml_parses_entities_and_errors() {
        let (p, a) = parse_profile_xml("<profile><steamID>Nguy&#x1ec5;n &amp; An</steamID><avatarMedium>http://m.jpg</avatarMedium><avatarFull>https://a.jpg</avatarFull></profile>");
        assert_eq!(p.as_deref(), Some("Nguyễn & An"));
        assert_eq!(a.as_deref(), Some("https://a.jpg"));
        assert_eq!(parse_profile_xml("<html>not xml"), (None, None));
        assert_eq!(
            parse_profile_xml("<profile><steamID>  </steamID></profile>"),
            (None, None)
        );
    }

    #[test]
    fn steam_path_resolution_and_proc_scan() {
        let tmp = tempfile::tempdir().unwrap();
        let forced = tmp.path().join("forced");
        std::fs::create_dir_all(&forced).unwrap();
        let forced_str = forced.to_string_lossy().to_string();
        let got = resolve_steam_install_path_with(
            |k| (k == "USM_STEAM_PATH").then(|| forced_str.clone()),
            None,
        );
        assert_eq!(got.as_deref(), Some(forced.as_path()));
        assert_eq!(resolve_steam_install_path_with(|_| None, None), None);

        let proc_root = tempfile::tempdir().unwrap();
        let pid = proc_root.path().join("4242");
        std::fs::create_dir_all(&pid).unwrap();
        std::fs::write(pid.join("comm"), "steam\n").unwrap();
        assert!(is_steam_running_in_proc(proc_root.path()));
        std::fs::write(pid.join("comm"), "bash\n").unwrap();
        assert!(!is_steam_running_in_proc(proc_root.path()));
    }

    #[test]
    fn steam_path_falls_back_to_home_candidates_in_order() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();

        assert_eq!(resolve_steam_install_path_with(|_| None, Some(home)), None);

        let local_share = home.join(".local/share/Steam");
        std::fs::create_dir_all(&local_share).unwrap();
        assert_eq!(
            resolve_steam_install_path_with(|_| None, Some(home)).as_deref(),
            Some(local_share.as_path())
        );

        // Earlier candidate `.steam/root` wins over `.local/share/Steam`.
        let steam_root = home.join(".steam/root");
        std::fs::create_dir_all(&steam_root).unwrap();
        assert_eq!(
            resolve_steam_install_path_with(|_| None, Some(home)).as_deref(),
            Some(steam_root.as_path())
        );

        // Invalid USM_STEAM_PATH (missing dir) is ignored in favor of home candidates.
        let missing = home.join("does-not-exist");
        let missing_str = missing.to_string_lossy().to_string();
        assert_eq!(
            resolve_steam_install_path_with(
                |k| (k == "USM_STEAM_PATH").then(|| missing_str.clone()),
                Some(home),
            )
            .as_deref(),
            Some(steam_root.as_path())
        );
    }

    #[test]
    fn steam_path_and_steam_home_fallbacks_after_usm_override() {
        let tmp = tempfile::tempdir().unwrap();
        let usm = tmp.path().join("usm");
        let steam_path = tmp.path().join("steam-path");
        let steam_home = tmp.path().join("steam-home");
        for dir in [&usm, &steam_path, &steam_home] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let usm_s = usm.to_string_lossy().to_string();
        let path_s = steam_path.to_string_lossy().to_string();
        let home_s = steam_home.to_string_lossy().to_string();

        let env_all = |k: &str| match k {
            "USM_STEAM_PATH" => Some(usm_s.clone()),
            "STEAM_PATH" => Some(path_s.clone()),
            "STEAM_HOME" => Some(home_s.clone()),
            _ => None,
        };
        assert_eq!(
            resolve_steam_install_path_with(env_all, None).as_deref(),
            Some(usm.as_path())
        );

        let env_no_usm = |k: &str| match k {
            "STEAM_PATH" => Some(path_s.clone()),
            "STEAM_HOME" => Some(home_s.clone()),
            _ => None,
        };
        assert_eq!(
            resolve_steam_install_path_with(env_no_usm, None).as_deref(),
            Some(steam_path.as_path())
        );

        let env_home_only = |k: &str| (k == "STEAM_HOME").then(|| home_s.clone());
        assert_eq!(
            resolve_steam_install_path_with(env_home_only, None).as_deref(),
            Some(steam_home.as_path())
        );

        // Non-existent STEAM_PATH falls through to STEAM_HOME, and whitespace is trimmed.
        let missing_s = tmp.path().join("missing").to_string_lossy().to_string();
        let env_missing_path = |k: &str| match k {
            "STEAM_PATH" => Some(missing_s.clone()),
            "STEAM_HOME" => Some(format!("  {home_s}  ")),
            _ => None,
        };
        assert_eq!(
            resolve_steam_install_path_with(env_missing_path, None).as_deref(),
            Some(steam_home.as_path())
        );
    }

    #[test]
    fn login_users_persona_fallback_and_root_node() {
        let vdf = r#""76561198000000003" { "AccountName" "only" }
            "76561198000000004" { "AccountName" "acct" "PersonaName" "  " "MostRecent" "1" "Timestamp" "10" }
            "76561197960265727" { "AccountName" "below-min" }"#;
        let root = crate::services::vdf::parse(vdf);
        let users = parse_login_users(&root);
        assert_eq!(users.len(), 2);
        assert_eq!(users[0].steam_id, "76561198000000004");
        assert_eq!(users[0].persona_name, "acct");
        assert_eq!(users[1].persona_name, "only");
        assert_eq!(users[1].avatar_url, None);
    }

    #[test]
    fn profile_xml_handles_bom_decl_and_avatar_fallback() {
        let xml = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<profile>\n  <steamID>  Alice  </steamID>\n  <avatarMedium>http://m.jpg</avatarMedium>\n</profile>";
        assert_eq!(
            parse_profile_xml(xml),
            (Some("Alice".to_string()), Some("http://m.jpg".to_string()))
        );
        assert_eq!(
            parse_profile_xml("<profile><steamID>broken</profile>"),
            (None, None)
        );
        assert_eq!(
            parse_profile_xml("<profile><steamID>&bogus;</steamID></profile>"),
            (None, None)
        );
    }

    #[test]
    fn local_steam_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<LocalSteam>();
    }
}
