//! Headless CLI for Ultra Steam Manager session operations.
//!
//! Commands print JSON to stdout, errors go to stderr, and the exit code is
//! `0` on success, `1` on runtime failure and `2` on usage errors. Refresh
//! tokens and other secrets are never printed.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde_json::json;
use ultra_steam_manager::models::QueuedGameRef;
use ultra_steam_manager::secrets::SecretVault;
use ultra_steam_manager::services::artwork::ArtResolved;
use ultra_steam_manager::services::card_farmer::CardFarmer;
use ultra_steam_manager::services::discord_rpc::DiscordRpcService;
use ultra_steam_manager::services::free_games::FreeGamesService;
use ultra_steam_manager::services::http::HttpClient;
use ultra_steam_manager::services::local_steam::LocalSteam;
use ultra_steam_manager::services::timed_unlocker::TimedUnlocker;
use ultra_steam_manager::steam::engine::{QrLoginState, SteamEngine};
use ultra_steam_manager::storage::{default_data_dir, Storage};

const QR_TIMEOUT: Duration = Duration::from_secs(180);
const QR_POLL_INTERVAL: Duration = Duration::from_secs(1);
const PERSONA_STATES: [&str; 7] = [
    "Online",
    "Busy",
    "Away",
    "Snooze",
    "LookingToTrade",
    "LookingToPlay",
    "Invisible",
];

const USAGE: &str = "usage: usm_cli [--data-dir <path>] <command>
commands:
  login qr
  login local [--steam-id <id>]
  accounts
  status
  switch <key>
  logout [key]
  persona <Online|Busy|Away|Snooze|LookingToTrade|LookingToPlay|Invisible> [--custom <text>]
  library [--refresh]
  sam <appId>
  sam-unlock <appId> <achId>...
  sam-lock <appId> <achId>...
  sam-stat <appId> <statId> <value>
  idle <appId>...
  idle-hold <seconds> <appId>...
  idle-status
  idle-stop
  free-games [--refresh]
  claim <appId> [--parent <parentAppId>]
  art <appId> [cover|header|hero]
  discord-status
  unlocker-status
  unlocker-config --min <n> --max <n> [--no-idle] [--skip-hidden] [--queue] <appId...>
  unlocker-start [--seconds <n>]
  unlocker-stop
  farmer-status
  farmer-scan
  farmer-start
  farmer-stop";

#[derive(Debug, PartialEq)]
enum CliCommand {
    LoginQr,
    LoginLocal {
        steam_id: Option<String>,
    },
    Accounts,
    Status,
    Switch {
        key: String,
    },
    Logout {
        key: Option<String>,
    },
    Persona {
        state: String,
        custom: Option<String>,
    },
    Library {
        refresh: bool,
    },
    Sam {
        app_id: i32,
    },
    SamUnlock {
        app_id: i32,
        achievement_ids: Vec<String>,
    },
    SamLock {
        app_id: i32,
        achievement_ids: Vec<String>,
    },
    SamStat {
        app_id: i32,
        stat_id: String,
        value: f64,
    },
    Idle {
        app_ids: Vec<i32>,
    },
    IdleHold {
        seconds: u64,
        app_ids: Vec<i32>,
    },
    IdleStatus,
    IdleStop,
    FreeGames {
        refresh: bool,
    },
    Claim {
        app_id: i32,
        parent_app_id: Option<i32>,
    },
    Art {
        app_id: i32,
        kind: String,
    },
    DiscordStatus,
    UnlockerStatus,
    UnlockerConfig {
        min_sec: i32,
        max_sec: i32,
        idle: bool,
        skip_hidden: bool,
        queue: Vec<i32>,
    },
    UnlockerStart {
        seconds: u64,
    },
    UnlockerStop,
    FarmerStatus,
    FarmerScan,
    FarmerStart,
    FarmerStop,
}

fn parse_cli_args(args: &[String]) -> Result<(Option<PathBuf>, CliCommand), String> {
    // `--data-dir` is a global option and may appear before or after the
    // command. When repeated, the last occurrence wins.
    let mut data_dir: Option<PathBuf> = None;
    let mut rest: Vec<&str> = Vec::new();
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--data-dir" {
            let Some(value) = args.get(index + 1) else {
                return Err("--data-dir requires a value".to_string());
            };
            if value.trim().is_empty() {
                return Err("--data-dir requires a non-empty value".to_string());
            }
            data_dir = Some(PathBuf::from(value));
            index += 2;
        } else {
            rest.push(args[index].as_str());
            index += 1;
        }
    }

    let Some((command, tail)) = rest.split_first() else {
        return Err(format!("missing command\n{USAGE}"));
    };
    let command = match *command {
        "login" => parse_login(tail)?,
        "accounts" => {
            if let Some(extra) = tail.first() {
                return Err(format!("accounts takes no arguments: {extra}"));
            }
            CliCommand::Accounts
        }
        "status" => {
            if let Some(extra) = tail.first() {
                return Err(format!("status takes no arguments: {extra}"));
            }
            CliCommand::Status
        }
        "switch" => {
            let [key] = tail else {
                return Err("usage: usm_cli switch <key>".to_string());
            };
            if key.trim().is_empty() {
                return Err("switch key must not be empty".to_string());
            }
            CliCommand::Switch {
                key: (*key).to_string(),
            }
        }
        "logout" => match tail {
            [] => CliCommand::Logout { key: None },
            [key] => {
                if key.trim().is_empty() {
                    return Err("logout key must not be empty".to_string());
                }
                CliCommand::Logout {
                    key: Some((*key).to_string()),
                }
            }
            _ => return Err("usage: usm_cli logout [key]".to_string()),
        },
        "persona" => parse_persona(tail)?,
        "library" => {
            parse_refresh_command("library", tail).map(|refresh| CliCommand::Library { refresh })?
        }
        "sam" => {
            let [app] = tail else {
                return Err("usage: usm_cli sam <appId>".to_string());
            };
            CliCommand::Sam {
                app_id: parse_positive_i32(app, "app id")?,
            }
        }
        "sam-unlock" => {
            let (app_id, achievement_ids) = parse_achievement_bulk("sam-unlock", tail)?;
            CliCommand::SamUnlock {
                app_id,
                achievement_ids,
            }
        }
        "sam-lock" => {
            let (app_id, achievement_ids) = parse_achievement_bulk("sam-lock", tail)?;
            CliCommand::SamLock {
                app_id,
                achievement_ids,
            }
        }
        "sam-stat" => {
            let [app, stat, value] = tail else {
                return Err("usage: usm_cli sam-stat <appId> <statId> <value>".to_string());
            };
            let app_id = parse_positive_i32(app, "app id")?;
            if stat.trim().is_empty() {
                return Err("sam-stat requires a non-empty stat id".to_string());
            }
            let value = value
                .parse::<f64>()
                .map_err(|_| format!("invalid stat value: {value}"))?;
            if !value.is_finite() {
                return Err(format!("stat value must be finite: {value}"));
            }
            CliCommand::SamStat {
                app_id,
                stat_id: (*stat).to_string(),
                value,
            }
        }
        "idle" => {
            if tail.is_empty() {
                return Err("usage: usm_cli idle <appId>...".to_string());
            }
            let app_ids = parse_app_id_list(tail)?;
            CliCommand::Idle { app_ids }
        }
        "idle-hold" => {
            let Some((seconds_raw, app_args)) = tail.split_first() else {
                return Err("usage: usm_cli idle-hold <seconds> <appId>...".to_string());
            };
            let seconds = seconds_raw
                .parse::<u64>()
                .map_err(|_| format!("invalid hold seconds: {seconds_raw}"))?;
            if seconds == 0 {
                return Err("hold seconds must be at least 1".to_string());
            }
            if app_args.is_empty() {
                return Err("idle-hold requires at least one app id".to_string());
            }
            let app_ids = parse_app_id_list(app_args)?;
            CliCommand::IdleHold { seconds, app_ids }
        }
        "idle-status" => {
            if let Some(extra) = tail.first() {
                return Err(format!("idle-status takes no arguments: {extra}"));
            }
            CliCommand::IdleStatus
        }
        "idle-stop" => {
            if let Some(extra) = tail.first() {
                return Err(format!("idle-stop takes no arguments: {extra}"));
            }
            CliCommand::IdleStop
        }
        "free-games" => parse_refresh_command("free-games", tail)
            .map(|refresh| CliCommand::FreeGames { refresh })?,
        "claim" => parse_claim(tail)?,
        "art" => parse_art(tail)?,
        "discord-status" => parse_no_args("discord-status", tail, CliCommand::DiscordStatus)?,
        "unlocker-status" => parse_no_args("unlocker-status", tail, CliCommand::UnlockerStatus)?,
        "unlocker-config" => parse_unlocker_config(tail)?,
        "unlocker-start" => parse_unlocker_start(tail)?,
        "unlocker-stop" => parse_no_args("unlocker-stop", tail, CliCommand::UnlockerStop)?,
        "farmer-status" => parse_no_args("farmer-status", tail, CliCommand::FarmerStatus)?,
        "farmer-scan" => parse_no_args("farmer-scan", tail, CliCommand::FarmerScan)?,
        "farmer-start" => parse_no_args("farmer-start", tail, CliCommand::FarmerStart)?,
        "farmer-stop" => parse_no_args("farmer-stop", tail, CliCommand::FarmerStop)?,
        other => return Err(format!("unknown command: {other}\n{USAGE}")),
    };

    Ok((data_dir, command))
}

fn parse_positive_i32(raw: &str, label: &str) -> Result<i32, String> {
    let value = raw
        .parse::<i32>()
        .map_err(|_| format!("invalid {label}: {raw}"))?;
    if value <= 0 {
        return Err(format!("{label} must be positive: {raw}"));
    }
    Ok(value)
}

fn parse_app_id_list(args: &[&str]) -> Result<Vec<i32>, String> {
    args.iter()
        .map(|raw| parse_positive_i32(raw, "app id"))
        .collect()
}

fn parse_refresh_command(command: &str, tail: &[&str]) -> Result<bool, String> {
    let mut refresh = false;
    for arg in tail {
        match *arg {
            "--refresh" => refresh = true,
            other => return Err(format!("unknown argument for {command}: {other}")),
        }
    }
    Ok(refresh)
}

fn parse_achievement_bulk(command: &str, tail: &[&str]) -> Result<(i32, Vec<String>), String> {
    let Some((app, ids)) = tail.split_first() else {
        return Err(format!("usage: usm_cli {command} <appId> <achId>..."));
    };
    let app_id = parse_positive_i32(app, "app id")?;
    if ids.is_empty() {
        return Err(format!("{command} requires at least one achievement id"));
    }
    let mut achievement_ids = Vec::with_capacity(ids.len());
    for id in ids {
        if id.trim().is_empty() {
            return Err(format!("{command} achievement id must not be empty"));
        }
        if id.starts_with('-') {
            return Err(format!("unknown argument for {command}: {id}"));
        }
        achievement_ids.push((*id).to_string());
    }
    Ok((app_id, achievement_ids))
}

fn parse_claim(tail: &[&str]) -> Result<CliCommand, String> {
    let Some((app, options)) = tail.split_first() else {
        return Err("usage: usm_cli claim <appId> [--parent <parentAppId>]".to_string());
    };
    let app_id = parse_positive_i32(app, "app id")?;
    let mut parent_app_id = None;
    let mut index = 0;
    while index < options.len() {
        match options[index] {
            "--parent" => {
                let Some(value) = options.get(index + 1) else {
                    return Err("--parent requires a value".to_string());
                };
                parent_app_id = Some(parse_positive_i32(value, "parent app id")?);
                index += 2;
            }
            other => return Err(format!("unknown argument for claim: {other}")),
        }
    }
    Ok(CliCommand::Claim {
        app_id,
        parent_app_id,
    })
}

fn parse_art(tail: &[&str]) -> Result<CliCommand, String> {
    let (app, kind_arg) = match tail {
        [app] => (*app, None),
        [app, kind] => (*app, Some(*kind)),
        _ => return Err("usage: usm_cli art <appId> [cover|header|hero]".to_string()),
    };
    let app_id = parse_positive_i32(app, "app id")?;
    let kind = match kind_arg {
        None => "cover".to_string(),
        Some(raw) => {
            let normalized = raw.trim().to_ascii_lowercase();
            match normalized.as_str() {
                "cover" | "header" | "hero" => normalized,
                _ => {
                    return Err(format!(
                        "unknown art kind: {raw} (expected cover, header or hero)"
                    ));
                }
            }
        }
    };
    Ok(CliCommand::Art { app_id, kind })
}

fn parse_no_args(command: &str, tail: &[&str], value: CliCommand) -> Result<CliCommand, String> {
    if let Some(extra) = tail.first() {
        return Err(format!("{command} takes no arguments: {extra}"));
    }
    Ok(value)
}

fn parse_unlocker_config(tail: &[&str]) -> Result<CliCommand, String> {
    let mut min_sec: Option<i32> = None;
    let mut max_sec: Option<i32> = None;
    let mut idle = true;
    let mut skip_hidden = false;
    let mut queue: Vec<i32> = Vec::new();
    let mut index = 0;
    while index < tail.len() {
        match tail[index] {
            "--min" => {
                let Some(value) = tail.get(index + 1) else {
                    return Err("--min requires a value".to_string());
                };
                let parsed = value
                    .parse::<i32>()
                    .map_err(|_| format!("invalid min seconds: {value}"))?;
                min_sec = Some(parsed);
                index += 2;
            }
            "--max" => {
                let Some(value) = tail.get(index + 1) else {
                    return Err("--max requires a value".to_string());
                };
                let parsed = value
                    .parse::<i32>()
                    .map_err(|_| format!("invalid max seconds: {value}"))?;
                max_sec = Some(parsed);
                index += 2;
            }
            "--no-idle" => {
                idle = false;
                index += 1;
            }
            "--skip-hidden" => {
                skip_hidden = true;
                index += 1;
            }
            "--queue" => {
                index += 1;
            }
            arg if arg.starts_with("--") => {
                return Err(format!("unknown argument for unlocker-config: {arg}"));
            }
            app => {
                queue.push(parse_positive_i32(app, "app id")?);
                index += 1;
            }
        }
    }
    let Some(min_sec) = min_sec else {
        return Err("unlocker-config requires --min <n>".to_string());
    };
    let Some(max_sec) = max_sec else {
        return Err("unlocker-config requires --max <n>".to_string());
    };
    Ok(CliCommand::UnlockerConfig {
        min_sec,
        max_sec,
        idle,
        skip_hidden,
        queue,
    })
}

fn parse_unlocker_start(tail: &[&str]) -> Result<CliCommand, String> {
    let mut seconds: u64 = 0;
    let mut index = 0;
    while index < tail.len() {
        match tail[index] {
            "--seconds" => {
                let Some(value) = tail.get(index + 1) else {
                    return Err("--seconds requires a value".to_string());
                };
                seconds = value
                    .parse::<u64>()
                    .map_err(|_| format!("invalid seconds: {value}"))?;
                index += 2;
            }
            other => return Err(format!("unknown argument for unlocker-start: {other}")),
        }
    }
    Ok(CliCommand::UnlockerStart { seconds })
}

fn parse_login(tail: &[&str]) -> Result<CliCommand, String> {
    let Some((mode, options)) = tail.split_first() else {
        return Err("usage: usm_cli login <qr|local>".to_string());
    };
    match *mode {
        "qr" => {
            if let Some(extra) = options.first() {
                return Err(format!("login qr takes no arguments: {extra}"));
            }
            Ok(CliCommand::LoginQr)
        }
        "local" => {
            let mut steam_id: Option<String> = None;
            let mut index = 0;
            while index < options.len() {
                match options[index] {
                    "--steam-id" => {
                        let Some(value) = options.get(index + 1) else {
                            return Err("--steam-id requires a value".to_string());
                        };
                        if value.trim().is_empty() {
                            return Err("--steam-id requires a non-empty value".to_string());
                        }
                        steam_id = Some((*value).to_string());
                        index += 2;
                    }
                    other => return Err(format!("unknown argument for login local: {other}")),
                }
            }
            Ok(CliCommand::LoginLocal { steam_id })
        }
        other => Err(format!("unknown login mode: {other}")),
    }
}

fn parse_persona(tail: &[&str]) -> Result<CliCommand, String> {
    let Some((state, options)) = tail.split_first() else {
        return Err("usage: usm_cli persona <state> [--custom <text>]".to_string());
    };
    if state.trim().is_empty() || state.starts_with("--") {
        return Err("persona requires a non-empty state".to_string());
    }
    let mut custom: Option<String> = None;
    let mut index = 0;
    while index < options.len() {
        match options[index] {
            "--custom" => {
                let Some(value) = options.get(index + 1) else {
                    return Err("--custom requires a value".to_string());
                };
                if value.trim().is_empty() {
                    return Err("--custom requires a non-empty value".to_string());
                }
                custom = Some((*value).to_string());
                index += 2;
            }
            other => return Err(format!("unknown argument for persona: {other}")),
        }
    }
    Ok(CliCommand::Persona {
        state: (*state).to_string(),
        custom,
    })
}

fn validate_persona_state(state: &str) -> Result<String, String> {
    let trimmed = state.trim();
    if trimmed.is_empty() {
        return Err("trạng thái persona không được để trống.".to_string());
    }
    PERSONA_STATES
        .iter()
        .find(|candidate| candidate.eq_ignore_ascii_case(trimmed))
        .map(|candidate| (*candidate).to_string())
        .ok_or_else(|| {
            format!(
                "trạng thái persona không hợp lệ: {state}. Giá trị hợp lệ: {}",
                PERSONA_STATES.join(", ")
            )
        })
}

/// Renders `url` as a terminal QR code (light modules on a dark terminal).
fn render_qr(url: &str) -> Option<String> {
    use qrcode::render::unicode::Dense1x2;

    let code = qrcode::QrCode::new(url.as_bytes()).ok()?;
    Some(
        code.render::<Dense1x2>()
            .dark_color(Dense1x2::Light)
            .light_color(Dense1x2::Dark)
            .build(),
    )
}

fn print_qr(url: &str) {
    match render_qr(url) {
        Some(rendered) => println!("{rendered}"),
        None => eprintln!("error: không thể tạo mã QR cho URL."),
    }
}

fn print_json<T: Serialize>(value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|err| format!("không thể mã hóa JSON: {err}"))?;
    println!("{text}");
    Ok(())
}

async fn run(data_dir: PathBuf, command: CliCommand) -> Result<ExitCode, String> {
    let vault =
        SecretVault::open(&data_dir).map_err(|err| format!("không thể mở secret vault: {err}"))?;
    let storage = Arc::new(
        Storage::new(data_dir, Arc::new(vault))
            .map_err(|err| format!("không thể khởi tạo storage: {err}"))?,
    );
    let http = HttpClient::new();
    let local_steam = Arc::new(LocalSteam::new(http.clone()));

    match command {
        CliCommand::Accounts => run_accounts(&storage, &local_steam),
        CliCommand::FreeGames { refresh } => run_free_games(&storage, http, refresh).await,
        other => {
            let engine = SteamEngine::new(storage.clone(), local_steam);
            let result = run_with_engine(&engine, &storage, &http, other).await;
            engine.shutdown().await;
            result
        }
    }
}

async fn run_free_games(
    storage: &Storage,
    http: HttpClient,
    refresh: bool,
) -> Result<ExitCode, String> {
    let language = storage.get_preferences().language;
    let service = FreeGamesService::new(http);
    let catalog = service.get_free_events(&language, refresh).await;
    print_json(&catalog)?;
    Ok(ExitCode::SUCCESS)
}

async fn auto_resume(engine: &Arc<SteamEngine>) -> Result<(), String> {
    engine
        .initialize_and_auto_resume()
        .await
        .map(|_| ())
        .map_err(|err| err.to_string())
}

fn run_accounts(storage: &Storage, local_steam: &LocalSteam) -> Result<ExitCode, String> {
    let payload = json!({
        "activeAccountKey": storage.active_account_key(),
        "savedAccounts": storage.saved_account_profiles(),
        "isSteamInstalled": local_steam.is_steam_installed(),
        "isSteamRunning": local_steam.is_steam_running(),
    });
    print_json(&payload)?;
    Ok(ExitCode::SUCCESS)
}

async fn run_with_engine(
    engine: &Arc<SteamEngine>,
    storage: &Arc<Storage>,
    http: &HttpClient,
    command: CliCommand,
) -> Result<ExitCode, String> {
    match command {
        CliCommand::Accounts => Err("internal error: accounts does not use the engine".to_string()),
        CliCommand::Status => run_status(engine).await,
        CliCommand::LoginQr => run_login_qr(engine).await,
        CliCommand::LoginLocal { steam_id } => {
            let account = engine
                .select_local_account(steam_id.as_deref())
                .await
                .map_err(|err| err.to_string())?;
            print_json(&account)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::Switch { key } => {
            let account = engine
                .switch_account(&key)
                .await
                .map_err(|err| err.to_string())?;
            print_json(&account)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::Logout { key } => {
            let active = engine
                .logout_account(key.as_deref())
                .await
                .map_err(|err| err.to_string())?;
            print_json(&json!({ "activeAccount": active }))?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::Persona { state, custom } => {
            let state = validate_persona_state(&state)?;
            auto_resume(engine).await?;
            let account = engine
                .update_presence(&state, custom.as_deref())
                .map_err(|err| err.to_string())?;
            print_json(&account)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::Library { refresh } => {
            auto_resume(engine).await?;
            let games = engine
                .get_games_library(refresh)
                .await
                .map_err(|err| err.to_string())?;
            print_json(&games)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::Sam { app_id } => {
            auto_resume(engine).await?;
            let data = engine
                .get_sam_data(app_id)
                .await
                .map_err(|err| err.to_string())?;
            print_json(&data)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::SamUnlock {
            app_id,
            achievement_ids,
        } => {
            auto_resume(engine).await?;
            let data = engine
                .update_sam_achievements(app_id, &achievement_ids, &[])
                .await
                .map_err(|err| err.to_string())?;
            print_json(&data)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::SamLock {
            app_id,
            achievement_ids,
        } => {
            auto_resume(engine).await?;
            let data = engine
                .update_sam_achievements(app_id, &[], &achievement_ids)
                .await
                .map_err(|err| err.to_string())?;
            print_json(&data)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::SamStat {
            app_id,
            stat_id,
            value,
        } => {
            auto_resume(engine).await?;
            let updates = vec![(stat_id, value)];
            let data = engine
                .update_sam_stats(app_id, &updates)
                .await
                .map_err(|err| err.to_string())?;
            print_json(&data)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::Idle { app_ids } => {
            auto_resume(engine).await?;
            let status = engine
                .set_idling_apps(&app_ids)
                .await
                .map_err(|err| err.to_string())?;
            print_json(&status)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::IdleHold { seconds, app_ids } => {
            auto_resume(engine).await?;
            let initial = engine
                .set_idling_apps(&app_ids)
                .await
                .map_err(|err| err.to_string())?;
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            let final_status = engine.get_idling_status();
            engine
                .stop_all_idling()
                .await
                .map_err(|err| err.to_string())?;
            print_json(&json!({ "initial": initial, "final": final_status }))?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::IdleStatus => {
            auto_resume(engine).await?;
            let status = engine.get_idling_status();
            print_json(&status)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::IdleStop => {
            auto_resume(engine).await?;
            let status = engine
                .stop_all_idling()
                .await
                .map_err(|err| err.to_string())?;
            print_json(&status)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::FreeGames { .. } => {
            Err("internal error: free-games does not use the engine".to_string())
        }
        CliCommand::Claim {
            app_id,
            parent_app_id,
        } => {
            auto_resume(engine).await?;
            let (granted, message) = engine
                .claim_free_license(app_id, parent_app_id)
                .await
                .map_err(|err| err.to_string())?;
            print_json(&json!({ "granted": granted, "message": message }))?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::Art { app_id, kind } => {
            let payload = match engine.artwork().resolve(app_id, &kind).await {
                Some(ArtResolved::LocalFile(path)) => json!({ "localFile": path }),
                Some(ArtResolved::Url(url)) => json!({ "url": url }),
                None => serde_json::Value::Null,
            };
            print_json(&payload)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::DiscordStatus => {
            let service = DiscordRpcService::new(
                http.clone(),
                storage.clone(),
                engine.clone(),
                engine.artwork(),
            );
            service.trigger_sync();
            tokio::time::sleep(Duration::from_millis(600)).await;
            let status = service.get_status();
            service.shutdown().await;
            print_json(&status)?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::UnlockerStatus => {
            let service = TimedUnlocker::new(engine.clone(), storage.clone());
            let state = service.get_state();
            print_json(&state)?;
            service.shutdown().await;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::UnlockerConfig {
            min_sec,
            max_sec,
            idle,
            skip_hidden,
            queue,
        } => {
            let queue = queue
                .into_iter()
                .map(|app_id| QueuedGameRef {
                    app_id,
                    name: engine.get_known_game_name(app_id),
                })
                .collect();
            let service = TimedUnlocker::new(engine.clone(), storage.clone());
            let state = service
                .update_config(queue, min_sec, max_sec, idle, skip_hidden)
                .map_err(|err| err.to_string())?;
            print_json(&state)?;
            service.shutdown().await;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::UnlockerStart { seconds } => {
            auto_resume(engine).await?;
            let service = TimedUnlocker::new(engine.clone(), storage.clone());
            let initial = service.start().map_err(|err| err.to_string())?;
            if seconds > 0 {
                tokio::time::sleep(Duration::from_secs(seconds)).await;
            }
            let final_state = service.stop().await;
            service.shutdown().await;
            print_json(&json!({ "initial": initial, "final": final_state }))?;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::UnlockerStop => {
            let service = TimedUnlocker::new(engine.clone(), storage.clone());
            let state = service.stop().await;
            print_json(&state)?;
            service.shutdown().await;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::FarmerStatus => {
            let farmer = CardFarmer::new(engine.clone(), storage.clone(), http.clone());
            let state = farmer.get_state();
            print_json(&state)?;
            farmer.shutdown().await;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::FarmerScan => {
            let farmer = CardFarmer::new(engine.clone(), storage.clone(), http.clone());
            let state = farmer.scan_badge_drops().await;
            print_json(&state)?;
            farmer.shutdown().await;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::FarmerStart => {
            auto_resume(engine).await?;
            let farmer = CardFarmer::new(engine.clone(), storage.clone(), http.clone());
            let state = match farmer.start().await {
                Ok(state) => state,
                Err(err) => {
                    farmer.shutdown().await;
                    return Err(err.to_string());
                }
            };
            print_json(&state)?;
            farmer.stop().await;
            farmer.shutdown().await;
            Ok(ExitCode::SUCCESS)
        }
        CliCommand::FarmerStop => {
            let farmer = CardFarmer::new(engine.clone(), storage.clone(), http.clone());
            let state = farmer.stop().await;
            print_json(&state)?;
            farmer.shutdown().await;
            Ok(ExitCode::SUCCESS)
        }
    }
}

async fn run_status(engine: &Arc<SteamEngine>) -> Result<ExitCode, String> {
    let resume_result = engine.initialize_and_auto_resume().await;
    let mut payload = json!({
        "activeAccount": engine.active_account(),
        "isCmLoggedOn": engine.is_cm_logged_on(),
        "savedAccounts": engine.saved_accounts(),
        "steamInstalled": engine.is_steam_installed(),
        "steamRunning": engine.is_steam_running(),
    });
    if let Err(err) = &resume_result {
        payload["resumeError"] = json!(err.to_string());
    }
    print_json(&payload)?;
    Ok(if resume_result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

async fn run_login_qr(engine: &Arc<SteamEngine>) -> Result<ExitCode, String> {
    let start = engine
        .start_qr_login()
        .await
        .map_err(|err| err.to_string())?;
    println!("QR URL: {}", start.challenge_url);
    print_qr(&start.challenge_url);
    let mut last_url = start.challenge_url;
    let started = tokio::time::Instant::now();

    loop {
        match engine.qr_status(&start.session_id) {
            QrLoginState::Waiting { challenge_url } | QrLoginState::Scanned { challenge_url } => {
                if challenge_url != last_url {
                    println!("QR URL: {challenge_url}");
                    print_qr(&challenge_url);
                    last_url = challenge_url;
                }
            }
            QrLoginState::Approved { account } => {
                print_json(&account)?;
                return Ok(ExitCode::SUCCESS);
            }
            state @ (QrLoginState::Expired { .. } | QrLoginState::Error { .. }) => {
                let text = serde_json::to_string_pretty(&state)
                    .map_err(|err| format!("không thể mã hóa JSON: {err}"))?;
                eprintln!("{text}");
                return Ok(ExitCode::from(1));
            }
        }

        if started.elapsed() >= QR_TIMEOUT {
            engine.cancel_qr_login(&start.session_id);
            eprintln!("error: hết thời gian chờ xác nhận QR (180s).");
            return Ok(ExitCode::from(1));
        }
        tokio::time::sleep(QR_POLL_INTERVAL).await;
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (data_dir, command) = match parse_cli_args(&args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::from(2);
        }
    };
    let data_dir = data_dir.unwrap_or_else(default_data_dir);

    match run(data_dir, command).await {
        Ok(code) => code,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Result<(Option<PathBuf>, CliCommand), String> {
        parse_cli_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn parses_all_cli_commands() {
        let p = |v: &[&str]| parse_cli_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(p(&["login", "qr"]).unwrap(), (None, CliCommand::LoginQr));
        assert_eq!(
            p(&[
                "--data-dir",
                "/tmp/d",
                "login",
                "local",
                "--steam-id",
                "765"
            ])
            .unwrap(),
            (
                Some(PathBuf::from("/tmp/d")),
                CliCommand::LoginLocal {
                    steam_id: Some("765".into())
                }
            )
        );
        assert_eq!(p(&["accounts"]).unwrap(), (None, CliCommand::Accounts));
        assert_eq!(p(&["status"]).unwrap(), (None, CliCommand::Status));
        assert_eq!(
            p(&["switch", "local:1"]).unwrap(),
            (
                None,
                CliCommand::Switch {
                    key: "local:1".into()
                }
            )
        );
        assert_eq!(
            p(&["logout"]).unwrap(),
            (None, CliCommand::Logout { key: None })
        );
        assert_eq!(
            p(&["persona", "Away", "--custom", "Đang treo game"]).unwrap(),
            (
                None,
                CliCommand::Persona {
                    state: "Away".into(),
                    custom: Some("Đang treo game".into())
                }
            )
        );
        assert!(p(&[]).is_err());
        assert!(p(&["login"]).is_err());
        assert!(p(&["--data-dir"]).is_err());
    }

    #[test]
    fn data_dir_can_follow_command_and_last_wins() {
        assert_eq!(
            p(&["accounts", "--data-dir", "/tmp/a"]).unwrap(),
            (Some(PathBuf::from("/tmp/a")), CliCommand::Accounts)
        );
        assert_eq!(
            p(&["--data-dir", "/tmp/a", "status", "--data-dir", "/tmp/b"]).unwrap(),
            (Some(PathBuf::from("/tmp/b")), CliCommand::Status)
        );
        assert!(p(&["status", "--data-dir"]).is_err());
        assert!(p(&["--data-dir", "", "status"]).is_err());
    }

    #[test]
    fn parses_optional_arguments() {
        assert_eq!(
            p(&["login", "local"]).unwrap(),
            (None, CliCommand::LoginLocal { steam_id: None })
        );
        assert_eq!(
            p(&["logout", "local:1"]).unwrap(),
            (
                None,
                CliCommand::Logout {
                    key: Some("local:1".into())
                }
            )
        );
        assert_eq!(
            p(&["persona", "Busy"]).unwrap(),
            (
                None,
                CliCommand::Persona {
                    state: "Busy".into(),
                    custom: None
                }
            )
        );
    }

    #[test]
    fn rejects_malformed_arguments() {
        assert!(p(&["nope"]).is_err());
        assert!(p(&["login", "nope"]).is_err());
        assert!(p(&["login", "qr", "extra"]).is_err());
        assert!(p(&["login", "local", "--steam-id"]).is_err());
        assert!(p(&["login", "local", "--unknown"]).is_err());
        assert!(p(&["accounts", "extra"]).is_err());
        assert!(p(&["status", "extra"]).is_err());
        assert!(p(&["switch"]).is_err());
        assert!(p(&["switch", "a", "b"]).is_err());
        assert!(p(&["logout", "a", "b"]).is_err());
        assert!(p(&["persona"]).is_err());
        assert!(p(&["persona", "Away", "--custom"]).is_err());
        assert!(p(&["persona", "Away", "--unknown"]).is_err());
        assert!(p(&["persona", "--custom", "x"]).is_err());
    }

    #[test]
    fn validates_persona_state_at_runtime() {
        for state in PERSONA_STATES {
            assert_eq!(validate_persona_state(state).unwrap(), state);
            assert_eq!(
                validate_persona_state(&state.to_lowercase()).unwrap(),
                state
            );
        }
        assert_eq!(validate_persona_state(" away ").unwrap(), "Away");
        assert!(validate_persona_state("").is_err());
        assert!(validate_persona_state("sleeping").is_err());
    }

    #[test]
    fn renders_qr_for_challenge_url() {
        let rendered = render_qr("https://s.team/q/1/abc").unwrap();
        assert!(!rendered.is_empty());
        assert!(rendered.contains('\u{2588}') || rendered.contains(' '));
    }

    #[test]
    fn parses_phase3_commands_and_flags() {
        assert_eq!(
            p(&["library"]).unwrap(),
            (None, CliCommand::Library { refresh: false })
        );
        assert_eq!(
            p(&["library", "--refresh"]).unwrap(),
            (None, CliCommand::Library { refresh: true })
        );
        assert_eq!(
            p(&["--data-dir", "/tmp/d", "library", "--refresh"]).unwrap(),
            (
                Some(PathBuf::from("/tmp/d")),
                CliCommand::Library { refresh: true }
            )
        );
        assert_eq!(
            p(&["library", "--data-dir", "/tmp/d", "--refresh"]).unwrap(),
            (
                Some(PathBuf::from("/tmp/d")),
                CliCommand::Library { refresh: true }
            )
        );
        assert_eq!(
            p(&["sam", "730"]).unwrap(),
            (None, CliCommand::Sam { app_id: 730 })
        );
        assert_eq!(
            p(&["sam-unlock", "730", "ACH_A", "ACH_B"]).unwrap(),
            (
                None,
                CliCommand::SamUnlock {
                    app_id: 730,
                    achievement_ids: vec!["ACH_A".into(), "ACH_B".into()]
                }
            )
        );
        assert_eq!(
            p(&["sam-lock", "730", "ACH_A"]).unwrap(),
            (
                None,
                CliCommand::SamLock {
                    app_id: 730,
                    achievement_ids: vec!["ACH_A".into()]
                }
            )
        );
        assert_eq!(
            p(&["sam-stat", "730", "StatId", "12.5"]).unwrap(),
            (
                None,
                CliCommand::SamStat {
                    app_id: 730,
                    stat_id: "StatId".into(),
                    value: 12.5
                }
            )
        );
        assert_eq!(
            p(&["idle", "10", "20"]).unwrap(),
            (
                None,
                CliCommand::Idle {
                    app_ids: vec![10, 20]
                }
            )
        );
        assert_eq!(
            p(&["idle-hold", "8", "10"]).unwrap(),
            (
                None,
                CliCommand::IdleHold {
                    seconds: 8,
                    app_ids: vec![10]
                }
            )
        );
        assert_eq!(p(&["idle-status"]).unwrap(), (None, CliCommand::IdleStatus));
        assert_eq!(p(&["idle-stop"]).unwrap(), (None, CliCommand::IdleStop));
        assert_eq!(
            p(&["free-games"]).unwrap(),
            (None, CliCommand::FreeGames { refresh: false })
        );
        assert_eq!(
            p(&["free-games", "--refresh"]).unwrap(),
            (None, CliCommand::FreeGames { refresh: true })
        );
        assert_eq!(
            p(&["claim", "123"]).unwrap(),
            (
                None,
                CliCommand::Claim {
                    app_id: 123,
                    parent_app_id: None
                }
            )
        );
        assert_eq!(
            p(&["claim", "123", "--parent", "456"]).unwrap(),
            (
                None,
                CliCommand::Claim {
                    app_id: 123,
                    parent_app_id: Some(456)
                }
            )
        );
        assert_eq!(
            p(&["art", "730"]).unwrap(),
            (
                None,
                CliCommand::Art {
                    app_id: 730,
                    kind: "cover".into()
                }
            )
        );
        assert_eq!(
            p(&["art", "730", "header"]).unwrap(),
            (
                None,
                CliCommand::Art {
                    app_id: 730,
                    kind: "header".into()
                }
            )
        );
        assert_eq!(
            p(&["art", "730", "HERO"]).unwrap(),
            (
                None,
                CliCommand::Art {
                    app_id: 730,
                    kind: "hero".into()
                }
            )
        );
    }

    #[test]
    fn rejects_malformed_phase3_arguments() {
        assert!(p(&["library", "--unknown"]).is_err());
        assert!(p(&["library", "extra"]).is_err());
        assert!(p(&["library", "0"]).is_err());
        assert!(p(&["sam"]).is_err());
        assert!(p(&["sam", "0"]).is_err());
        assert!(p(&["sam", "-5"]).is_err());
        assert!(p(&["sam", "abc"]).is_err());
        assert!(p(&["sam", "730", "extra"]).is_err());
        assert!(p(&["sam-unlock", "730"]).is_err());
        assert!(p(&["sam-unlock", "0", "ACH"]).is_err());
        assert!(p(&["sam-unlock", "730", "--flag"]).is_err());
        assert!(p(&["sam-unlock", "730", ""]).is_err());
        assert!(p(&["sam-lock", "730"]).is_err());
        assert!(p(&["sam-lock", "730", "--flag"]).is_err());
        assert!(p(&["sam-stat", "730", "stat"]).is_err());
        assert!(p(&["sam-stat", "730", "stat", "notnum"]).is_err());
        assert!(p(&["sam-stat", "730", "stat", "NaN"]).is_err());
        assert!(p(&["sam-stat", "730", "stat", "inf"]).is_err());
        assert!(p(&["sam-stat", "0", "stat", "1"]).is_err());
        assert!(p(&["sam-stat", "730", "", "1"]).is_err());
        assert!(p(&["idle"]).is_err());
        assert!(p(&["idle", "0"]).is_err());
        assert!(p(&["idle", "730", "-1"]).is_err());
        assert!(p(&["idle", "730", "x"]).is_err());
        assert!(p(&["idle-hold"]).is_err());
        assert!(p(&["idle-hold", "8"]).is_err());
        assert!(p(&["idle-hold", "0", "730"]).is_err());
        assert!(p(&["idle-hold", "-1", "730"]).is_err());
        assert!(p(&["idle-hold", "8", "0"]).is_err());
        assert!(p(&["idle-status", "extra"]).is_err());
        assert!(p(&["idle-stop", "extra"]).is_err());
        assert!(p(&["free-games", "--unknown"]).is_err());
        assert!(p(&["free-games", "extra"]).is_err());
        assert!(p(&["claim"]).is_err());
        assert!(p(&["claim", "0"]).is_err());
        assert!(p(&["claim", "-1"]).is_err());
        assert!(p(&["claim", "123", "--parent"]).is_err());
        assert!(p(&["claim", "123", "--parent", "0"]).is_err());
        assert!(p(&["claim", "123", "--parent", "abc"]).is_err());
        assert!(p(&["claim", "123", "--unknown"]).is_err());
        assert!(p(&["claim", "123", "extra"]).is_err());
        assert!(p(&["art"]).is_err());
        assert!(p(&["art", "730", "cover", "extra"]).is_err());
        assert!(p(&["art", "0"]).is_err());
        assert!(p(&["art", "730", "banner"]).is_err());
        assert!(p(&["art", "730", "unknown"]).is_err());
        assert!(p(&["art", "730", ""]).is_err());
    }

    #[test]
    fn parses_phase4_commands_and_flags() {
        assert_eq!(
            p(&["discord-status"]).unwrap(),
            (None, CliCommand::DiscordStatus)
        );
        assert_eq!(
            p(&["unlocker-status"]).unwrap(),
            (None, CliCommand::UnlockerStatus)
        );
        assert_eq!(
            p(&["unlocker-stop"]).unwrap(),
            (None, CliCommand::UnlockerStop)
        );
        assert_eq!(
            p(&["farmer-status"]).unwrap(),
            (None, CliCommand::FarmerStatus)
        );
        assert_eq!(p(&["farmer-scan"]).unwrap(), (None, CliCommand::FarmerScan));
        assert_eq!(
            p(&["farmer-start"]).unwrap(),
            (None, CliCommand::FarmerStart)
        );
        assert_eq!(p(&["farmer-stop"]).unwrap(), (None, CliCommand::FarmerStop));
        assert_eq!(
            p(&["unlocker-start"]).unwrap(),
            (None, CliCommand::UnlockerStart { seconds: 0 })
        );
        assert_eq!(
            p(&["unlocker-start", "--seconds", "15"]).unwrap(),
            (None, CliCommand::UnlockerStart { seconds: 15 })
        );
        assert_eq!(
            p(&["unlocker-start", "--seconds", "0"]).unwrap(),
            (None, CliCommand::UnlockerStart { seconds: 0 })
        );
        assert_eq!(
            p(&[
                "unlocker-config",
                "--min",
                "10",
                "--max",
                "20",
                "--queue",
                "730",
                "2406770"
            ])
            .unwrap(),
            (
                None,
                CliCommand::UnlockerConfig {
                    min_sec: 10,
                    max_sec: 20,
                    idle: true,
                    skip_hidden: false,
                    queue: vec![730, 2406770]
                }
            )
        );
        assert_eq!(
            p(&["unlocker-config", "--min", "10", "--max", "20", "730"]).unwrap(),
            (
                None,
                CliCommand::UnlockerConfig {
                    min_sec: 10,
                    max_sec: 20,
                    idle: true,
                    skip_hidden: false,
                    queue: vec![730]
                }
            )
        );
        assert_eq!(
            p(&[
                "unlocker-config",
                "--min",
                "0",
                "--max",
                "-5",
                "--no-idle",
                "--skip-hidden",
                "730"
            ])
            .unwrap(),
            (
                None,
                CliCommand::UnlockerConfig {
                    min_sec: 0,
                    max_sec: -5,
                    idle: false,
                    skip_hidden: true,
                    queue: vec![730]
                }
            )
        );
        assert_eq!(
            p(&["unlocker-config", "--min", "10", "--max", "20"]).unwrap(),
            (
                None,
                CliCommand::UnlockerConfig {
                    min_sec: 10,
                    max_sec: 20,
                    idle: true,
                    skip_hidden: false,
                    queue: vec![]
                }
            )
        );
        assert_eq!(
            p(&[
                "--data-dir",
                "/tmp/d",
                "unlocker-config",
                "--min",
                "5",
                "--max",
                "8",
                "--queue",
                "10"
            ])
            .unwrap(),
            (
                Some(PathBuf::from("/tmp/d")),
                CliCommand::UnlockerConfig {
                    min_sec: 5,
                    max_sec: 8,
                    idle: true,
                    skip_hidden: false,
                    queue: vec![10]
                }
            )
        );
        assert_eq!(
            p(&["discord-status", "--data-dir", "/tmp/d"]).unwrap(),
            (Some(PathBuf::from("/tmp/d")), CliCommand::DiscordStatus)
        );
        assert_eq!(
            p(&["farmer-start", "--data-dir", "/tmp/d"]).unwrap(),
            (Some(PathBuf::from("/tmp/d")), CliCommand::FarmerStart)
        );
    }

    #[test]
    fn rejects_malformed_phase4_arguments() {
        for command in [
            "discord-status",
            "unlocker-status",
            "unlocker-stop",
            "farmer-status",
            "farmer-scan",
            "farmer-start",
            "farmer-stop",
        ] {
            assert!(
                p(&[command, "extra"]).is_err(),
                "{command} should reject extra"
            );
        }
        assert!(p(&["unlocker-config"]).is_err());
        assert!(p(&["unlocker-config", "--min", "10"]).is_err());
        assert!(p(&["unlocker-config", "--max", "20"]).is_err());
        assert!(p(&["unlocker-config", "--min"]).is_err());
        assert!(p(&["unlocker-config", "--max"]).is_err());
        assert!(p(&["unlocker-config", "--min", "abc", "--max", "20"]).is_err());
        assert!(p(&["unlocker-config", "--min", "10", "--max", "x"]).is_err());
        assert!(p(&["unlocker-config", "--min", "10", "--max"]).is_err());
        assert!(p(&["unlocker-config", "--min", "--max", "20"]).is_err());
        assert!(p(&["unlocker-config", "--min", "10", "--max", "20", "--unknown"]).is_err());
        assert!(p(&["unlocker-config", "--min", "10", "--max", "20", "--idle"]).is_err());
        assert!(p(&[
            "unlocker-config",
            "--min",
            "10",
            "--max",
            "20",
            "--queue",
            "0"
        ])
        .is_err());
        assert!(p(&["unlocker-config", "--min", "10", "--max", "20", "-1"]).is_err());
        assert!(p(&["unlocker-config", "--min", "10", "--max", "20", "abc"]).is_err());
        assert!(p(&["unlocker-config", "--min", "10", "--max", "20", ""]).is_err());
        assert!(p(&["unlocker-start", "--seconds"]).is_err());
        assert!(p(&["unlocker-start", "--seconds", "abc"]).is_err());
        assert!(p(&["unlocker-start", "--seconds", "-1"]).is_err());
        assert!(p(&["unlocker-start", "--seconds", "1.5"]).is_err());
        assert!(p(&["unlocker-start", "5"]).is_err());
        assert!(p(&["unlocker-start", "--unknown"]).is_err());
    }
}
