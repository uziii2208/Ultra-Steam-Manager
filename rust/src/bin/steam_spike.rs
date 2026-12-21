//! Live Steam protocol spike: anonymous logon, QR login and a raw
//! `ClientGetUserStats` probe.
//!
//! Nothing is written to disk and tokens are never logged.

use std::future::Future;
use std::pin::Pin;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use steamkit::base::client_msg::{ClientMsgProtobuf, IClientMsg};
use steamkit::base::generated::steam_language::{EMsg, EResult};
use steamkit::base::packet_base::IPacketMsg;
use steamkit::error::SteamResult;
use steamkit::steam::authentication::auth_session_details::AuthSessionDetails;
use steamkit::steam::handlers::client_msg_handler::ClientMsgHandler;
use steamkit::steam::handlers::steam_user::callbacks::LoggedOnCallback;
use steamkit::steam::handlers::steam_user::steam_user::{LogOnDetails, SteamUser};
use steamkit::steam::steam_client::callbacks::ConnectedCallback;
use steamkit::steam::steam_client::steam_client::SteamClient;
use steamkit::types::game_id::GameID;
use steamkit::types::steam_id::SteamID;
use steamkit_protos::steam::{CMsgClientGetUserStats, CMsgClientGetUserStatsResponse};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use ultra_steam_manager::steam::job_wait::JobWaiter;

const QR_CONFIRM_TIMEOUT: Duration = Duration::from_secs(180);
const LOGON_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const STATS_TIMEOUT: Duration = Duration::from_secs(8);

/// Parsed command line for the spike binary.
#[derive(Debug, PartialEq, Eq)]
enum SpikeCommand {
    Anon,
    Qr { app_id: Option<u32> },
}

fn parse_cli_args(args: &[String]) -> Result<SpikeCommand, String> {
    match args.first().map(String::as_str) {
        Some("anon") => {
            if args.len() != 1 {
                return Err("usage: steam_spike anon".to_string());
            }
            Ok(SpikeCommand::Anon)
        }
        Some("qr") => {
            let mut app_id = None;
            let mut index = 1;
            while index < args.len() {
                match args[index].as_str() {
                    "--app-id" => {
                        if app_id.is_some() {
                            return Err("--app-id specified more than once".to_string());
                        }
                        let Some(value) = args.get(index + 1) else {
                            return Err("--app-id requires a value".to_string());
                        };
                        let parsed = value
                            .parse::<u32>()
                            .map_err(|_| format!("invalid --app-id value: {value}"))?;
                        app_id = Some(parsed);
                        index += 2;
                    }
                    other => return Err(format!("unknown argument: {other}")),
                }
            }
            Ok(SpikeCommand::Qr { app_id })
        }
        Some(other) => Err(format!("unknown command: {other}")),
        None => Err("usage: steam_spike <anon | qr [--app-id <N>]>".to_string()),
    }
}

/// A summary of a raw `CMsgClientGetUserStatsResponse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StatsProbe {
    pub schema_len: usize,
    pub stat_count: usize,
    pub achievement_block_count: usize,
}

/// Encodes an app id the same way `new GameID((uint)appId).ToUInt64()` does.
fn app_game_id(app_id: u32) -> u64 {
    match i32::try_from(app_id) {
        Ok(app_id) => GameID::from_app_id(app_id).to_u64(),
        Err(_) => GameID::from_value(u64::from(app_id)).to_u64(),
    }
}

struct ProbeHandler {
    waiter: Arc<JobWaiter<CMsgClientGetUserStatsResponse>>,
}

impl ClientMsgHandler for ProbeHandler {
    fn handle_msg<'a, 'b, 'c, 'async_trait>(
        &'a self,
        _client: &'b SteamClient,
        packet_msg: &'c dyn IPacketMsg,
    ) -> Pin<Box<dyn Future<Output = SteamResult<()>> + Send + 'async_trait>>
    where
        'a: 'async_trait,
        'b: 'async_trait,
        'c: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            if packet_msg.msg_type() != EMsg::ClientGetUserStatsResponse {
                return Ok(());
            }
            // Ignore malformed responses instead of tearing down the client.
            let Ok(packet) =
                ClientMsgProtobuf::<CMsgClientGetUserStatsResponse>::from_packet(packet_msg)
            else {
                return Ok(());
            };
            let job_id = packet.target_job_id().value();
            let game_id = packet.body.game_id;
            self.waiter.complete(job_id, game_id, packet.body);
            Ok(())
        })
    }
}

/// Sends a raw `ClientGetUserStats` request and waits for its response.
async fn probe_raw_stats(
    client: &Arc<SteamClient>,
    steam_id: u64,
    app_id: u32,
) -> Result<StatsProbe, String> {
    let waiter = Arc::new(JobWaiter::<CMsgClientGetUserStatsResponse>::new());
    client
        .add_handler(ProbeHandler {
            waiter: Arc::clone(&waiter),
        })
        .map_err(|err| format!("failed to add ProbeHandler: {err}"))?;

    let game_id = app_game_id(app_id);
    let job_id = client.get_next_job_id().value();
    let rx = waiter.register(job_id, Some(game_id));

    let send_result = {
        let mut msg = ClientMsgProtobuf::<CMsgClientGetUserStats>::new(EMsg::ClientGetUserStats);
        msg.set_source_job_id(job_id.into());
        let body = msg.body_mut();
        body.game_id = Some(game_id);
        body.crc_stats = Some(0);
        body.schema_local_version = Some(-1);
        body.steam_id_for_user = Some(steam_id);
        client
            .send(&msg)
            .map_err(|err| format!("failed to send ClientGetUserStats: {err}"))
    };

    if let Err(err) = send_result {
        waiter.cancel(job_id);
        client.remove_handler_type::<ProbeHandler>();
        return Err(err);
    }

    let response = JobWaiter::wait_with_timeout(rx, STATS_TIMEOUT).await;
    client.remove_handler_type::<ProbeHandler>();

    let Some(body) = response else {
        waiter.cancel(job_id);
        return Err("timeout waiting for ClientGetUserStatsResponse".to_string());
    };

    let eresult = EResult::from_value(body.eresult.unwrap_or(EResult::Fail.value()))
        .unwrap_or(EResult::Invalid);
    if eresult != EResult::OK {
        return Err(format!("eresult {eresult:?}"));
    }

    Ok(StatsProbe {
        schema_len: body.schema.as_ref().map_or(0, Vec::len),
        stat_count: body.stats.len(),
        achievement_block_count: body.achievement_blocks.len(),
    })
}

/// A oneshot sender slot that can be consumed from a `Fn` callback.
struct SharedSender<T>(Mutex<Option<oneshot::Sender<T>>>);

impl<T> SharedSender<T> {
    fn new() -> (Self, oneshot::Receiver<T>) {
        let (sender, receiver) = oneshot::channel();
        (Self(Mutex::new(Some(sender))), receiver)
    }

    fn send(&self, value: T) {
        let sender = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(sender) = sender {
            let _ = sender.send(value);
        }
    }
}

/// Aborts a background task when dropped.
struct AbortOnDrop {
    handle: tokio::task::JoinHandle<()>,
}

impl AbortOnDrop {
    fn new(handle: tokio::task::JoinHandle<()>) -> Self {
        Self { handle }
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

/// Pumps the client's callback queue so `subscribe` handlers run while the
/// flow awaits logon / auth results.
fn spawn_callback_pump(client: &Arc<SteamClient>) -> AbortOnDrop {
    let pump_client = Arc::clone(client);
    let handle = tokio::spawn(async move {
        loop {
            pump_client
                .run_wait_callbacks_timeout(Duration::from_millis(200))
                .await;
        }
    });
    AbortOnDrop::new(handle)
}

fn print_qr(url: &str) {
    use qrcode::render::unicode::Dense1x2;

    match qrcode::QrCode::new(url.as_bytes()) {
        Ok(code) => {
            // Inverted colors keep the code dark-on-light in a dark terminal.
            let rendered = code
                .render::<Dense1x2>()
                .dark_color(Dense1x2::Light)
                .light_color(Dense1x2::Dark)
                .build();
            println!("{rendered}");
        }
        Err(err) => println!("(could not render QR code: {err})"),
    }
}

async fn run_anon() -> Result<(), String> {
    let client = SteamClient::new();
    let steam_user = client
        .get_required_handler::<SteamUser>()
        .map_err(|err| format!("SteamUser handler unavailable: {err}"))?;

    let (logon_slot, logon_rx) = SharedSender::<Result<EResult, String>>::new();
    let logon_slot = Arc::new(logon_slot);

    // Log on anonymously as soon as the CM connection is established.
    let user_for_connect = Arc::clone(&steam_user);
    let connected_logon_slot = Arc::clone(&logon_slot);
    let connected_sub = client.subscribe::<ConnectedCallback>(Box::new(move |_| {
        if let Err(err) = user_for_connect.log_on_anonymous() {
            connected_logon_slot.send(Err(format!("anonymous logon failed: {err}")));
        }
    }));

    let logged_on_slot = Arc::clone(&logon_slot);
    let logged_on_sub = client.subscribe::<LoggedOnCallback>(Box::new(move |callback| {
        logged_on_slot.send(Ok(callback.result()));
    }));

    let pump = spawn_callback_pump(&client);

    let outcome = match client.connect(None) {
        Ok(()) => match tokio::time::timeout(LOGON_TIMEOUT, logon_rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("logon result channel closed".to_string()),
            Err(_) => Err("timeout waiting for anonymous logon".to_string()),
        },
        Err(err) => Err(format!("connect failed: {err}")),
    };

    let _ = client.disconnect().await;
    drop(pump);
    client.unsubscribe(connected_sub);
    client.unsubscribe(logged_on_sub);

    match outcome? {
        EResult::OK => {
            println!("anon logon OK");
            Ok(())
        }
        other => Err(format!("anonymous logon failed: {other:?}")),
    }
}

async fn run_qr(app_id: Option<u32>) -> Result<(), String> {
    let client = SteamClient::new();
    let result = run_qr_flow(&client, app_id).await;
    let _ = client.disconnect().await;
    result
}

async fn run_qr_flow(client: &Arc<SteamClient>, app_id: Option<u32>) -> Result<(), String> {
    let (connected_slot, connected_rx) = SharedSender::<()>::new();
    let connected_slot = Arc::new(connected_slot);
    let connected_sub = client.subscribe::<ConnectedCallback>(Box::new(move |_| {
        connected_slot.send(());
    }));

    let pump = spawn_callback_pump(client);

    client
        .connect(None)
        .map_err(|err| format!("connect failed: {err}"))?;
    match tokio::time::timeout(CONNECT_TIMEOUT, connected_rx).await {
        Ok(Ok(())) => {}
        Ok(Err(_)) => return Err("connected channel closed".to_string()),
        Err(_) => return Err("timeout waiting for Steam connection".to_string()),
    }

    let details = AuthSessionDetails {
        device_friendly_name: Some("Ultra Steam Manager".to_string()),
        is_persistent_session: true,
        website_id: Some("Client".to_string()),
        ..AuthSessionDetails::new()
    };
    let qr = client
        .authentication()
        .begin_auth_session_via_qr(&details)
        .await
        .map_err(|err| format!("failed to begin QR auth session: {err}"))?;

    let url = qr.challenge_url();
    println!("QR URL: {url}");
    print_qr(&url);

    let mut url_changes = qr.challenge_url_changed();
    let url_printer = AbortOnDrop::new(tokio::spawn(async move {
        loop {
            match url_changes.recv().await {
                Ok(new_url) => {
                    println!("\nQR URL refreshed: {new_url}");
                    print_qr(&new_url);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    }));

    let cancel = CancellationToken::new();
    let auth = tokio::select! {
        result = qr.polling_wait_for_result(cancel.clone()) => {
            result.map_err(|err| format!("QR authentication failed: {err}"))?
        }
        _ = tokio::time::sleep(QR_CONFIRM_TIMEOUT) => {
            cancel.cancel();
            return Err("timeout waiting for QR confirmation".to_string());
        }
    };
    drop(url_printer);

    let steam_user = client
        .get_required_handler::<SteamUser>()
        .map_err(|err| format!("SteamUser handler unavailable: {err}"))?;

    let (logon_slot, logon_rx) = SharedSender::<(EResult, Option<SteamID>)>::new();
    let logon_slot = Arc::new(logon_slot);
    let logon_callback_slot = Arc::clone(&logon_slot);
    let logged_on_sub = client.subscribe::<LoggedOnCallback>(Box::new(move |callback| {
        logon_callback_slot.send((callback.result(), callback.client_steam_id()));
    }));

    steam_user
        .log_on(&LogOnDetails {
            username: Some(auth.account_name.clone()),
            access_token: Some(auth.refresh_token.clone()),
            should_remember_password: true,
            ..Default::default()
        })
        .map_err(|err| format!("logon request failed: {err}"))?;

    let logon = match tokio::time::timeout(LOGON_TIMEOUT, logon_rx).await {
        Ok(Ok(logon)) => logon,
        Ok(Err(_)) => return Err("logon result channel closed".to_string()),
        Err(_) => return Err("timeout waiting for logon after QR authentication".to_string()),
    };
    client.unsubscribe(logged_on_sub);
    client.unsubscribe(connected_sub);

    let (result, callback_steam_id) = logon;
    if result != EResult::OK {
        return Err(format!("logon after QR failed: {result:?}"));
    }

    let steam_id = callback_steam_id
        .or_else(|| steam_user.steam_id())
        .ok_or_else(|| "logged on without a SteamID".to_string())?;
    let steam_id_u64 = steam_id.convert_to_u64();
    println!("steam_id={steam_id_u64}");

    if let Some(app_id) = app_id {
        let probe = probe_raw_stats(client, steam_id_u64, app_id).await?;
        println!(
            "schema_len={} stats={} ach_blocks={}",
            probe.schema_len, probe.stat_count, probe.achievement_block_count
        );
    }

    drop(pump);
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse_cli_args(&args) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::from(2);
        }
    };

    let result = match command {
        SpikeCommand::Anon => run_anon().await,
        SpikeCommand::Qr { app_id } => run_qr(app_id).await,
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_cli_commands() {
        assert_eq!(
            parse_cli_args(&["anon".into()]).unwrap(),
            SpikeCommand::Anon
        );
        assert_eq!(
            parse_cli_args(&["qr".into()]).unwrap(),
            SpikeCommand::Qr { app_id: None }
        );
        assert_eq!(
            parse_cli_args(&["qr".into(), "--app-id".into(), "730".into()]).unwrap(),
            SpikeCommand::Qr { app_id: Some(730) }
        );
        assert!(parse_cli_args(&[]).is_err());
        assert!(parse_cli_args(&["qr".into(), "--app-id".into(), "abc".into()]).is_err());
        assert!(parse_cli_args(&["nope".into()]).is_err());
    }
}
