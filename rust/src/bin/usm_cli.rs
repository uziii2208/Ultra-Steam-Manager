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
use ultra_steam_manager::secrets::SecretVault;
use ultra_steam_manager::services::http::HttpClient;
use ultra_steam_manager::services::local_steam::LocalSteam;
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
  persona <Online|Busy|Away|Snooze|LookingToTrade|LookingToPlay|Invisible> [--custom <text>]";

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
        other => return Err(format!("unknown command: {other}\n{USAGE}")),
    };

    Ok((data_dir, command))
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
    let local_steam = Arc::new(LocalSteam::new(HttpClient::new()));

    match command {
        CliCommand::Accounts => run_accounts(&storage, &local_steam),
        other => {
            let engine = SteamEngine::new(storage, local_steam);
            let result = run_with_engine(&engine, other).await;
            engine.shutdown().await;
            result
        }
    }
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
            engine
                .initialize_and_auto_resume()
                .await
                .map_err(|err| err.to_string())?;
            let account = engine
                .update_presence(&state, custom.as_deref())
                .map_err(|err| err.to_string())?;
            print_json(&account)?;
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
}
