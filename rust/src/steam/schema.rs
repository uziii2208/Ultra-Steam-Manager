//! Steam binary achievement schema reader.
//!
//! Reads Valve's binary KeyValue format used by `UserGameStatsSchema_*.bin` and
//! `UserGameStats_*.bin`, then extracts achievement/stat schema definitions and
//! local user stat values/unlock timestamps.

use std::collections::HashMap;
use std::io::Cursor;

/// Maximum nesting depth for binary KeyValue containers. Guards against
/// stack exhaustion from maliciously nested input.
const MAX_DEPTH: usize = 64;

#[derive(Debug, thiserror::Error)]
pub enum SchemaError {
    #[error("unexpected eof")]
    UnexpectedEof,
    #[error("invalid binary type {0}")]
    InvalidType(u8),
    #[error("invalid utf8")]
    InvalidUtf8,
    #[error("io: {0}")]
    Io(String),
    #[error("nesting depth exceeded")]
    DepthExceeded,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VdfValue {
    String(String),
    Int32(i32),
    Float32(f32),
    UInt64(u64),
    Int64(i64),
    Other,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BinaryKv {
    pub name: String,
    pub value: Option<VdfValue>,
    pub children: Vec<BinaryKv>,
}

impl BinaryKv {
    /// Case-insensitive direct child lookup.
    pub fn get(&self, key: &str) -> Option<&BinaryKv> {
        self.children
            .iter()
            .find(|child| child.name.eq_ignore_ascii_case(key))
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(|node| match &node.value {
            Some(VdfValue::String(s)) => Some(s.as_str()),
            _ => None,
        })
    }

    pub fn get_i64(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(node_i64)
    }
}

fn node_i64(node: &BinaryKv) -> Option<i64> {
    match &node.value {
        Some(VdfValue::Int32(v)) => Some(*v as i64),
        Some(VdfValue::Int64(v)) => Some(*v),
        Some(VdfValue::UInt64(v)) => Some(i64::try_from(*v).unwrap_or(i64::MAX)),
        _ => None,
    }
}

fn node_text(node: &BinaryKv) -> Option<String> {
    match &node.value {
        Some(VdfValue::String(s)) => Some(s.clone()),
        Some(VdfValue::Int32(v)) => Some(v.to_string()),
        Some(VdfValue::Int64(v)) => Some(v.to_string()),
        Some(VdfValue::UInt64(v)) => Some(v.to_string()),
        Some(VdfValue::Float32(v)) => Some(v.to_string()),
        Some(VdfValue::Other) | None => None,
    }
}

fn node_i32_or_str(node: &BinaryKv) -> Option<i32> {
    match &node.value {
        Some(VdfValue::String(s)) => s.trim().parse::<i32>().ok(),
        Some(VdfValue::Int32(v)) => Some(*v),
        Some(VdfValue::Int64(v)) => i32::try_from(*v).ok(),
        Some(VdfValue::UInt64(v)) => i32::try_from(*v).ok(),
        _ => None,
    }
}

fn read_cstring(c: &mut Cursor<&[u8]>) -> Result<String, SchemaError> {
    let buf = *c.get_ref();
    let pos = c.position() as usize;
    let rest = buf.get(pos..).ok_or(SchemaError::UnexpectedEof)?;
    let nul = rest
        .iter()
        .position(|&b| b == 0)
        .ok_or(SchemaError::UnexpectedEof)?;
    let text = std::str::from_utf8(&rest[..nul])
        .map_err(|_| SchemaError::InvalidUtf8)?
        .to_owned();
    c.set_position((pos + nul + 1) as u64);
    Ok(text)
}

fn read_array<const N: usize>(c: &mut Cursor<&[u8]>) -> Result<[u8; N], SchemaError> {
    let buf = *c.get_ref();
    let pos = c.position() as usize;
    let end = pos.checked_add(N).ok_or(SchemaError::UnexpectedEof)?;
    let bytes = buf.get(pos..end).ok_or(SchemaError::UnexpectedEof)?;
    let mut out = [0u8; N];
    out.copy_from_slice(bytes);
    c.set_position(end as u64);
    Ok(out)
}

enum ParsedNode {
    End,
    Entry(BinaryKv),
}

fn read_node(c: &mut Cursor<&[u8]>, depth: usize) -> Result<ParsedNode, SchemaError> {
    let [ty] = read_array::<1>(c)?;
    if ty == 8 {
        return Ok(ParsedNode::End);
    }
    if !matches!(ty, 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 10) {
        return Err(SchemaError::InvalidType(ty));
    }
    let name = read_cstring(c)?;
    if ty == 0 {
        if depth >= MAX_DEPTH {
            return Err(SchemaError::DepthExceeded);
        }
        let mut children = Vec::new();
        loop {
            match read_node(c, depth + 1)? {
                ParsedNode::End => break,
                ParsedNode::Entry(node) => children.push(node),
            }
        }
        return Ok(ParsedNode::Entry(BinaryKv {
            name,
            value: None,
            children,
        }));
    }
    let value = match ty {
        1 | 5 => VdfValue::String(read_cstring(c)?),
        2 => VdfValue::Int32(i32::from_le_bytes(read_array::<4>(c)?)),
        3 => VdfValue::Float32(f32::from_le_bytes(read_array::<4>(c)?)),
        4 | 6 => {
            let _ = read_array::<4>(c)?;
            VdfValue::Other
        }
        7 => VdfValue::UInt64(u64::from_le_bytes(read_array::<8>(c)?)),
        10 => VdfValue::Int64(i64::from_le_bytes(read_array::<8>(c)?)),
        _ => unreachable!(),
    };
    Ok(ParsedNode::Entry(BinaryKv {
        name,
        value: Some(value),
        children: Vec::new(),
    }))
}

/// Reads a Valve binary KeyValue stream into a virtual root node.
pub fn read_binary_kv(bytes: &[u8]) -> Result<BinaryKv, SchemaError> {
    if bytes.is_empty() {
        return Err(SchemaError::UnexpectedEof);
    }
    let mut cursor = Cursor::new(bytes);
    let mut children = Vec::new();
    loop {
        if cursor.position() as usize >= bytes.len() {
            break;
        }
        match read_node(&mut cursor, 0)? {
            ParsedNode::End => break,
            ParsedNode::Entry(node) => children.push(node),
        }
    }
    Ok(BinaryKv {
        name: String::new(),
        value: None,
        children,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatKind {
    Int,
    Float,
}

impl StatKind {
    pub fn as_str(self) -> &'static str {
        match self {
            StatKind::Int => "int",
            StatKind::Float => "float",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AchievementSchemaEntry {
    pub id: String,
    pub stat_id: i32,
    pub bit_index: u8,
    pub name: String,
    pub description: String,
    pub icon_unlocked: String,
    pub icon_locked: String,
    pub hidden: bool,
    pub protected_by_server: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StatSchemaEntry {
    pub id: String,
    pub stat_num: i32,
    pub name: String,
    pub kind: StatKind,
    pub default_value: f64,
    pub increment_only: bool,
    pub protected_by_server: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedSamSchema {
    pub game_name: String,
    pub achievements: Vec<AchievementSchemaEntry>,
    pub stats: Vec<StatSchemaEntry>,
}

fn resolve_localized(node: Option<&BinaryKv>, language: &str) -> String {
    let Some(node) = node else {
        return String::new();
    };
    if let Some(text) = node_text(node) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if node.children.is_empty() {
        return String::new();
    }
    let prefer_vietnamese = language.eq_ignore_ascii_case("vi-VN");
    let order: &[&str] = if prefer_vietnamese {
        &["vietnamese", "english", "tchinese", "schinese"]
    } else {
        &["english", "vietnamese"]
    };
    for lang_key in order {
        if let Some(child) = node.get(lang_key) {
            if let Some(text) = node_text(child) {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    return trimmed.to_string();
                }
            }
        }
    }
    for child in &node.children {
        if let Some(text) = node_text(child) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    String::new()
}

fn build_icon_url(app_id: i32, icon_file: &str) -> String {
    let icon = icon_file.trim();
    if icon.is_empty() {
        return String::new();
    }
    let lower = icon.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return icon.to_string();
    }
    format!(
        "https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/{app_id}/{}",
        icon.trim_start_matches('/')
    )
}

fn is_truthy(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
}

/// Schema files wrap their contents in a single container named after the app
/// id; also tolerate schemas whose fields live directly at the root.
fn schema_scope(root: &BinaryKv, app_id: i32) -> &BinaryKv {
    if root.get("stats").is_some() || root.get("gamename").is_some() {
        return root;
    }
    let app_id_str = app_id.to_string();
    if let Some(node) = root
        .children
        .iter()
        .find(|child| child.name.eq_ignore_ascii_case(&app_id_str))
    {
        return node;
    }
    if root.children.len() == 1 {
        return &root.children[0];
    }
    root
}

pub fn parse_schema(
    bytes: &[u8],
    app_id: i32,
    language: &str,
) -> Result<ParsedSamSchema, SchemaError> {
    let kv = read_binary_kv(bytes)?;
    let scope = schema_scope(&kv, app_id);
    let game_name = scope
        .get("gamename")
        .and_then(node_text)
        .unwrap_or_default();

    let Some(stats_root) = scope.get("stats") else {
        return Ok(ParsedSamSchema {
            game_name,
            ..Default::default()
        });
    };
    if stats_root.children.is_empty() {
        return Ok(ParsedSamSchema {
            game_name,
            ..Default::default()
        });
    }

    let mut achievements = Vec::new();
    let mut stats = Vec::new();

    for stat_kv in &stats_root.children {
        let stat_id = stat_kv
            .get("id")
            .and_then(node_i32_or_str)
            .or_else(|| stat_kv.name.trim().parse::<i32>().ok())
            .unwrap_or(-1);
        if stat_id < 0 {
            continue;
        }

        let raw_type = stat_kv
            .get("type")
            .and_then(node_text)
            .or_else(|| stat_kv.get("type_int").and_then(node_text))
            .unwrap_or_default();
        let raw_type = raw_type.trim();
        let bits_node = stat_kv.get("bits");
        let is_achievement_block = raw_type == "4"
            || raw_type.eq_ignore_ascii_case("ACHIEVEMENTS")
            || raw_type.eq_ignore_ascii_case("ACHIEVEMENT")
            || bits_node.is_some_and(|bits| !bits.children.is_empty());

        let block_permission = stat_kv
            .get("permission")
            .and_then(node_i32_or_str)
            .unwrap_or(0);

        if is_achievement_block {
            let Some(bits) = bits_node else {
                continue;
            };
            for bit_kv in &bits.children {
                let bit_index = bit_kv
                    .get("bit")
                    .and_then(node_i32_or_str)
                    .or_else(|| bit_kv.name.trim().parse::<i32>().ok())
                    .unwrap_or(-1);
                if !(0..=31).contains(&bit_index) {
                    continue;
                }

                let bit_name = bit_kv.get("name").and_then(node_text).unwrap_or_default();
                if bit_name.trim().is_empty() {
                    continue;
                }

                let display = bit_kv.get("display");
                let ach_id = bit_name;

                let localized_name =
                    resolve_localized(display.and_then(|node| node.get("name")), language);
                let name = if localized_name.trim().is_empty() {
                    ach_id.clone()
                } else {
                    localized_name
                };
                let description =
                    resolve_localized(display.and_then(|node| node.get("desc")), language);

                let hidden_raw = display
                    .and_then(|node| node.get("hidden"))
                    .and_then(node_text)
                    .or_else(|| bit_kv.get("hidden").and_then(node_text))
                    .unwrap_or_else(|| "0".to_string());
                let hidden = is_truthy(&hidden_raw);

                let icon = display
                    .and_then(|node| node.get("icon"))
                    .and_then(node_text)
                    .unwrap_or_default();
                let mut icon_gray = display
                    .and_then(|node| node.get("icon_gray"))
                    .and_then(node_text)
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let icon = icon.trim();
                if icon_gray.is_empty() {
                    icon_gray = icon.to_string();
                }

                let bit_permission = bit_kv
                    .get("permission")
                    .and_then(node_i32_or_str)
                    .unwrap_or(block_permission);

                achievements.push(AchievementSchemaEntry {
                    id: ach_id,
                    stat_id,
                    bit_index: bit_index as u8,
                    name,
                    description,
                    icon_unlocked: build_icon_url(app_id, icon),
                    icon_locked: build_icon_url(app_id, &icon_gray),
                    hidden,
                    protected_by_server: (bit_permission & 2) != 0,
                });
            }
        } else if raw_type == "1"
            || raw_type.eq_ignore_ascii_case("INT")
            || raw_type == "2"
            || raw_type.eq_ignore_ascii_case("FLOAT")
            || raw_type == "3"
            || raw_type.eq_ignore_ascii_case("AVGRATE")
        {
            let is_float = raw_type == "2"
                || raw_type == "3"
                || raw_type.eq_ignore_ascii_case("FLOAT")
                || raw_type.eq_ignore_ascii_case("AVGRATE");

            let stat_api_id = stat_kv.get("name").and_then(node_text).unwrap_or_default();
            let stat_api_id = if stat_api_id.trim().is_empty() {
                format!("stat_{stat_id}")
            } else {
                stat_api_id
            };

            let localized_name = resolve_localized(
                stat_kv
                    .get("display")
                    .and_then(|display| display.get("name")),
                language,
            );
            let name = if localized_name.trim().is_empty() {
                stat_api_id.clone()
            } else {
                localized_name
            };

            let increment_only = stat_kv
                .get("incrementonly")
                .and_then(node_text)
                .is_some_and(|raw| is_truthy(&raw));

            let default_value = stat_kv
                .get("default")
                .and_then(node_text)
                .filter(|raw| !raw.trim().is_empty())
                .and_then(|raw| raw.trim().parse::<f64>().ok())
                .unwrap_or(0.0);

            stats.push(StatSchemaEntry {
                id: stat_api_id,
                stat_num: stat_id,
                name,
                kind: if is_float {
                    StatKind::Float
                } else {
                    StatKind::Int
                },
                default_value,
                increment_only,
                protected_by_server: (block_permission & 2) != 0,
            });
        }
    }

    Ok(ParsedSamSchema {
        game_name,
        achievements,
        stats,
    })
}

pub fn parse_schema_file(
    path: &std::path::Path,
    app_id: i32,
    language: &str,
) -> Result<ParsedSamSchema, SchemaError> {
    let bytes = std::fs::read(path).map_err(|err| SchemaError::Io(err.to_string()))?;
    parse_schema(&bytes, app_id, language)
}

pub type LocalUserStats = (HashMap<u32, u32>, HashMap<(u32, u8), i64>);

pub fn read_local_user_stats(bytes: &[u8]) -> Result<LocalUserStats, SchemaError> {
    let kv = read_binary_kv(bytes)?;
    let mut stat_values: HashMap<u32, u32> = HashMap::new();
    let mut unlock_times: HashMap<(u32, u8), i64> = HashMap::new();

    let scope = if kv.children.len() == 1
        && kv.children[0].value.is_none()
        && !kv.children[0].children.is_empty()
    {
        &kv.children[0]
    } else if let Some(cache) = kv
        .get("cache")
        .filter(|node| node.value.is_none() && !node.children.is_empty())
    {
        cache
    } else {
        &kv
    };

    let children = match scope.get("stats") {
        Some(stats_node) if !stats_node.children.is_empty() => &stats_node.children,
        _ => &scope.children,
    };

    for entry in children {
        let Ok(stat_id) = entry.name.parse::<u32>() else {
            continue;
        };

        if let Some(data_node) = entry.get("data") {
            if let Some(raw) = node_i64(data_node) {
                stat_values.insert(stat_id, raw as u32);
            }
        }

        if let Some(times_node) = entry.get("AchievementTimes") {
            for time_child in &times_node.children {
                let Ok(bit_raw) = time_child.name.trim().parse::<i64>() else {
                    continue;
                };
                if !(0..=31).contains(&bit_raw) {
                    continue;
                }
                if let Some(ts) = node_i64(time_child) {
                    if ts > 0 {
                        unlock_times.insert((stat_id, bit_raw as u8), ts);
                    }
                }
            }
        }
    }

    Ok((stat_values, unlock_times))
}

pub fn read_local_user_stats_file(path: &std::path::Path) -> Result<LocalUserStats, SchemaError> {
    let bytes = std::fs::read(path).map_err(|err| SchemaError::Io(err.to_string()))?;
    read_local_user_stats(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> Vec<u8> {
        let mut b = v.as_bytes().to_vec();
        b.push(0);
        b
    }
    fn entry_str(name: &str, val: &str) -> Vec<u8> {
        let mut b = vec![1];
        b.extend(s(name));
        b.extend(s(val));
        b
    }
    fn entry_i32(name: &str, val: i32) -> Vec<u8> {
        let mut b = vec![2];
        b.extend(s(name));
        b.extend(val.to_le_bytes());
        b
    }
    fn entry_f32(name: &str, val: f32) -> Vec<u8> {
        let mut b = vec![3];
        b.extend(s(name));
        b.extend(val.to_le_bytes());
        b
    }
    fn entry_u64(name: &str, val: u64) -> Vec<u8> {
        let mut b = vec![7];
        b.extend(s(name));
        b.extend(val.to_le_bytes());
        b
    }
    fn entry_i64(name: &str, val: i64) -> Vec<u8> {
        let mut b = vec![10];
        b.extend(s(name));
        b.extend(val.to_le_bytes());
        b
    }
    fn container(name: &str, children: &[Vec<u8>]) -> Vec<u8> {
        let mut b = vec![0];
        b.extend(s(name));
        for c in children {
            b.extend(c);
        }
        b.push(8);
        b
    }
    fn root(children: &[Vec<u8>]) -> Vec<u8> {
        let mut b = vec![];
        for c in children {
            b.extend(c);
        }
        b.push(8);
        b
    }

    fn fixture_schema() -> Vec<u8> {
        let ach_block = container(
            "12",
            &[
                entry_str("type", "ACHIEVEMENTS"),
                container(
                    "bits",
                    &[
                        container(
                            "0",
                            &[
                                entry_str("name", "ACH_ONE"),
                                container(
                                    "display",
                                    &[
                                        container(
                                            "name",
                                            &[
                                                entry_str("english", "First"),
                                                entry_str("vietnamese", "Đầu tiên"),
                                            ],
                                        ),
                                        container("desc", &[entry_str("english", "Desc one")]),
                                        entry_str("hidden", "1"),
                                        entry_str("icon", "abc.jpg"),
                                        entry_str("icon_gray", "abc_g.jpg"),
                                    ],
                                ),
                                entry_i32("permission", 2),
                            ],
                        ),
                        container(
                            "1",
                            &[
                                entry_str("name", "ACH_TWO"),
                                container(
                                    "display",
                                    &[
                                        container("name", &[entry_str("english", "Second")]),
                                        entry_str("hidden", "0"),
                                        entry_str("icon", "two.jpg"),
                                    ],
                                ),
                            ],
                        ),
                    ],
                ),
            ],
        );
        let stat_block = container(
            "11",
            &[
                entry_str("type", "INT"),
                entry_str("name", "Score"),
                container(
                    "display",
                    &[container(
                        "name",
                        &[
                            entry_str("vietnamese", "Điểm"),
                            entry_str("english", "Score"),
                        ],
                    )],
                ),
                entry_str("default", "5"),
                entry_str("incrementonly", "1"),
            ],
        );
        root(&[container(
            "2406770",
            &[
                container("stats", &[stat_block, ach_block]),
                entry_i32("version", 11),
                entry_str("gamename", "Test Game"),
            ],
        )])
    }

    #[test]
    fn parses_schema_and_localizes() {
        let bytes = fixture_schema();
        let vi = parse_schema(&bytes, 2406770, "vi-VN").unwrap();
        assert_eq!(vi.game_name, "Test Game");
        assert_eq!(vi.achievements.len(), 2);
        let a = &vi.achievements[0];
        assert_eq!(a.id, "ACH_ONE");
        assert_eq!(a.stat_id, 12);
        assert_eq!(a.bit_index, 0);
        assert_eq!(a.name, "Đầu tiên");
        assert_eq!(a.description, "Desc one");
        assert!(a.hidden && a.protected_by_server);
        assert_eq!(
            a.icon_unlocked,
            "https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/2406770/abc.jpg"
        );
        assert_eq!(
            a.icon_locked,
            "https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/2406770/abc_g.jpg"
        );
        let b = &vi.achievements[1];
        assert!(!b.protected_by_server);
        assert_eq!(
            b.icon_unlocked,
            "https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/2406770/two.jpg"
        );
        assert_eq!(b.icon_locked, b.icon_unlocked);
        let en = parse_schema(&bytes, 2406770, "en-US").unwrap();
        assert_eq!(en.achievements[0].name, "First");
        assert_eq!(vi.stats[0].id, "Score");
        assert_eq!(vi.stats[0].stat_num, 11);
        assert_eq!(vi.stats[0].kind, StatKind::Int);
        assert_eq!(vi.stats[0].default_value, 5.0);
        assert_eq!(vi.stats[0].name, "Điểm");
        assert!(vi.stats[0].increment_only && !vi.stats[0].protected_by_server);
    }

    #[test]
    fn malformed_binary_returns_err_not_panic() {
        assert!(matches!(
            read_binary_kv(&[]),
            Err(SchemaError::UnexpectedEof)
        ));
        assert!(matches!(
            read_binary_kv(&[1, b'a', 0]),
            Err(SchemaError::UnexpectedEof)
        ));
        assert!(matches!(
            read_binary_kv(&[2, b'a', 0, 1, 2]),
            Err(SchemaError::UnexpectedEof)
        ));
        assert!(matches!(
            read_binary_kv(&[99, b'a', 0]),
            Err(SchemaError::InvalidType(99))
        ));
        assert!(matches!(
            read_binary_kv(&[0, b'x', 0]),
            Err(SchemaError::UnexpectedEof)
        ));
        assert!(matches!(
            read_binary_kv(&[1, 0xff, 0xfe, 0]),
            Err(SchemaError::InvalidUtf8)
        ));
        for len in 0..24 {
            let mut f = fixture_schema();
            f.truncate(len);
            let _ = parse_schema(&f, 1, "vi-VN"); // must not panic
        }
    }

    #[test]
    fn reads_local_user_stats() {
        let bytes = root(&[container(
            "stats",
            &[container(
                "12",
                &[
                    entry_i32("data", 0b11),
                    container(
                        "AchievementTimes",
                        &[
                            entry_i32("0", 1700000000), // encoding int32 for test; real file may use i64 type 10
                        ],
                    ),
                ],
            )],
        )]);
        let (vals, times) = read_local_user_stats(&bytes).unwrap();
        assert_eq!(vals.get(&12), Some(&3));
        assert_eq!(times.get(&(12, 0)), Some(&1700000000));
    }

    #[test]
    fn parses_real_local_schema_when_present() {
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        let path = std::path::PathBuf::from(home)
            .join(".local/share/Steam/appcache/stats/UserGameStatsSchema_2406770.bin");
        if !path.exists() {
            return;
        }
        let schema = parse_schema_file(&path, 2406770, "en-US").unwrap();
        assert_eq!(schema.achievements.len(), 1);
        assert_eq!(schema.achievements[0].id, "BodycamZombie");
        assert_eq!(schema.achievements[0].name, "Bodycam Zombie");
    }

    #[test]
    fn reads_local_user_stats_through_cache_wrapper() {
        let bytes = root(&[container(
            "cache",
            &[
                entry_i32("crc", 123),
                entry_i32("PendingChanges", 0),
                container(
                    "12",
                    &[
                        entry_i32("data", 0b11),
                        container(
                            "AchievementTimes",
                            &[entry_i32("0", 1700000000), entry_i32("2", 1700000005)],
                        ),
                    ],
                ),
            ],
        )]);
        let (vals, times) = read_local_user_stats(&bytes).unwrap();
        assert_eq!(vals.get(&12), Some(&3));
        assert_eq!(times.get(&(12, 0)), Some(&1700000000));
        assert_eq!(times.get(&(12, 2)), Some(&1700000005));
    }

    #[test]
    fn reads_real_local_user_stats_when_present() {
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        let path = std::path::PathBuf::from(home)
            .join(".local/share/Steam/appcache/stats/UserGameStats_1337616952_730.bin");
        if !path.exists() {
            return;
        }
        let (vals, _times) = read_local_user_stats_file(&path).unwrap();
        assert!(!vals.is_empty());
    }

    #[test]
    fn binary_kv_supports_all_value_types_and_case_insensitive_lookup() {
        let ptr = {
            let mut b = vec![4];
            b.extend(s("ptr"));
            b.extend(0x1234_5678u32.to_le_bytes());
            b
        };
        let color = {
            let mut b = vec![6];
            b.extend(s("color"));
            b.extend([0u8, 0, 0, 0]);
            b
        };
        let wide = {
            let mut b = vec![5];
            b.extend(s("wide"));
            b.extend(s("wide-val"));
            b
        };
        let bytes = root(&[
            entry_i32("i32", -5),
            entry_f32("f32", 1.5),
            entry_u64("u64", 7),
            entry_i64("i64", -9),
            entry_str("text", "hi"),
            ptr,
            color,
            wide,
        ]);
        let kv = read_binary_kv(&bytes).unwrap();
        assert_eq!(kv.get_str("TEXT"), Some("hi"));
        assert_eq!(kv.get_str("wide"), Some("wide-val"));
        assert_eq!(kv.get_i64("i32"), Some(-5));
        assert_eq!(kv.get_i64("i64"), Some(-9));
        assert_eq!(kv.get_i64("u64"), Some(7));
        assert_eq!(
            kv.get("f32").and_then(|n| n.value.clone()),
            Some(VdfValue::Float32(1.5))
        );
        assert_eq!(
            kv.get("ptr").and_then(|n| n.value.clone()),
            Some(VdfValue::Other)
        );
        assert_eq!(
            kv.get("color").and_then(|n| n.value.clone()),
            Some(VdfValue::Other)
        );
        assert!(kv.get("missing").is_none());
        assert!(kv.get_str("i32").is_none());
    }

    #[test]
    fn root_eof_after_complete_entry_is_ok_but_deep_nesting_is_err() {
        let kv = read_binary_kv(&entry_str("a", "b")).unwrap();
        assert_eq!(kv.get_str("a"), Some("b"));

        let mut deep = Vec::new();
        for i in 0..200 {
            deep.push(0);
            deep.extend(s(&format!("n{i}")));
        }
        deep.extend([8u8; 200]);
        assert!(read_binary_kv(&deep).is_err());
    }

    #[test]
    fn parse_schema_handles_missing_stats_and_float_kinds() {
        let no_stats = root(&[entry_str("gamename", "Name Only")]);
        let parsed = parse_schema(&no_stats, 5, "en-US").unwrap();
        assert_eq!(parsed.game_name, "Name Only");
        assert!(parsed.achievements.is_empty());
        assert!(parsed.stats.is_empty());

        let bytes = root(&[container(
            "7",
            &[
                container(
                    "stats",
                    &[
                        container(
                            "3",
                            &[entry_str("type", "FLOAT"), entry_str("default", "1.25")],
                        ),
                        container("4", &[entry_str("type", "2"), entry_i32("permission", 2)]),
                        container("5", &[entry_str("type", "3")]),
                        container("6", &[entry_str("type", "AVGRATE")]),
                        container("8", &[entry_str("type", "4")]),
                        container(
                            "9",
                            &[container(
                                "bits",
                                &[container("2", &[entry_str("name", "BLOCK_BIT")])],
                            )],
                        ),
                    ],
                ),
                entry_str("gamename", "G"),
            ],
        )]);
        let parsed = parse_schema(&bytes, 7, "en-US").unwrap();
        assert_eq!(parsed.stats.len(), 4);
        assert_eq!(parsed.stats[0].id, "stat_3");
        assert_eq!(parsed.stats[0].kind, StatKind::Float);
        assert_eq!(parsed.stats[0].default_value, 1.25);
        assert_eq!(parsed.stats[1].id, "stat_4");
        assert_eq!(parsed.stats[1].kind, StatKind::Float);
        assert!(parsed.stats[1].protected_by_server);
        assert_eq!(parsed.stats[2].kind, StatKind::Float);
        assert_eq!(parsed.stats[3].kind, StatKind::Float);
        assert_eq!(parsed.achievements.len(), 1);
        assert_eq!(parsed.achievements[0].id, "BLOCK_BIT");
        assert_eq!(parsed.achievements[0].bit_index, 2);
        assert_eq!(parsed.achievements[0].stat_id, 9);
        assert_eq!(parsed.achievements[0].icon_unlocked, "");
        assert_eq!(parsed.achievements[0].icon_locked, "");
    }

    #[test]
    fn parse_schema_file_missing_returns_io() {
        let missing = std::env::temp_dir().join("usm-schema-definitely-missing-9f3a.bin");
        assert!(matches!(
            parse_schema_file(&missing, 1, "en-US"),
            Err(SchemaError::Io(_))
        ));
        assert!(matches!(
            read_local_user_stats_file(&missing),
            Err(SchemaError::Io(_))
        ));
    }

    #[test]
    fn local_user_stats_skips_invalid_bits_and_accepts_i64_timestamps() {
        let bytes = root(&[
            entry_str("not-a-stat", "ignore"),
            container(
                "10",
                &[
                    entry_i32("data", -1),
                    container(
                        "AchievementTimes",
                        &[
                            entry_i64("31", 1700000001),
                            entry_i32("32", 1700000002),
                            entry_i32("bad", 1700000003),
                            entry_i32("1", 0),
                        ],
                    ),
                ],
            ),
        ]);
        let (vals, times) = read_local_user_stats(&bytes).unwrap();
        assert_eq!(vals.get(&10), Some(&u32::MAX));
        assert_eq!(times.get(&(10, 31)), Some(&1700000001));
        assert!(!times.contains_key(&(10, 32)));
        assert!(!times.contains_key(&(10, 1)));
        assert_eq!(times.len(), 1);
    }
}
