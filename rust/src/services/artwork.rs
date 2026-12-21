//! 4-tier Steam artwork resolution (PICS common, StoreBrowse, local librarycache, CDN probe).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use steamkit::types::key_value::KeyValue;

use crate::models::GameItem;
use crate::services::http::HttpClient;
use crate::services::local_steam::LocalSteam;

const STORE_ASSETS_BASE: &str = "https://shared.akamai.steamstatic.com/store_item_assets/";
const STORE_BROWSE_URL: &str = "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/";
const STORE_SEARCH_URL: &str = "https://store.steampowered.com/api/storesearch/";
const STORE_BROWSE_TIMEOUT: Duration = Duration::from_secs(12);
const PROBE_TIMEOUT: Duration = Duration::from_millis(3500);
const STORE_SEARCH_TIMEOUT: Duration = Duration::from_secs(5);
const CACHE_TTL_SEC: i64 = 6 * 3600;
const LOCAL_PATHS_TTL: Duration = Duration::from_secs(300);
const STORE_BROWSE_CHUNK_SIZE: usize = 85;
const MAX_CONCURRENCY: usize = 8;
const MAX_TEST_GAMES_TO_SEARCH: usize = 12;
const TEST_SERVER_SUFFIX_PATTERN: &str = r"(?i)(\s*[-–:]\s*(Public Test|Test Server|Experimental Server|Beta Test|Playtest|PTS|Staging|Technical Test|Test))+$";

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CachedArtworkEntry {
    pub cover_url: Option<String>,
    pub header_url: Option<String>,
    pub hero_url: Option<String>,
    pub parent_app_id: i32,
    pub checked_at_unix_sec: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtResolved {
    LocalFile(PathBuf),
    Url(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LocalArtworkPaths {
    pub cover: Option<PathBuf>,
    pub header: Option<PathBuf>,
    pub hero: Option<PathBuf>,
}

pub struct ArtworkResolver {
    http: HttpClient,
    local_steam: Arc<LocalSteam>,
    cache_file: PathBuf,
    cache: Mutex<HashMap<i32, CachedArtworkEntry>>,
    local_paths: Mutex<HashMap<i32, (LocalArtworkPaths, Instant)>>,
    save_lock: Mutex<()>,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct ProbeOutcome {
    cover_url: Option<String>,
    header_url: Option<String>,
    hero_url: Option<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn starts_with_ignore_ascii_case(value: &str, prefix: &str) -> bool {
    value
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn is_http_url(value: &str) -> bool {
    starts_with_ignore_ascii_case(value, "http://")
        || starts_with_ignore_ascii_case(value, "https://")
}

fn has_text(value: &Option<String>) -> bool {
    value.as_deref().is_some_and(|text| !text.trim().is_empty())
}

fn cleaned(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .filter(|text| !text.trim().is_empty())
        .map(ToString::to_string)
}

/// Converts a local artwork file path into the absolute path string stored in
/// [`CachedArtworkEntry`] fields when the local librarycache tier resolves art.
fn local_path_to_string(path: &Path) -> String {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    absolute.to_string_lossy().into_owned()
}

fn local_artwork_outcome(local_paths: &LocalArtworkPaths) -> ProbeOutcome {
    ProbeOutcome {
        cover_url: local_paths.cover.as_deref().map(local_path_to_string),
        header_url: local_paths.header.as_deref().map(local_path_to_string),
        hero_url: local_paths.hero.as_deref().map(local_path_to_string),
    }
}

fn unix_now_sec() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn json_string<'a>(object: &'a Value, property: &str) -> Option<&'a str> {
    object
        .get(property)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
}

fn json_app_id(object: &Value, property: &str) -> Option<i32> {
    object
        .get(property)
        .and_then(Value::as_i64)
        .and_then(|value| i32::try_from(value).ok())
        .filter(|value| *value > 0)
}

/// Strips a trailing test-server suffix from a game title, returning the
/// trimmed base title when the input actually changed.
pub fn strip_test_server_suffix(name: &str) -> Option<String> {
    static REGEX: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let regex =
        REGEX.get_or_init(|| regex::Regex::new(TEST_SERVER_SUFFIX_PATTERN).expect("valid regex"));
    let stripped = regex.replace(name, "");
    let trimmed = stripped.trim();
    if trimmed.is_empty() || trimmed == name.trim() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Lowercases and keeps only Unicode alphanumeric characters.
pub fn normalize_base_title(title: &str) -> String {
    title
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Builds a store asset URL from a StoreBrowse `asset_url_format` and a
/// relative (or absolute) asset path.
pub fn build_store_asset_url(format: &str, relative: &str) -> String {
    if is_http_url(relative) {
        return relative.to_string();
    }
    let rel = relative.trim_start_matches('/');
    let substituted = if format.contains("${FILENAME}") {
        format.replace("${FILENAME}", rel)
    } else {
        format!("steam/apps/{rel}")
    };
    format!("{STORE_ASSETS_BASE}{}", substituted.trim_start_matches('/'))
}

/// Parses `IStoreBrowseService/GetItems/v1` JSON into per-app artwork entries.
pub fn parse_store_browse_items(json: &Value) -> Vec<(i32, CachedArtworkEntry)> {
    let Some(items) = json
        .get("response")
        .and_then(|response| response.get("store_items"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };

    let now = unix_now_sec();
    let mut entries = Vec::new();
    for item in items {
        let Some(app_id) = json_app_id(item, "appid") else {
            continue;
        };
        let Some(assets) = item.get("assets").filter(|assets| assets.is_object()) else {
            continue;
        };

        let default_format = format!("steam/apps/{app_id}/${{FILENAME}}");
        let format = json_string(assets, "asset_url_format").unwrap_or(&default_format);
        let lib_cap = json_string(assets, "library_capsule");
        let lib_cap_2x = json_string(assets, "library_capsule_2x");
        let header = json_string(assets, "header");
        let main_cap = json_string(assets, "main_capsule");
        let small_cap = json_string(assets, "small_capsule");
        let hero = json_string(assets, "library_hero");
        let hero_2x = json_string(assets, "library_hero_2x");

        let cover_rel = lib_cap.or(lib_cap_2x).or(main_cap).or(header);
        let header_rel = header.or(main_cap).or(small_cap).or(lib_cap);
        let hero_rel = hero.or(hero_2x).or(main_cap).or(header);

        if cover_rel.is_none() && header_rel.is_none() && hero_rel.is_none() {
            continue;
        }

        entries.push((
            app_id,
            CachedArtworkEntry {
                cover_url: cover_rel.map(|rel| build_store_asset_url(format, rel)),
                header_url: header_rel.map(|rel| build_store_asset_url(format, rel)),
                hero_url: hero_rel.map(|rel| build_store_asset_url(format, rel)),
                parent_app_id: 0,
                checked_at_unix_sec: now,
            },
        ));
    }
    entries
}

fn collect_artwork_files(dir: &Path, by_file_name: &mut HashMap<String, PathBuf>) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                    let lowered = name.to_lowercase();
                    if !lowered.is_empty() {
                        by_file_name.entry(lowered).or_insert(path);
                    }
                }
            }
        }
    }
}

fn pick_first_match(
    by_file_name: &HashMap<String, PathBuf>,
    preferred_names: &[&str],
) -> Option<PathBuf> {
    preferred_names
        .iter()
        .find_map(|name| by_file_name.get(*name).cloned())
}

fn pick_first_existing_flat(dir: &Path, candidates: &[String]) -> Option<PathBuf> {
    candidates
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

/// Resolves local artwork paths from Steam's `appcache/librarycache`
/// directory, supporting both the modern per-app directory layout and the
/// legacy flat file layout.
pub fn local_artwork_paths(lib_cache_dir: &Path, app_id: i32) -> LocalArtworkPaths {
    let mut paths = LocalArtworkPaths::default();
    if app_id <= 0 {
        return paths;
    }

    let per_app_dir = lib_cache_dir.join(app_id.to_string());
    if per_app_dir.is_dir() {
        let mut by_file_name = HashMap::new();
        collect_artwork_files(&per_app_dir, &mut by_file_name);
        paths.cover = pick_first_match(
            &by_file_name,
            &[
                "library_600x900.jpg",
                "library_capsule.jpg",
                "library_capsule_2x.jpg",
                "header.jpg",
            ],
        );
        paths.header = pick_first_match(
            &by_file_name,
            &[
                "header.jpg",
                "library_header.jpg",
                "library_600x900.jpg",
                "library_capsule.jpg",
            ],
        );
        paths.hero = pick_first_match(
            &by_file_name,
            &[
                "library_hero.jpg",
                "library_hero_2x.jpg",
                "header.jpg",
                "library_600x900.jpg",
            ],
        );
    }

    if paths.cover.is_none() {
        paths.cover = pick_first_existing_flat(
            lib_cache_dir,
            &[
                format!("{app_id}_library_600x900.jpg"),
                format!("{app_id}_header.jpg"),
            ],
        );
    }
    if paths.header.is_none() {
        paths.header = pick_first_existing_flat(
            lib_cache_dir,
            &[
                format!("{app_id}_header.jpg"),
                format!("{app_id}_library_600x900.jpg"),
            ],
        );
    }
    if paths.hero.is_none() {
        paths.hero = pick_first_existing_flat(
            lib_cache_dir,
            &[
                format!("{app_id}_library_hero.jpg"),
                format!("{app_id}_header.jpg"),
            ],
        );
    }
    paths
}

fn pick_local_kind_path<'a>(
    paths: &'a LocalArtworkPaths,
    normalized_kind: &str,
) -> Option<&'a PathBuf> {
    match normalized_kind {
        "header" | "banner" => paths.header.as_ref(),
        "hero" => paths.hero.as_ref(),
        _ => paths.cover.as_ref(),
    }
}

fn load_cache_from_disk(cache_file: &Path) -> HashMap<i32, CachedArtworkEntry> {
    let Ok(text) = std::fs::read_to_string(cache_file) else {
        return HashMap::new();
    };
    serde_json::from_str::<HashMap<i32, CachedArtworkEntry>>(&text).unwrap_or_default()
}

fn normalize_pics_relative_url(app_id: i32, raw: &str) -> String {
    let trimmed = raw.trim();
    if is_http_url(trimmed) {
        return trimmed.to_string();
    }
    format!(
        "{STORE_ASSETS_BASE}steam/apps/{app_id}/{}",
        trimmed.trim_start_matches('/')
    )
}

fn extract_pics_localized_map(app_id: i32, node: &KeyValue) -> Option<String> {
    if node == KeyValue::invalid() {
        return None;
    }

    if let Some(direct) = node
        .as_string()
        .filter(|value| !value.trim().is_empty() && node.children().is_empty())
    {
        return Some(normalize_pics_relative_url(app_id, direct));
    }

    let preferred = node
        .get("english")
        .as_string()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            node.get("vietnamese")
                .as_string()
                .filter(|value| !value.trim().is_empty())
        })
        .or_else(|| {
            node.children()
                .iter()
                .filter_map(KeyValue::as_string)
                .find(|value| !value.trim().is_empty())
        });

    preferred.map(|value| normalize_pics_relative_url(app_id, value))
}

fn extract_pics_library_asset(app_id: i32, common: &KeyValue, node_key: &str) -> Option<String> {
    let full = common.get("library_assets_full").get(node_key);
    if full != KeyValue::invalid() {
        if let Some(image) = extract_pics_localized_map(app_id, full.get("image"))
            .or_else(|| extract_pics_localized_map(app_id, full.get("image2x")))
        {
            return Some(image);
        }
    }

    let legacy = common
        .get("library_assets")
        .get(node_key)
        .as_string()
        .filter(|value| !value.trim().is_empty())?;
    Some(normalize_pics_relative_url(app_id, legacy))
}

fn copy_artwork(target: &mut CachedArtworkEntry, source: &CachedArtworkEntry) {
    if target.cover_url.is_none() {
        target.cover_url = source.cover_url.clone();
    }
    if target.header_url.is_none() {
        target.header_url = source.header_url.clone();
    }
    if target.hero_url.is_none() {
        target.hero_url = source.hero_url.clone();
    }
}

async fn fetch_store_browse_chunk_data(
    http: &HttpClient,
    app_ids: &[i32],
) -> Vec<(i32, CachedArtworkEntry)> {
    if app_ids.is_empty() {
        return Vec::new();
    }
    let input_json = serde_json::json!({
        "ids": app_ids
            .iter()
            .map(|app_id| serde_json::json!({"appid": app_id}))
            .collect::<Vec<_>>(),
        "context": {"country_code": "US", "language": "english"},
        "data_request": {"include_assets": true}
    })
    .to_string();
    let Ok(mut url) = reqwest::Url::parse(STORE_BROWSE_URL) else {
        return Vec::new();
    };
    url.query_pairs_mut().append_pair("input_json", &input_json);
    let Ok(json) = http.get_json(url.as_str(), STORE_BROWSE_TIMEOUT).await else {
        return Vec::new();
    };
    parse_store_browse_items(&json)
}

async fn probe_fallback_data(
    http: &HttpClient,
    app_id: i32,
    snapshot: &CachedArtworkEntry,
    local_paths: &LocalArtworkPaths,
) -> ProbeOutcome {
    let mut cover = cleaned(&snapshot.cover_url);
    let mut header = cleaned(&snapshot.header_url);
    let mut hero = cleaned(&snapshot.hero_url);

    if app_id <= 0 {
        return ProbeOutcome {
            cover_url: cover,
            header_url: header,
            hero_url: hero,
        };
    }

    // Local librarycache is checked before any CDN HEAD probe. The stored
    // values are absolute local file paths (documented in the cache format);
    // `resolve()` still returns `ArtResolved::LocalFile` for local artwork.
    let local = local_artwork_outcome(local_paths);
    if cover.is_none() {
        cover = local.cover_url;
    }
    if header.is_none() {
        header = local.header_url;
    }
    if hero.is_none() {
        hero = local.hero_url;
    }

    if has_text(&cover) && has_text(&header) {
        return ProbeOutcome {
            cover_url: cover,
            header_url: header,
            hero_url: hero,
        };
    }

    let cover_url = format!("{STORE_ASSETS_BASE}steam/apps/{app_id}/library_600x900.jpg");
    let header_url = format!("{STORE_ASSETS_BASE}steam/apps/{app_id}/header.jpg");
    let main_url = format!("{STORE_ASSETS_BASE}steam/apps/{app_id}/capsule_616x353.jpg");
    let hero_url = format!("{STORE_ASSETS_BASE}steam/apps/{app_id}/library_hero.jpg");

    let need_cover = cover.is_none();
    let need_header = header.is_none();
    let (cover_ok, header_ok) = tokio::join!(
        async { need_cover && http.head_ok(&cover_url, PROBE_TIMEOUT).await },
        async { need_header && http.head_ok(&header_url, PROBE_TIMEOUT).await },
    );
    let main_ok = if need_header && !header_ok {
        http.head_ok(&main_url, PROBE_TIMEOUT).await
    } else {
        false
    };

    if cover_ok && cover.is_none() {
        cover = Some(cover_url);
    }
    if header_ok {
        if header.is_none() {
            header = Some(header_url.clone());
        }
        if cover.is_none() {
            cover = Some(header_url);
        }
    } else if main_ok {
        if header.is_none() {
            header = Some(main_url.clone());
        }
        if cover.is_none() {
            cover = Some(main_url);
        }
    }
    if cover.is_none() {
        cover = header.clone();
    }

    if hero.is_none() && (cover.is_some() || header.is_some()) {
        let hero_ok = http.head_ok(&hero_url, PROBE_TIMEOUT).await;
        hero = Some(if hero_ok {
            hero_url
        } else {
            header.clone().or_else(|| cover.clone()).unwrap_or_default()
        });
    }

    ProbeOutcome {
        cover_url: cover,
        header_url: header,
        hero_url: hero,
    }
}

impl ArtworkResolver {
    pub fn new(http: HttpClient, local_steam: Arc<LocalSteam>, cache_file: PathBuf) -> Self {
        let cache = load_cache_from_disk(&cache_file);
        Self {
            http,
            local_steam,
            cache_file,
            cache: Mutex::new(cache),
            local_paths: Mutex::new(HashMap::new()),
            save_lock: Mutex::new(()),
        }
    }

    pub fn try_get_cached(&self, app_id: i32) -> Option<CachedArtworkEntry> {
        lock(&self.cache).get(&app_id).cloned()
    }

    pub fn ingest_pics_common(&self, app_id: i32, common: &KeyValue) {
        if app_id <= 0 || common == KeyValue::invalid() {
            return;
        }

        let cover = extract_pics_library_asset(app_id, common, "library_capsule")
            .or_else(|| extract_pics_localized_map(app_id, common.get("small_capsule")));
        let header = extract_pics_library_asset(app_id, common, "library_header")
            .or_else(|| extract_pics_localized_map(app_id, common.get("header_image")));
        let hero = extract_pics_library_asset(app_id, common, "library_hero");
        let parent_id = common.get("parent").as_integer(0);

        if cover.is_none() && header.is_none() && hero.is_none() && parent_id <= 0 {
            return;
        }

        let now = unix_now_sec();
        let mut cache = lock(&self.cache);
        let entry = cache.entry(app_id).or_default();
        if let Some(cover) = cover.filter(|value| !value.trim().is_empty()) {
            entry.cover_url = Some(cover);
        }
        if let Some(header) = header.filter(|value| !value.trim().is_empty()) {
            entry.header_url = Some(header);
        }
        if let Some(hero) = hero.filter(|value| !value.trim().is_empty()) {
            entry.hero_url = Some(hero);
        }
        if parent_id > 0 {
            entry.parent_app_id = parent_id;
        }
        if has_text(&entry.cover_url) || has_text(&entry.header_url) {
            entry.checked_at_unix_sec = now;
        }
    }

    pub async fn enrich_games(&self, games: &mut [GameItem]) {
        if games.is_empty() {
            return;
        }

        let now_sec = unix_now_sec();
        let mut dirty = false;

        // Seed missing entries from local librarycache before any network
        // lookup (PICS/StoreBrowse and CDN probes are lower priority).
        for game in games.iter() {
            if game.app_id <= 0 {
                continue;
            }
            let needs_local = self
                .cache_lookup(game.app_id)
                .is_none_or(|hit| !has_text(&hit.cover_url) && !has_text(&hit.header_url));
            if needs_local {
                let local_paths = self.local_paths_for(game.app_id);
                if self.apply_local_artwork(game.app_id, &local_paths) {
                    dirty = true;
                }
            }
        }

        let mut needs_lookup = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for game in games.iter() {
            if game.app_id <= 0 {
                continue;
            }
            let skip = self.cache_lookup(game.app_id).is_some_and(|hit| {
                has_text(&hit.cover_url)
                    || has_text(&hit.header_url)
                    || now_sec - hit.checked_at_unix_sec < CACHE_TTL_SEC
            });
            if !skip && seen.insert(game.app_id) {
                needs_lookup.push(game.app_id);
            }
        }

        if !needs_lookup.is_empty() {
            let chunks: Vec<Vec<i32>> = needs_lookup
                .chunks(STORE_BROWSE_CHUNK_SIZE)
                .map(<[i32]>::to_vec)
                .collect();
            self.fetch_store_browse_chunks_bounded(&chunks).await;

            let still_missing: Vec<i32> = needs_lookup
                .iter()
                .copied()
                .filter(|app_id| {
                    self.cache_lookup(*app_id).is_none_or(|entry| {
                        !has_text(&entry.cover_url) && !has_text(&entry.header_url)
                    })
                })
                .collect();
            self.probe_unresolved_bounded(&still_missing).await;
            dirty = true;
        }

        let mut by_normalized_title: HashMap<String, CachedArtworkEntry> = HashMap::new();
        for game in games.iter() {
            if let Some(art) = self.cache_lookup(game.app_id) {
                if has_text(&art.cover_url) || has_text(&art.header_url) {
                    by_normalized_title.insert(normalize_base_title(&game.name), art);
                }
            }
        }

        let mut unresolved_test_games: Vec<(i32, String)> = Vec::new();
        for game in games.iter() {
            let entry = self.cache_lookup(game.app_id);
            let has_any = entry
                .as_ref()
                .is_some_and(|entry| has_text(&entry.cover_url) || has_text(&entry.header_url));
            if has_any {
                continue;
            }

            if let Some(entry) = entry.as_ref() {
                if entry.parent_app_id > 0 {
                    if let Some(parent_art) = self.cache_lookup(entry.parent_app_id) {
                        if has_text(&parent_art.cover_url) || has_text(&parent_art.header_url) {
                            self.copy_inherited_artwork(game.app_id, &parent_art, None, None);
                            dirty = true;
                            continue;
                        }
                    }
                }
            }

            if let Some(stripped) = strip_test_server_suffix(&game.name) {
                let normalized_base = normalize_base_title(&stripped);
                if let Some(sibling_art) = by_normalized_title.get(&normalized_base).cloned() {
                    self.copy_inherited_artwork(game.app_id, &sibling_art, Some(now_sec), None);
                    dirty = true;
                } else if unresolved_test_games.len() < MAX_TEST_GAMES_TO_SEARCH {
                    unresolved_test_games.push((game.app_id, stripped));
                }
            }
        }

        if !unresolved_test_games.is_empty() {
            let mut parent_ids_to_fetch: HashMap<i32, i32> = HashMap::new();
            for (test_app_id, base_title) in unresolved_test_games.iter() {
                let found_parent_id = self.try_search_store_app_id_by_name(base_title).await;
                if found_parent_id > 0 {
                    parent_ids_to_fetch.insert(*test_app_id, found_parent_id);
                }
            }

            if !parent_ids_to_fetch.is_empty() {
                let mut parent_ids: Vec<i32> = parent_ids_to_fetch.values().copied().collect();
                parent_ids.sort_unstable();
                parent_ids.dedup();
                self.fetch_store_browse_chunk(&parent_ids).await;

                for (test_app_id, parent_app_id) in parent_ids_to_fetch {
                    if let Some(parent_art) = self.cache_lookup(parent_app_id) {
                        if has_text(&parent_art.cover_url) || has_text(&parent_art.header_url) {
                            self.copy_inherited_artwork(
                                test_app_id,
                                &parent_art,
                                Some(now_sec),
                                Some(parent_app_id),
                            );
                            dirty = true;
                        }
                    }
                }
            }
        }

        {
            let cache = lock(&self.cache);
            for game in games.iter_mut() {
                if let Some(resolved) = cache.get(&game.app_id) {
                    let cover = cleaned(&resolved.cover_url);
                    let header = cleaned(&resolved.header_url);
                    let hero = cleaned(&resolved.hero_url);
                    game.cover_url = cover.clone().or_else(|| header.clone());
                    game.header_url = header.clone().or_else(|| cover.clone());
                    game.hero_url = hero.or(header).or(cover);
                }
            }
        }

        if dirty {
            self.save_cache();
        }
    }

    pub fn save_cache(&self) {
        static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);
        let _save_guard = lock(&self.save_lock);
        let snapshot = lock(&self.cache).clone();
        let Ok(bytes) = serde_json::to_vec(&snapshot) else {
            return;
        };
        if let Some(parent) = self.cache_file.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        let file_name = self
            .cache_file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("artwork_v3.json");
        let counter = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_path = self
            .cache_file
            .with_file_name(format!("{file_name}.{}.{counter}.tmp", std::process::id()));
        if std::fs::write(&tmp_path, bytes).is_err() {
            return;
        }
        if std::fs::rename(&tmp_path, &self.cache_file).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
    }

    pub async fn resolve(&self, app_id: i32, kind: &str) -> Option<ArtResolved> {
        if app_id <= 0 {
            return None;
        }
        let normalized_kind = kind.trim().to_lowercase();

        if let Some(local_file) = self.try_find_local_library_cache_file(app_id, &normalized_kind) {
            return Some(ArtResolved::LocalFile(local_file));
        }

        let needs_lookup = self
            .cache_lookup(app_id)
            .is_none_or(|entry| !has_text(&entry.cover_url) && !has_text(&entry.header_url));
        if needs_lookup {
            self.fetch_store_browse_chunk(&[app_id]).await;
            let still_missing = self
                .cache_lookup(app_id)
                .is_none_or(|entry| !has_text(&entry.cover_url) && !has_text(&entry.header_url));
            if still_missing {
                self.probe_fallback(app_id).await;
                self.save_cache();
            }
        }

        let entry = self.cache_lookup(app_id)?;
        let url = match normalized_kind.as_str() {
            "header" | "banner" => cleaned(&entry.header_url).or_else(|| cleaned(&entry.cover_url)),
            "hero" => cleaned(&entry.hero_url)
                .or_else(|| cleaned(&entry.header_url))
                .or_else(|| cleaned(&entry.cover_url)),
            _ => cleaned(&entry.cover_url).or_else(|| cleaned(&entry.header_url)),
        }?;

        if is_http_url(&url) {
            Some(ArtResolved::Url(url))
        } else {
            None
        }
    }

    fn cache_lookup(&self, app_id: i32) -> Option<CachedArtworkEntry> {
        lock(&self.cache).get(&app_id).cloned()
    }

    fn copy_inherited_artwork(
        &self,
        app_id: i32,
        source: &CachedArtworkEntry,
        checked_at: Option<i64>,
        parent_app_id: Option<i32>,
    ) {
        let mut cache = lock(&self.cache);
        let target = cache.entry(app_id).or_default();
        copy_artwork(target, source);
        if let Some(parent_app_id) = parent_app_id {
            target.parent_app_id = parent_app_id;
        }
        if let Some(checked_at) = checked_at {
            target.checked_at_unix_sec = checked_at;
        }
    }

    fn local_paths_for(&self, app_id: i32) -> LocalArtworkPaths {
        {
            let local_paths = lock(&self.local_paths);
            if let Some((paths, checked_at)) = local_paths.get(&app_id) {
                if checked_at.elapsed() < LOCAL_PATHS_TTL {
                    return paths.clone();
                }
            }
        }

        let lib_cache_dir = self
            .local_steam
            .steam_install_path()
            .map(|steam| steam.join("appcache").join("librarycache"))
            .filter(|dir| dir.is_dir());
        let paths = match lib_cache_dir {
            Some(dir) => local_artwork_paths(&dir, app_id),
            None => LocalArtworkPaths::default(),
        };
        lock(&self.local_paths).insert(app_id, (paths.clone(), Instant::now()));
        paths
    }

    fn try_find_local_library_cache_file(
        &self,
        app_id: i32,
        normalized_kind: &str,
    ) -> Option<PathBuf> {
        let paths = self.local_paths_for(app_id);
        pick_local_kind_path(&paths, normalized_kind).cloned()
    }

    fn apply_local_artwork(&self, app_id: i32, local_paths: &LocalArtworkPaths) -> bool {
        if local_paths.cover.is_none() && local_paths.header.is_none() && local_paths.hero.is_none()
        {
            return false;
        }
        let local = local_artwork_outcome(local_paths);
        let now = unix_now_sec();
        let mut cache = lock(&self.cache);
        let entry = cache.entry(app_id).or_default();
        if !has_text(&entry.cover_url) {
            entry.cover_url = local.cover_url;
        }
        if !has_text(&entry.header_url) {
            entry.header_url = local.header_url;
        }
        if !has_text(&entry.hero_url) {
            entry.hero_url = local.hero_url;
        }
        let resolved = has_text(&entry.cover_url) || has_text(&entry.header_url);
        if resolved {
            entry.checked_at_unix_sec = now;
        }
        resolved
    }

    async fn fetch_store_browse_chunk(&self, app_ids: &[i32]) {
        let parsed = fetch_store_browse_chunk_data(&self.http, app_ids).await;
        self.apply_store_browse_items(parsed);
    }

    async fn fetch_store_browse_chunks_bounded(&self, chunks: &[Vec<i32>]) {
        let mut join_set = tokio::task::JoinSet::new();
        let mut iter = chunks.iter();
        for _ in 0..MAX_CONCURRENCY {
            let Some(chunk) = iter.next() else {
                break;
            };
            let http = self.http.clone();
            let app_ids = chunk.clone();
            join_set.spawn(async move { fetch_store_browse_chunk_data(&http, &app_ids).await });
        }
        while let Some(result) = join_set.join_next().await {
            if let Ok(parsed) = result {
                self.apply_store_browse_items(parsed);
            }
            if let Some(chunk) = iter.next() {
                let http = self.http.clone();
                let app_ids = chunk.clone();
                join_set.spawn(async move { fetch_store_browse_chunk_data(&http, &app_ids).await });
            }
        }
    }

    fn apply_store_browse_items(&self, parsed: Vec<(i32, CachedArtworkEntry)>) {
        if parsed.is_empty() {
            return;
        }
        let mut cache = lock(&self.cache);
        for (app_id, item) in parsed {
            let entry = cache.entry(app_id).or_default();
            if let Some(cover) = item.cover_url.filter(|value| !value.trim().is_empty()) {
                entry.cover_url = Some(cover);
            }
            if let Some(header) = item.header_url.filter(|value| !value.trim().is_empty()) {
                entry.header_url = Some(header);
            }
            if let Some(hero) = item.hero_url.filter(|value| !value.trim().is_empty()) {
                entry.hero_url = Some(hero);
            }
            entry.checked_at_unix_sec = item.checked_at_unix_sec;
        }
    }

    async fn probe_fallback(&self, app_id: i32) {
        if app_id <= 0 {
            return;
        }
        let snapshot = self.cache_lookup(app_id).unwrap_or_default();
        let local_paths = self.local_paths_for(app_id);
        let outcome = probe_fallback_data(&self.http, app_id, &snapshot, &local_paths).await;
        self.apply_probe_outcome(app_id, outcome);
    }

    async fn probe_unresolved_bounded(&self, app_ids: &[i32]) {
        let snapshots: Vec<(i32, CachedArtworkEntry, LocalArtworkPaths)> = app_ids
            .iter()
            .map(|app_id| {
                (
                    *app_id,
                    self.cache_lookup(*app_id).unwrap_or_default(),
                    self.local_paths_for(*app_id),
                )
            })
            .collect();
        let mut join_set = tokio::task::JoinSet::new();
        let mut iter = snapshots.into_iter();
        for _ in 0..MAX_CONCURRENCY {
            let Some((app_id, snapshot, local_paths)) = iter.next() else {
                break;
            };
            let http = self.http.clone();
            join_set.spawn(async move {
                (
                    app_id,
                    probe_fallback_data(&http, app_id, &snapshot, &local_paths).await,
                )
            });
        }
        while let Some(result) = join_set.join_next().await {
            if let Ok((app_id, outcome)) = result {
                self.apply_probe_outcome(app_id, outcome);
            }
            if let Some((app_id, snapshot, local_paths)) = iter.next() {
                let http = self.http.clone();
                join_set.spawn(async move {
                    (
                        app_id,
                        probe_fallback_data(&http, app_id, &snapshot, &local_paths).await,
                    )
                });
            }
        }
    }

    fn apply_probe_outcome(&self, app_id: i32, outcome: ProbeOutcome) {
        let now = unix_now_sec();
        let mut cache = lock(&self.cache);
        let entry = cache.entry(app_id).or_default();
        if !has_text(&entry.cover_url) {
            entry.cover_url = outcome.cover_url;
        }
        if !has_text(&entry.header_url) {
            entry.header_url = outcome.header_url;
        }
        if !has_text(&entry.hero_url) {
            entry.hero_url = outcome.hero_url;
        }
        entry.checked_at_unix_sec = now;
    }

    async fn try_search_store_app_id_by_name(&self, base_title: &str) -> i32 {
        let Ok(mut url) = reqwest::Url::parse(STORE_SEARCH_URL) else {
            return 0;
        };
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("term", base_title);
            pairs.append_pair("l", "english");
            pairs.append_pair("cc", "US");
        }
        let Ok(json) = self.http.get_json(url.as_str(), STORE_SEARCH_TIMEOUT).await else {
            return 0;
        };
        let Some(items) = json.get("items").and_then(Value::as_array) else {
            return 0;
        };

        let target_normalized = normalize_base_title(base_title);
        for item in items {
            if let Some(name) = json_string(item, "name") {
                if normalize_base_title(name) == target_normalized {
                    if let Some(id) = json_app_id(item, "id") {
                        return id;
                    }
                }
            }
        }
        items
            .first()
            .and_then(|item| json_app_id(item, "id"))
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::http::HttpClient;
    use crate::services::local_steam::LocalSteam;
    use serde_json::json;
    use std::sync::{Arc, OnceLock};

    const BASE: &str = "https://shared.akamai.steamstatic.com/store_item_assets/";

    fn env_lock() -> &'static tokio::sync::Mutex<()> {
        static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
    }

    fn new_resolver(tmp: &tempfile::TempDir) -> ArtworkResolver {
        let http = HttpClient::new();
        let local = Arc::new(LocalSteam::new(HttpClient::new()));
        ArtworkResolver::new(
            http,
            local,
            tmp.path().join("cache").join("artwork_v3.json"),
        )
    }

    fn new_resolver_for_file(cache_file: PathBuf) -> ArtworkResolver {
        ArtworkResolver::new(
            HttpClient::new(),
            Arc::new(LocalSteam::new(HttpClient::new())),
            cache_file,
        )
    }

    fn game(app_id: i32, name: &str) -> GameItem {
        GameItem {
            app_id,
            name: name.to_string(),
            playtime_minutes: 0,
            last_played_unix: 0,
            achievements_unlocked: None,
            achievements_total: None,
            card_drops_remaining: None,
            cover_url: None,
            header_url: None,
            hero_url: None,
        }
    }

    fn leaf(name: &str, value: &str) -> KeyValue {
        KeyValue::with_name_and_value(name, value)
    }

    #[test]
    fn strip_test_server_suffix_cases() {
        assert_eq!(
            strip_test_server_suffix("Paladins - Public Test").as_deref(),
            Some("Paladins")
        );
        assert_eq!(
            strip_test_server_suffix("Game: Test Server").as_deref(),
            Some("Game")
        );
        assert_eq!(strip_test_server_suffix("Normal"), None);
        assert_eq!(
            strip_test_server_suffix("Paladins – Beta Test").as_deref(),
            Some("Paladins")
        );
        assert_eq!(
            strip_test_server_suffix("Game - Experimental Server - Playtest").as_deref(),
            Some("Game")
        );
        assert_eq!(
            strip_test_server_suffix("Paladins - public test").as_deref(),
            Some("Paladins")
        );
        assert_eq!(
            strip_test_server_suffix("Game - PTS").as_deref(),
            Some("Game")
        );
        assert_eq!(strip_test_server_suffix("Test Server"), None);
        assert_eq!(strip_test_server_suffix("Normal "), None);
        assert_eq!(strip_test_server_suffix(""), None);
    }

    #[test]
    fn normalize_base_title_cases() {
        assert_eq!(normalize_base_title("Half-Life: Alyx"), "halflifealyx");
        assert_eq!(
            normalize_base_title("  Dark and Darker!! 2 "),
            "darkanddarker2"
        );
        assert_eq!(normalize_base_title(""), "");
        assert_eq!(normalize_base_title("Đấu Trường"), "đấutrường");
        assert_eq!(normalize_base_title("Café 2"), "café2");
    }

    #[test]
    fn build_store_asset_url_cases() {
        assert_eq!(
            build_store_asset_url("steam/apps/730/${FILENAME}", "library_capsule.jpg"),
            format!("{BASE}steam/apps/730/library_capsule.jpg")
        );
        assert_eq!(
            build_store_asset_url("steam/apps/730/${FILENAME}", "/library_capsule.jpg"),
            format!("{BASE}steam/apps/730/library_capsule.jpg")
        );
        assert_eq!(
            build_store_asset_url("custom/${FILENAME}", "a/b.jpg"),
            format!("{BASE}custom/a/b.jpg")
        );
        assert_eq!(
            build_store_asset_url("steam/apps/730/${FILENAME}", "https://cdn.example/x.jpg"),
            "https://cdn.example/x.jpg"
        );
        assert_eq!(
            build_store_asset_url("steam/apps/730/${FILENAME}", "HTTP://cdn.example/y.jpg"),
            "HTTP://cdn.example/y.jpg"
        );
        assert_eq!(
            build_store_asset_url("ignored", "730/header.jpg"),
            format!("{BASE}steam/apps/730/header.jpg")
        );
        assert_eq!(
            build_store_asset_url("ignored", "header.jpg"),
            format!("{BASE}steam/apps/header.jpg")
        );
    }

    #[test]
    fn parse_store_browse_items_fixture_and_malformed() {
        let json = json!({
            "response": {
                "store_items": [
                    {
                        "appid": 730,
                        "assets": {
                            "library_capsule": "capsule.jpg",
                            "header": "header.jpg",
                            "library_hero": "hero.jpg"
                        }
                    },
                    {
                        "appid": 440,
                        "assets": {
                            "asset_url_format": "custom/path/${FILENAME}",
                            "small_capsule": "small.jpg"
                        }
                    },
                    {
                        "appid": 620,
                        "assets": {
                            "main_capsule": "main.jpg"
                        }
                    },
                    {
                        "appid": 100,
                        "assets": {
                            "asset_url_format": "x/${FILENAME}",
                            "library_capsule": "/lead.jpg"
                        }
                    },
                    {"appid": 10},
                    {"appid": 0, "assets": {"header": "h.jpg"}},
                    {"appid": "bad", "assets": {"header": "h.jpg"}},
                    {"appid": 20, "assets": {"header": "   "}}
                ]
            }
        });
        let items = parse_store_browse_items(&json);
        assert_eq!(items.len(), 4);

        let (id, entry) = &items[0];
        assert_eq!(*id, 730);
        assert_eq!(
            entry.cover_url.as_deref(),
            Some(format!("{BASE}steam/apps/730/capsule.jpg").as_str())
        );
        assert_eq!(
            entry.header_url.as_deref(),
            Some(format!("{BASE}steam/apps/730/header.jpg").as_str())
        );
        assert_eq!(
            entry.hero_url.as_deref(),
            Some(format!("{BASE}steam/apps/730/hero.jpg").as_str())
        );
        assert!(entry.checked_at_unix_sec > 0);
        assert_eq!(entry.parent_app_id, 0);

        let (id, entry) = &items[1];
        assert_eq!(*id, 440);
        assert_eq!(entry.cover_url, None);
        assert_eq!(
            entry.header_url.as_deref(),
            Some(format!("{BASE}custom/path/small.jpg").as_str())
        );
        assert_eq!(entry.hero_url, None);

        let (id, entry) = &items[2];
        assert_eq!(*id, 620);
        for field in [&entry.cover_url, &entry.header_url, &entry.hero_url] {
            assert_eq!(
                field.as_deref(),
                Some(format!("{BASE}steam/apps/620/main.jpg").as_str())
            );
        }

        let (id, entry) = &items[3];
        assert_eq!(*id, 100);
        assert_eq!(
            entry.cover_url.as_deref(),
            Some(format!("{BASE}x/lead.jpg").as_str())
        );

        assert!(parse_store_browse_items(&Value::Null).is_empty());
        assert!(parse_store_browse_items(&json!({})).is_empty());
        assert!(parse_store_browse_items(&json!({"response": {}})).is_empty());
        assert!(parse_store_browse_items(&json!({"response": {"store_items": "nope"}})).is_empty());
        assert!(parse_store_browse_items(&json!({
            "response": {"store_items": [{"appid": 5}]}
        }))
        .is_empty());
    }

    #[test]
    fn cached_entry_serde_camel_case_and_defaults() {
        let entry: CachedArtworkEntry =
            serde_json::from_str(r#"{"coverUrl":"https://c/1.jpg"}"#).unwrap();
        assert_eq!(entry.cover_url.as_deref(), Some("https://c/1.jpg"));
        assert_eq!(entry.header_url, None);
        assert_eq!(entry.hero_url, None);
        assert_eq!(entry.parent_app_id, 0);
        assert_eq!(entry.checked_at_unix_sec, 0);

        let value = serde_json::to_value(&entry).unwrap();
        assert_eq!(value["coverUrl"], "https://c/1.jpg");
        assert!(value.get("parentAppId").is_some());
        assert!(value.get("checkedAtUnixSec").is_some());
        assert!(value.get("headerUrl").is_some());
        assert!(value.get("heroUrl").is_some());
    }

    #[test]
    fn local_artwork_paths_modern_and_flat_layouts() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = tmp.path().join("librarycache");
        let nested = lib.join("730/sub/dir");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(lib.join("730")).unwrap();
        std::fs::write(lib.join("730/library_600x900.jpg"), b"x").unwrap();
        std::fs::write(nested.join("library_capsule.jpg"), b"x").unwrap();
        std::fs::write(nested.join("Header.JPG"), b"x").unwrap();
        std::fs::write(nested.join("library_hero.jpg"), b"x").unwrap();

        let paths = local_artwork_paths(&lib, 730);
        assert_eq!(paths.cover, Some(lib.join("730/library_600x900.jpg")));
        assert_eq!(paths.header, Some(nested.join("Header.JPG")));
        assert_eq!(paths.hero, Some(nested.join("library_hero.jpg")));

        // Without the top-priority names, cover falls through to capsule_2x.
        let lib2 = tmp.path().join("librarycache2");
        let deep = lib2.join("440/deep");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("library_capsule_2x.jpg"), b"x").unwrap();
        let paths = local_artwork_paths(&lib2, 440);
        assert_eq!(paths.cover, Some(deep.join("library_capsule_2x.jpg")));
        assert_eq!(paths.header, None);
        assert_eq!(paths.hero, None);

        // Legacy flat layout with an empty modern app directory present.
        let flat = tmp.path().join("flatcache");
        std::fs::create_dir_all(flat.join("440")).unwrap();
        std::fs::write(flat.join("440/readme.txt"), b"x").unwrap();
        for name in [
            "440_header.jpg",
            "440_library_600x900.jpg",
            "440_library_hero.jpg",
        ] {
            std::fs::write(flat.join(name), b"x").unwrap();
        }
        let paths = local_artwork_paths(&flat, 440);
        assert_eq!(paths.cover, Some(flat.join("440_library_600x900.jpg")));
        assert_eq!(paths.header, Some(flat.join("440_header.jpg")));
        assert_eq!(paths.hero, Some(flat.join("440_library_hero.jpg")));

        // Missing directory / invalid app id yields no paths.
        let missing = local_artwork_paths(&tmp.path().join("missing"), 730);
        assert_eq!(missing, LocalArtworkPaths::default());
        let invalid = local_artwork_paths(&flat, 0);
        assert_eq!(invalid, LocalArtworkPaths::default());
    }

    #[test]
    fn cache_load_handles_corrupt_and_valid_json() {
        let tmp = tempfile::tempdir().unwrap();
        let cache_file = tmp.path().join("artwork_v3.json");
        std::fs::write(&cache_file, "{not valid json").unwrap();
        let resolver = new_resolver_for_file(cache_file.clone());
        assert_eq!(resolver.try_get_cached(730), None);

        std::fs::write(
            &cache_file,
            r#"{"730":{"coverUrl":"https://c/730.jpg","headerUrl":null,"heroUrl":null,"parentAppId":10,"checkedAtUnixSec":123}}"#,
        )
        .unwrap();
        let resolver = new_resolver_for_file(cache_file);
        let entry = resolver.try_get_cached(730).unwrap();
        assert_eq!(entry.cover_url.as_deref(), Some("https://c/730.jpg"));
        assert_eq!(entry.header_url, None);
        assert_eq!(entry.parent_app_id, 10);
        assert_eq!(entry.checked_at_unix_sec, 123);
        assert_eq!(resolver.try_get_cached(999), None);
    }

    #[test]
    fn ingest_pics_common_extracts_localized_and_legacy_assets() {
        let tmp = tempfile::tempdir().unwrap();
        let resolver = new_resolver(&tmp);

        let mut common = KeyValue::with_name("common");
        let mut assets_full = KeyValue::with_name("library_assets_full");

        let mut capsule = KeyValue::with_name("library_capsule");
        let mut image = KeyValue::with_name("image");
        image.children_mut().push(leaf("english", "   "));
        image
            .children_mut()
            .push(leaf("vietnamese", "/capsule_vn.jpg"));
        capsule.set("image", image);
        assets_full.set("library_capsule", capsule);

        let mut header = KeyValue::with_name("library_header");
        header.set("image", leaf("image", "header_leaf.jpg"));
        assets_full.set("library_header", header);

        let mut legacy_assets = KeyValue::with_name("library_assets");
        legacy_assets.set("library_hero", leaf("library_hero", "legacy_hero.jpg"));

        common.set("library_assets_full", assets_full);
        common.set("library_assets", legacy_assets);
        common.set("parent", leaf("parent", "228980"));

        resolver.ingest_pics_common(730, &common);
        let entry = resolver.try_get_cached(730).unwrap();
        assert_eq!(
            entry.cover_url.as_deref(),
            Some(format!("{BASE}steam/apps/730/capsule_vn.jpg").as_str())
        );
        assert_eq!(
            entry.header_url.as_deref(),
            Some(format!("{BASE}steam/apps/730/header_leaf.jpg").as_str())
        );
        assert_eq!(
            entry.hero_url.as_deref(),
            Some(format!("{BASE}steam/apps/730/legacy_hero.jpg").as_str())
        );
        assert_eq!(entry.parent_app_id, 228980);
        assert!(entry.checked_at_unix_sec > 0);

        // Parent-only update keeps existing artwork.
        let mut parent_only = KeyValue::with_name("common");
        parent_only.set("parent", leaf("parent", "999"));
        resolver.ingest_pics_common(730, &parent_only);
        let updated = resolver.try_get_cached(730).unwrap();
        assert_eq!(updated.parent_app_id, 999);
        assert_eq!(updated.cover_url, entry.cover_url);

        // New app with only a parent gets an entry but no checked_at.
        resolver.ingest_pics_common(731, &parent_only);
        let only_parent = resolver.try_get_cached(731).unwrap();
        assert_eq!(only_parent.parent_app_id, 999);
        assert_eq!(only_parent.cover_url, None);
        assert_eq!(only_parent.checked_at_unix_sec, 0);
    }

    #[test]
    fn ingest_pics_common_small_capsule_header_image_and_first_child() {
        let tmp = tempfile::tempdir().unwrap();
        let resolver = new_resolver(&tmp);

        let mut common = KeyValue::with_name("common");
        let mut small_capsule = KeyValue::with_name("small_capsule");
        small_capsule
            .children_mut()
            .push(leaf("english", "small.jpg"));
        common.set("small_capsule", small_capsule);
        common.set(
            "header_image",
            leaf("header_image", "https://cdn.example/h.jpg"),
        );

        resolver.ingest_pics_common(42, &common);
        let entry = resolver.try_get_cached(42).unwrap();
        assert_eq!(
            entry.cover_url.as_deref(),
            Some(format!("{BASE}steam/apps/42/small.jpg").as_str())
        );
        assert_eq!(
            entry.header_url.as_deref(),
            Some("https://cdn.example/h.jpg")
        );
        assert_eq!(entry.hero_url, None);

        // First non-empty child when english/vietnamese are absent.
        let mut common2 = KeyValue::with_name("common");
        let mut assets_full = KeyValue::with_name("library_assets_full");
        let mut hero = KeyValue::with_name("library_hero");
        let mut image = KeyValue::with_name("image");
        image.children_mut().push(leaf("german", ""));
        image.children_mut().push(leaf("french", "hero_fr.jpg"));
        image.children_mut().push(leaf("spanish", "hero_es.jpg"));
        hero.set("image", image);
        assets_full.set("library_hero", hero);
        common2.set("library_assets_full", assets_full);

        resolver.ingest_pics_common(43, &common2);
        let entry = resolver.try_get_cached(43).unwrap();
        assert_eq!(
            entry.hero_url.as_deref(),
            Some(format!("{BASE}steam/apps/43/hero_fr.jpg").as_str())
        );
        assert_eq!(entry.cover_url, None);
        assert_eq!(entry.header_url, None);
        assert_eq!(entry.checked_at_unix_sec, 0);
    }

    #[test]
    fn save_cache_round_trips_through_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let resolver = new_resolver(&tmp);
        let mut common = KeyValue::with_name("common");
        common.set("header_image", leaf("header_image", "h.jpg"));
        resolver.ingest_pics_common(730, &common);
        resolver.save_cache();

        assert!(resolver.cache_file.is_file());
        let reloaded = new_resolver_for_file(resolver.cache_file.clone());
        assert_eq!(reloaded.try_get_cached(730), resolver.try_get_cached(730));
    }

    #[test]
    fn concurrent_save_cache_is_serialized_and_leaves_valid_file() {
        let tmp = tempfile::tempdir().unwrap();
        let resolver = new_resolver(&tmp);
        for app_id in 1..=8 {
            let mut common = KeyValue::with_name("common");
            common.set(
                "header_image",
                leaf("header_image", &format!("h{app_id}.jpg")),
            );
            resolver.ingest_pics_common(app_id, &common);
        }

        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| resolver.save_cache());
            }
        });

        let reloaded = new_resolver_for_file(resolver.cache_file.clone());
        for app_id in 1..=8 {
            let entry = reloaded.try_get_cached(app_id).unwrap();
            assert_eq!(
                entry.header_url.as_deref(),
                Some(format!("{BASE}steam/apps/{app_id}/h{app_id}.jpg").as_str())
            );
        }

        let cache_dir = resolver.cache_file.parent().unwrap();
        let names: Vec<String> = std::fs::read_dir(cache_dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["artwork_v3.json".to_string()]);
    }

    #[tokio::test]
    async fn enrich_games_empty_is_noop() {
        let tmp = tempfile::tempdir().unwrap();
        let resolver = new_resolver(&tmp);
        let mut games: Vec<GameItem> = Vec::new();
        resolver.enrich_games(&mut games).await;
        assert!(games.is_empty());
        assert!(!resolver.cache_file.exists());
    }

    #[tokio::test]
    async fn enrich_games_stamps_cached_artwork_without_network() {
        let tmp = tempfile::tempdir().unwrap();
        let resolver = new_resolver(&tmp);

        let mut common = KeyValue::with_name("common");
        let mut assets_full = KeyValue::with_name("library_assets_full");
        let mut capsule = KeyValue::with_name("library_capsule");
        capsule.set("image", leaf("image", "capsule.jpg"));
        assets_full.set("library_capsule", capsule);
        let mut header = KeyValue::with_name("library_header");
        header.set("image", leaf("image", "header.jpg"));
        assets_full.set("library_header", header);
        common.set("library_assets_full", assets_full);
        resolver.ingest_pics_common(730, &common);

        let mut header_only = KeyValue::with_name("common");
        header_only.set("header_image", leaf("header_image", "only_header.jpg"));
        resolver.ingest_pics_common(731, &header_only);

        let mut games = vec![
            game(730, "Full Art"),
            game(731, "Header Only"),
            game(0, "Invalid"),
        ];
        resolver.enrich_games(&mut games).await;

        let cover = format!("{BASE}steam/apps/730/capsule.jpg");
        let header_url = format!("{BASE}steam/apps/730/header.jpg");
        assert_eq!(games[0].cover_url.as_deref(), Some(cover.as_str()));
        assert_eq!(games[0].header_url.as_deref(), Some(header_url.as_str()));
        assert_eq!(games[0].hero_url.as_deref(), Some(header_url.as_str()));

        let only_header = format!("{BASE}steam/apps/731/only_header.jpg");
        assert_eq!(games[1].cover_url.as_deref(), Some(only_header.as_str()));
        assert_eq!(games[1].header_url.as_deref(), Some(only_header.as_str()));
        assert_eq!(games[1].hero_url.as_deref(), Some(only_header.as_str()));

        assert_eq!(games[2].cover_url, None);
        assert_eq!(games[2].header_url, None);
        assert_eq!(games[2].hero_url, None);
    }

    #[tokio::test]
    async fn resolve_returns_local_file_for_all_kinds_without_network() {
        let _guard = env_lock().lock().await;
        let tmp = tempfile::tempdir().unwrap();
        let steam = tmp.path().join("steam");
        let app_dir = steam.join("appcache/librarycache/730/nested");
        std::fs::create_dir_all(&app_dir).unwrap();
        let cover = app_dir.join("library_600x900.jpg");
        let header = app_dir.join("header.jpg");
        let hero = app_dir.join("library_hero.jpg");
        for path in [&cover, &header, &hero] {
            std::fs::write(path, b"x").unwrap();
        }

        let previous = std::env::var("USM_STEAM_PATH").ok();
        std::env::set_var("USM_STEAM_PATH", &steam);
        let resolver = new_resolver(&tmp);
        let got_cover = resolver.resolve(730, "cover").await;
        let got_banner = resolver.resolve(730, "banner").await;
        let got_header = resolver.resolve(730, "header").await;
        let got_hero = resolver.resolve(730, "hero").await;
        let got_default = resolver.resolve(730, "something-else").await;
        match previous {
            Some(value) => std::env::set_var("USM_STEAM_PATH", value),
            None => std::env::remove_var("USM_STEAM_PATH"),
        }

        assert_eq!(got_cover, Some(ArtResolved::LocalFile(cover.clone())));
        assert_eq!(got_default, Some(ArtResolved::LocalFile(cover)));
        assert_eq!(got_banner, Some(ArtResolved::LocalFile(header.clone())));
        assert_eq!(got_header, Some(ArtResolved::LocalFile(header)));
        assert_eq!(got_hero, Some(ArtResolved::LocalFile(hero)));
    }

    #[tokio::test]
    async fn probe_fallback_data_prefers_local_librarycache_without_network() {
        let http = HttpClient::new();
        let snapshot = CachedArtworkEntry::default();
        let local_paths = LocalArtworkPaths {
            cover: Some(PathBuf::from("/tmp/usm-local-cover.jpg")),
            header: Some(PathBuf::from("/tmp/usm-local-header.jpg")),
            hero: Some(PathBuf::from("/tmp/usm-local-hero.jpg")),
        };
        let started = std::time::Instant::now();
        let outcome = probe_fallback_data(&http, 730, &snapshot, &local_paths).await;
        assert_eq!(
            outcome.cover_url.as_deref(),
            Some("/tmp/usm-local-cover.jpg")
        );
        assert_eq!(
            outcome.header_url.as_deref(),
            Some("/tmp/usm-local-header.jpg")
        );
        assert_eq!(outcome.hero_url.as_deref(), Some("/tmp/usm-local-hero.jpg"));
        // Local artwork must short-circuit before any CDN HEAD probe.
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test]
    async fn enrich_games_seeds_local_librarycache_paths_without_cdn_probes() {
        let _guard = env_lock().lock().await;
        let tmp = tempfile::tempdir().unwrap();
        let steam = tmp.path().join("steam");
        let app_dir = steam.join("appcache/librarycache/730");
        std::fs::create_dir_all(&app_dir).unwrap();
        let cover = app_dir.join("library_600x900.jpg");
        let header = app_dir.join("header.jpg");
        let hero = app_dir.join("library_hero.jpg");
        for path in [&cover, &header, &hero] {
            std::fs::write(path, b"x").unwrap();
        }

        let previous = std::env::var("USM_STEAM_PATH").ok();
        std::env::set_var("USM_STEAM_PATH", &steam);
        let resolver = new_resolver(&tmp);
        let mut games = vec![game(730, "Local Only")];
        resolver.enrich_games(&mut games).await;
        match previous {
            Some(value) => std::env::set_var("USM_STEAM_PATH", value),
            None => std::env::remove_var("USM_STEAM_PATH"),
        }

        let cover_path = local_path_to_string(&cover);
        let header_path = local_path_to_string(&header);
        let hero_path = local_path_to_string(&hero);
        assert_eq!(games[0].cover_url.as_deref(), Some(cover_path.as_str()));
        assert_eq!(games[0].header_url.as_deref(), Some(header_path.as_str()));
        assert_eq!(games[0].hero_url.as_deref(), Some(hero_path.as_str()));

        let entry = resolver.try_get_cached(730).unwrap();
        assert_eq!(entry.cover_url.as_deref(), Some(cover_path.as_str()));
        assert_eq!(entry.header_url.as_deref(), Some(header_path.as_str()));
        assert_eq!(entry.hero_url.as_deref(), Some(hero_path.as_str()));
        assert!(entry.checked_at_unix_sec > 0);
    }

    #[tokio::test]
    async fn resolve_rejects_non_http_cached_url_without_network() {
        let _guard = env_lock().lock().await;
        let tmp = tempfile::tempdir().unwrap();
        let empty_steam = tmp.path().join("steam");
        std::fs::create_dir_all(&empty_steam).unwrap();
        let previous = std::env::var("USM_STEAM_PATH").ok();
        std::env::set_var("USM_STEAM_PATH", &empty_steam);
        let resolver = new_resolver(&tmp);
        lock(&resolver.cache).insert(
            424_242,
            CachedArtworkEntry {
                cover_url: Some("ftp://example.invalid/cover.jpg".to_string()),
                header_url: None,
                hero_url: None,
                parent_app_id: 0,
                checked_at_unix_sec: unix_now_sec(),
            },
        );
        let got = resolver.resolve(424_242, "cover").await;
        match previous {
            Some(value) => std::env::set_var("USM_STEAM_PATH", value),
            None => std::env::remove_var("USM_STEAM_PATH"),
        }
        assert_eq!(got, None);
    }
}
