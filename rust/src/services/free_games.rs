//! Live Steam free-to-keep giveaways and trending free releases scanner.
//!
//! Mirrors `backend/Services/FreeGamesService.cs`.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::Value;

use crate::models::{FreeSteamDealItem, FreeSteamEventsCatalog};
use crate::services::http::HttpClient;

const STORE_ASSETS_BASE: &str = "https://shared.akamai.steamstatic.com/store_item_assets/";
const SEARCH_TIMEOUT: Duration = Duration::from_secs(10);
const METADATA_TIMEOUT: Duration = Duration::from_secs(12);
const CACHE_TTL: Duration = Duration::from_secs(15 * 60);
const MAX_TRENDING_ITEMS: usize = 12;
const APP_ID_FROM_URL_PATTERN: &str = r"(?i)/steam/apps/(\d+)/";

#[derive(Debug)]
struct CacheEntry {
    language: String,
    fetched_at: Instant,
    catalog: FreeSteamEventsCatalog,
}

pub struct FreeGamesService {
    http: HttpClient,
    cache: Mutex<Option<CacheEntry>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn app_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(APP_ID_FROM_URL_PATTERN).expect("valid app id regex"))
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

fn starts_with_ignore_ascii_case(value: &str, prefix: &str) -> bool {
    value
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// Returns the string value of a property if it is a non-blank JSON string.
fn get_str(value: &Value, prop: &str) -> Option<String> {
    let Value::String(text) = value.as_object()?.get(prop)? else {
        return None;
    };
    if text.trim().is_empty() {
        None
    } else {
        Some(text.clone())
    }
}

fn get_i32(value: &Value, prop: &str) -> Option<i32> {
    let number = value.as_object()?.get(prop)?.as_i64()?;
    i32::try_from(number).ok()
}

fn get_i64(value: &Value, prop: &str) -> Option<i64> {
    value.as_object()?.get(prop)?.as_i64()
}

/// Percent-encodes a query component (RFC 3986 unreserved characters kept).
fn percent_encode_component(value: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

impl FreeGamesService {
    pub fn new(http: HttpClient) -> Self {
        Self {
            http,
            cache: Mutex::new(None),
        }
    }

    pub fn cached_giveaway_count(&self) -> usize {
        let guard = lock(&self.cache);
        guard
            .as_ref()
            .map(|entry| entry.catalog.giveaways.len())
            .unwrap_or(0)
    }

    fn cached_catalog(&self, steam_lang: &str) -> Option<FreeSteamEventsCatalog> {
        let guard = lock(&self.cache);
        let entry = guard.as_ref()?;
        if entry.language == steam_lang && entry.fetched_at.elapsed() < CACHE_TTL {
            Some(entry.catalog.clone())
        } else {
            None
        }
    }

    pub async fn get_free_events(
        &self,
        language: &str,
        force_refresh: bool,
    ) -> FreeSteamEventsCatalog {
        let steam_lang = steam_language(language);

        if !force_refresh {
            if let Some(catalog) = self.cached_catalog(steam_lang) {
                return catalog;
            }
        }

        let vn_url = format!(
            "https://store.steampowered.com/search/results/?maxprice=free&specials=1&ndl=1&cc=VN&l={steam_lang}&json=1"
        );
        let us_url = "https://store.steampowered.com/search/results/?maxprice=free&specials=1&ndl=1&cc=US&l=english&json=1".to_string();
        let trending_url = format!(
            "https://store.steampowered.com/search/results/?maxprice=free&filter=popularnew&category1=998&ndl=1&cc=VN&l={steam_lang}&json=1"
        );

        let (vn_ids, us_ids, trending_raw) = tokio::join!(
            fetch_search_app_ids(&self.http, &vn_url),
            fetch_search_app_ids(&self.http, &us_url),
            fetch_search_app_ids(&self.http, &trending_url),
        );

        let mut giveaway_ids = Vec::new();
        let mut giveaway_seen = HashSet::new();
        for id in vn_ids.into_iter().chain(us_ids) {
            if giveaway_seen.insert(id) {
                giveaway_ids.push(id);
            }
        }

        let mut trending_ids = Vec::new();
        let mut trending_seen = HashSet::new();
        for id in trending_raw {
            if !giveaway_seen.contains(&id) && trending_seen.insert(id) {
                trending_ids.push(id);
                if trending_ids.len() == MAX_TRENDING_ITEMS {
                    break;
                }
            }
        }

        let mut all_ids = Vec::new();
        let mut all_seen = HashSet::new();
        for id in giveaway_ids.iter().chain(trending_ids.iter()) {
            if all_seen.insert(*id) {
                all_ids.push(*id);
            }
        }

        let mut details_by_id =
            fetch_store_items_metadata(&self.http, &all_ids, steam_lang, "VN").await;

        // US-only giveaways may not be visible in the VN country context; retry with US.
        let missing_giveaways: Vec<i32> = giveaway_ids
            .iter()
            .copied()
            .filter(|id| !details_by_id.contains_key(id))
            .collect();
        if !missing_giveaways.is_empty() {
            let us_details =
                fetch_store_items_metadata(&self.http, &missing_giveaways, steam_lang, "US").await;
            details_by_id.extend(us_details);
        }

        let mut giveaways = Vec::new();
        for id in &giveaway_ids {
            if let Some(item) = details_by_id.get_mut(id) {
                item.kind = "giveaway".to_string();
                if item.discount_pct <= 0 {
                    item.discount_pct = 100;
                }
                giveaways.push(item.clone());
            }
        }

        let mut trending_free = Vec::new();
        for id in &trending_ids {
            if let Some(item) = details_by_id.get_mut(id) {
                item.kind = "free_popular".to_string();
                trending_free.push(item.clone());
            }
        }

        let catalog = FreeSteamEventsCatalog {
            fetched_at_unix_ms: now_unix_ms(),
            giveaways,
            trending_free,
        };

        {
            let mut guard = lock(&self.cache);
            *guard = Some(CacheEntry {
                language: steam_lang.to_string(),
                fetched_at: Instant::now(),
                catalog: catalog.clone(),
            });
        }

        catalog
    }
}

async fn fetch_search_app_ids(http: &HttpClient, url: &str) -> Vec<i32> {
    match http.get_json(url, SEARCH_TIMEOUT).await {
        Ok(json) => extract_app_ids_from_search(&json),
        Err(_) => Vec::new(),
    }
}

async fn fetch_store_items_metadata(
    http: &HttpClient,
    app_ids: &[i32],
    steam_lang: &str,
    country_code: &str,
) -> HashMap<i32, FreeSteamDealItem> {
    if app_ids.is_empty() {
        return HashMap::new();
    }

    let ids_json = app_ids
        .iter()
        .map(|id| format!("{{\"appid\":{id}}}"))
        .collect::<Vec<_>>()
        .join(",");
    let input_json = format!(
        "{{\"ids\":[{ids_json}],\"context\":{{\"country_code\":\"{country_code}\",\"language\":\"{steam_lang}\"}},\"data_request\":{{\"include_assets\":true,\"include_basic_info\":true,\"include_release\":true}}}}"
    );
    let url = format!(
        "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/?input_json={}",
        percent_encode_component(&input_json)
    );

    match http.get_json(&url, METADATA_TIMEOUT).await {
        Ok(json) => parse_store_items(&json, steam_lang),
        Err(_) => HashMap::new(),
    }
}

pub fn steam_language(language: &str) -> &'static str {
    if language.eq_ignore_ascii_case("en-US") {
        "english"
    } else {
        "vietnamese"
    }
}

pub fn extract_app_ids_from_search(json: &Value) -> Vec<i32> {
    let mut ids = Vec::new();
    let Some(items) = json.get("items").and_then(Value::as_array) else {
        return ids;
    };
    let regex = app_id_regex();
    for item in items {
        let Some(logo) = get_str(item, "logo") else {
            continue;
        };
        let Some(captures) = regex.captures(&logo) else {
            continue;
        };
        let Some(app_id) = captures
            .get(1)
            .and_then(|matched| matched.as_str().parse::<i32>().ok())
        else {
            continue;
        };
        if app_id > 0 {
            ids.push(app_id);
        }
    }
    ids
}

pub fn parse_store_items(json: &Value, steam_lang: &str) -> HashMap<i32, FreeSteamDealItem> {
    let mut map = HashMap::new();
    let Some(items) = json
        .get("response")
        .and_then(|response| response.get("store_items"))
        .and_then(Value::as_array)
    else {
        return map;
    };

    let default_final_price = if steam_lang == "vietnamese" {
        "Miễn phí"
    } else {
        "Free"
    };

    for item in items {
        let Some(app_id) = get_i32(item, "appid").filter(|id| *id > 0) else {
            continue;
        };

        let name = get_str(item, "name").unwrap_or_else(|| format!("Steam App #{app_id}"));
        let item_type = get_i32(item, "type").unwrap_or(0);
        let item_type_label = if item_type == 4 {
            "DLC / Gói mở rộng"
        } else {
            "Game"
        }
        .to_string();

        let parent_app_id = item
            .get("related_items")
            .and_then(|related| get_i32(related, "parent_appid"))
            .filter(|id| *id > 0);

        let mut short_description = String::new();
        let mut publisher = String::new();
        if let Some(basic_info) = item.get("basic_info").filter(|value| value.is_object()) {
            short_description = get_str(basic_info, "short_description").unwrap_or_default();
            if let Some(publishers) = basic_info
                .get("publishers")
                .and_then(Value::as_array)
                .filter(|publishers| !publishers.is_empty())
            {
                publisher = get_str(&publishers[0], "name").unwrap_or_default();
            } else if let Some(developers) = basic_info
                .get("developers")
                .and_then(Value::as_array)
                .filter(|developers| !developers.is_empty())
            {
                publisher = get_str(&developers[0], "name").unwrap_or_default();
            }
        }

        let mut header_url = None;
        let mut cover_url = None;
        if let Some(assets) = item.get("assets").filter(|value| value.is_object()) {
            let format = get_str(assets, "asset_url_format")
                .unwrap_or_else(|| format!("steam/apps/{app_id}/${{FILENAME}}"));
            let header_rel = get_str(assets, "header")
                .or_else(|| get_str(assets, "main_capsule"))
                .or_else(|| get_str(assets, "small_capsule"));
            let cover_rel = get_str(assets, "library_capsule")
                .or_else(|| get_str(assets, "library_capsule_2x"))
                .or_else(|| header_rel.clone());
            if let Some(rel) = header_rel.as_deref() {
                header_url = Some(build_asset_url(&format, rel));
            }
            if let Some(rel) = cover_rel.as_deref() {
                cover_url = Some(build_asset_url(&format, rel));
            }
        }

        let mut package_id = None;
        let mut original_price_formatted = None;
        let mut final_price_formatted = default_final_price.to_string();
        let mut discount_pct = 0;
        let mut free_to_keep_ends_unix = None;

        if let Some(bpo) = item
            .get("best_purchase_option")
            .filter(|value| value.is_object())
        {
            package_id = get_i32(bpo, "packageid").filter(|id| *id > 0);
            original_price_formatted = get_str(bpo, "formatted_original_price");
            if let Some(final_price) = get_str(bpo, "formatted_final_price") {
                final_price_formatted = final_price;
            }
            if let Some(discount) = get_i32(bpo, "discount_pct") {
                discount_pct = discount;
            }
            if let Some(ends) = get_i64(bpo, "free_to_keep_ends").filter(|ends| *ends > 0) {
                free_to_keep_ends_unix = Some(ends);
            }
        }

        map.insert(
            app_id,
            FreeSteamDealItem {
                app_id,
                package_id,
                parent_app_id,
                name,
                kind: "giveaway".to_string(),
                item_type_label,
                short_description,
                publisher,
                original_price_formatted,
                final_price_formatted,
                discount_pct,
                free_to_keep_ends_unix,
                header_url,
                cover_url,
                store_url: format!("https://store.steampowered.com/app/{app_id}"),
            },
        );
    }

    map
}

pub fn build_asset_url(format: &str, rel: &str) -> String {
    if starts_with_ignore_ascii_case(rel, "http://")
        || starts_with_ignore_ascii_case(rel, "https://")
    {
        return rel.to_string();
    }

    let trimmed = rel.trim_start_matches('/');
    let substituted = if format.contains("${FILENAME}") {
        format.replace("${FILENAME}", trimmed)
    } else {
        format!("steam/apps/{trimmed}")
    };

    format!("{STORE_ASSETS_BASE}{}", substituted.trim_start_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Instant;

    #[test]
    fn steam_language_maps_en_us_case_insensitively() {
        assert_eq!(steam_language("en-US"), "english");
        assert_eq!(steam_language("EN-us"), "english");
        assert_eq!(steam_language("en-us"), "english");
        assert_eq!(steam_language("vi-VN"), "vietnamese");
        assert_eq!(steam_language(""), "vietnamese");
        assert_eq!(steam_language("fr-FR"), "vietnamese");
    }

    #[test]
    fn extract_app_ids_from_search_preserves_order_and_skips_invalid() {
        let json = json!({
            "items": [
                {"logo": "https://cdn.akamai.steamstatic.com/steam/apps/123/header.jpg?t=1"},
                {"logo": "/STEAM/APPS/456/capsule.png"},
                {"logo": "https://cdn/steam/apps/0/x.jpg"},
                {"logo": "https://example.com/foo.jpg"},
                {"logo": "   "},
                {"name": "no logo"},
                {"logo": 42},
                {"logo": "/steam/apps/abc/x.jpg"},
                {"logo": "/steam/apps/999999999999/x.jpg"},
                {"logo": "/steam/apps/123/other.jpg"}
            ],
            "total_count": 10
        });
        assert_eq!(extract_app_ids_from_search(&json), vec![123, 456, 123]);
    }

    #[test]
    fn extract_app_ids_from_search_handles_empty_and_malformed() {
        assert!(extract_app_ids_from_search(&json!({})).is_empty());
        assert!(extract_app_ids_from_search(&json!({"items": []})).is_empty());
        assert!(extract_app_ids_from_search(&json!({"items": "nope"})).is_empty());
        assert!(extract_app_ids_from_search(&json!(null)).is_empty());
        assert!(extract_app_ids_from_search(&json!([1, 2, 3])).is_empty());
    }

    fn sample_store_items() -> Value {
        json!({
            "response": {
                "store_items": [
                    {
                        "appid": 200,
                        "name": "Cool DLC",
                        "type": 4,
                        "related_items": {"parent_appid": 100},
                        "basic_info": {
                            "short_description": "Adds stuff",
                            "publishers": [{"name": "PubCo"}],
                            "developers": [{"name": "DevCo"}]
                        },
                        "assets": {
                            "asset_url_format": "steam/apps/200/${FILENAME}",
                            "header": "header.jpg",
                            "main_capsule": "main.jpg",
                            "library_capsule": "library.jpg"
                        },
                        "best_purchase_option": {
                            "packageid": 555,
                            "formatted_original_price": "100.000₫",
                            "formatted_final_price": "0₫",
                            "discount_pct": 100,
                            "free_to_keep_ends": 1700000000
                        }
                    },
                    {
                        "appid": 300,
                        "type": 0,
                        "basic_info": {
                            "short_description": "",
                            "publishers": [],
                            "developers": [{"name": "DevOnly"}]
                        },
                        "assets": {},
                        "best_purchase_option": {}
                    },
                    {
                        "appid": 400,
                        "name": "Minimal",
                        "assets": {"header": "/h.jpg", "library_capsule_2x": "lib2x.jpg"},
                        "best_purchase_option": {"formatted_final_price": "Free", "discount_pct": 0}
                    },
                    {"appid": 0, "name": "bad"},
                    {"name": "no appid"}
                ]
            }
        })
    }

    #[test]
    fn parse_store_items_maps_giveaway_dlc_fields() {
        let map = parse_store_items(&sample_store_items(), "vietnamese");
        let item = map.get(&200).expect("app 200 present");
        assert_eq!(item.app_id, 200);
        assert_eq!(item.package_id, Some(555));
        assert_eq!(item.parent_app_id, Some(100));
        assert_eq!(item.name, "Cool DLC");
        assert_eq!(item.kind, "giveaway");
        assert_eq!(item.item_type_label, "DLC / Gói mở rộng");
        assert_eq!(item.short_description, "Adds stuff");
        assert_eq!(item.publisher, "PubCo");
        assert_eq!(item.original_price_formatted.as_deref(), Some("100.000₫"));
        assert_eq!(item.final_price_formatted, "0₫");
        assert_eq!(item.discount_pct, 100);
        assert_eq!(item.free_to_keep_ends_unix, Some(1700000000));
        assert_eq!(
            item.header_url.as_deref(),
            Some(
                "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/200/header.jpg"
            )
        );
        assert_eq!(
            item.cover_url.as_deref(),
            Some("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/200/library.jpg")
        );
        assert_eq!(item.store_url, "https://store.steampowered.com/app/200");
    }

    #[test]
    fn parse_store_items_applies_defaults_and_developer_fallback() {
        let map = parse_store_items(&sample_store_items(), "en-US");
        let item = map.get(&300).expect("app 300 present");
        assert_eq!(item.name, "Steam App #300");
        assert_eq!(item.kind, "giveaway");
        assert_eq!(item.item_type_label, "Game");
        assert_eq!(item.parent_app_id, None);
        assert_eq!(item.short_description, "");
        assert_eq!(item.publisher, "DevOnly");
        assert_eq!(item.original_price_formatted, None);
        assert_eq!(item.final_price_formatted, "Free");
        assert_eq!(item.discount_pct, 0);
        assert_eq!(item.free_to_keep_ends_unix, None);
        assert_eq!(item.header_url, None);
        assert_eq!(item.cover_url, None);
        assert_eq!(item.package_id, None);
        assert_eq!(item.store_url, "https://store.steampowered.com/app/300");
    }

    #[test]
    fn parse_store_items_uses_vietnamese_default_price() {
        let map = parse_store_items(&sample_store_items(), "vietnamese");
        let item = map.get(&300).expect("app 300 present");
        assert_eq!(item.final_price_formatted, "Miễn phí");
    }

    #[test]
    fn parse_store_items_builds_asset_urls_with_default_format() {
        let map = parse_store_items(&sample_store_items(), "vietnamese");
        let item = map.get(&400).expect("app 400 present");
        assert_eq!(item.name, "Minimal");
        assert_eq!(
            item.header_url.as_deref(),
            Some("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/400/h.jpg")
        );
        assert_eq!(
            item.cover_url.as_deref(),
            Some(
                "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/400/lib2x.jpg"
            )
        );
        assert_eq!(item.final_price_formatted, "Free");
        assert_eq!(item.publisher, "");
        assert_eq!(item.short_description, "");
        assert_eq!(item.original_price_formatted, None);
        assert_eq!(item.parent_app_id, None);
        assert_eq!(item.package_id, None);
    }

    #[test]
    fn parse_store_items_skips_invalid_and_malformed() {
        let map = parse_store_items(&sample_store_items(), "vietnamese");
        assert_eq!(map.len(), 3);
        assert!(!map.contains_key(&0));

        assert!(parse_store_items(&json!({}), "vietnamese").is_empty());
        assert!(parse_store_items(&json!([]), "vietnamese").is_empty());
        assert!(parse_store_items(&json!({"response": {}}), "vietnamese").is_empty());
        assert!(
            parse_store_items(&json!({"response": {"store_items": "nope"}}), "vietnamese")
                .is_empty()
        );
        assert!(
            parse_store_items(&json!({"response": {"store_items": []}}), "vietnamese").is_empty()
        );
    }

    #[test]
    fn parse_store_items_falls_back_to_capsules_and_whitespace_handling() {
        let json = json!({
            "response": {
                "store_items": [
                    {
                        "appid": 501,
                        "name": "  ",
                        "basic_info": {
                            "publishers": [{"name": "   "}],
                            "developers": [{"name": "DevCo"}]
                        },
                        "assets": {
                            "asset_url_format": "store_item_assets/${FILENAME}",
                            "main_capsule": "capsule.jpg",
                            "small_capsule": "small.jpg"
                        }
                    },
                    {
                        "appid": 502,
                        "assets": {
                            "small_capsule": "small.jpg"
                        },
                        "best_purchase_option": {
                            "free_to_keep_ends": 0,
                            "discount_pct": -5
                        }
                    }
                ]
            }
        });
        let map = parse_store_items(&json, "en-US");
        let first = map.get(&501).unwrap();
        assert_eq!(first.name, "Steam App #501");
        assert_eq!(first.publisher, "");
        assert_eq!(
            first.header_url.as_deref(),
            Some("https://shared.akamai.steamstatic.com/store_item_assets/store_item_assets/capsule.jpg")
        );
        assert_eq!(
            first.cover_url.as_deref(),
            Some("https://shared.akamai.steamstatic.com/store_item_assets/store_item_assets/capsule.jpg")
        );
        let second = map.get(&502).unwrap();
        assert_eq!(second.free_to_keep_ends_unix, None);
        assert_eq!(second.discount_pct, -5);
        assert_eq!(
            second.header_url.as_deref(),
            Some(
                "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/502/small.jpg"
            )
        );
    }

    #[test]
    fn build_asset_url_handles_absolute_and_relative_paths() {
        assert_eq!(
            build_asset_url("whatever", "https://example.com/a.jpg"),
            "https://example.com/a.jpg"
        );
        assert_eq!(
            build_asset_url("whatever", "HTTP://example.com/b.jpg"),
            "HTTP://example.com/b.jpg"
        );
        assert_eq!(
            build_asset_url("steam/apps/42/${FILENAME}", "/header.jpg"),
            "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/42/header.jpg"
        );
        assert_eq!(
            build_asset_url("steam/apps/42/${FILENAME}", "header.jpg"),
            "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/42/header.jpg"
        );
        assert_eq!(
            build_asset_url("no-placeholder", "/path/to/img.jpg"),
            "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/path/to/img.jpg"
        );
        assert_eq!(
            build_asset_url("/leading/slash/${FILENAME}", "h.jpg"),
            "https://shared.akamai.steamstatic.com/store_item_assets/leading/slash/h.jpg"
        );
    }

    #[test]
    fn percent_encoding_matches_uri_escaping() {
        assert_eq!(
            percent_encode_component("{\"ids\":[{\"appid\":1}]}"),
            "%7B%22ids%22%3A%5B%7B%22appid%22%3A1%7D%5D%7D"
        );
        assert_eq!(percent_encode_component("a-b_c.d~e f"), "a-b_c.d~e%20f");
    }

    #[test]
    fn new_service_has_empty_cache() {
        let service = FreeGamesService::new(HttpClient::new());
        assert_eq!(service.cached_giveaway_count(), 0);
    }

    #[tokio::test]
    async fn cached_catalog_hit_returns_without_network() {
        let service = FreeGamesService::new(HttpClient::new());
        let catalog = FreeSteamEventsCatalog {
            fetched_at_unix_ms: 123,
            giveaways: vec![FreeSteamDealItem {
                app_id: 10,
                ..Default::default()
            }],
            trending_free: vec![],
        };
        {
            let mut guard = service.cache.lock().unwrap();
            *guard = Some(CacheEntry {
                language: "vietnamese".to_string(),
                fetched_at: Instant::now(),
                catalog: catalog.clone(),
            });
        }
        assert_eq!(service.cached_giveaway_count(), 1);
        let got = service.get_free_events("vi-VN", false).await;
        assert_eq!(got, catalog);
    }
}
