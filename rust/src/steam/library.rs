//! Pure helpers for the games library merge pipeline: Unified Player
//! `GetOwnedGames` mapping, PICS product-info parsing and library sorting.

use std::cmp::Reverse;

use steamkit::types::key_value::KeyValue;
use steamkit_protos::steam::CPlayerGetOwnedGamesResponse;

use crate::models::GameItem;

/// Steam system app ids that are never shown in the game library.
const EXCLUDED_APP_IDS: [i32; 2] = [228980, 250820];

/// Maps a `Player.GetOwnedGames` response into library entries, skipping
/// invalid/system app ids. Blank names fall back to `App {id}`.
pub fn map_owned_games_response(resp: &CPlayerGetOwnedGamesResponse) -> Vec<GameItem> {
    let mut games = Vec::new();
    for game in &resp.games {
        let app_id = game.appid.unwrap_or(0);
        if app_id <= 0 || EXCLUDED_APP_IDS.contains(&app_id) {
            continue;
        }
        let name = match game.name.as_deref() {
            Some(raw) if !raw.trim().is_empty() => raw.to_string(),
            _ => format!("App {app_id}"),
        };
        games.push(GameItem {
            app_id,
            name,
            playtime_minutes: game.playtime_forever.unwrap_or(0),
            last_played_unix: i64::from(game.rtime_last_played.unwrap_or(0)),
            achievements_unlocked: None,
            achievements_total: None,
            card_drops_remaining: None,
            cover_url: None,
            header_url: None,
            hero_url: None,
        });
    }
    games
}

/// Extracts the positive app ids listed in a PICS package `appids` node.
pub fn parse_pics_package_appids(kv: &KeyValue) -> Vec<u32> {
    let node = kv.get("appids");
    if node == KeyValue::invalid() {
        return Vec::new();
    }
    node.children()
        .iter()
        .filter_map(|child| {
            let value = child.as_unsigned_integer(0);
            (value > 0).then_some(value)
        })
        .collect()
}

/// Parses a PICS app product into a `GameItem` when it is a named `game`
/// product. Artwork is ingested separately from the `common` node.
pub fn parse_pics_app_product(kv: &KeyValue, app_id: u32) -> Option<GameItem> {
    let app_id = i32::try_from(app_id).ok().filter(|id| *id > 0)?;
    let common = kv.get("common");
    if common == KeyValue::invalid() {
        return None;
    }
    let app_type = common.get("type").as_string().unwrap_or("");
    if !app_type.eq_ignore_ascii_case("game") {
        return None;
    }
    let name = common.get("name").as_string()?;
    if name.trim().is_empty() {
        return None;
    }
    Some(GameItem {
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
    })
}

/// Sorts games by playtime descending, then name (case-insensitive)
/// ascending.
pub fn sort_games(games: &mut [GameItem]) {
    games.sort_by_cached_key(|game| (Reverse(game.playtime_minutes), game.name.to_lowercase()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use steamkit_protos::steam::c_player_get_owned_games_response::Game;

    fn key_value(name: &str, value: &str) -> KeyValue {
        KeyValue::with_name_and_value(name, value)
    }

    fn game(app_id: i32, name: &str, playtime: i32) -> GameItem {
        GameItem {
            app_id,
            name: name.to_string(),
            playtime_minutes: playtime,
            last_played_unix: 0,
            achievements_unlocked: None,
            achievements_total: None,
            card_drops_remaining: None,
            cover_url: None,
            header_url: None,
            hero_url: None,
        }
    }

    #[test]
    fn maps_owned_games_response_skips_invalid_and_system_apps() {
        let response = CPlayerGetOwnedGamesResponse {
            game_count: Some(6),
            games: vec![
                Game {
                    appid: Some(730),
                    name: Some("Counter-Strike 2".to_string()),
                    playtime_forever: Some(125),
                    rtime_last_played: Some(1_700_000_000),
                    ..Default::default()
                },
                Game {
                    appid: Some(228980),
                    name: Some("Steamworks Common Redistributables".to_string()),
                    playtime_forever: Some(0),
                    rtime_last_played: Some(0),
                    ..Default::default()
                },
                Game {
                    appid: Some(250820),
                    name: Some("SteamVR".to_string()),
                    ..Default::default()
                },
                Game {
                    appid: Some(0),
                    name: Some("Zero".to_string()),
                    ..Default::default()
                },
                Game {
                    appid: Some(-3),
                    name: Some("Negative".to_string()),
                    ..Default::default()
                },
                Game {
                    appid: Some(440),
                    name: Some("   ".to_string()),
                    playtime_forever: None,
                    rtime_last_played: None,
                    ..Default::default()
                },
            ],
        };

        let games = map_owned_games_response(&response);
        assert_eq!(games.len(), 2);

        assert_eq!(games[0].app_id, 730);
        assert_eq!(games[0].name, "Counter-Strike 2");
        assert_eq!(games[0].playtime_minutes, 125);
        assert_eq!(games[0].last_played_unix, 1_700_000_000);
        assert_eq!(games[0].cover_url, None);

        assert_eq!(games[1].app_id, 440);
        assert_eq!(games[1].name, "App 440");
        assert_eq!(games[1].playtime_minutes, 0);
        assert_eq!(games[1].last_played_unix, 0);
    }

    #[test]
    fn maps_empty_owned_games_response() {
        let response = CPlayerGetOwnedGamesResponse::default();
        assert!(map_owned_games_response(&response).is_empty());
    }

    #[test]
    fn parses_pics_package_appids() {
        let mut appids = KeyValue::with_name("appids");
        appids.children_mut().push(key_value("0", "730"));
        appids.children_mut().push(key_value("1", "440"));
        appids.children_mut().push(key_value("2", "0"));
        appids.children_mut().push(key_value("3", "not-a-number"));
        appids.children_mut().push(key_value("4", " 620 "));
        let mut kv = KeyValue::with_name("packageinfo");
        kv.set("appids", appids);

        assert_eq!(parse_pics_package_appids(&kv), vec![730, 440, 620]);
    }

    #[test]
    fn parses_pics_package_appids_malformed() {
        assert!(parse_pics_package_appids(&KeyValue::new()).is_empty());
        let mut kv = KeyValue::with_name("packageinfo");
        kv.set("appids", KeyValue::with_name("appids"));
        assert!(parse_pics_package_appids(&kv).is_empty());

        let mut other = KeyValue::with_name("packageinfo");
        other.set("name", key_value("name", "730"));
        assert!(parse_pics_package_appids(&other).is_empty());
    }

    #[test]
    fn parses_pics_app_product_game() {
        let mut common = KeyValue::with_name("common");
        common.set("type", key_value("type", "Game"));
        common.set("name", key_value("name", "Portal 2"));
        let mut kv = KeyValue::with_name("appinfo");
        kv.set("common", common);

        let game = parse_pics_app_product(&kv, 620).unwrap();
        assert_eq!(game.app_id, 620);
        assert_eq!(game.name, "Portal 2");
        assert_eq!(game.playtime_minutes, 0);
        assert_eq!(game.last_played_unix, 0);
    }

    #[test]
    fn parses_pics_app_product_rejects_non_games_and_blank_names() {
        let mut dlc_common = KeyValue::with_name("common");
        dlc_common.set("type", key_value("type", "DLC"));
        dlc_common.set("name", key_value("name", "Some DLC"));
        let mut dlc = KeyValue::with_name("appinfo");
        dlc.set("common", dlc_common);
        assert!(parse_pics_app_product(&dlc, 100).is_none());

        let mut blank_common = KeyValue::with_name("common");
        blank_common.set("type", key_value("type", "game"));
        blank_common.set("name", key_value("name", "   "));
        let mut blank = KeyValue::with_name("appinfo");
        blank.set("common", blank_common);
        assert!(parse_pics_app_product(&blank, 101).is_none());

        let mut missing_name_common = KeyValue::with_name("common");
        missing_name_common.set("type", key_value("type", "game"));
        let mut missing_name = KeyValue::with_name("appinfo");
        missing_name.set("common", missing_name_common);
        assert!(parse_pics_app_product(&missing_name, 102).is_none());

        let mut no_common = KeyValue::with_name("appinfo");
        no_common.set("other", key_value("other", "x"));
        assert!(parse_pics_app_product(&no_common, 103).is_none());
        assert!(parse_pics_app_product(&KeyValue::new(), 104).is_none());
        assert!(parse_pics_app_product(&dlc, 0).is_none());
    }

    #[test]
    fn parses_pics_app_product_case_insensitive_type() {
        let mut common = KeyValue::with_name("common");
        common.set("type", key_value("type", "GAME"));
        common.set("name", key_value("name", "Half-Life"));
        let mut kv = KeyValue::with_name("appinfo");
        kv.set("common", common);
        assert_eq!(parse_pics_app_product(&kv, 70).unwrap().name, "Half-Life");
    }

    #[test]
    fn sorts_by_playtime_desc_then_lowercase_name() {
        let mut games = vec![
            game(1, "zeta", 10),
            game(2, "Alpha", 10),
            game(3, "beta", 50),
            game(4, "gamma", 0),
            game(5, "Delta", 10),
        ];
        sort_games(&mut games);
        let order: Vec<i32> = games.iter().map(|g| g.app_id).collect();
        assert_eq!(order, vec![3, 2, 5, 1, 4]);
    }

    #[test]
    fn sorts_empty_and_single_slices() {
        let mut empty: Vec<GameItem> = Vec::new();
        sort_games(&mut empty);
        assert!(empty.is_empty());

        let mut single = vec![game(10, "Solo", 0)];
        sort_games(&mut single);
        assert_eq!(single[0].app_id, 10);
    }
}
