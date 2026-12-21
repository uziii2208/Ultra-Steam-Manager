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
use serde_json::Value;

use crate::models::{AchievementItem, GameItem, GameSamData, LocalSteamAccountCandidate, StatItem};
use crate::services::http::HttpClient;
use crate::services::vdf::{parse_file, VdfNode};
use crate::steam::schema::{parse_schema_file, read_local_user_stats_file, ParsedSamSchema};

/// Smallest valid individual SteamID64 (`76561197960265728`).
const STEAM_ID64_BASE: u64 = 76_561_197_960_265_728;
const INSTALL_PATH_CACHE_TTL: Duration = Duration::from_secs(30);
const RUNNING_CACHE_TTL: Duration = Duration::from_secs(6);
const PROFILE_XML_TIMEOUT: Duration = Duration::from_secs(4);
const REMOTE_FETCH_TIMEOUT: Duration = Duration::from_secs(10);

/// Tool/runtime app ids excluded from library listings (Steamworks Common
/// Redistributables and SteamVR).
const EXCLUDED_APP_IDS: [i32; 2] = [228980, 250820];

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

/// Raw local SAM data read from Steam's binary schema and user stats files.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalSamRaw {
    pub schema: ParsedSamSchema,
    pub stat_values: HashMap<u32, u32>,
    pub unlock_times: HashMap<(u32, u8), i64>,
}

fn is_excluded_app_id(app_id: i32) -> bool {
    EXCLUDED_APP_IDS.contains(&app_id)
}

fn normalize_library_path(raw: &str) -> PathBuf {
    let collapsed = raw.replace("\\\\", "\\");
    #[cfg(windows)]
    let normalized = collapsed.replace('/', "\\");
    #[cfg(not(windows))]
    let normalized = collapsed.replace('\\', "/");
    PathBuf::from(normalized)
}

fn empty_game_item(
    app_id: i32,
    name: String,
    playtime_minutes: i32,
    last_played_unix: i64,
) -> GameItem {
    GameItem {
        app_id,
        name,
        playtime_minutes,
        last_played_unix,
        achievements_unlocked: None,
        achievements_total: None,
        card_drops_remaining: None,
        cover_url: None,
        header_url: None,
        hero_url: None,
    }
}

/// Scans `steamapps/appmanifest_*.acf` in the root Steam library and every
/// library listed in `libraryfolders.vdf`.
pub fn scan_installed_games(steam_path: &Path) -> Vec<GameItem> {
    let mut library_dirs: Vec<PathBuf> = Vec::new();
    let root_apps = steam_path.join("steamapps");
    if root_apps.is_dir() {
        library_dirs.push(root_apps.clone());
    }

    let library_folders_vdf = root_apps.join("libraryfolders.vdf");
    if library_folders_vdf.is_file() {
        let parsed = parse_file(&library_folders_vdf);
        let folders_root = parsed.get("libraryfolders").unwrap_or(&parsed);
        for (_, folder_node) in folders_root.children() {
            let Some(folder_path) = folder_node
                .value
                .as_deref()
                .or_else(|| folder_node.get_string("path"))
            else {
                continue;
            };
            if folder_path.trim().is_empty() {
                continue;
            }
            let apps_dir = normalize_library_path(folder_path).join("steamapps");
            if apps_dir.is_dir() && !library_dirs.contains(&apps_dir) {
                library_dirs.push(apps_dir);
            }
        }
    }

    let mut by_app_id: HashMap<i32, GameItem> = HashMap::new();
    for apps_dir in library_dirs {
        let Ok(entries) = std::fs::read_dir(&apps_dir) else {
            continue;
        };
        let mut manifests: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                    return false;
                };
                let lower = name.to_ascii_lowercase();
                lower.starts_with("appmanifest_") && lower.ends_with(".acf") && path.is_file()
            })
            .collect();
        manifests.sort();

        for acf_path in manifests {
            let root = parse_file(&acf_path);
            if root.children().is_empty() {
                continue;
            }
            let app_state = root.get("AppState").unwrap_or(&root);
            let app_id = app_state.get_i32("appid", 0);
            if app_id <= 0 || is_excluded_app_id(app_id) {
                continue;
            }
            let name = app_state
                .get_string("name")
                .filter(|value| !value.trim().is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("App {app_id}"));
            let last_played = app_state.get_i64("LastPlayed", 0);
            by_app_id.insert(app_id, empty_game_item(app_id, name, 0, last_played));
        }
    }

    let mut games: Vec<GameItem> = by_app_id.into_values().collect();
    games.sort_by_key(|game| game.name.to_lowercase());
    games
}

/// Loads the raw binary schema plus local user stats for an app. Returns
/// `None` when the schema is missing or malformed; missing/invalid user stats
/// yield empty maps.
pub fn load_local_sam_raw(
    steam_path: &Path,
    steam_id: &str,
    app_id: i32,
    language: &str,
) -> Option<LocalSamRaw> {
    let account_id32 = (steam_id.parse::<u64>().ok()? & 0xFFFF_FFFF) as u32;
    let stats_dir = steam_path.join("appcache").join("stats");
    let schema_path = stats_dir.join(format!("UserGameStatsSchema_{app_id}.bin"));
    let schema = parse_schema_file(&schema_path, app_id, language).ok()?;

    let user_path = stats_dir.join(format!("UserGameStats_{account_id32}_{app_id}.bin"));
    let (stat_values, unlock_times) = if user_path.is_file() {
        read_local_user_stats_file(&user_path).unwrap_or_default()
    } else {
        (HashMap::new(), HashMap::new())
    };

    Some(LocalSamRaw {
        schema,
        stat_values,
        unlock_times,
    })
}

/// Fills `achievements_total`/`achievements_unlocked` for games that don't
/// already have a known total and have a local binary schema.
pub fn enrich_games_with_local_achievement_counts(
    steam_path: &Path,
    steam_id: &str,
    games: &mut [GameItem],
) {
    let Ok(steam_id64) = steam_id.parse::<u64>() else {
        return;
    };
    let stats_dir = steam_path.join("appcache").join("stats");
    if !stats_dir.is_dir() {
        return;
    }
    let account_id32 = (steam_id64 & 0xFFFF_FFFF) as u32;

    for game in games.iter_mut() {
        if game.achievements_total.is_some() {
            continue;
        }
        let schema_path = stats_dir.join(format!("UserGameStatsSchema_{}.bin", game.app_id));
        if !schema_path.is_file() {
            continue;
        }
        let Ok(schema) = parse_schema_file(&schema_path, game.app_id, "en-US") else {
            continue;
        };
        if schema.achievements.is_empty() {
            continue;
        }

        game.achievements_total = Some(schema.achievements.len() as i32);
        let user_path = stats_dir.join(format!("UserGameStats_{account_id32}_{}.bin", game.app_id));
        if !user_path.is_file() {
            continue;
        }
        let (stat_values, unlock_times) =
            read_local_user_stats_file(&user_path).unwrap_or_default();
        let mut unlocked = 0i32;
        for achievement in &schema.achievements {
            let u_stat = achievement.stat_id as u32;
            let has_bit = achievement.bit_index < 32
                && stat_values
                    .get(&u_stat)
                    .is_some_and(|mask| (mask & (1u32 << achievement.bit_index)) != 0);
            let has_time = unlock_times
                .get(&(u_stat, achievement.bit_index))
                .is_some_and(|ts| *ts > 0);
            if has_bit || has_time {
                unlocked += 1;
            }
        }
        game.achievements_unlocked = Some(unlocked);
    }
}

/// Merges remote-owned games with locally installed games. Remote entries are
/// the base; local metadata improves names and last-played timestamps.
pub fn merge_games(remote: Vec<GameItem>, local: Vec<GameItem>) -> Vec<GameItem> {
    let mut merged: HashMap<i32, GameItem> = HashMap::new();
    for game in remote {
        if game.app_id > 0 && !is_excluded_app_id(game.app_id) {
            merged.insert(game.app_id, game);
        }
    }

    for local_game in local {
        if local_game.app_id <= 0 || is_excluded_app_id(local_game.app_id) {
            continue;
        }
        if let Some(existing) = merged.get_mut(&local_game.app_id) {
            if existing.name.trim().is_empty() || existing.name.starts_with("App ") {
                existing.name = local_game.name;
            }
            if local_game.last_played_unix > existing.last_played_unix {
                existing.last_played_unix = local_game.last_played_unix;
            }
        } else {
            merged.insert(local_game.app_id, local_game);
        }
    }

    let mut games: Vec<GameItem> = merged.into_values().collect();
    games.sort_by(|left, right| {
        right
            .playtime_minutes
            .cmp(&left.playtime_minutes)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    games
}

fn game_item_from_webapi_json(item: &Value) -> Option<GameItem> {
    let app_id = item
        .get("appid")?
        .as_i64()
        .and_then(|value| i32::try_from(value).ok())?;
    if app_id <= 0 {
        return None;
    }
    let name = match item.get("name").and_then(Value::as_str) {
        Some(raw) if !raw.trim().is_empty() => raw.to_string(),
        _ => format!("App {app_id}"),
    };
    let playtime_minutes = item
        .get("playtime_forever")
        .and_then(Value::as_i64)
        .and_then(|value| i32::try_from(value).ok())
        .unwrap_or(0);
    let last_played_unix = item
        .get("rtime_last_played")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    Some(empty_game_item(
        app_id,
        name,
        playtime_minutes,
        last_played_unix,
    ))
}

/// Parses `IPlayerService/GetOwnedGames` JSON.
pub fn parse_webapi_owned_games(json: &Value) -> Vec<GameItem> {
    let Some(games) = json
        .get("response")
        .and_then(|response| response.get("games"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    games
        .iter()
        .filter_map(game_item_from_webapi_json)
        .collect()
}

#[derive(Clone, Copy)]
enum XmlGameField {
    AppId,
    Name,
    Hours,
}

fn is_xml_tag(name: &str, expected: &str) -> bool {
    name.eq_ignore_ascii_case(expected)
}

fn append_xml_game_text(
    field: Option<XmlGameField>,
    text: &str,
    current: &mut Option<(String, String, String)>,
) {
    let Some((app_id, name, hours)) = current.as_mut() else {
        return;
    };
    match field {
        Some(XmlGameField::AppId) => app_id.push_str(text),
        Some(XmlGameField::Name) => name.push_str(text),
        Some(XmlGameField::Hours) => hours.push_str(text),
        None => {}
    }
}

fn finish_xml_game(app_id_raw: &str, name_raw: &str, hours_raw: &str) -> Option<GameItem> {
    let app_id = app_id_raw.trim().parse::<i32>().ok()?;
    if app_id <= 0 {
        return None;
    }
    let name = name_raw.trim();
    let name = if name.is_empty() {
        format!("App {app_id}")
    } else {
        name.to_string()
    };
    let hours_clean: String = hours_raw.chars().filter(|ch| *ch != ',').collect();
    let hours_clean = hours_clean.trim();
    let playtime_minutes = if hours_clean.is_empty() {
        0
    } else {
        match hours_clean.parse::<f64>() {
            Ok(hours) if hours.is_finite() => (hours * 60.0).round() as i32,
            _ => 0,
        }
    };
    Some(empty_game_item(app_id, name, playtime_minutes, 0))
}

/// Parses Steam Community profile games XML (`<games><game>...`).
pub fn parse_community_games_xml(xml: &str) -> Vec<GameItem> {
    parse_community_games_xml_inner(xml).unwrap_or_default()
}

fn parse_community_games_xml_inner(xml: &str) -> Result<Vec<GameItem>, ()> {
    let trimmed = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut reader = Reader::from_str(trimmed);
    reader.config_mut().trim_text(false);

    let mut games = Vec::new();
    let mut field_stack: Vec<Option<XmlGameField>> = Vec::new();
    let mut current: Option<(String, String, String)> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                let name = element.name();
                if is_xml_tag(name.as_ref(), "game") {
                    current = Some((String::new(), String::new(), String::new()));
                    field_stack.push(None);
                } else {
                    let field = if is_xml_tag(name.as_ref(), "appID") {
                        Some(XmlGameField::AppId)
                    } else if is_xml_tag(name.as_ref(), "name") {
                        Some(XmlGameField::Name)
                    } else if is_xml_tag(name.as_ref(), "hoursOnRecord") {
                        Some(XmlGameField::Hours)
                    } else {
                        None
                    };
                    field_stack.push(field);
                }
            }
            Ok(Event::Empty(_)) => {}
            Ok(Event::End(element)) => {
                field_stack.pop();
                if is_xml_tag(element.name().as_ref(), "game") {
                    if let Some((app_id, name, hours)) = current.take() {
                        if let Some(game) = finish_xml_game(&app_id, &name, &hours) {
                            games.push(game);
                        }
                    }
                }
            }
            Ok(Event::Text(text)) => {
                append_xml_game_text(
                    field_stack.last().copied().flatten(),
                    text.xml10_content().as_ref(),
                    &mut current,
                );
            }
            Ok(Event::CData(text)) => {
                append_xml_game_text(
                    field_stack.last().copied().flatten(),
                    text.into_inner().as_ref(),
                    &mut current,
                );
            }
            Ok(Event::GeneralRef(reference)) => {
                let resolved = match reference.resolve_char_ref() {
                    Ok(Some(ch)) => ch.to_string(),
                    Ok(None) => resolve_xml_entity(&reference).ok_or(())?.to_string(),
                    Err(_) => return Err(()),
                };
                append_xml_game_text(
                    field_stack.last().copied().flatten(),
                    &resolved,
                    &mut current,
                );
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => return Err(()),
        }
    }

    Ok(games)
}

fn find_ignore_ascii_case(haystack: &str, needle: &str) -> Option<usize> {
    let haystack_bytes = haystack.as_bytes();
    let needle_bytes = needle.as_bytes();
    if needle_bytes.is_empty() {
        return Some(0);
    }
    if haystack_bytes.len() < needle_bytes.len() {
        return None;
    }
    haystack_bytes
        .windows(needle_bytes.len())
        .position(|window| window.eq_ignore_ascii_case(needle_bytes))
}

fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn decode_html_entity(entity: &str) -> Option<char> {
    match entity {
        "quot" => Some('"'),
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{00a0}'),
        _ => {
            let numeric = entity.strip_prefix('#')?;
            let code = if let Some(hex) = numeric.strip_prefix(['x', 'X']) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                numeric.parse::<u32>().ok()?
            };
            char::from_u32(code)
        }
    }
}

fn html_unescape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        if ch != '&' {
            out.push(ch);
            continue;
        }
        let rest = &input[index + 1..];
        let Some(semicolon) = rest.find(';') else {
            out.push(ch);
            continue;
        };
        if semicolon > 12 {
            out.push(ch);
            continue;
        }
        let entity = &rest[..semicolon];
        if let Some(decoded) = decode_html_entity(entity) {
            out.push(decoded);
            let target = index + 1 + semicolon + 1;
            while let Some(&(next_index, _)) = chars.peek() {
                if next_index < target {
                    chars.next();
                } else {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Extracts the embedded `data-profile-gameslist` JSON from a Steam Community
/// games HTML page and parses its `rgGames` array.
pub fn parse_community_games_html_json(html: &str) -> Vec<GameItem> {
    const MARKER: &str = "data-profile-gameslist=\"";
    let Some(marker_start) = find_ignore_ascii_case(html, MARKER) else {
        return Vec::new();
    };
    let value_start = marker_start + MARKER.len();
    let rest = &html[value_start..];
    let Some(value_end) = rest.find('"') else {
        return Vec::new();
    };
    let decoded = html_unescape(&rest[..value_end]);
    let Ok(json) = serde_json::from_str::<Value>(&decoded) else {
        return Vec::new();
    };
    let Some(games) = json.get("rgGames").and_then(Value::as_array) else {
        return Vec::new();
    };
    games
        .iter()
        .filter_map(game_item_from_webapi_json)
        .collect()
}

fn round_two_decimals(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn lookup_percent_ignore_case(percents: &HashMap<String, f64>, id: &str) -> Option<f64> {
    if let Some(value) = percents.get(id) {
        return Some(*value);
    }
    percents
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(id))
        .map(|(_, value)| *value)
}

fn parse_global_percentages_json(json: &Value) -> HashMap<String, f64> {
    let mut percents = HashMap::new();
    let Some(achievements) = json
        .get("achievementpercentages")
        .and_then(|root| root.get("achievements"))
        .and_then(Value::as_array)
    else {
        return percents;
    };
    for item in achievements {
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        if name.trim().is_empty() {
            continue;
        }
        let Some(percent) = item.get("percent").and_then(|percent| {
            if let Some(value) = percent.as_f64() {
                Some(value)
            } else {
                percent
                    .as_str()
                    .and_then(|raw| raw.trim().parse::<f64>().ok())
            }
        }) else {
            continue;
        };
        if percent.is_finite() {
            percents.insert(name.to_string(), percent);
        }
    }
    percents
}

/// Parses the three Steam Web API SAM payloads into `GameSamData`, mirroring
/// the C# `TryLoadWebApiSamDataAsync` assembly logic.
pub fn parse_webapi_sam(
    schema_json: &Value,
    player_json: &Value,
    global_percents: &HashMap<String, f64>,
    app_id: i32,
    fallback_name: &str,
) -> Option<GameSamData> {
    let game = schema_json.get("game")?.as_object()?;

    let mut unlocked: HashMap<String, (bool, i64)> = HashMap::new();
    if let Some(player_achievements) = player_json
        .get("playerstats")
        .and_then(|stats| stats.get("achievements"))
        .and_then(Value::as_array)
    {
        for item in player_achievements {
            let Some(api_name) = item.get("apiname").and_then(Value::as_str) else {
                continue;
            };
            if api_name.trim().is_empty() {
                continue;
            }
            let achieved = item.get("achieved").and_then(Value::as_i64) == Some(1);
            let unlock_time = item.get("unlocktime").and_then(Value::as_i64).unwrap_or(0);
            unlocked.insert(api_name.to_ascii_lowercase(), (achieved, unlock_time));
        }
    }

    let schema_game_name = game
        .get("gameName")
        .and_then(Value::as_str)
        .unwrap_or(fallback_name);
    let game_name = if fallback_name.trim().is_empty() {
        schema_game_name.to_string()
    } else {
        fallback_name.to_string()
    };

    let mut achievements = Vec::new();
    let mut stats = Vec::new();

    if let Some(available) = game.get("availableGameStats") {
        if let Some(achievement_array) = available.get("achievements").and_then(Value::as_array) {
            let mut idx: i32 = 0;
            for item in achievement_array {
                let id = item.get("name").and_then(Value::as_str).unwrap_or("");
                if id.trim().is_empty() {
                    continue;
                }
                let display = item
                    .get("displayName")
                    .and_then(Value::as_str)
                    .unwrap_or(id);
                let description = item
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let icon = item.get("icon").and_then(Value::as_str).unwrap_or("");
                let icon_gray = item.get("icongray").and_then(Value::as_str).unwrap_or(icon);
                let hidden = item.get("hidden").and_then(Value::as_i64) == Some(1);
                let (achieved, unlock_time) = match unlocked.get(&id.to_ascii_lowercase()).copied()
                {
                    Some((true, timestamp)) => (true, timestamp),
                    _ => (false, 0),
                };
                let global_percent =
                    lookup_percent_ignore_case(global_percents, id).map(round_two_decimals);

                achievements.push(AchievementItem {
                    id: id.to_string(),
                    bit_index: idx % 32,
                    stat_id: idx / 32,
                    name: display.to_string(),
                    description: description.to_string(),
                    icon_unlocked: icon.to_string(),
                    icon_locked: icon_gray.to_string(),
                    achieved,
                    unlock_time_unix: unlock_time,
                    global_percent,
                    hidden,
                    protected_by_server: false,
                });
                idx += 1;
            }
        }

        if let Some(stat_array) = available.get("stats").and_then(Value::as_array) {
            let mut stat_num = 1;
            for item in stat_array {
                let id = item.get("name").and_then(Value::as_str).unwrap_or("");
                if id.trim().is_empty() {
                    continue;
                }
                let display = item
                    .get("displayName")
                    .and_then(Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or(id);
                let default_value = item
                    .get("defaultvalue")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);

                stats.push(StatItem {
                    id: id.to_string(),
                    stat_num,
                    name: display.to_string(),
                    kind: "int".to_string(),
                    value: default_value,
                    increment_only: false,
                    protected_by_server: false,
                });
                stat_num += 1;
            }
        }
    }

    Some(GameSamData {
        app_id,
        game_name,
        achievements,
        stats,
        source: "web_api".to_string(),
    })
}

fn build_url(base: &str, query: &[(&str, &str)]) -> Option<String> {
    let mut url = reqwest::Url::parse(base).ok()?;
    {
        let mut pairs = url.query_pairs_mut();
        for (key, value) in query {
            pairs.append_pair(key, value);
        }
    }
    Some(url.to_string())
}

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

    pub fn scan_installed_games(&self) -> Vec<GameItem> {
        let Some(steam_path) = self.steam_install_path() else {
            return Vec::new();
        };
        scan_installed_games(&steam_path)
    }

    pub fn load_local_sam_raw_for(
        &self,
        steam_id: &str,
        app_id: i32,
        language: &str,
    ) -> Option<LocalSamRaw> {
        let steam_path = self.steam_install_path()?;
        load_local_sam_raw(&steam_path, steam_id, app_id, language)
    }

    pub fn enrich_local_achievement_counts(&self, steam_id: &str, games: &mut [GameItem]) {
        let Some(steam_path) = self.steam_install_path() else {
            return;
        };
        enrich_games_with_local_achievement_counts(&steam_path, steam_id, games);
    }

    pub async fn fetch_remote_owned_games(
        &self,
        steam_id: &str,
        web_api_key: Option<&str>,
    ) -> Vec<GameItem> {
        if steam_id.trim().is_empty() {
            return Vec::new();
        }

        if let Some(api_key) = web_api_key.map(str::trim).filter(|key| !key.is_empty()) {
            if let Some(list) = self.fetch_owned_games_via_web_api(steam_id, api_key).await {
                if !list.is_empty() {
                    return list;
                }
            }
        }

        self.fetch_owned_games_via_community(steam_id).await
    }

    async fn fetch_owned_games_via_web_api(
        &self,
        steam_id: &str,
        api_key: &str,
    ) -> Option<Vec<GameItem>> {
        let url = build_url(
            "https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/",
            &[
                ("key", api_key),
                ("steamid", steam_id),
                ("include_appinfo", "1"),
                ("include_played_free_games", "1"),
                ("format", "json"),
            ],
        )?;
        let json = self.http.get_json(&url, REMOTE_FETCH_TIMEOUT).await.ok()?;
        Some(parse_webapi_owned_games(&json))
    }

    async fn fetch_owned_games_via_community(&self, steam_id: &str) -> Vec<GameItem> {
        let url = format!("https://steamcommunity.com/profiles/{steam_id}/games?tab=all&xml=1");
        let Ok(body) = self.http.get_text(&url, REMOTE_FETCH_TIMEOUT).await else {
            return Vec::new();
        };
        if body.trim().is_empty() {
            return Vec::new();
        }

        let trimmed = body.trim_start();
        let mut games = Vec::new();
        if trimmed.starts_with('<') && !starts_with_ignore_ascii_case(trimmed, "<!DOCTYPE html") {
            games = parse_community_games_xml(&body);
        }

        if games.is_empty() && find_ignore_ascii_case(&body, "data-profile-gameslist").is_some() {
            games = parse_community_games_html_json(&body);
        }
        games
    }

    pub async fn fetch_web_api_sam(
        &self,
        steam_id: &str,
        app_id: i32,
        fallback_name: &str,
        language: &str,
        api_key: &str,
    ) -> Option<GameSamData> {
        if api_key.trim().is_empty() {
            return None;
        }
        let steam_lang = if language.eq_ignore_ascii_case("vi-VN") {
            "vietnamese"
        } else {
            "english"
        };
        let app_id_str = app_id.to_string();
        let schema_url = build_url(
            "https://api.steampowered.com/ISteamUserStats/GetSchemaForGame/v2/",
            &[("key", api_key), ("appid", &app_id_str), ("l", steam_lang)],
        )?;
        let schema_json = self
            .http
            .get_json(&schema_url, REMOTE_FETCH_TIMEOUT)
            .await
            .ok()?;

        let player_json = match build_url(
            "https://api.steampowered.com/ISteamUserStats/GetPlayerAchievements/v1/",
            &[
                ("key", api_key),
                ("steamid", steam_id),
                ("appid", &app_id_str),
            ],
        ) {
            Some(player_url) => self
                .http
                .get_json(&player_url, REMOTE_FETCH_TIMEOUT)
                .await
                .unwrap_or(Value::Null),
            None => Value::Null,
        };

        let percents = match build_url(
            "https://api.steampowered.com/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/",
            &[("gameid", &app_id_str)],
        ) {
            Some(global_url) => match self
                .http
                .get_json(&global_url, REMOTE_FETCH_TIMEOUT)
                .await
            {
                Ok(json) => parse_global_percentages_json(&json),
                Err(_) => HashMap::new(),
            },
            None => HashMap::new(),
        };

        parse_webapi_sam(&schema_json, &player_json, &percents, app_id, fallback_name)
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

    fn write_fixture(path: &Path, content: impl AsRef<[u8]>) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    fn make_game(app_id: i32, name: &str, playtime: i32, last_played: i64) -> GameItem {
        GameItem {
            app_id,
            name: name.to_string(),
            playtime_minutes: playtime,
            last_played_unix: last_played,
            achievements_unlocked: None,
            achievements_total: None,
            card_drops_remaining: None,
            cover_url: None,
            header_url: None,
            hero_url: None,
        }
    }

    fn manifest(app_id: i32, name: Option<&str>, last_played: i64) -> String {
        let name_line = name
            .map(|n| format!("\"name\" \"{n}\"\n"))
            .unwrap_or_default();
        format!(
            "\"AppState\"\n{{\n\"appid\" \"{app_id}\"\n{name_line}\"LastPlayed\" \"{last_played}\"\n}}\n"
        )
    }

    #[test]
    fn scan_installed_games_reads_root_and_library_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let steam = tmp.path().join("steam");
        let root_apps = steam.join("steamapps");
        write_fixture(
            &root_apps.join("appmanifest_730.acf"),
            manifest(730, Some("Zeta Game"), 100),
        );
        write_fixture(
            &root_apps.join("appmanifest_440.acf"),
            manifest(440, Some("Alpha Game"), 50),
        );
        write_fixture(
            &root_apps.join("appmanifest_1000.acf"),
            manifest(1000, None, 12),
        );
        write_fixture(
            &root_apps.join("appmanifest_228980.acf"),
            manifest(228980, Some("Steamworks Common Redistributables"), 0),
        );
        write_fixture(
            &root_apps.join("appmanifest_250820.acf"),
            manifest(250820, Some("SteamVR"), 0),
        );

        let lib2 = tmp.path().join("library-two");
        write_fixture(
            &lib2.join("steamapps/appmanifest_620.acf"),
            manifest(620, Some("beta Game"), 70),
        );
        // Duplicate app id in a later library: later manifest wins.
        write_fixture(
            &lib2.join("steamapps/appmanifest_730.acf"),
            manifest(730, Some("Zeta Updated"), 200),
        );
        let missing_lib = tmp.path().join("missing-library");
        write_fixture(
            &root_apps.join("libraryfolders.vdf"),
            format!(
                "\"libraryfolders\"\n{{\n  \"0\" {{ \"path\" \"{}\" }}\n  \"1\" {{ \"path\" \"{}\" }}\n}}\n",
                lib2.display(),
                missing_lib.display()
            ),
        );

        let games = scan_installed_games(&steam);
        let names: Vec<&str> = games.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["Alpha Game", "App 1000", "beta Game", "Zeta Updated"]
        );
        let ids: Vec<i32> = games.iter().map(|g| g.app_id).collect();
        assert_eq!(ids, vec![440, 1000, 620, 730]);
        assert!(!ids.contains(&228980));
        assert!(!ids.contains(&250820));
        let cs = games.iter().find(|g| g.app_id == 730).unwrap();
        assert_eq!(cs.last_played_unix, 200);
        assert_eq!(cs.playtime_minutes, 0);
        assert!(games
            .iter()
            .any(|g| g.name == "beta Game" && g.last_played_unix == 70));

        assert!(scan_installed_games(&tmp.path().join("does-not-exist")).is_empty());
    }

    #[test]
    fn scan_installed_games_supports_legacy_library_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let steam = tmp.path().join("steam");
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        let legacy = tmp.path().join("legacy-lib");
        write_fixture(
            &legacy.join("steamapps/appmanifest_999.acf"),
            manifest(999, Some("Legacy Game"), 33),
        );
        write_fixture(
            &steam.join("steamapps/libraryfolders.vdf"),
            format!(
                "\"LibraryFolders\"\n{{\n  \"TimeNextStatsReport\" \"123456\"\n  \"1\" \"{}\"\n}}\n",
                legacy.display()
            ),
        );

        let games = scan_installed_games(&steam);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].app_id, 999);
        assert_eq!(games[0].name, "Legacy Game");
        assert_eq!(games[0].last_played_unix, 33);
    }

    fn bi_str(v: &str) -> Vec<u8> {
        let mut bytes = v.as_bytes().to_vec();
        bytes.push(0);
        bytes
    }

    fn bi_entry_str(name: &str, val: &str) -> Vec<u8> {
        let mut bytes = vec![1];
        bytes.extend(bi_str(name));
        bytes.extend(bi_str(val));
        bytes
    }

    fn bi_entry_i32(name: &str, val: i32) -> Vec<u8> {
        let mut bytes = vec![2];
        bytes.extend(bi_str(name));
        bytes.extend(val.to_le_bytes());
        bytes
    }

    fn bi_entry_i64(name: &str, val: i64) -> Vec<u8> {
        let mut bytes = vec![10];
        bytes.extend(bi_str(name));
        bytes.extend(val.to_le_bytes());
        bytes
    }

    fn bi_container(name: &str, children: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = vec![0];
        bytes.extend(bi_str(name));
        for child in children {
            bytes.extend(child);
        }
        bytes.push(8);
        bytes
    }

    fn bi_root(children: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for child in children {
            bytes.extend(child);
        }
        bytes.push(8);
        bytes
    }

    fn schema_fixture() -> Vec<u8> {
        bi_root(&[bi_container(
            "100",
            &[
                bi_container(
                    "stats",
                    &[
                        bi_container(
                            "12",
                            &[
                                bi_entry_str("type", "ACHIEVEMENTS"),
                                bi_container(
                                    "bits",
                                    &[
                                        bi_container("0", &[bi_entry_str("name", "ACH_ONE")]),
                                        bi_container("1", &[bi_entry_str("name", "ACH_TWO")]),
                                    ],
                                ),
                            ],
                        ),
                        bi_container(
                            "11",
                            &[
                                bi_entry_str("type", "INT"),
                                bi_entry_str("name", "Score"),
                                bi_entry_str("default", "3"),
                            ],
                        ),
                    ],
                ),
                bi_entry_str("gamename", "Fixture Game"),
            ],
        )])
    }

    fn user_stats_fixture() -> Vec<u8> {
        bi_root(&[bi_container(
            "stats",
            &[bi_container(
                "12",
                &[
                    bi_entry_i32("data", 1),
                    bi_container("AchievementTimes", &[bi_entry_i64("1", 1_700_000_000)]),
                ],
            )],
        )])
    }

    #[test]
    fn load_local_sam_raw_reads_schema_and_user_stats() {
        let tmp = tempfile::tempdir().unwrap();
        let stats_dir = tmp.path().join("appcache/stats");
        write_fixture(
            &stats_dir.join("UserGameStatsSchema_100.bin"),
            schema_fixture(),
        );
        write_fixture(
            &stats_dir.join("UserGameStatsSchema_200.bin"),
            schema_fixture(),
        );
        write_fixture(&stats_dir.join("UserGameStatsSchema_300.bin"), [99u8]);

        let steam_id = "76561197960278073";
        let account_id32 = (steam_id.parse::<u64>().unwrap() & 0xFFFF_FFFF) as u32;
        write_fixture(
            &stats_dir.join(format!("UserGameStats_{account_id32}_100.bin")),
            user_stats_fixture(),
        );

        let raw = load_local_sam_raw(tmp.path(), steam_id, 100, "en-US").unwrap();
        assert_eq!(raw.schema.game_name, "Fixture Game");
        assert_eq!(raw.schema.achievements.len(), 2);
        assert_eq!(raw.schema.stats.len(), 1);
        assert_eq!(raw.schema.stats[0].id, "Score");
        assert_eq!(raw.stat_values.get(&12), Some(&1));
        assert_eq!(raw.unlock_times.get(&(12, 1)), Some(&1_700_000_000));

        // Schema present, user stats file missing: empty maps.
        let raw = load_local_sam_raw(tmp.path(), steam_id, 200, "en-US").unwrap();
        assert!(raw.stat_values.is_empty());
        assert!(raw.unlock_times.is_empty());

        // Missing schema and malformed schema both yield None.
        assert!(load_local_sam_raw(tmp.path(), steam_id, 999, "en-US").is_none());
        assert!(load_local_sam_raw(tmp.path(), steam_id, 300, "en-US").is_none());
        // Invalid SteamID cannot be turned into an account id.
        assert!(load_local_sam_raw(tmp.path(), "not-a-steamid", 100, "en-US").is_none());
    }

    #[test]
    fn enrich_games_with_local_achievement_counts_sets_total_and_unlocked() {
        let tmp = tempfile::tempdir().unwrap();
        let stats_dir = tmp.path().join("appcache/stats");
        write_fixture(
            &stats_dir.join("UserGameStatsSchema_100.bin"),
            schema_fixture(),
        );
        write_fixture(
            &stats_dir.join("UserGameStatsSchema_200.bin"),
            schema_fixture(),
        );

        let steam_id = "76561197960278073";
        let account_id32 = (steam_id.parse::<u64>().unwrap() & 0xFFFF_FFFF) as u32;
        write_fixture(
            &stats_dir.join(format!("UserGameStats_{account_id32}_100.bin")),
            user_stats_fixture(),
        );

        let preset = GameItem {
            achievements_total: Some(9),
            ..make_game(100, "Preset", 0, 0)
        };
        let mut games = vec![
            make_game(100, "Has Everything", 0, 0),
            make_game(200, "Schema Only", 0, 0),
            make_game(999, "No Schema", 0, 0),
            preset,
        ];
        enrich_games_with_local_achievement_counts(tmp.path(), steam_id, &mut games);

        assert_eq!(games[0].achievements_total, Some(2));
        assert_eq!(games[0].achievements_unlocked, Some(2));
        assert_eq!(games[1].achievements_total, Some(2));
        assert_eq!(games[1].achievements_unlocked, None);
        assert_eq!(games[2].achievements_total, None);
        assert_eq!(games[2].achievements_unlocked, None);
        assert_eq!(games[3].achievements_total, Some(9));
        assert_eq!(games[3].achievements_unlocked, None);
    }

    #[test]
    fn merge_games_prefers_remote_playtime_but_keeps_best_local_fields() {
        let remote = vec![
            make_game(10, "App 10", 60, 100),
            make_game(20, "Portal", 30, 50),
            make_game(40, "", 100, 10),
            make_game(228980, "Excluded Remote", 0, 0),
            make_game(0, "Invalid", 0, 0),
        ];
        let local = vec![
            make_game(10, "Local Ten", 0, 200),
            make_game(20, "Portal Local", 0, 20),
            make_game(30, "Alpha", 0, 70),
            make_game(40, "Fallback Name", 0, 30),
            make_game(250820, "Excluded Local", 0, 0),
        ];

        let merged = merge_games(remote, local);
        let ids: Vec<i32> = merged.iter().map(|g| g.app_id).collect();
        // Sorted by playtime desc, then name case-insensitive.
        assert_eq!(ids, vec![40, 10, 20, 30]);

        let g40 = merged.iter().find(|g| g.app_id == 40).unwrap();
        assert_eq!(g40.name, "Fallback Name");
        assert_eq!(g40.playtime_minutes, 100);
        assert_eq!(g40.last_played_unix, 30);

        let g10 = merged.iter().find(|g| g.app_id == 10).unwrap();
        assert_eq!(g10.name, "Local Ten");
        assert_eq!(g10.playtime_minutes, 60);
        assert_eq!(g10.last_played_unix, 200);

        let g20 = merged.iter().find(|g| g.app_id == 20).unwrap();
        assert_eq!(g20.name, "Portal");
        assert_eq!(g20.playtime_minutes, 30);
        assert_eq!(g20.last_played_unix, 50);

        let g30 = merged.iter().find(|g| g.app_id == 30).unwrap();
        assert_eq!(g30.name, "Alpha");
        assert!(!merged
            .iter()
            .any(|g| g.app_id == 228980 || g.app_id == 250820));
    }

    #[test]
    fn parse_webapi_owned_games_fixture_and_malformed() {
        let json = serde_json::json!({
            "response": {
                "games": [
                    {"appid": 730, "name": "CS2", "playtime_forever": 120, "rtime_last_played": 1700},
                    {"appid": 10, "playtime_forever": 0},
                    {"appid": 0, "name": "zero"},
                    {"appid": -5, "name": "negative"},
                    {"appid": "bad", "name": "string id"}
                ]
            }
        });
        let games = parse_webapi_owned_games(&json);
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].app_id, 730);
        assert_eq!(games[0].name, "CS2");
        assert_eq!(games[0].playtime_minutes, 120);
        assert_eq!(games[0].last_played_unix, 1700);
        assert_eq!(games[1].app_id, 10);
        assert_eq!(games[1].name, "App 10");

        assert!(parse_webapi_owned_games(&serde_json::Value::Null).is_empty());
        assert!(parse_webapi_owned_games(&serde_json::json!({})).is_empty());
        assert!(parse_webapi_owned_games(&serde_json::json!({"response": {}})).is_empty());
        assert!(
            parse_webapi_owned_games(&serde_json::json!({"response": {"games": "nope"}}))
                .is_empty()
        );
    }

    #[test]
    fn parse_community_games_xml_fixture_and_malformed() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<gamesList>
  <games>
    <game>
      <appID>440</appID>
      <name>Team Fortress &amp; 2</name>
      <hoursOnRecord>1,234.5</hoursOnRecord>
    </game>
    <game>
      <appID>620</appID>
      <name>Portal 2</name>
      <hoursOnRecord>2.01</hoursOnRecord>
    </game>
    <game>
      <appID>0</appID>
      <name>Invalid</name>
    </game>
  </games>
</gamesList>"#;
        let games = parse_community_games_xml(xml);
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].app_id, 440);
        assert_eq!(games[0].name, "Team Fortress & 2");
        assert_eq!(games[0].playtime_minutes, 74_070);
        assert_eq!(games[1].app_id, 620);
        assert_eq!(games[1].playtime_minutes, 121);
        assert_eq!(games[1].last_played_unix, 0);

        assert!(parse_community_games_xml("not xml <<<").is_empty());
        assert!(
            parse_community_games_xml("<games><game><appID>abc</appID></game></games>").is_empty()
        );
        assert!(parse_community_games_xml("").is_empty());
    }

    #[test]
    fn parse_community_games_html_json_fixture_and_malformed() {
        let html = r#"<html><body>
<div id="games" data-profile-gameslist="{&quot;rgGames&quot;:[{&quot;appid&quot;:730,&quot;name&quot;:&quot;Counter-Strike 2&quot;,&quot;playtime_forever&quot;:90,&quot;rtime_last_played&quot;:1700000000},{&quot;appid&quot;:10}]}"></div>
</body></html>"#;
        let games = parse_community_games_html_json(html);
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].app_id, 730);
        assert_eq!(games[0].name, "Counter-Strike 2");
        assert_eq!(games[0].playtime_minutes, 90);
        assert_eq!(games[0].last_played_unix, 1_700_000_000);
        assert_eq!(games[1].app_id, 10);
        assert_eq!(games[1].name, "App 10");
        assert_eq!(games[1].playtime_minutes, 0);

        assert!(parse_community_games_html_json("<html></html>").is_empty());
        assert!(parse_community_games_html_json(
            r#"<div data-profile-gameslist="{&quot;rgGames&quot;: not-json}"></div>"#
        )
        .is_empty());
        assert!(parse_community_games_html_json("").is_empty());
    }

    #[test]
    fn parse_webapi_sam_fixture() {
        let schema = serde_json::json!({
            "game": {
                "gameName": "Schema Game",
                "availableGameStats": {
                    "achievements": [
                        {
                            "name": "ACH_ONE",
                            "displayName": "First",
                            "description": "Do it",
                            "icon": "http://i/u.jpg",
                            "icongray": "http://i/g.jpg",
                            "hidden": 1
                        },
                        {
                            "name": "ACH_TWO",
                            "displayName": "Second"
                        }
                    ],
                    "stats": [
                        {"name": "STAT_ONE", "displayName": "Score", "defaultvalue": 7},
                        {"name": "STAT_TWO", "defaultvalue": "notnum"},
                        {"name": ""}
                    ]
                }
            }
        });
        let player = serde_json::json!({
            "playerstats": {
                "achievements": [
                    {"apiname": "ACH_ONE", "achieved": 1, "unlocktime": 1700000000},
                    {"apiname": "ACH_TWO", "achieved": 0, "unlocktime": 123}
                ]
            }
        });
        let mut percents = HashMap::new();
        percents.insert("ACH_ONE".to_string(), 12.3456);
        percents.insert("ach_two".to_string(), 50.0);

        let sam = parse_webapi_sam(&schema, &player, &percents, 730, "Fallback").unwrap();
        assert_eq!(sam.app_id, 730);
        assert_eq!(sam.game_name, "Fallback");
        assert_eq!(sam.source, "web_api");
        assert_eq!(sam.achievements.len(), 2);
        let first = &sam.achievements[0];
        assert_eq!(first.id, "ACH_ONE");
        assert_eq!(first.bit_index, 0);
        assert_eq!(first.stat_id, 0);
        assert_eq!(first.name, "First");
        assert_eq!(first.description, "Do it");
        assert_eq!(first.icon_unlocked, "http://i/u.jpg");
        assert_eq!(first.icon_locked, "http://i/g.jpg");
        assert!(first.achieved);
        assert_eq!(first.unlock_time_unix, 1_700_000_000);
        assert_eq!(first.global_percent, Some(12.35));
        assert!(first.hidden);
        assert!(!first.protected_by_server);
        let second = &sam.achievements[1];
        assert_eq!(second.id, "ACH_TWO");
        assert_eq!(second.bit_index, 1);
        assert_eq!(second.stat_id, 0);
        assert_eq!(second.name, "Second");
        assert_eq!(second.icon_unlocked, "");
        assert_eq!(second.icon_locked, "");
        assert!(!second.achieved);
        assert_eq!(second.unlock_time_unix, 0);
        assert_eq!(second.global_percent, Some(50.0));
        assert!(!second.hidden);

        assert_eq!(sam.stats.len(), 2);
        let stat = &sam.stats[0];
        assert_eq!(stat.id, "STAT_ONE");
        assert_eq!(stat.stat_num, 1);
        assert_eq!(stat.name, "Score");
        assert_eq!(stat.kind, "int");
        assert_eq!(stat.value, 7.0);
        assert!(!stat.increment_only);
        assert!(!stat.protected_by_server);
        let stat2 = &sam.stats[1];
        assert_eq!(stat2.id, "STAT_TWO");
        assert_eq!(stat2.stat_num, 2);
        assert_eq!(stat2.name, "STAT_TWO");
        assert_eq!(stat2.value, 0.0);

        // Empty fallback keeps the schema game name; missing player stats is fine.
        let sam = parse_webapi_sam(
            &schema,
            &serde_json::Value::Null,
            &HashMap::new(),
            730,
            "  ",
        )
        .unwrap();
        assert_eq!(sam.game_name, "Schema Game");
        assert!(!sam.achievements[0].achieved);
        assert_eq!(sam.achievements[0].global_percent, None);

        // Missing/non-object game yields None.
        assert!(parse_webapi_sam(&serde_json::json!({}), &player, &percents, 730, "F").is_none());
        assert!(parse_webapi_sam(
            &serde_json::json!({"game": null}),
            &player,
            &percents,
            730,
            "F"
        )
        .is_none());
        assert!(parse_webapi_sam(
            &serde_json::Value::Null,
            &serde_json::Value::Null,
            &HashMap::new(),
            730,
            ""
        )
        .is_none());
    }

    #[test]
    fn parse_webapi_sam_maps_achievement_index_to_stat_block_and_bit() {
        let achievements: Vec<serde_json::Value> = (0..33)
            .map(|i| serde_json::json!({"name": format!("A{i}")}))
            .collect();
        let schema = serde_json::json!({
            "game": {
                "availableGameStats": {
                    "achievements": achievements
                }
            }
        });
        let sam =
            parse_webapi_sam(&schema, &serde_json::Value::Null, &HashMap::new(), 100, "").unwrap();
        assert_eq!(sam.achievements.len(), 33);
        assert_eq!(sam.achievements[31].bit_index, 31);
        assert_eq!(sam.achievements[31].stat_id, 0);
        assert_eq!(sam.achievements[32].bit_index, 0);
        assert_eq!(sam.achievements[32].stat_id, 1);
        assert_eq!(sam.achievements[32].name, "A32");
    }
}
