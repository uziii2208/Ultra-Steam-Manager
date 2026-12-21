//! Discord Rich Presence service over Unix IPC.
//!
//! Ports `backend/Services/DiscordRpcService.cs` to Linux: instead of Windows
//! named pipes, frames are exchanged over `discord-ipc-{0..9}` Unix domain
//! sockets found under `$XDG_RUNTIME_DIR`, the Flatpak path, `/tmp` and
//! `$TMPDIR`. Frame layout is an 8-byte little-endian header (opcode u32,
//! length u32) followed by a UTF-8 JSON body.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::unix::OwnedWriteHalf;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, Notify};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::models::DiscordRpcStatus;
use crate::services::artwork::ArtworkResolver;
use crate::services::http::HttpClient;
use crate::steam::engine::SteamEngine;
use crate::storage::Storage;

/// Verified official "Steam" Application ID on Discord's detectable catalog.
pub const OFFICIAL_STEAM_DISCORD_APP_ID: &str = "1441992353979170936";

const DETECTABLE_API_URL: &str = "https://discord.com/api/v9/applications/detectable";
const DETECTABLE_CACHE_TTL_SECS: i64 = 5 * 24 * 60 * 60;
const CLOSED_BACKOFF_MS: [u64; 4] = [3_500, 8_000, 15_000, 30_000];
const WAIT_DISABLED: Duration = Duration::from_secs(60);
const WAIT_ACTIVE_OR_WAITING: Duration = Duration::from_millis(3_500);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(400);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(4);
const ACTIVITY_VERIFY_TIMEOUT: Duration = Duration::from_secs(3);
const CLEAR_ACTIVITY_TIMEOUT: Duration = Duration::from_secs(1);
const SHUTDOWN_CLEAR_TIMEOUT: Duration = Duration::from_millis(450);
const PERIODIC_REFRESH: Duration = Duration::from_secs(25);
const DETECTABLE_FETCH_TIMEOUT: Duration = Duration::from_secs(15);

const OPCODE_HANDSHAKE: u32 = 0;
const OPCODE_FRAME: u32 = 1;
const OPCODE_CLOSE: u32 = 2;
const OPCODE_PING: u32 = 3;
const OPCODE_PONG: u32 = 4;

const MAX_FRAME_LEN: usize = 256 * 1024;
const MAX_DISCORD_STRING_CHARS: usize = 120;
const MAX_DISCORD_IMAGE_URL_CHARS: usize = 250;

static NONCE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

fn now_unix_sec() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

fn is_english(language: &str) -> bool {
    language == "en-US"
}

fn disabled_message(language: &str) -> &'static str {
    if is_english(language) {
        "Disabled"
    } else {
        "Đang tắt"
    }
}

fn waiting_message(language: &str) -> &'static str {
    if is_english(language) {
        "Waiting for an idling game or pin a specific game"
    } else {
        "Đang chờ treo game (hoặc bấm icon Discord trên thẻ game bất kỳ)"
    }
}

fn not_running_message(language: &str) -> &'static str {
    if is_english(language) {
        "Discord Desktop is not running on this PC."
    } else {
        "Chưa phát hiện ứng dụng Discord Desktop đang mở trên máy."
    }
}

fn rejected_message(language: &str) -> &'static str {
    if is_english(language) {
        "Discord rejected Application ID."
    } else {
        "Discord từ chối Application ID."
    }
}

fn reconnecting_message(language: &str) -> &'static str {
    if is_english(language) {
        "Reconnecting to Discord Desktop..."
    } else {
        "Đang kết nối lại Discord Desktop..."
    }
}

fn playing_state_default(language: &str) -> &'static str {
    if is_english(language) {
        "Playing on Steam"
    } else {
        "Đang chơi trên Steam"
    }
}

fn showing_message(language: &str, game_name: &str) -> String {
    if is_english(language) {
        format!("Showing \"{game_name}\" on Discord")
    } else {
        format!("Đang hiển thị \"{game_name}\" trên Discord")
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn new_nonce() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_ok() {
        return hex_encode(&bytes);
    }
    let counter = NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let value = (now_unix_ms() as u64) ^ counter.rotate_left(17);
    format!("{value:032x}")
}

fn unique_suffix() -> String {
    let counter = NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mixed = (now_unix_ms() as u64) ^ counter;
    let pid = std::process::id();
    format!("{pid:x}{mixed:x}")
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    haystack
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}

/// Encodes the 8-byte little-endian Discord IPC frame header.
pub fn encode_frame_header(opcode: u32, len: u32) -> [u8; 8] {
    let mut header = [0u8; 8];
    header[..4].copy_from_slice(&opcode.to_le_bytes());
    header[4..].copy_from_slice(&len.to_le_bytes());
    header
}

/// Parses a frame header, rejecting negative or oversized (> 256 KiB) lengths.
pub fn parse_frame_header(header: &[u8; 8]) -> Option<(u32, usize)> {
    let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = i32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    if !(0..=MAX_FRAME_LEN as i32).contains(&len) {
        return None;
    }
    Some((opcode, len as usize))
}

/// Encodes a complete frame (header + UTF-8 body).
pub fn encode_frame(opcode: u32, json: &str) -> Vec<u8> {
    let body = json.as_bytes();
    let mut packet = Vec::with_capacity(8 + body.len());
    packet.extend_from_slice(&encode_frame_header(opcode, body.len() as u32));
    packet.extend_from_slice(body);
    packet
}

/// Decodes one complete frame from a byte buffer.
pub fn decode_frame(buf: &[u8]) -> Option<(u32, String)> {
    let header: [u8; 8] = buf.get(..8)?.try_into().ok()?;
    let (opcode, len) = parse_frame_header(&header)?;
    let body = buf.get(8..8 + len)?;
    let payload = String::from_utf8(body.to_vec()).ok()?;
    Some((opcode, payload))
}

/// Writes one frame to an async writer.
pub async fn write_frame_async<W: AsyncWrite + Unpin>(
    writer: &mut W,
    opcode: u32,
    json: &str,
) -> std::io::Result<()> {
    let packet = encode_frame(opcode, json);
    writer.write_all(&packet).await?;
    writer.flush().await
}

/// Reads one frame from an async reader. Returns `None` on EOF, bad header or
/// invalid UTF-8.
pub async fn read_raw_frame_async<R: AsyncRead + Unpin>(reader: &mut R) -> Option<(u32, String)> {
    let mut header = [0u8; 8];
    reader.read_exact(&mut header).await.ok()?;
    let (opcode, len) = parse_frame_header(&header)?;
    let mut body = vec![0u8; len];
    if len > 0 {
        reader.read_exact(&mut body).await.ok()?;
    }
    let payload = String::from_utf8(body).ok()?;
    Some((opcode, payload))
}

/// Keeps only alphanumeric characters, lowercased (Unicode-aware like C#).
pub fn normalize_title(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for ch in title.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        }
    }
    out
}

fn starts_with_https(value: &str) -> bool {
    value
        .as_bytes()
        .get(..8)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"https://"))
}

fn steam_header_fallback(app_id: i32) -> String {
    format!(
        "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{app_id}/header.jpg"
    )
}

/// Sanitizes a cover/header URL for Discord: must be HTTPS, drops the query
/// string, and falls back to Steam's header asset when missing/too long.
pub fn sanitize_discord_image_url(candidate: Option<&str>, app_id: i32) -> String {
    let Some(raw) = candidate else {
        return steam_header_fallback(app_id);
    };
    if raw.trim().is_empty() || !starts_with_https(raw) {
        return steam_header_fallback(app_id);
    }
    let mut url = raw;
    if let Some(q_idx) = url.find('?').filter(|index| *index > 0) {
        url = &url[..q_idx];
    }
    if url.chars().count() <= MAX_DISCORD_IMAGE_URL_CHARS {
        url.to_string()
    } else {
        steam_header_fallback(app_id)
    }
}

/// Trims, falls back on blank input, pads to at least 2 chars with spaces and
/// truncates to 120 chars.
pub fn clamp_discord_string(input: Option<&str>, fallback: &str) -> String {
    let mut value = match input {
        Some(raw) if !raw.trim().is_empty() => raw.trim().to_string(),
        _ => fallback.to_string(),
    };
    let length = value.chars().count();
    if length < 2 {
        for _ in 0..(2 - length) {
            value.push(' ');
        }
    }
    if value.chars().count() > MAX_DISCORD_STRING_CHARS {
        value = value.chars().take(MAX_DISCORD_STRING_CHARS).collect();
    }
    value
}

/// Parses Discord's detectable applications catalog into (Steam AppID -> Discord
/// AppID) and (normalized title -> Discord AppID) maps. First entry wins.
pub fn parse_detectable_catalog(json: &Value) -> (HashMap<i32, String>, HashMap<String, String>) {
    let mut by_app = HashMap::new();
    let mut by_title = HashMap::new();
    let Some(items) = json.as_array() else {
        return (by_app, by_title);
    };

    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        let Some(discord_id) = object.get("id").and_then(Value::as_str) else {
            continue;
        };
        if discord_id.trim().is_empty() {
            continue;
        }

        if let Some(name) = object.get("name").and_then(Value::as_str) {
            let norm = normalize_title(name);
            if !norm.is_empty() {
                by_title
                    .entry(norm)
                    .or_insert_with(|| discord_id.to_string());
            }
        }

        if let Some(aliases) = object.get("aliases").and_then(Value::as_array) {
            for alias in aliases {
                let Some(alias_str) = alias.as_str() else {
                    continue;
                };
                let norm = normalize_title(alias_str);
                if !norm.is_empty() {
                    by_title
                        .entry(norm)
                        .or_insert_with(|| discord_id.to_string());
                }
            }
        }

        if let Some(skus) = object.get("third_party_skus").and_then(Value::as_array) {
            for sku in skus {
                let Some(sku_object) = sku.as_object() else {
                    continue;
                };
                let Some(distributor) = sku_object.get("distributor").and_then(Value::as_str)
                else {
                    continue;
                };
                let Some(sku_id) = sku_object.get("id").and_then(Value::as_str) else {
                    continue;
                };
                if !distributor.eq_ignore_ascii_case("steam") {
                    continue;
                }
                let Ok(steam_app_id) = sku_id.trim().parse::<i32>() else {
                    continue;
                };
                if steam_app_id > 0 {
                    by_app
                        .entry(steam_app_id)
                        .or_insert_with(|| discord_id.to_string());
                }
            }
        }
    }

    (by_app, by_title)
}

/// Resolves the Discord Application ID: valid custom Client ID > Steam AppID
/// mapping > normalized title mapping > official "Steam" fallback.
pub fn resolve_discord_client_id(
    by_app: &HashMap<i32, String>,
    by_title: &HashMap<String, String>,
    steam_app_id: i32,
    game_name: &str,
    custom_client_id: Option<&str>,
) -> (String, bool) {
    if let Some(custom) = custom_client_id {
        let trimmed = custom.trim();
        if trimmed.len() >= 17 && trimmed.chars().all(|ch| ch.is_ascii_digit()) {
            return (trimmed.to_string(), true);
        }
    }

    if let Some(by_id) = by_app
        .get(&steam_app_id)
        .filter(|value| !value.trim().is_empty())
    {
        return (by_id.clone(), true);
    }

    let norm = normalize_title(game_name);
    if !norm.is_empty() {
        if let Some(by_id) = by_title.get(&norm).filter(|value| !value.trim().is_empty()) {
            return (by_id.clone(), true);
        }
    }

    (OFFICIAL_STEAM_DISCORD_APP_ID.to_string(), false)
}

/// Builds the exact three-tier (or two-tier without button) activity payloads
/// used by the C# `SendActivityWithMultiTierFallbackAsync`.
#[allow(clippy::too_many_arguments)]
pub fn build_activity_payloads(
    app_id: i32,
    game_name: &str,
    details: &str,
    state: &str,
    image_url: &str,
    start_unix_ms: i64,
    show_button: bool,
    language: &str,
) -> Vec<Value> {
    let safe_details = clamp_discord_string(Some(details), game_name);
    let safe_state = clamp_discord_string(Some(state), "Steam");
    let large_text_raw = format!("{game_name} (AppID {app_id})");
    let safe_large_text = clamp_discord_string(Some(&large_text_raw), game_name);
    let store_url = format!("https://store.steampowered.com/app/{app_id}");
    let button_label = if is_english(language) {
        "View on Steam"
    } else {
        "Xem trên Steam"
    };

    let mut payloads = Vec::with_capacity(if show_button { 3 } else { 2 });
    if show_button {
        payloads.push(json!({
            "type": 0,
            "details": safe_details.as_str(),
            "state": safe_state.as_str(),
            "timestamps": { "start": start_unix_ms },
            "assets": {
                "large_image": image_url,
                "large_text": safe_large_text.as_str(),
            },
            "buttons": [
                { "label": button_label, "url": store_url.as_str() },
            ],
        }));
    }
    payloads.push(json!({
        "type": 0,
        "details": safe_details.as_str(),
        "state": safe_state.as_str(),
        "timestamps": { "start": start_unix_ms },
        "assets": {
            "large_image": image_url,
            "large_text": safe_large_text.as_str(),
        },
    }));
    payloads.push(json!({
        "type": 0,
        "details": safe_details.as_str(),
        "state": safe_state.as_str(),
        "timestamps": { "start": start_unix_ms },
    }));
    payloads
}

fn push_unique_candidate(
    candidates: &mut Vec<PathBuf>,
    seen: &mut HashSet<PathBuf>,
    path: PathBuf,
) {
    if seen.insert(path.clone()) {
        candidates.push(path);
    }
}

/// Pure IPC candidate lookup preserving order and deduplicating identical paths.
pub fn ipc_candidates_with(runtime_dir: Option<&str>, tmp_dir: Option<&str>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();

    if let Some(runtime) = runtime_dir.filter(|value| !value.trim().is_empty()) {
        let runtime = Path::new(runtime);
        for index in 0..10 {
            push_unique_candidate(
                &mut candidates,
                &mut seen,
                runtime.join(format!("discord-ipc-{index}")),
            );
        }
        let flatpak = runtime.join("app").join("com.discordapp.Discord");
        for index in 0..10 {
            push_unique_candidate(
                &mut candidates,
                &mut seen,
                flatpak.join(format!("discord-ipc-{index}")),
            );
        }
    }

    for index in 0..10 {
        push_unique_candidate(
            &mut candidates,
            &mut seen,
            PathBuf::from(format!("/tmp/discord-ipc-{index}")),
        );
    }

    if let Some(tmp) = tmp_dir.filter(|value| !value.trim().is_empty()) {
        let tmp = Path::new(tmp);
        for index in 0..10 {
            push_unique_candidate(
                &mut candidates,
                &mut seen,
                tmp.join(format!("discord-ipc-{index}")),
            );
        }
    }

    candidates
}

/// Linux Unix-socket candidates for Discord Desktop IPC.
pub fn ipc_candidates() -> Vec<PathBuf> {
    let runtime = std::env::var("XDG_RUNTIME_DIR").ok();
    let tmp = std::env::var("TMPDIR").ok();
    ipc_candidates_with(runtime.as_deref(), tmp.as_deref())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct DetectableCacheDocument {
    fetched_at_unix_sec: i64,
    by_steam_app_id: HashMap<i32, String>,
    by_norm_title: HashMap<String, String>,
}

struct IpcConnection {
    writer: Arc<tokio::sync::Mutex<OwnedWriteHalf>>,
    frames_rx: tokio::sync::Mutex<mpsc::UnboundedReceiver<(u32, String)>>,
    disconnected: Arc<AtomicBool>,
    reader_task: JoinHandle<()>,
}

impl IpcConnection {
    fn new(stream: UnixStream) -> Self {
        let (mut read_half, write_half) = stream.into_split();
        let writer = Arc::new(tokio::sync::Mutex::new(write_half));
        let (frames_tx, frames_rx) = mpsc::unbounded_channel();
        let disconnected = Arc::new(AtomicBool::new(false));
        let reader_writer = Arc::clone(&writer);
        let reader_disconnected = Arc::clone(&disconnected);

        let reader_task = tokio::spawn(async move {
            loop {
                let Some((opcode, payload)) = read_raw_frame_async(&mut read_half).await else {
                    reader_disconnected.store(true, Ordering::SeqCst);
                    break;
                };
                if opcode == OPCODE_PING {
                    let write_ok = {
                        let mut guard = reader_writer.lock().await;
                        write_frame_async(&mut *guard, OPCODE_PONG, &payload)
                            .await
                            .is_ok()
                    };
                    if !write_ok {
                        reader_disconnected.store(true, Ordering::SeqCst);
                        break;
                    }
                } else {
                    let is_close = opcode == OPCODE_CLOSE;
                    if frames_tx.send((opcode, payload)).is_err() {
                        break;
                    }
                    if is_close {
                        reader_disconnected.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            }
        });

        Self {
            writer,
            frames_rx: tokio::sync::Mutex::new(frames_rx),
            disconnected,
            reader_task,
        }
    }

    async fn send_frame(&self, opcode: u32, json: &str) -> std::io::Result<()> {
        let mut guard = self.writer.lock().await;
        write_frame_async(&mut *guard, opcode, json).await
    }

    async fn next_frame(&self, timeout: Duration) -> Option<(u32, String)> {
        let receive = async {
            let mut receiver = self.frames_rx.lock().await;
            receiver.recv().await
        };
        tokio::time::timeout(timeout, receive).await.ok().flatten()
    }
}

impl Drop for IpcConnection {
    fn drop(&mut self) {
        self.reader_task.abort();
    }
}

async fn connect_and_handshake_candidates(
    client_id: &str,
    language: &str,
    candidates: &[PathBuf],
) -> Result<IpcConnection, String> {
    let handshake_json = json!({ "v": 1, "client_id": client_id }).to_string();

    for candidate in candidates {
        let connect = tokio::time::timeout(CONNECT_TIMEOUT, UnixStream::connect(candidate)).await;
        let Ok(Ok(stream)) = connect else {
            continue;
        };
        let connection = IpcConnection::new(stream);

        let write = tokio::time::timeout(
            HANDSHAKE_TIMEOUT,
            connection.send_frame(OPCODE_HANDSHAKE, &handshake_json),
        )
        .await;
        if !matches!(write, Ok(Ok(()))) {
            continue;
        }

        let Some((opcode, payload)) = connection.next_frame(HANDSHAKE_TIMEOUT).await else {
            continue;
        };

        if opcode == OPCODE_CLOSE
            || contains_ignore_ascii_case(&payload, "\"code\":4000")
            || contains_ignore_ascii_case(&payload, "\"evt\":\"ERROR\"")
        {
            return Err(rejected_message(language).to_string());
        }

        return Ok(connection);
    }

    Err(not_running_message(language).to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActivitySendResult {
    Accepted,
    RejectedByValidator,
    PipeBroken,
}

async fn send_set_activity_and_verify(
    connection: &IpcConnection,
    activity: &Value,
) -> ActivitySendResult {
    let frame_json = json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": std::process::id(),
            "activity": activity,
        },
        "nonce": new_nonce(),
    })
    .to_string();

    let write = tokio::time::timeout(
        ACTIVITY_VERIFY_TIMEOUT,
        connection.send_frame(OPCODE_FRAME, &frame_json),
    )
    .await;
    if !matches!(write, Ok(Ok(()))) {
        return ActivitySendResult::PipeBroken;
    }

    let Some((opcode, payload)) = connection.next_frame(ACTIVITY_VERIFY_TIMEOUT).await else {
        return ActivitySendResult::PipeBroken;
    };
    if opcode == OPCODE_CLOSE {
        return ActivitySendResult::PipeBroken;
    }
    if contains_ignore_ascii_case(&payload, "\"evt\":\"ERROR\"") {
        return ActivitySendResult::RejectedByValidator;
    }
    ActivitySendResult::Accepted
}

#[allow(clippy::too_many_arguments)]
async fn send_activity_with_multi_tier_fallback(
    connection: &IpcConnection,
    app_id: i32,
    game_name: &str,
    details_text: &str,
    secondary_state_text: &str,
    image_url: &str,
    start_unix_ms: i64,
    show_button: bool,
    language: &str,
) -> bool {
    let payloads = build_activity_payloads(
        app_id,
        game_name,
        details_text,
        secondary_state_text,
        image_url,
        start_unix_ms,
        show_button,
        language,
    );
    for payload in &payloads {
        match send_set_activity_and_verify(connection, payload).await {
            ActivitySendResult::Accepted => return true,
            ActivitySendResult::PipeBroken => return false,
            ActivitySendResult::RejectedByValidator => {}
        }
    }
    false
}

async fn send_clear_activity_best_effort(connection: &IpcConnection, timeout: Duration) {
    let frame_json = json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": std::process::id(),
            "activity": Value::Null,
        },
        "nonce": new_nonce(),
    })
    .to_string();
    let operation = async {
        if connection
            .send_frame(OPCODE_FRAME, &frame_json)
            .await
            .is_err()
        {
            return;
        }
        let _ = connection.next_frame(CLEAR_ACTIVITY_TIMEOUT).await;
    };
    let _ = tokio::time::timeout(timeout, operation).await;
}

struct ServiceState {
    status: DiscordRpcStatus,
    pipe: Option<Arc<IpcConnection>>,
    connected_client_id: Option<String>,
    last_payload_signature: Option<String>,
    last_activity_sent_at: Option<Instant>,
    fallback_start_unix_ms: i64,
}

#[derive(Default)]
struct CatalogState {
    by_app: HashMap<i32, String>,
    by_title: HashMap<String, String>,
    loaded_at_sec: i64,
    disk_cache_loaded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReconcileOutcome {
    DisabledAndDisconnected,
    DiscordDesktopClosed,
    ActiveOrWaiting,
}

/// Discord Rich Presence reconciler. Owns the IPC socket and updates
/// `DiscordRpcStatus` as idling state, preferences or Discord Desktop change.
pub struct DiscordRpcService {
    http: HttpClient,
    storage: Arc<Storage>,
    engine: Arc<SteamEngine>,
    artwork: Arc<ArtworkResolver>,
    detectable_cache_path: PathBuf,
    state: Mutex<ServiceState>,
    catalog: Mutex<CatalogState>,
    notify: Notify,
    cancel: CancellationToken,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl DiscordRpcService {
    /// Creates the service and spawns the reconcile loop when called inside a
    /// Tokio runtime. Without a runtime no loop is spawned and no panic occurs.
    pub fn new(
        http: HttpClient,
        storage: Arc<Storage>,
        engine: Arc<SteamEngine>,
        artwork: Arc<ArtworkResolver>,
    ) -> Arc<Self> {
        let prefs = storage.get_preferences();
        let detectable_cache_path = storage
            .root_dir()
            .join("cache")
            .join("discord_detectable_v1.json");

        let service = Arc::new(Self {
            http,
            storage,
            engine,
            artwork,
            detectable_cache_path,
            state: Mutex::new(ServiceState {
                status: DiscordRpcStatus {
                    enabled: false,
                    connected: false,
                    active_game_app_id: None,
                    active_game_name: None,
                    status_message: disabled_message(&prefs.language).to_string(),
                },
                pipe: None,
                connected_client_id: None,
                last_payload_signature: None,
                last_activity_sent_at: None,
                fallback_start_unix_ms: now_unix_ms(),
            }),
            catalog: Mutex::new(CatalogState::default()),
            notify: Notify::new(),
            cancel: CancellationToken::new(),
            task: Mutex::new(None),
        });

        if prefs.discord_rpc_enabled {
            service.ensure_detectable_disk_cache_loaded();
        }

        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let loop_service = Arc::clone(&service);
            let join = handle.spawn(async move {
                loop_service.run_reconcile_loop().await;
            });
            let mut task = lock(&service.task);
            *task = Some(join);
        }

        service
    }

    /// Wakes the reconcile loop for an immediate sync.
    pub fn trigger_sync(&self) {
        self.notify.notify_one();
    }

    /// Returns a snapshot of the current Discord RPC status.
    pub fn get_status(&self) -> DiscordRpcStatus {
        lock(&self.state).status.clone()
    }

    /// Cancels the loop, sends a best-effort clear activity (450 ms), closes
    /// the IPC socket and joins/aborts the background task.
    pub async fn shutdown(&self) {
        self.cancel.cancel();
        self.notify.notify_waiters();
        let handle = {
            let mut task = lock(&self.task);
            task.take()
        };
        if let Some(handle) = handle {
            handle.abort();
            let _ = handle.await;
        }
        self.clear_and_close_pipe(SHUTDOWN_CLEAR_TIMEOUT).await;
    }

    fn ensure_detectable_disk_cache_loaded(&self) {
        let mut catalog = lock(&self.catalog);
        if catalog.disk_cache_loaded {
            return;
        }
        catalog.disk_cache_loaded = true;
        let Ok(bytes) = std::fs::read(&self.detectable_cache_path) else {
            return;
        };
        let Ok(doc) = serde_json::from_slice::<DetectableCacheDocument>(&bytes) else {
            return;
        };
        catalog.by_app = doc.by_steam_app_id;
        catalog.by_title = doc.by_norm_title;
        catalog.loaded_at_sec = doc.fetched_at_unix_sec;
    }

    fn save_detectable_cache_to_disk(&self, doc: &DetectableCacheDocument) {
        if let Some(parent) = self.detectable_cache_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let Ok(bytes) = serde_json::to_vec(doc) else {
            return;
        };
        let mut tmp_name = self.detectable_cache_path.as_os_str().to_os_string();
        tmp_name.push(format!(".{}.tmp", unique_suffix()));
        let tmp_path = PathBuf::from(tmp_name);
        match std::fs::write(&tmp_path, &bytes) {
            Ok(()) => {
                if std::fs::rename(&tmp_path, &self.detectable_cache_path).is_err() {
                    let _ = std::fs::remove_file(&tmp_path);
                }
            }
            Err(_) => {
                let _ = std::fs::remove_file(&tmp_path);
            }
        }
    }

    async fn ensure_detectable_catalog_loaded(&self) {
        self.ensure_detectable_disk_cache_loaded();
        let now_sec = now_unix_sec();
        {
            let catalog = lock(&self.catalog);
            if catalog.by_app.len() > 100
                && now_sec - catalog.loaded_at_sec < DETECTABLE_CACHE_TTL_SECS
            {
                return;
            }
        }

        let Ok(json) = self
            .http
            .get_json(DETECTABLE_API_URL, DETECTABLE_FETCH_TIMEOUT)
            .await
        else {
            return;
        };
        if !json.is_array() {
            return;
        }
        let (by_app, by_title) = parse_detectable_catalog(&json);
        if by_app.is_empty() && by_title.is_empty() {
            return;
        }
        {
            let mut catalog = lock(&self.catalog);
            catalog.by_app = by_app.clone();
            catalog.by_title = by_title.clone();
            catalog.loaded_at_sec = now_sec;
        }
        let doc = DetectableCacheDocument {
            fetched_at_unix_sec: now_sec,
            by_steam_app_id: by_app,
            by_norm_title: by_title,
        };
        self.save_detectable_cache_to_disk(&doc);
    }

    async fn try_connect_and_handshake(
        &self,
        client_id: &str,
        language: &str,
    ) -> Result<IpcConnection, String> {
        let candidates = ipc_candidates();
        connect_and_handshake_candidates(client_id, language, &candidates).await
    }

    fn pipe_connected(&self) -> bool {
        let state = lock(&self.state);
        state
            .pipe
            .as_ref()
            .is_some_and(|connection| !connection.disconnected.load(Ordering::SeqCst))
    }

    fn current_pipe(&self) -> Option<Arc<IpcConnection>> {
        lock(&self.state).pipe.clone()
    }

    fn disconnect_pipe(&self) {
        let pipe = {
            let mut state = lock(&self.state);
            state.connected_client_id = None;
            state.last_payload_signature = None;
            state.pipe.take()
        };
        drop(pipe);
    }

    async fn clear_and_close_pipe(&self, timeout: Duration) {
        if let Some(connection) = self.current_pipe() {
            if !connection.disconnected.load(Ordering::SeqCst) {
                send_clear_activity_best_effort(&connection, timeout).await;
            }
        }
        self.disconnect_pipe();
    }

    fn update_status(
        &self,
        enabled: bool,
        connected: bool,
        app_id: Option<i32>,
        game_name: Option<String>,
        message: String,
    ) {
        let mut state = lock(&self.state);
        state.status = DiscordRpcStatus {
            enabled,
            connected,
            active_game_app_id: app_id,
            active_game_name: game_name,
            status_message: message,
        };
    }

    async fn wait_for_sync(&self, duration: Duration) {
        tokio::select! {
            () = self.cancel.cancelled() => {}
            () = self.notify.notified() => {}
            () = tokio::time::sleep(duration) => {}
        }
    }

    async fn run_reconcile_loop(self: Arc<Self>) {
        let mut closed_backoff_step = 0usize;
        loop {
            if self.cancel.is_cancelled() {
                break;
            }
            let outcome = tokio::select! {
                biased;
                () = self.cancel.cancelled() => break,
                outcome = self.reconcile_once() => outcome,
            };

            let wait_duration = match outcome {
                ReconcileOutcome::DisabledAndDisconnected => {
                    closed_backoff_step = 0;
                    WAIT_DISABLED
                }
                ReconcileOutcome::DiscordDesktopClosed => {
                    let index = closed_backoff_step.min(CLOSED_BACKOFF_MS.len() - 1);
                    let wait = Duration::from_millis(CLOSED_BACKOFF_MS[index]);
                    if closed_backoff_step < CLOSED_BACKOFF_MS.len() - 1 {
                        closed_backoff_step += 1;
                    }
                    wait
                }
                ReconcileOutcome::ActiveOrWaiting => {
                    closed_backoff_step = 0;
                    WAIT_ACTIVE_OR_WAITING
                }
            };
            self.wait_for_sync(wait_duration).await;
        }
        self.clear_and_close_pipe(SHUTDOWN_CLEAR_TIMEOUT).await;
    }

    async fn reconcile_once(&self) -> ReconcileOutcome {
        let prefs = self.storage.get_preferences();
        if !prefs.discord_rpc_enabled {
            let has_pipe = {
                let state = lock(&self.state);
                state.pipe.is_some()
            };
            if has_pipe {
                self.clear_and_close_pipe(SHUTDOWN_CLEAR_TIMEOUT).await;
            }
            self.update_status(
                false,
                false,
                None,
                None,
                disabled_message(&prefs.language).to_string(),
            );
            return ReconcileOutcome::DisabledAndDisconnected;
        }

        self.ensure_detectable_disk_cache_loaded();

        let idling = self.engine.get_idling_status();
        let custom_valid = prefs.discord_rpc_mode.eq_ignore_ascii_case("custom")
            && prefs.discord_rpc_custom_app_id.is_some_and(|id| id > 0);
        let target_app_id = if custom_valid {
            prefs.discord_rpc_custom_app_id
        } else {
            idling
                .current_batch_app_ids
                .first()
                .or_else(|| idling.active_app_ids.first())
                .copied()
        };

        let Some(app_id) = target_app_id.filter(|id| *id > 0) else {
            let should_clear = {
                let state = lock(&self.state);
                state
                    .pipe
                    .as_ref()
                    .is_some_and(|connection| !connection.disconnected.load(Ordering::SeqCst))
                    && state.last_payload_signature.as_deref() != Some("IDLE_NONE")
            };
            if should_clear {
                if let Some(connection) = self.current_pipe() {
                    send_clear_activity_best_effort(&connection, CLEAR_ACTIVITY_TIMEOUT).await;
                }
                let mut state = lock(&self.state);
                state.last_payload_signature = Some("IDLE_NONE".to_string());
            }
            let connected = self.pipe_connected();
            self.update_status(
                true,
                connected,
                None,
                None,
                waiting_message(&prefs.language).to_string(),
            );
            return ReconcileOutcome::ActiveOrWaiting;
        };

        let game_name = self.engine.get_known_game_name(app_id);
        self.ensure_detectable_catalog_loaded().await;

        let (mut resolved_client_id, mut is_exact) = {
            let catalog = lock(&self.catalog);
            resolve_discord_client_id(
                &catalog.by_app,
                &catalog.by_title,
                app_id,
                &game_name,
                prefs.discord_rpc_client_id.as_deref(),
            )
        };

        let art = self.artwork.try_get_cached(app_id);
        let image_url = sanitize_discord_image_url(
            art.as_ref()
                .and_then(|entry| entry.cover_url.as_deref().or(entry.header_url.as_deref())),
            app_id,
        );

        let start_ms = {
            let state = lock(&self.state);
            idling
                .started_at_unix_ms
                .get(&app_id)
                .copied()
                .filter(|value| *value > 0)
                .unwrap_or(state.fallback_start_unix_ms)
        };

        let needs_connect = {
            let state = lock(&self.state);
            match &state.pipe {
                None => true,
                Some(connection) => {
                    connection.disconnected.load(Ordering::SeqCst)
                        || state.connected_client_id.as_deref() != Some(resolved_client_id.as_str())
                }
            }
        };
        if needs_connect {
            self.clear_and_close_pipe(SHUTDOWN_CLEAR_TIMEOUT).await;
            let mut handshake = self
                .try_connect_and_handshake(&resolved_client_id, &prefs.language)
                .await;
            let has_custom_client_id = prefs
                .discord_rpc_client_id
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty());
            if handshake.is_err()
                && has_custom_client_id
                && resolved_client_id != OFFICIAL_STEAM_DISCORD_APP_ID
            {
                let (auto_id, auto_exact) = {
                    let catalog = lock(&self.catalog);
                    resolve_discord_client_id(
                        &catalog.by_app,
                        &catalog.by_title,
                        app_id,
                        &game_name,
                        None,
                    )
                };
                resolved_client_id = auto_id;
                is_exact = auto_exact;
                handshake = self
                    .try_connect_and_handshake(&resolved_client_id, &prefs.language)
                    .await;
            }
            match handshake {
                Ok(connection) => {
                    let mut state = lock(&self.state);
                    state.pipe = Some(Arc::new(connection));
                    state.connected_client_id = Some(resolved_client_id.clone());
                    state.last_payload_signature = None;
                }
                Err(err_msg) => {
                    self.update_status(true, false, Some(app_id), Some(game_name), err_msg);
                    return ReconcileOutcome::DiscordDesktopClosed;
                }
            }
        }

        let Some(connection) = self.current_pipe() else {
            self.disconnect_pipe();
            return ReconcileOutcome::DiscordDesktopClosed;
        };

        let state_text = match prefs.discord_rpc_custom_state.as_deref() {
            Some(value) if !value.trim().is_empty() => value.trim().to_string(),
            _ => playing_state_default(&prefs.language).to_string(),
        };
        let details_text = if is_exact {
            state_text.clone()
        } else {
            game_name.clone()
        };
        let secondary_state_text = if is_exact {
            format!("Steam • AppID {app_id}")
        } else {
            state_text
        };

        let signature = format!(
            "{}|{}|{}|{}|{}|{}|{}",
            resolved_client_id,
            app_id,
            details_text,
            secondary_state_text,
            image_url,
            start_ms,
            prefs.discord_rpc_show_button
        );

        let (signature_changed, needs_periodic_refresh) = {
            let state = lock(&self.state);
            let changed = state.last_payload_signature.as_deref() != Some(signature.as_str());
            let refresh = match state.last_activity_sent_at {
                None => true,
                Some(sent_at) => sent_at.elapsed() > PERIODIC_REFRESH,
            };
            (changed, refresh)
        };

        if signature_changed || needs_periodic_refresh {
            {
                let mut state = lock(&self.state);
                state.fallback_start_unix_ms = start_ms;
            }
            let sent = send_activity_with_multi_tier_fallback(
                &connection,
                app_id,
                &game_name,
                &details_text,
                &secondary_state_text,
                &image_url,
                start_ms,
                prefs.discord_rpc_show_button,
                &prefs.language,
            )
            .await;
            if !sent {
                self.disconnect_pipe();
                drop(connection);
                self.update_status(
                    true,
                    false,
                    Some(app_id),
                    Some(game_name),
                    reconnecting_message(&prefs.language).to_string(),
                );
                return ReconcileOutcome::DiscordDesktopClosed;
            }
            let mut state = lock(&self.state);
            state.last_payload_signature = Some(signature);
            state.last_activity_sent_at = Some(Instant::now());
        } else if !self.pipe_connected() {
            return ReconcileOutcome::DiscordDesktopClosed;
        }

        let message = showing_message(&prefs.language, &game_name);
        self.update_status(true, true, Some(app_id), Some(game_name), message);
        ReconcileOutcome::ActiveOrWaiting
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::secrets::SecretVault;
    use crate::services::http::HttpClient;
    use crate::services::local_steam::LocalSteam;
    use crate::steam::engine::SteamEngine;
    use crate::storage::Storage;

    #[test]
    fn frame_header_roundtrip_and_rejects_oversized_or_negative_lengths() {
        let header = encode_frame_header(1, 4096);
        assert_eq!(parse_frame_header(&header), Some((1, 4096)));
        assert_eq!(&header[..4], &1u32.to_le_bytes());
        assert_eq!(&header[4..], &4096u32.to_le_bytes());

        let zero = encode_frame_header(0, 0);
        assert_eq!(parse_frame_header(&zero), Some((0, 0)));

        let max = encode_frame_header(2, MAX_FRAME_LEN as u32);
        assert_eq!(parse_frame_header(&max), Some((2, MAX_FRAME_LEN)));

        let oversized = encode_frame_header(1, (MAX_FRAME_LEN + 1) as u32);
        assert_eq!(parse_frame_header(&oversized), None);

        let negative = encode_frame_header(1, (-1i32) as u32);
        assert_eq!(parse_frame_header(&negative), None);

        let min_negative = encode_frame_header(1, i32::MIN as u32);
        assert_eq!(parse_frame_header(&min_negative), None);
    }

    #[test]
    fn frame_encode_decode_roundtrip_including_zero_len() {
        let packet = encode_frame(OPCODE_FRAME, r#"{"cmd":"SET_ACTIVITY"}"#);
        assert_eq!(&packet[..4], &OPCODE_FRAME.to_le_bytes());
        assert_eq!(&packet[4..8], &((packet.len() - 8) as u32).to_le_bytes());
        assert_eq!(
            decode_frame(&packet),
            Some((OPCODE_FRAME, r#"{"cmd":"SET_ACTIVITY"}"#.to_string()))
        );

        let empty = encode_frame(OPCODE_HANDSHAKE, "");
        assert_eq!(
            decode_frame(&empty),
            Some((OPCODE_HANDSHAKE, String::new()))
        );

        assert_eq!(decode_frame(&packet[..7]), None);
        assert_eq!(decode_frame(&packet[..packet.len() - 1]), None);

        let mut bad = encode_frame(OPCODE_FRAME, "x");
        *bad.last_mut().unwrap() = 0xFF;
        assert_eq!(decode_frame(&bad), None);
    }

    #[tokio::test]
    async fn frames_roundtrip_over_tokio_duplex() {
        let (mut client, mut server) = tokio::io::duplex(256);
        write_frame_async(&mut client, OPCODE_FRAME, r#"{"ok":true}"#)
            .await
            .unwrap();
        write_frame_async(&mut client, OPCODE_PING, "")
            .await
            .unwrap();

        assert_eq!(
            read_raw_frame_async(&mut server).await,
            Some((OPCODE_FRAME, r#"{"ok":true}"#.to_string()))
        );
        assert_eq!(
            read_raw_frame_async(&mut server).await,
            Some((OPCODE_PING, String::new()))
        );
        drop(client);
        assert_eq!(read_raw_frame_async(&mut server).await, None);
    }

    #[tokio::test]
    async fn handshake_replies_pong_to_ping_and_accepts_ready() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("discord-ipc-0");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let server_path = path.clone();

        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (opcode, payload) = read_raw_frame_async(&mut stream).await.unwrap();
            assert_eq!(opcode, OPCODE_HANDSHAKE);
            let handshake: serde_json::Value = serde_json::from_str(&payload).unwrap();
            assert_eq!(handshake["v"], 1);
            assert_eq!(handshake["client_id"], OFFICIAL_STEAM_DISCORD_APP_ID);

            write_frame_async(&mut stream, OPCODE_PING, "ping-body")
                .await
                .unwrap();
            let (pong_opcode, pong_payload) = read_raw_frame_async(&mut stream).await.unwrap();
            assert_eq!(pong_opcode, OPCODE_PONG);
            assert_eq!(pong_payload, "ping-body");

            write_frame_async(
                &mut stream,
                OPCODE_FRAME,
                r#"{"cmd":"DISPATCH","evt":"READY"}"#,
            )
            .await
            .unwrap();
        });

        let result = tokio::time::timeout(
            Duration::from_secs(2),
            connect_and_handshake_candidates(
                OFFICIAL_STEAM_DISCORD_APP_ID,
                "vi-VN",
                std::slice::from_ref(&server_path),
            ),
        )
        .await
        .unwrap();
        let connection = result.expect("handshake should succeed");
        drop(connection);
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn handshake_rejects_error_payload_and_skips_missing_sockets() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("discord-ipc-0");
        let path = dir.path().join("discord-ipc-1");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();

        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = read_raw_frame_async(&mut stream).await.unwrap();
            write_frame_async(
                &mut stream,
                OPCODE_FRAME,
                r#"{"evt":"ERROR","data":{"code":4000}}"#,
            )
            .await
            .unwrap();
        });

        let result = tokio::time::timeout(
            Duration::from_secs(2),
            connect_and_handshake_candidates("123", "vi-VN", &[missing, path]),
        )
        .await
        .unwrap();
        assert_eq!(
            result.err().expect("handshake must be rejected"),
            "Discord từ chối Application ID."
        );
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn handshake_reports_not_running_when_no_socket_exists() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("no-discord-ipc");
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            connect_and_handshake_candidates("123", "en-US", &[missing]),
        )
        .await
        .unwrap();
        assert_eq!(
            result.err().expect("no socket must fail"),
            "Discord Desktop is not running on this PC."
        );
    }

    #[test]
    fn status_message_helpers_use_exact_vi_and_en_strings() {
        assert_eq!(
            rejected_message("en-US"),
            "Discord rejected Application ID."
        );
        assert_eq!(rejected_message("vi-VN"), "Discord từ chối Application ID.");
        assert_eq!(
            not_running_message("en-US"),
            "Discord Desktop is not running on this PC."
        );
        assert_eq!(
            not_running_message("vi-VN"),
            "Chưa phát hiện ứng dụng Discord Desktop đang mở trên máy."
        );
        assert_eq!(disabled_message("en-US"), "Disabled");
        assert_eq!(disabled_message("vi-VN"), "Đang tắt");
        assert_eq!(disabled_message("en-GB"), "Đang tắt");
        assert_eq!(
            waiting_message("en-US"),
            "Waiting for an idling game or pin a specific game"
        );
        assert_eq!(
            waiting_message("vi-VN"),
            "Đang chờ treo game (hoặc bấm icon Discord trên thẻ game bất kỳ)"
        );
        assert_eq!(playing_state_default("en-US"), "Playing on Steam");
        assert_eq!(playing_state_default("vi-VN"), "Đang chơi trên Steam");
        assert_eq!(
            reconnecting_message("en-US"),
            "Reconnecting to Discord Desktop..."
        );
        assert_eq!(
            reconnecting_message("vi-VN"),
            "Đang kết nối lại Discord Desktop..."
        );
        assert_eq!(
            showing_message("en-US", "CS2"),
            "Showing \"CS2\" on Discord"
        );
        assert_eq!(
            showing_message("vi-VN", "CS2"),
            "Đang hiển thị \"CS2\" trên Discord"
        );
    }

    #[test]
    fn normalize_title_keeps_alphanumeric_lowercase() {
        assert_eq!(
            normalize_title("Counter-Strike: Global Offensive"),
            "counterstrikeglobaloffensive"
        );
        assert_eq!(normalize_title("  Dota 2  "), "dota2");
        assert_eq!(normalize_title(""), "");
        assert_eq!(normalize_title("!!! ---"), "");
        assert_eq!(normalize_title("Đấu Trường"), "đấutrường");
    }

    #[test]
    fn clamp_discord_string_trims_pads_falls_back_and_truncates() {
        assert_eq!(clamp_discord_string(Some("  Hello  "), "Fallback"), "Hello");
        assert_eq!(clamp_discord_string(Some("   "), "Fallback"), "Fallback");
        assert_eq!(clamp_discord_string(None, "Fallback"), "Fallback");
        assert_eq!(clamp_discord_string(Some("x"), "Fallback"), "x ");
        assert_eq!(clamp_discord_string(Some(""), "ab"), "ab");
        let long = "a".repeat(200);
        assert_eq!(clamp_discord_string(Some(&long), "fb"), "a".repeat(120));
    }

    #[test]
    fn sanitize_discord_image_url_enforces_https_query_strip_and_length() {
        let fallback =
            "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/730/header.jpg";
        assert_eq!(
            sanitize_discord_image_url(Some("https://cdn.example/a.jpg"), 730),
            "https://cdn.example/a.jpg"
        );
        assert_eq!(
            sanitize_discord_image_url(Some("https://cdn.example/a.jpg?t=123&x=1"), 730),
            "https://cdn.example/a.jpg"
        );
        assert_eq!(
            sanitize_discord_image_url(Some("HTTPS://cdn.example/a.jpg?x"), 730),
            "HTTPS://cdn.example/a.jpg"
        );
        assert_eq!(
            sanitize_discord_image_url(Some("http://cdn.example/a.jpg"), 730),
            fallback
        );
        assert_eq!(sanitize_discord_image_url(Some(""), 730), fallback);
        assert_eq!(sanitize_discord_image_url(Some("   "), 730), fallback);
        assert_eq!(sanitize_discord_image_url(None, 730), fallback);

        let prefix = "https://x.test/";
        let padding = "a".repeat(250 - prefix.len());
        let exact = format!("{prefix}{padding}");
        assert_eq!(exact.chars().count(), 250);
        assert_eq!(sanitize_discord_image_url(Some(&exact), 730), exact);
        let too_long = format!("{exact}a");
        assert_eq!(sanitize_discord_image_url(Some(&too_long), 730), fallback);
    }

    #[test]
    fn parse_detectable_catalog_extracts_steam_skus_and_first_win_titles() {
        let fixture = json!([
            {
                "id": "1001",
                "name": "Counter-Strike 2",
                "aliases": ["CS2", "Counter Strike 2"],
                "third_party_skus": [
                    {"distributor": "steam", "id": "730"},
                    {"distributor": "STEAM", "id": "12345"},
                    {"distributor": "epic", "id": "999"},
                    {"distributor": "steam", "id": "-5"},
                    {"distributor": "steam", "id": "not-a-number"}
                ]
            },
            {
                "id": "1002",
                "name": "Counter-Strike 2",
                "aliases": ["CS2", "Alias Two"],
                "third_party_skus": [{"distributor": "steam", "id": "730"}]
            },
            {"id": "1003", "name": "!!!", "aliases": []},
            {"id": "  ", "name": "Ignored"},
            {"name": "No Id"},
            {"id": 42, "name": "Numeric Id"},
            "not-an-object",
            {
                "id": "1004",
                "name": "Game Four",
                "aliases": [42, "  "],
                "third_party_skus": [
                    "bad",
                    {"distributor": "steam", "id": "+444"}
                ]
            }
        ]);
        let (by_app, by_title) = parse_detectable_catalog(&fixture);

        assert_eq!(by_app.get(&730).map(String::as_str), Some("1001"));
        assert_eq!(by_app.get(&12345).map(String::as_str), Some("1001"));
        assert_eq!(by_app.get(&444).map(String::as_str), Some("1004"));
        assert_eq!(by_app.len(), 3);

        assert_eq!(
            by_title.get("counterstrike2").map(String::as_str),
            Some("1001")
        );
        assert_eq!(by_title.get("cs2").map(String::as_str), Some("1001"));
        assert_eq!(by_title.get("aliastwo").map(String::as_str), Some("1002"));
        assert_eq!(by_title.get("gamefour").map(String::as_str), Some("1004"));
        assert_eq!(by_title.len(), 4);
        assert!(!by_title.contains_key(""));

        let (empty_app, empty_title) = parse_detectable_catalog(&json!({"not": "an array"}));
        assert!(empty_app.is_empty());
        assert!(empty_title.is_empty());
    }

    #[test]
    fn resolve_discord_client_id_precedence_and_validation() {
        let mut by_app = HashMap::new();
        by_app.insert(730, "1111111111111111111".to_string());
        let mut by_title = HashMap::new();
        by_title.insert(
            "counterstrike2".to_string(),
            "2222222222222222222".to_string(),
        );

        let custom = "12345678901234567";
        assert_eq!(
            resolve_discord_client_id(&by_app, &by_title, 730, "Counter-Strike 2", Some(custom)),
            (custom.to_string(), true)
        );
        assert_eq!(
            resolve_discord_client_id(
                &by_app,
                &by_title,
                730,
                "Counter-Strike 2",
                Some(" 12345678901234567 ")
            ),
            (custom.to_string(), true)
        );
        assert_eq!(
            resolve_discord_client_id(&by_app, &by_title, 730, "Counter-Strike 2", Some("1234")),
            ("1111111111111111111".to_string(), true)
        );
        assert_eq!(
            resolve_discord_client_id(
                &by_app,
                &by_title,
                730,
                "Counter-Strike 2",
                Some("1234567890123456a")
            ),
            ("1111111111111111111".to_string(), true)
        );
        assert_eq!(
            resolve_discord_client_id(&by_app, &by_title, 999, "Counter-Strike 2!", None),
            ("2222222222222222222".to_string(), true)
        );
        assert_eq!(
            resolve_discord_client_id(&by_app, &by_title, 999, "Unknown Game", None),
            (OFFICIAL_STEAM_DISCORD_APP_ID.to_string(), false)
        );
        assert_eq!(
            resolve_discord_client_id(
                &by_app,
                &by_title,
                999,
                "Unknown Game",
                Some("1234567890123456")
            ),
            (OFFICIAL_STEAM_DISCORD_APP_ID.to_string(), false)
        );

        let mut blank_app = HashMap::new();
        blank_app.insert(5, "   ".to_string());
        assert_eq!(
            resolve_discord_client_id(&blank_app, &by_title, 5, "Unknown", None),
            (OFFICIAL_STEAM_DISCORD_APP_ID.to_string(), false)
        );
    }

    #[test]
    fn official_steam_discord_app_id_is_verified_19_digit_id() {
        assert_eq!(OFFICIAL_STEAM_DISCORD_APP_ID, "1441992353979170936");
        assert_eq!(OFFICIAL_STEAM_DISCORD_APP_ID.len(), 19);
        assert!(OFFICIAL_STEAM_DISCORD_APP_ID
            .chars()
            .all(|ch| ch.is_ascii_digit()));
    }

    #[test]
    fn build_activity_payloads_with_button_returns_three_tiers_with_exact_start_ms() {
        let start_ms = 1_700_000_000_123i64;
        let payloads = build_activity_payloads(
            730,
            "Counter-Strike 2",
            "Playing on Steam",
            "Steam • AppID 730",
            "https://cdn.example/730.jpg",
            start_ms,
            true,
            "en-US",
        );
        assert_eq!(payloads.len(), 3);

        let tier1 = &payloads[0];
        assert_eq!(tier1["type"], 0);
        assert_eq!(tier1["details"], "Playing on Steam");
        assert_eq!(tier1["state"], "Steam • AppID 730");
        assert_eq!(tier1["timestamps"]["start"], start_ms);
        assert_eq!(
            tier1["assets"]["large_image"],
            "https://cdn.example/730.jpg"
        );
        assert_eq!(
            tier1["assets"]["large_text"],
            "Counter-Strike 2 (AppID 730)"
        );
        assert_eq!(tier1["buttons"][0]["label"], "View on Steam");
        assert_eq!(
            tier1["buttons"][0]["url"],
            "https://store.steampowered.com/app/730"
        );
        assert_eq!(tier1["buttons"].as_array().map(Vec::len), Some(1));

        let tier2 = &payloads[1];
        assert_eq!(tier2["type"], 0);
        assert_eq!(tier2["details"], "Playing on Steam");
        assert_eq!(tier2["state"], "Steam • AppID 730");
        assert_eq!(tier2["timestamps"]["start"], start_ms);
        assert_eq!(
            tier2["assets"]["large_text"],
            "Counter-Strike 2 (AppID 730)"
        );
        assert!(tier2.get("buttons").is_none());

        let tier3 = &payloads[2];
        assert_eq!(tier3["type"], 0);
        assert_eq!(tier3["details"], "Playing on Steam");
        assert_eq!(tier3["state"], "Steam • AppID 730");
        assert_eq!(tier3["timestamps"]["start"], start_ms);
        assert!(tier3.get("assets").is_none());
        assert!(tier3.get("buttons").is_none());

        let vi = build_activity_payloads(
            730,
            "Game",
            "details",
            "state",
            "https://img",
            start_ms,
            true,
            "vi-VN",
        );
        assert_eq!(vi.len(), 3);
        assert_eq!(vi[0]["buttons"][0]["label"], "Xem trên Steam");

        let other = build_activity_payloads(
            730,
            "Game",
            "details",
            "state",
            "https://img",
            start_ms,
            true,
            "en-GB",
        );
        assert_eq!(other[0]["buttons"][0]["label"], "Xem trên Steam");
    }

    #[test]
    fn build_activity_payloads_clamps_fields_and_omits_buttons_when_disabled() {
        let start_ms = 999i64;
        let payloads = build_activity_payloads(
            42,
            "Game",
            "   ",
            "S",
            "https://img",
            start_ms,
            false,
            "en-US",
        );
        assert_eq!(payloads.len(), 2);
        assert_eq!(payloads[0]["type"], 0);
        assert_eq!(payloads[0]["details"], "Game");
        assert_eq!(payloads[0]["state"], "S ");
        assert_eq!(payloads[0]["timestamps"]["start"], start_ms);
        assert!(payloads[0].get("buttons").is_none());
        assert!(payloads[0].get("assets").is_some());

        assert_eq!(payloads[1]["type"], 0);
        assert_eq!(payloads[1]["details"], "Game");
        assert_eq!(payloads[1]["state"], "S ");
        assert_eq!(payloads[1]["timestamps"]["start"], start_ms);
        assert!(payloads[1].get("assets").is_none());
        assert!(payloads[1].get("buttons").is_none());
    }

    #[test]
    fn ipc_candidates_with_orders_runtime_flatpak_tmp_and_dedupes() {
        let candidates = ipc_candidates_with(Some("/run/user/1000"), Some("/var/tmp"));
        assert_eq!(candidates.len(), 40);
        assert_eq!(candidates[0], PathBuf::from("/run/user/1000/discord-ipc-0"));
        assert_eq!(candidates[9], PathBuf::from("/run/user/1000/discord-ipc-9"));
        assert_eq!(
            candidates[10],
            PathBuf::from("/run/user/1000/app/com.discordapp.Discord/discord-ipc-0")
        );
        assert_eq!(
            candidates[19],
            PathBuf::from("/run/user/1000/app/com.discordapp.Discord/discord-ipc-9")
        );
        assert_eq!(candidates[20], PathBuf::from("/tmp/discord-ipc-0"));
        assert_eq!(candidates[29], PathBuf::from("/tmp/discord-ipc-9"));
        assert_eq!(candidates[30], PathBuf::from("/var/tmp/discord-ipc-0"));
        assert_eq!(candidates[39], PathBuf::from("/var/tmp/discord-ipc-9"));

        let deduped = ipc_candidates_with(Some("/run/user/1000"), Some("/tmp"));
        assert_eq!(deduped.len(), 30);
        let unique: HashSet<_> = deduped.iter().collect();
        assert_eq!(unique.len(), deduped.len());

        let no_env = ipc_candidates_with(None, None);
        assert_eq!(no_env.len(), 10);
        assert_eq!(no_env[0], PathBuf::from("/tmp/discord-ipc-0"));
        assert_eq!(no_env[9], PathBuf::from("/tmp/discord-ipc-9"));

        let all = ipc_candidates();
        assert!(all.contains(&PathBuf::from("/tmp/discord-ipc-0")));
        assert!(all.contains(&PathBuf::from("/tmp/discord-ipc-9")));
    }

    #[test]
    fn detectable_cache_document_serde_roundtrip_uses_csharp_field_names() {
        let mut by_steam_app_id = HashMap::new();
        by_steam_app_id.insert(730, "1001".to_string());
        let mut by_norm_title = HashMap::new();
        by_norm_title.insert("counterstrike2".to_string(), "1001".to_string());
        let doc = DetectableCacheDocument {
            fetched_at_unix_sec: 1_712_345_678,
            by_steam_app_id,
            by_norm_title,
        };

        let value = serde_json::to_value(&doc).unwrap();
        assert_eq!(value["fetchedAtUnixSec"], 1_712_345_678i64);
        assert_eq!(value["bySteamAppId"]["730"], "1001");
        assert_eq!(value["byNormTitle"]["counterstrike2"], "1001");

        let encoded = serde_json::to_string(&doc).unwrap();
        let decoded: DetectableCacheDocument = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, doc);

        let empty: DetectableCacheDocument = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, DetectableCacheDocument::default());
    }

    #[tokio::test]
    async fn activity_send_falls_back_from_buttons_tier_on_error_event() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("discord-ipc-0");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let server_path = path.clone();

        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (opcode, _) = read_raw_frame_async(&mut stream).await.unwrap();
            assert_eq!(opcode, OPCODE_HANDSHAKE);
            write_frame_async(
                &mut stream,
                OPCODE_FRAME,
                r#"{"cmd":"DISPATCH","evt":"READY"}"#,
            )
            .await
            .unwrap();

            let (opcode, payload) = read_raw_frame_async(&mut stream).await.unwrap();
            assert_eq!(opcode, OPCODE_FRAME);
            let first: serde_json::Value = serde_json::from_str(&payload).unwrap();
            assert_eq!(first["cmd"], "SET_ACTIVITY");
            assert_eq!(
                first["args"]["pid"].as_u64(),
                Some(u64::from(std::process::id()))
            );
            assert_eq!(
                first["args"]["activity"]["buttons"][0]["label"],
                "View on Steam"
            );
            assert_eq!(first["nonce"].as_str().map(str::len), Some(32));
            write_frame_async(
                &mut stream,
                OPCODE_FRAME,
                r#"{"cmd":"SET_ACTIVITY","evt":"ERROR"}"#,
            )
            .await
            .unwrap();

            let (opcode, payload) = read_raw_frame_async(&mut stream).await.unwrap();
            assert_eq!(opcode, OPCODE_FRAME);
            let second: serde_json::Value = serde_json::from_str(&payload).unwrap();
            assert!(second["args"]["activity"].get("buttons").is_none());
            assert_eq!(
                second["args"]["activity"]["assets"]["large_image"],
                "https://img/730.jpg"
            );
            write_frame_async(
                &mut stream,
                OPCODE_FRAME,
                r#"{"cmd":"SET_ACTIVITY","evt":"ANSWERED"}"#,
            )
            .await
            .unwrap();
        });

        let connection = tokio::time::timeout(
            Duration::from_secs(2),
            connect_and_handshake_candidates(
                OFFICIAL_STEAM_DISCORD_APP_ID,
                "en-US",
                std::slice::from_ref(&server_path),
            ),
        )
        .await
        .unwrap()
        .expect("handshake should succeed");
        let sent = tokio::time::timeout(
            Duration::from_secs(2),
            send_activity_with_multi_tier_fallback(
                &connection,
                730,
                "Counter-Strike 2",
                "Playing on Steam",
                "Steam • AppID 730",
                "https://img/730.jpg",
                1_234_567_890_123,
                true,
                "en-US",
            ),
        )
        .await
        .unwrap();
        assert!(sent);
        drop(connection);
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn new_without_tokio_runtime_does_not_panic_and_starts_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(SecretVault::from_key([7u8; 32]));
        let storage = Arc::new(Storage::new(dir.path().to_path_buf(), vault).unwrap());
        let local_steam = Arc::new(LocalSteam::new(HttpClient::new()));
        let engine = SteamEngine::new(Arc::clone(&storage), local_steam);
        let artwork = engine.artwork();

        let service = DiscordRpcService::new(HttpClient::new(), storage, engine, artwork);
        let status = service.get_status();
        assert!(!status.enabled);
        assert!(!status.connected);
        assert_eq!(status.status_message, "Đang tắt");
        service.trigger_sync();
    }

    #[tokio::test]
    async fn service_with_runtime_reconciles_enabled_waiting_without_game() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(SecretVault::from_key([9u8; 32]));
        let storage = Arc::new(Storage::new(dir.path().to_path_buf(), vault).unwrap());
        storage
            .update_preferences(|prefs| {
                prefs.discord_rpc_enabled = true;
                prefs.language = "en-US".to_string();
            })
            .unwrap();
        let local_steam = Arc::new(LocalSteam::new(HttpClient::new()));
        let engine = SteamEngine::new(Arc::clone(&storage), local_steam);
        let artwork = engine.artwork();

        let service = DiscordRpcService::new(HttpClient::new(), storage, engine, artwork);
        service.trigger_sync();

        let status = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let status = service.get_status();
                if status.enabled && status.status_message == waiting_message("en-US") {
                    break status;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("waiting status should be reconciled");
        assert!(!status.connected);
        assert!(status.active_game_app_id.is_none());
        assert!(status.active_game_name.is_none());

        service.shutdown().await;
    }
}
