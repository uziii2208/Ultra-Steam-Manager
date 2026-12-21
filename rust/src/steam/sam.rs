use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::Value;
use steamkit::base::client_msg::ClientMsgProtobuf;
use steamkit::base::generated::steam_language::EMsg;
use steamkit::base::packet_base::IPacketMsg;
use steamkit::error::SteamResult;
use steamkit::steam::handlers::client_msg_handler::ClientMsgHandler;
use steamkit::steam::steam_client::steam_client::SteamClient;
use steamkit_protos::steam::{CMsgClientGetUserStatsResponse, CMsgClientStoreUserStatsResponse};
use tokio::sync::oneshot;

use crate::models::{AchievementItem, GameSamData, StatItem};
use crate::services::http::HttpClient;

use super::job_wait::JobWaiter;
use super::schema::{AchievementSchemaEntry, ParsedSamSchema, StatKind};

#[derive(Debug, Clone)]
pub struct CachedSamState {
    pub crc_stats: u32,
    pub schema: ParsedSamSchema,
    pub raw_stats: HashMap<u32, u32>,
    pub unlock_times: HashMap<(u32, u8), i64>,
}

pub struct SamUserStatsHandler {
    get: JobWaiter<CMsgClientGetUserStatsResponse>,
    store: JobWaiter<CMsgClientStoreUserStatsResponse>,
}

impl SamUserStatsHandler {
    pub fn new() -> Self {
        Self {
            get: JobWaiter::new(),
            store: JobWaiter::new(),
        }
    }

    pub fn wait_get(
        &self,
        job_id: u64,
        game_id: Option<u64>,
    ) -> oneshot::Receiver<CMsgClientGetUserStatsResponse> {
        self.get.register(job_id, game_id)
    }

    pub fn wait_store(
        &self,
        job_id: u64,
        game_id: Option<u64>,
    ) -> oneshot::Receiver<CMsgClientStoreUserStatsResponse> {
        self.store.register(job_id, game_id)
    }

    pub fn cancel_get(&self, job_id: u64) {
        self.get.cancel(job_id);
    }

    pub fn cancel_store(&self, job_id: u64) {
        self.store.cancel(job_id);
    }

    #[cfg(test)]
    pub(crate) fn pending_get_count(&self) -> usize {
        self.get.pending_len()
    }

    #[cfg(test)]
    pub(crate) fn pending_store_count(&self) -> usize {
        self.store.pending_len()
    }
}

impl Default for SamUserStatsHandler {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl ClientMsgHandler for SamUserStatsHandler {
    async fn handle_msg(
        &self,
        _client: &SteamClient,
        packet_msg: &dyn IPacketMsg,
    ) -> SteamResult<()> {
        match packet_msg.msg_type() {
            EMsg::ClientGetUserStatsResponse => {
                // Ignore malformed responses instead of tearing down the client.
                let Ok(packet) =
                    ClientMsgProtobuf::<CMsgClientGetUserStatsResponse>::from_packet(packet_msg)
                else {
                    return Ok(());
                };
                let job_id = packet.header().proto.jobid_target.unwrap_or(0);
                let game_id = packet.body.game_id;
                self.get.complete(job_id, game_id, packet.body);
            }
            EMsg::ClientStoreUserStatsResponse => {
                let Ok(packet) =
                    ClientMsgProtobuf::<CMsgClientStoreUserStatsResponse>::from_packet(packet_msg)
                else {
                    return Ok(());
                };
                let job_id = packet.header().proto.jobid_target.unwrap_or(0);
                let game_id = packet.body.game_id;
                self.store.complete(job_id, game_id, packet.body);
            }
            _ => {}
        }
        Ok(())
    }
}

const GLOBAL_PERCENT_TIMEOUT: Duration = Duration::from_secs(6);

/// Parses the `achievementpercentages.achievements` array from the Steam Web
/// API global achievement percentages response.
pub fn parse_global_percentages(json: &Value) -> HashMap<String, f64> {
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
        if !percent.is_finite() {
            continue;
        }
        // The C# dictionary is OrdinalIgnoreCase: a case-variant duplicate
        // updates the existing entry's value while keeping the first key's
        // casing.
        let existing = percents
            .keys()
            .find(|key| key.eq_ignore_ascii_case(name))
            .cloned();
        if let Some(key) = existing {
            percents.insert(key, percent);
        } else {
            percents.insert(name.to_string(), percent);
        }
    }
    percents
}

type GlobalPercentCache = HashMap<i32, HashMap<String, f64>>;

fn global_percent_cache() -> &'static Mutex<GlobalPercentCache> {
    static CACHE: OnceLock<Mutex<GlobalPercentCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Returns the cached non-empty global percentage map for `app_id` without
/// issuing an HTTP request. Empty responses are never cached (matching the
/// C# `SamSchemaParser` behavior).
async fn fetch_global_percentages_with_cache<F, Fut>(
    app_id: i32,
    cache: &Mutex<GlobalPercentCache>,
    fetch_remote: F,
) -> HashMap<String, f64>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = HashMap<String, f64>>,
{
    if let Some(cached) = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&app_id)
        .cloned()
    {
        return cached;
    }
    let percents = fetch_remote().await;
    if !percents.is_empty() {
        cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(app_id, percents.clone());
    }
    percents
}

pub async fn fetch_global_percentages(http: &HttpClient, app_id: i32) -> HashMap<String, f64> {
    fetch_global_percentages_with_cache(app_id, global_percent_cache(), || async {
        let url = format!(
            "https://api.steampowered.com/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/?gameid={app_id}"
        );
        match http.get_json(&url, GLOBAL_PERCENT_TIMEOUT).await {
            Ok(json) => parse_global_percentages(&json),
            Err(_) => HashMap::new(),
        }
    })
    .await
}

fn round_scaled(value: f64, scale: f64) -> f64 {
    // Match C# Math.Round default (MidpointRounding.ToEven). If scaling a huge
    // finite value overflows to infinity, keep the original finite value.
    let scaled = value * scale;
    if !scaled.is_finite() {
        return value;
    }
    let rounded = scaled.round_ties_even() / scale;
    if rounded == 0.0 {
        0.0
    } else {
        rounded
    }
}

pub(crate) fn round_two(value: f64) -> f64 {
    round_scaled(value, 100.0)
}

fn round_four(value: f64) -> f64 {
    round_scaled(value, 10000.0)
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

#[allow(clippy::too_many_arguments)]
pub fn compose_sam_data_with_percents(
    app_id: i32,
    fallback_name: &str,
    source: &str,
    schema: &ParsedSamSchema,
    raw_stats: &HashMap<u32, u32>,
    unlock_times: &HashMap<(u32, u8), i64>,
    global_percents: &HashMap<String, f64>,
) -> GameSamData {
    let mut achievements = Vec::with_capacity(schema.achievements.len());
    for def in &schema.achievements {
        let u_stat_id = def.stat_id as u32;
        let bit_mask = 1u32.wrapping_shl(u32::from(def.bit_index));
        let has_bit = raw_stats
            .get(&u_stat_id)
            .is_some_and(|block_val| (block_val & bit_mask) != 0);
        let ts = unlock_times
            .get(&(u_stat_id, def.bit_index))
            .copied()
            .unwrap_or(0);
        let has_time = ts > 0;
        let is_achieved = has_bit || has_time;
        let global_percent = lookup_percent_ignore_case(global_percents, &def.id).map(round_two);

        achievements.push(AchievementItem {
            id: def.id.clone(),
            bit_index: i32::from(def.bit_index),
            stat_id: def.stat_id,
            name: def.name.clone(),
            description: def.description.clone(),
            icon_unlocked: def.icon_unlocked.clone(),
            icon_locked: def.icon_locked.clone(),
            achieved: is_achieved,
            unlock_time_unix: if is_achieved { ts } else { 0 },
            global_percent,
            hidden: def.hidden,
            protected_by_server: def.protected_by_server,
        });
    }

    let mut stats = Vec::with_capacity(schema.stats.len());
    for def in &schema.stats {
        let u_stat_id = def.stat_num as u32;
        let value = match raw_stats.get(&u_stat_id) {
            Some(&raw_bits) => match def.kind {
                StatKind::Float => round_four(decode_stat_value(StatKind::Float, raw_bits)),
                StatKind::Int => decode_stat_value(StatKind::Int, raw_bits),
            },
            None => def.default_value,
        };
        stats.push(StatItem {
            id: def.id.clone(),
            stat_num: def.stat_num,
            name: def.name.clone(),
            kind: def.kind.as_str().to_string(),
            value,
            increment_only: def.increment_only,
            protected_by_server: def.protected_by_server,
        });
    }

    let game_name = if !fallback_name.trim().is_empty() {
        fallback_name.to_string()
    } else if !schema.game_name.trim().is_empty() {
        schema.game_name.clone()
    } else {
        format!("App {app_id}")
    };

    GameSamData {
        app_id,
        game_name,
        achievements,
        stats,
        source: source.to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn compose_sam_data(
    http: &HttpClient,
    app_id: i32,
    fallback_name: &str,
    source: &str,
    schema: &ParsedSamSchema,
    raw_stats: &HashMap<u32, u32>,
    unlock_times: &HashMap<(u32, u8), i64>,
    _language: &str,
) -> GameSamData {
    let global_percents = fetch_global_percentages(http, app_id).await;
    compose_sam_data_with_percents(
        app_id,
        fallback_name,
        source,
        schema,
        raw_stats,
        unlock_times,
        &global_percents,
    )
}

/// Computes the achievement bitmask blocks that must be sent to Steam after
/// applying `unlock_ids` / `lock_ids` to the current raw stats.
///
/// Grouping and mask semantics mirror the C# `ComputeModifiedAchievementBlocks`:
/// current mask is seeded from `raw_stats` plus any positive `unlock_times`,
/// server-protected definitions are skipped, and only changed blocks are
/// returned. Achievement ids are matched case-insensitively (the C# caller
/// builds `OrdinalIgnoreCase` sets, so ids are normalized to lowercase here).
pub fn compute_modified_achievement_blocks(
    schema: &ParsedSamSchema,
    raw_stats: &HashMap<u32, u32>,
    unlock_times: &HashMap<(u32, u8), i64>,
    unlock_ids: &HashSet<String>,
    lock_ids: &HashSet<String>,
) -> HashMap<u32, u32> {
    // C# builds these sets with StringComparer.OrdinalIgnoreCase.
    let unlock_lower: HashSet<String> = unlock_ids.iter().map(|id| id.to_lowercase()).collect();
    let lock_lower: HashSet<String> = lock_ids.iter().map(|id| id.to_lowercase()).collect();

    let mut groups: HashMap<i32, Vec<&AchievementSchemaEntry>> = HashMap::new();
    for def in &schema.achievements {
        groups.entry(def.stat_id).or_default().push(def);
    }

    let mut modified_blocks = HashMap::new();
    for (stat_id, defs) in groups {
        let u_stat_id = stat_id as u32;
        let mut current_mask = raw_stats.get(&u_stat_id).copied().unwrap_or(0);
        for def in &defs {
            let timestamp = unlock_times.get(&(u_stat_id, def.bit_index));
            if timestamp.is_some_and(|ts| *ts > 0) {
                current_mask |= 1u32.wrapping_shl(u32::from(def.bit_index));
            }
        }

        let mut new_mask = current_mask;
        for def in &defs {
            if def.protected_by_server {
                continue;
            }
            let bit = 1u32.wrapping_shl(u32::from(def.bit_index));
            let id = def.id.to_lowercase();
            if unlock_lower.contains(&id) {
                new_mask |= bit;
            } else if lock_lower.contains(&id) {
                new_mask &= !bit;
            }
        }

        if new_mask != current_mask {
            modified_blocks.insert(u_stat_id, new_mask);
        }
    }
    modified_blocks
}

pub fn encode_stat_value(kind: StatKind, value: f64) -> u32 {
    match kind {
        StatKind::Int => (value.round_ties_even() as i32) as u32,
        StatKind::Float => (value as f32).to_bits(),
    }
}

pub fn decode_stat_value(kind: StatKind, raw: u32) -> f64 {
    match kind {
        StatKind::Float => f32::from_bits(raw) as f64,
        StatKind::Int => (raw as i32) as f64,
    }
}

pub fn update_sam_state_after_store(
    state: &mut CachedSamState,
    crc_stats: u32,
    stat_mutations: &HashMap<u32, u32>,
    modified_blocks: &HashMap<u32, u32>,
    now_unix_sec: i64,
) {
    state.crc_stats = crc_stats;
    for (&stat_id, &value) in stat_mutations {
        state.raw_stats.insert(stat_id, value);
    }
    for (&stat_id, &mask) in modified_blocks {
        state.raw_stats.insert(stat_id, mask);
        for bit in 0..32u8 {
            let bit_mask = 1u32.wrapping_shl(u32::from(bit));
            if mask & bit_mask != 0 {
                let entry = state.unlock_times.entry((stat_id, bit));
                match entry {
                    std::collections::hash_map::Entry::Occupied(mut occupied) => {
                        if *occupied.get() <= 0 {
                            occupied.insert(now_unix_sec);
                        }
                    }
                    std::collections::hash_map::Entry::Vacant(vacant) => {
                        vacant.insert(now_unix_sec);
                    }
                }
            } else {
                state.unlock_times.remove(&(stat_id, bit));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam::schema::{AchievementSchemaEntry, StatSchemaEntry};
    use serde_json::json;
    use steamkit::base::packet_base::PacketClientMsgProtobuf;
    use steamkit::types::job_id::JobID;

    const TIMEOUT: Duration = Duration::from_secs(1);

    fn ach(id: &str, stat_id: i32, bit_index: u8) -> AchievementSchemaEntry {
        AchievementSchemaEntry {
            id: id.to_string(),
            stat_id,
            bit_index,
            name: format!("Name {id}"),
            description: format!("Desc {id}"),
            icon_unlocked: format!("https://icon/{id}.jpg"),
            icon_locked: format!("https://icon/{id}_g.jpg"),
            hidden: false,
            protected_by_server: false,
        }
    }

    fn stat(id: &str, stat_num: i32, kind: StatKind, default_value: f64) -> StatSchemaEntry {
        StatSchemaEntry {
            id: id.to_string(),
            stat_num,
            name: format!("Name {id}"),
            kind,
            default_value,
            increment_only: false,
            protected_by_server: false,
        }
    }

    fn set(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn modified_blocks_unlock_bits_protected_lock_clear_and_unchanged() {
        let mut protected = ach("ACH_PROTECTED", 10, 1);
        protected.protected_by_server = true;
        let schema = ParsedSamSchema {
            game_name: String::new(),
            achievements: vec![
                ach("ACH_BIT0", 10, 0),
                ach("ACH_BIT31", 10, 31),
                protected,
                ach("ACH_LOCKED", 10, 2),
                ach("ACH_OTHER", 20, 5),
            ],
            stats: vec![],
        };

        // unlock bit 0 and bit 31
        let blocks = compute_modified_achievement_blocks(
            &schema,
            &HashMap::new(),
            &HashMap::new(),
            &set(&["ACH_BIT0", "ACH_BIT31"]),
            &HashSet::new(),
        );
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[&10], (1u32 << 0) | (1u32 << 31));

        // protected achievement is skipped even when requested
        let blocks = compute_modified_achievement_blocks(
            &schema,
            &HashMap::new(),
            &HashMap::new(),
            &set(&["ACH_PROTECTED"]),
            &HashSet::new(),
        );
        assert!(blocks.is_empty());

        // lock clears a bit seeded from raw_stats; block still emitted with new mask
        let raw: HashMap<u32, u32> = [(10u32, 1u32 << 2)].into_iter().collect();
        let blocks = compute_modified_achievement_blocks(
            &schema,
            &raw,
            &HashMap::new(),
            &HashSet::new(),
            &set(&["ACH_LOCKED"]),
        );
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[&10], 0);

        // unchanged block is omitted (raw already has the bit set)
        let raw: HashMap<u32, u32> = [(10u32, 1u32 << 0)].into_iter().collect();
        let blocks = compute_modified_achievement_blocks(
            &schema,
            &raw,
            &HashMap::new(),
            &set(&["ACH_BIT0"]),
            &HashSet::new(),
        );
        assert!(blocks.is_empty());

        // multiple stats in one call
        let blocks = compute_modified_achievement_blocks(
            &schema,
            &HashMap::new(),
            &HashMap::new(),
            &set(&["ACH_BIT0", "ACH_OTHER"]),
            &HashSet::new(),
        );
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[&10], 1);
        assert_eq!(blocks[&20], 1u32 << 5);
    }

    #[test]
    fn modified_blocks_seed_from_unlock_times_and_clear_them() {
        let schema = ParsedSamSchema {
            game_name: String::new(),
            achievements: vec![ach("ACH_A", 10, 0), ach("ACH_B", 10, 3)],
            stats: vec![],
        };
        let unlock_times: HashMap<(u32, u8), i64> =
            [((10u32, 0u8), 1_700_000_000i64), ((10u32, 3u8), 0i64)]
                .into_iter()
                .collect();

        // bit 0 is considered achieved from the unlock timestamp, so locking it
        // produces a block with that bit cleared.
        let blocks = compute_modified_achievement_blocks(
            &schema,
            &HashMap::new(),
            &unlock_times,
            &HashSet::new(),
            &set(&["ACH_A"]),
        );
        assert_eq!(blocks.get(&10), Some(&0));

        // bit 3 has a non-positive timestamp so it is not seeded; unlocking it
        // emits only bit 3.
        let blocks = compute_modified_achievement_blocks(
            &schema,
            &HashMap::new(),
            &unlock_times,
            &set(&["ACH_B"]),
            &HashSet::new(),
        );
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[&10], (1u32 << 0) | (1u32 << 3));
    }

    #[test]
    fn modified_blocks_ids_are_case_insensitive_and_unlock_wins() {
        let schema = ParsedSamSchema {
            game_name: String::new(),
            achievements: vec![ach("ACH_ONE", 10, 0), ach("ACH_TWO", 10, 1)],
            stats: vec![],
        };
        let blocks = compute_modified_achievement_blocks(
            &schema,
            &HashMap::new(),
            &HashMap::new(),
            &set(&["ach_one"]),
            &HashSet::new(),
        );
        assert_eq!(blocks.get(&10), Some(&1));

        // unlock takes precedence over lock when both list the same id
        let blocks = compute_modified_achievement_blocks(
            &schema,
            &HashMap::new(),
            &HashMap::new(),
            &set(&["ACH_TWO"]),
            &set(&["ach_two"]),
        );
        assert_eq!(blocks.get(&10), Some(&(1u32 << 1)));
    }

    #[test]
    fn stat_encoding_and_decoding() {
        assert_eq!(encode_stat_value(StatKind::Int, 7.6), 8);
        assert_eq!(encode_stat_value(StatKind::Int, 2.5), 2); // ties to even
        assert_eq!(encode_stat_value(StatKind::Int, 3.5), 4);
        assert_eq!(encode_stat_value(StatKind::Int, -1.0), u32::MAX);
        assert_eq!(decode_stat_value(StatKind::Int, 8), 8.0);
        assert_eq!(decode_stat_value(StatKind::Int, u32::MAX), -1.0);

        let bits = encode_stat_value(StatKind::Float, 1.25);
        assert_eq!(bits, 0x3FA0_0000);
        assert_eq!(decode_stat_value(StatKind::Float, bits), 1.25);
        let roundtrip = encode_stat_value(StatKind::Float, 123.456_789);
        assert_eq!(
            decode_stat_value(StatKind::Float, roundtrip),
            123.456_789_f64 as f32 as f64
        );
    }

    struct ComposeFixture {
        schema: ParsedSamSchema,
        raw_stats: HashMap<u32, u32>,
        unlock_times: HashMap<(u32, u8), i64>,
        percents: HashMap<String, f64>,
    }

    fn compose_fixture() -> ComposeFixture {
        let mut protected = ach("ACH_PROTECTED", 12, 3);
        protected.protected_by_server = true;
        let mut score = stat("Score", 11, StatKind::Int, 5.0);
        score.increment_only = true;
        let schema = ParsedSamSchema {
            game_name: "Schema Game".to_string(),
            achievements: vec![
                ach("ACH_A", 12, 0),
                ach("ACH_B", 12, 1),
                ach("ACH_C", 12, 2),
                protected,
            ],
            stats: vec![
                score,
                stat("Rate", 13, StatKind::Float, 1.5),
                stat("DefaultOnly", 14, StatKind::Float, 2.25),
            ],
        };
        let raw_stats: HashMap<u32, u32> = [
            (12u32, 0b0001u32),
            (11u32, 42u32),
            (13u32, encode_stat_value(StatKind::Float, 1.234_567)),
        ]
        .into_iter()
        .collect();
        let unlock_times: HashMap<(u32, u8), i64> =
            [((12u32, 1u8), 1_700_000_000i64), ((12u32, 2u8), 0i64)]
                .into_iter()
                .collect();
        let percents: HashMap<String, f64> = [
            ("ACH_A".to_string(), 12.3456),
            ("ach_b".to_string(), 48.12678),
            ("OTHER".to_string(), 1.0),
        ]
        .into_iter()
        .collect();
        ComposeFixture {
            schema,
            raw_stats,
            unlock_times,
            percents,
        }
    }

    #[test]
    fn composes_sam_data_with_percents() {
        let fixture = compose_fixture();
        let data = compose_sam_data_with_percents(
            730,
            "",
            "steamkit_cm",
            &fixture.schema,
            &fixture.raw_stats,
            &fixture.unlock_times,
            &fixture.percents,
        );
        assert_eq!(data.app_id, 730);
        assert_eq!(data.game_name, "Schema Game");
        assert_eq!(data.source, "steamkit_cm");
        assert_eq!(data.achievements.len(), 4);

        let a = &data.achievements[0];
        assert_eq!(a.id, "ACH_A");
        assert_eq!(a.bit_index, 0);
        assert_eq!(a.stat_id, 12);
        assert_eq!(a.name, "Name ACH_A");
        assert_eq!(a.description, "Desc ACH_A");
        assert_eq!(a.icon_unlocked, "https://icon/ACH_A.jpg");
        assert_eq!(a.icon_locked, "https://icon/ACH_A_g.jpg");
        assert!(a.achieved);
        assert_eq!(a.unlock_time_unix, 0);
        assert_eq!(a.global_percent, Some(12.35));
        assert!(!a.hidden && !a.protected_by_server);

        let b = &data.achievements[1];
        assert!(b.achieved);
        assert_eq!(b.unlock_time_unix, 1_700_000_000);
        assert_eq!(b.global_percent, Some(48.13));

        let c = &data.achievements[2];
        assert!(!c.achieved);
        assert_eq!(c.unlock_time_unix, 0);
        assert_eq!(c.global_percent, None);

        assert!(data.achievements[3].protected_by_server);
        assert!(!data.achievements[3].achieved);

        assert_eq!(data.stats.len(), 3);
        let score = &data.stats[0];
        assert_eq!(score.id, "Score");
        assert_eq!(score.stat_num, 11);
        assert_eq!(score.kind, "int");
        assert_eq!(score.value, 42.0);
        assert!(score.increment_only);
        let rate = &data.stats[1];
        assert_eq!(rate.kind, "float");
        assert_eq!(rate.value, 1.2346);
        let default_only = &data.stats[2];
        assert_eq!(default_only.kind, "float");
        assert_eq!(default_only.value, 2.25);
    }

    #[test]
    fn rounding_uses_ties_even_and_guards_overflow() {
        // C# Math.Round uses MidpointRounding.ToEven by default.
        assert_eq!(round_two(50.125), 50.12);
        assert_eq!(round_two(50.375), 50.38);
        assert_eq!(round_four(1.03125), 1.0312);
        assert_eq!(round_four(1.09375), 1.0938);
        // Scaling overflows to infinity: keep the finite original value.
        assert_eq!(round_two(f64::MAX), f64::MAX);
        assert_eq!(round_four(f64::MAX), f64::MAX);
        assert_eq!(round_two(-0.0).to_bits(), 0.0_f64.to_bits());
    }

    #[test]
    fn compose_rounds_midpoints_to_even() {
        let schema = ParsedSamSchema {
            game_name: "G".to_string(),
            achievements: vec![ach("MID", 12, 0)],
            stats: vec![stat("MidFloat", 13, StatKind::Float, 0.0)],
        };
        let raw_stats: HashMap<u32, u32> = [(13u32, encode_stat_value(StatKind::Float, 1.03125))]
            .into_iter()
            .collect();
        let percents: HashMap<String, f64> = [("mid".to_string(), 50.125)].into_iter().collect();
        let data = compose_sam_data_with_percents(
            1,
            "",
            "src",
            &schema,
            &raw_stats,
            &HashMap::new(),
            &percents,
        );
        assert_eq!(data.achievements[0].global_percent, Some(50.12));
        assert_eq!(data.stats[0].value, 1.0312);
    }

    #[test]
    fn compose_fallback_name_and_unlock_time_rules() {
        let mut fixture = compose_fixture();
        let schema = fixture.schema;
        let raw_stats = &mut fixture.raw_stats;
        let unlock_times = &mut fixture.unlock_times;
        let percents = &fixture.percents;
        let data = compose_sam_data_with_percents(
            730,
            "Fallback Name",
            "src",
            &schema,
            raw_stats,
            unlock_times,
            percents,
        );
        assert_eq!(data.game_name, "Fallback Name");

        let empty_schema = ParsedSamSchema {
            game_name: "  ".to_string(),
            ..Default::default()
        };
        let data = compose_sam_data_with_percents(
            730,
            "   ",
            "src",
            &empty_schema,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(data.game_name, "App 730");

        // achieved via bit and timestamp present -> timestamp kept
        raw_stats.insert(12, 1 << 0);
        unlock_times.insert((12, 0), 1500);
        // negative timestamp: not achieved, unlock time stays 0
        unlock_times.insert((12, 1), -9);
        let data = compose_sam_data_with_percents(
            730,
            "",
            "src",
            &schema,
            raw_stats,
            unlock_times,
            percents,
        );
        let a = &data.achievements[0];
        assert!(a.achieved);
        assert_eq!(a.unlock_time_unix, 1500);
        let b = &data.achievements[1];
        assert!(!b.achieved);
        assert_eq!(b.unlock_time_unix, 0);
    }

    #[test]
    fn parses_global_percentages_and_ignores_invalid() {
        let json = json!({
            "achievementpercentages": {
                "achievements": [
                    {"name": "AchOne", "percent": 12.345},
                    {"name": "AchTwo", "percent": "48.5"},
                    {"name": "AchInt", "percent": 50},
                    {"name": "AchBad", "percent": "not-a-number"},
                    {"name": "AchNull", "percent": null},
                    {"name": "", "percent": 5.0},
                    {"name": "   ", "percent": 5.0},
                    {"percent": 1.0},
                    "junk",
                    {"name": "AchBool", "percent": true},
                    {"name": "DupKey", "percent": 10.0},
                    {"name": "dupkey", "percent": 20.0}
                ]
            }
        });
        let percents = parse_global_percentages(&json);
        assert_eq!(percents.len(), 4);
        assert_eq!(percents.get("AchOne"), Some(&12.345));
        assert_eq!(percents.get("AchTwo"), Some(&48.5));
        assert_eq!(percents.get("AchInt"), Some(&50.0));
        // Case-variant duplicate updates the existing entry, keeps first casing.
        assert_eq!(percents.get("DupKey"), Some(&20.0));
        assert!(!percents.contains_key("dupkey"));
        assert_eq!(
            percents
                .keys()
                .filter(|key| key.eq_ignore_ascii_case("dupkey"))
                .count(),
            1
        );

        assert!(parse_global_percentages(&json!({})).is_empty());
        assert!(parse_global_percentages(&json!({
            "achievementpercentages": {"achievements": "nope"}
        }))
        .is_empty());
        assert!(parse_global_percentages(&json!(null)).is_empty());
    }

    #[tokio::test]
    async fn global_percentages_cache_hit_skips_fetch_and_miss_caches_nonempty() {
        let cache: Mutex<GlobalPercentCache> = Mutex::new(HashMap::new());
        let mut seeded = HashMap::new();
        seeded.insert("ACH_A".to_string(), 12.5);

        let fetched =
            fetch_global_percentages_with_cache(730, &cache, || async { seeded.clone() }).await;
        assert_eq!(fetched.get("ACH_A"), Some(&12.5));
        assert_eq!(
            cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(&730),
            Some(&fetched)
        );

        // A cached app must return without invoking the remote fetch closure.
        let cached = fetch_global_percentages_with_cache(730, &cache, || async {
            panic!("cached global percentages must not perform an HTTP fetch")
        })
        .await;
        assert_eq!(cached, fetched);
    }

    #[tokio::test]
    async fn global_percentages_cache_does_not_cache_empty_maps() {
        let cache: Mutex<GlobalPercentCache> = Mutex::new(HashMap::new());
        let empty =
            fetch_global_percentages_with_cache(731, &cache, || async { HashMap::new() }).await;
        assert!(empty.is_empty());
        assert!(cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&731)
            .is_none());

        let mut later = HashMap::new();
        later.insert("ACH_B".to_string(), 25.0);
        let fetched =
            fetch_global_percentages_with_cache(731, &cache, || async { later.clone() }).await;
        assert_eq!(fetched.get("ACH_B"), Some(&25.0));
        assert_eq!(
            cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(&731),
            Some(&fetched)
        );
    }

    #[test]
    fn update_sam_state_after_store_sets_stats_and_blocks() {
        let mut state = CachedSamState {
            crc_stats: 1,
            schema: ParsedSamSchema::default(),
            raw_stats: [(10u32, 0u32), (11u32, 5u32)].into_iter().collect(),
            unlock_times: [((10u32, 0u8), 111i64)].into_iter().collect(),
        };
        let mutations: HashMap<u32, u32> = [(11u32, 6u32)].into_iter().collect();
        let blocks: HashMap<u32, u32> = [(10u32, 0b11u32)].into_iter().collect();
        update_sam_state_after_store(&mut state, 99, &mutations, &blocks, 5000);
        assert_eq!(state.crc_stats, 99);
        assert_eq!(state.raw_stats.get(&10), Some(&0b11));
        assert_eq!(state.raw_stats.get(&11), Some(&6));
        assert_eq!(state.unlock_times.get(&(10, 0)), Some(&111));
        assert_eq!(state.unlock_times.get(&(10, 1)), Some(&5000));

        // clearing a bit removes its unlock time
        let blocks: HashMap<u32, u32> = [(10u32, 0b01u32)].into_iter().collect();
        update_sam_state_after_store(&mut state, 100, &HashMap::new(), &blocks, 6000);
        assert_eq!(state.raw_stats.get(&10), Some(&0b01));
        assert_eq!(state.unlock_times.get(&(10, 0)), Some(&111));
        assert!(!state.unlock_times.contains_key(&(10, 1)));
    }

    fn get_response_packet(job_id: Option<u64>, game_id: Option<u64>, crc: u32) -> Vec<u8> {
        let mut msg = ClientMsgProtobuf::<CMsgClientGetUserStatsResponse>::new(
            EMsg::ClientGetUserStatsResponse,
        );
        msg.header_mut().proto.jobid_target = job_id;
        msg.body = CMsgClientGetUserStatsResponse {
            game_id,
            eresult: Some(1),
            crc_stats: Some(crc),
            schema: Some(vec![1, 2, 3]),
            stats: Vec::new(),
            achievement_blocks: Vec::new(),
        };
        steamkit::base::client_msg::IClientMsg::serialize(&msg)
    }

    fn store_response_packet(job_id: Option<u64>, game_id: Option<u64>, crc: u32) -> Vec<u8> {
        let mut msg = ClientMsgProtobuf::<CMsgClientStoreUserStatsResponse>::new(
            EMsg::ClientStoreUserStatsResponse,
        );
        msg.header_mut().proto.jobid_target = job_id;
        msg.body = CMsgClientStoreUserStatsResponse {
            game_id,
            eresult: Some(1),
            crc_stats: Some(crc),
            stats_failed_validation: Vec::new(),
            stats_out_of_date: Some(false),
        };
        steamkit::base::client_msg::IClientMsg::serialize(&msg)
    }

    struct RawPacket {
        msg_type: EMsg,
        data: Vec<u8>,
    }

    impl IPacketMsg for RawPacket {
        fn is_proto(&self) -> bool {
            true
        }
        fn msg_type(&self) -> EMsg {
            self.msg_type
        }
        fn target_job_id(&self) -> JobID {
            JobID::from_value(0)
        }
        fn source_job_id(&self) -> JobID {
            JobID::from_value(0)
        }
        fn get_data(&self) -> &[u8] {
            &self.data
        }
    }

    #[tokio::test]
    async fn handler_completes_get_and_store_waiters() {
        let client = SteamClient::new();
        client.add_handler(SamUserStatsHandler::new()).unwrap();
        let handler = client.get_handler::<SamUserStatsHandler>().unwrap();

        let rx = handler.wait_get(42, Some(730));
        let packet = PacketClientMsgProtobuf::new(
            EMsg::ClientGetUserStatsResponse,
            get_response_packet(Some(42), Some(730), 7),
        )
        .unwrap();
        assert!(client.receive_test_packet_msg(&packet).await);
        let body = JobWaiter::wait_with_timeout(rx, TIMEOUT).await.unwrap();
        assert_eq!(body.game_id, Some(730));
        assert_eq!(body.crc_stats, Some(7));
        assert_eq!(body.eresult, Some(1));

        let rx = handler.wait_store(77, Some(730));
        let packet = PacketClientMsgProtobuf::new(
            EMsg::ClientStoreUserStatsResponse,
            store_response_packet(Some(77), Some(730), 9),
        )
        .unwrap();
        assert!(client.receive_test_packet_msg(&packet).await);
        let body = JobWaiter::wait_with_timeout(rx, TIMEOUT).await.unwrap();
        assert_eq!(body.game_id, Some(730));
        assert_eq!(body.crc_stats, Some(9));

        // mismatched target job id falls back to the pending waiter by game id
        let rx = handler.wait_get(42, Some(731));
        let packet = PacketClientMsgProtobuf::new(
            EMsg::ClientGetUserStatsResponse,
            get_response_packet(Some(999), Some(731), 11),
        )
        .unwrap();
        assert!(client.receive_test_packet_msg(&packet).await);
        let body = JobWaiter::wait_with_timeout(rx, TIMEOUT).await.unwrap();
        assert_eq!(body.crc_stats, Some(11));

        // missing target job id and wrong game id fall back to the sole pending
        // waiter
        let rx = handler.wait_get(43, Some(732));
        let packet = PacketClientMsgProtobuf::new(
            EMsg::ClientGetUserStatsResponse,
            get_response_packet(None, Some(733), 12),
        )
        .unwrap();
        assert!(client.receive_test_packet_msg(&packet).await);
        let body = JobWaiter::wait_with_timeout(rx, TIMEOUT).await.unwrap();
        assert_eq!(body.crc_stats, Some(12));

        // malformed response is ignored (no error, waiter still pending)
        let rx = handler.wait_get(88, Some(999));
        let malformed = RawPacket {
            msg_type: EMsg::ClientGetUserStatsResponse,
            data: vec![0xff, 0xff],
        };
        assert!(handler.handle_msg(&client, &malformed).await.is_ok());
        assert_eq!(handler.get.pending_len(), 1);
        handler.cancel_get(88);
        assert!(JobWaiter::wait_with_timeout(rx, Duration::from_millis(20))
            .await
            .is_none());
    }
}
