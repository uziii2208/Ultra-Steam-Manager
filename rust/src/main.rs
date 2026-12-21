//! Native egui/eframe entrypoint for Ultra Steam Manager.
//!
//! CLI flags:
//! - `--version` — print `ultra-steam-manager <version>` and exit.
//! - `--help` — print usage and exit.
//! - `--mem-report` — print process `VmRSS`/`VmHWM` as JSON and exit (no GUI).
//! - `--data-dir <path>` — override the Core/UI data directory.
//! - `--verbose` — print startup diagnostics to stderr (never writes files or logs secrets).

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;

use ultra_steam_manager::app::{format_mem_report, read_mem_stats, CoreConfig, CoreHandle};
use ultra_steam_manager::storage::default_data_dir;
use ultra_steam_manager::ui::app::UltraApp;
use ultra_steam_manager::ui::shell::{DEFAULT_WINDOW_SIZE, MIN_WINDOW_SIZE};
use ultra_steam_manager::APP_VERSION;

const BIN_NAME: &str = "ultra-steam-manager";
const APP_TITLE: &str = "Ultra Steam Manager";
const APP_ID: &str = "ultra-steam-manager";

const USAGE: &str = "usage: ultra-steam-manager [OPTIONS]
options:
  --version          Print version and exit
  --help             Print this help and exit
  --mem-report       Print process VmRSS/VmHWM as JSON and exit
  --data-dir <path>  Use <path> for preferences, sessions, cache and vault
                     (default: $USM_DATA_DIR, $XDG_DATA_HOME/ultra-steam-manager,
                     ~/.local/share/ultra-steam-manager)
  --verbose          Print startup diagnostics to stderr (never logs secrets)";

/// Options for launching the GUI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRunOptions {
    pub data_dir: Option<PathBuf>,
    pub verbose: bool,
}

/// Parsed CLI action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppCli {
    Version,
    MemReport,
    Run(AppRunOptions),
    Help,
}

/// Parse arguments (excluding argv[0]).
///
/// `--data-dir` is a global option and may appear anywhere; when repeated the
/// last occurrence wins, matching `usm_cli`. Both `--data-dir <path>` and
/// `--data-dir=<path>` are accepted. Unknown flags or positional arguments
/// return `Err` (the caller exits with code 2).
pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<AppCli, String> {
    let args: Vec<String> = args.into_iter().collect();
    let mut data_dir: Option<PathBuf> = None;
    let mut verbose = false;
    let mut version = false;
    let mut help = false;
    let mut mem_report = false;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--version" => {
                version = true;
                index += 1;
            }
            "--help" => {
                help = true;
                index += 1;
            }
            "--mem-report" => {
                mem_report = true;
                index += 1;
            }
            "--verbose" => {
                verbose = true;
                index += 1;
            }
            "--data-dir" => {
                let Some(value) = args.get(index + 1) else {
                    return Err("--data-dir requires a value".to_string());
                };
                if value.trim().is_empty() {
                    return Err("--data-dir requires a non-empty value".to_string());
                }
                data_dir = Some(PathBuf::from(value));
                index += 2;
            }
            _ => {
                if let Some(value) = arg.strip_prefix("--data-dir=") {
                    if value.trim().is_empty() {
                        return Err("--data-dir requires a non-empty value".to_string());
                    }
                    data_dir = Some(PathBuf::from(value));
                    index += 1;
                } else if arg.starts_with('-') {
                    return Err(format!("unknown flag: {arg}"));
                } else {
                    return Err(format!("unexpected argument: {arg}"));
                }
            }
        }
    }

    if help {
        return Ok(AppCli::Help);
    }
    if version {
        return Ok(AppCli::Version);
    }
    if mem_report {
        return Ok(AppCli::MemReport);
    }
    Ok(AppCli::Run(AppRunOptions { data_dir, verbose }))
}

/// Decode an image into raw RGBA pixels. Returns `None` on any decode error
/// instead of panicking.
fn decode_icon(image_bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let decoded = image::load_from_memory(image_bytes).ok()?;
    let rgba = decoded.to_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if rgba.as_raw().len() != expected {
        return None;
    }
    Some((rgba.into_raw(), width, height))
}

/// Build eframe native options: frameless window with app id, title, default
/// and minimum sizes, and an optional RGBA icon.
pub fn build_native_options(
    icon_rgba: Option<(Vec<u8>, u32, u32)>,
    start_minimized: bool,
) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_decorations(false)
        .with_inner_size(egui::vec2(DEFAULT_WINDOW_SIZE[0], DEFAULT_WINDOW_SIZE[1]))
        .with_min_inner_size(egui::vec2(MIN_WINDOW_SIZE[0], MIN_WINDOW_SIZE[1]))
        .with_app_id(APP_ID)
        .with_title(APP_TITLE);
    if let Some((rgba, width, height)) = icon_rgba {
        viewport = viewport.with_icon(egui::IconData {
            rgba,
            width,
            height,
        });
    }
    if start_minimized {
        viewport = viewport.with_visible(false);
    }
    eframe::NativeOptions {
        viewport,
        ..Default::default()
    }
}

fn run_gui(options: AppRunOptions) -> i32 {
    let data_dir = options.data_dir.unwrap_or_else(default_data_dir);
    if options.verbose {
        eprintln!(
            "{BIN_NAME} {APP_VERSION}: data_dir={} verbose=true",
            data_dir.display()
        );
    }
    let icon = decode_icon(include_bytes!("../assets/logo-64.png"));
    let native_options = build_native_options(icon, false);
    let data_dir_for_app = data_dir.clone();
    let result = eframe::run_native(
        APP_TITLE,
        native_options,
        Box::new(move |cc| {
            let repaint_ctx = cc.egui_ctx.clone();
            let repaint: Arc<dyn Fn() + Send + Sync> =
                Arc::new(move || repaint_ctx.request_repaint());
            let core = CoreHandle::spawn(CoreConfig {
                data_dir,
                repaint,
                auto_resume: true,
                force_file_vault: false,
            });
            Ok(Box::new(UltraApp::new_with_data_dir(
                cc,
                core,
                data_dir_for_app,
            )))
        }),
    );
    match result {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("error: failed to start {APP_TITLE}: {err}");
            1
        }
    }
}

fn run_from_args<I: IntoIterator<Item = String>>(args: I) -> i32 {
    match parse_args(args) {
        Ok(AppCli::Version) => {
            println!("{BIN_NAME} {APP_VERSION}");
            0
        }
        Ok(AppCli::Help) => {
            println!("{USAGE}");
            0
        }
        Ok(AppCli::MemReport) => match read_mem_stats() {
            Some(stats) => {
                println!("{}", format_mem_report(&stats));
                0
            }
            None => {
                eprintln!("error: unable to read memory statistics from /proc/self/status");
                1
            }
        },
        Ok(AppCli::Run(options)) => run_gui(options),
        Err(err) => {
            eprintln!("error: {err}\n\n{USAGE}");
            2
        }
    }
}

fn main() {
    let code = run_from_args(std::env::args().skip(1));
    if code != 0 {
        std::process::exit(code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ultra_steam_manager::app::MemStats;

    fn p(args: &[&str]) -> Result<AppCli, String> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parse_args_defaults_to_run() {
        assert_eq!(
            p(&[]).unwrap(),
            AppCli::Run(AppRunOptions {
                data_dir: None,
                verbose: false,
            })
        );
    }

    #[test]
    fn parse_args_handles_simple_flags() {
        assert_eq!(p(&["--version"]).unwrap(), AppCli::Version);
        assert_eq!(p(&["--help"]).unwrap(), AppCli::Help);
        assert_eq!(p(&["--mem-report"]).unwrap(), AppCli::MemReport);
    }

    #[test]
    fn parse_args_data_dir_and_verbose() {
        assert_eq!(
            p(&["--data-dir", "/x"]).unwrap(),
            AppCli::Run(AppRunOptions {
                data_dir: Some(PathBuf::from("/x")),
                verbose: false,
            })
        );
        assert_eq!(
            p(&["--data-dir=/x"]).unwrap(),
            AppCli::Run(AppRunOptions {
                data_dir: Some(PathBuf::from("/x")),
                verbose: false,
            })
        );
        assert_eq!(
            p(&["--verbose"]).unwrap(),
            AppCli::Run(AppRunOptions {
                data_dir: None,
                verbose: true,
            })
        );
        assert_eq!(
            p(&[
                "--verbose",
                "--data-dir",
                "/tmp/usm",
                "--data-dir=/tmp/last"
            ])
            .unwrap(),
            AppCli::Run(AppRunOptions {
                data_dir: Some(PathBuf::from("/tmp/last")),
                verbose: true,
            })
        );
    }

    #[test]
    fn parse_args_rejects_bad_data_dir_and_unknown_flags() {
        assert!(p(&["--data-dir"]).is_err());
        assert!(p(&["--data-dir", ""]).is_err());
        assert!(p(&["--data-dir", "   "]).is_err());
        assert!(p(&["--data-dir="]).is_err());
        assert!(p(&["--nope"]).is_err());
        assert!(p(&["-x"]).is_err());
        assert!(p(&["positional"]).is_err());
    }

    #[test]
    fn build_native_options_sets_viewport_fields() {
        assert_eq!(DEFAULT_WINDOW_SIZE, [1200.0, 780.0]);
        assert_eq!(MIN_WINDOW_SIZE, [960.0, 640.0]);
        let options = build_native_options(None, false);
        let viewport = &options.viewport;
        assert_eq!(viewport.decorations, Some(false));
        assert_eq!(viewport.inner_size, Some(egui::vec2(1200.0, 780.0)));
        assert_eq!(viewport.min_inner_size, Some(egui::vec2(960.0, 640.0)));
        assert_eq!(viewport.app_id.as_deref(), Some("ultra-steam-manager"));
        assert_eq!(viewport.title.as_deref(), Some("Ultra Steam Manager"));
        assert!(viewport.icon.is_none());
        assert_ne!(viewport.visible, Some(false));
    }

    #[test]
    fn build_native_options_icon_and_start_minimized() {
        let rgba = vec![255u8; 4 * 4 * 4];
        let options = build_native_options(Some((rgba.clone(), 4, 4)), true);
        let viewport = &options.viewport;
        let icon = viewport.icon.as_ref().expect("icon should be set");
        assert_eq!(icon.width, 4);
        assert_eq!(icon.height, 4);
        assert_eq!(icon.rgba, rgba);
        assert_eq!(viewport.visible, Some(false));
    }

    #[test]
    fn decode_icon_accepts_logo_and_rejects_corrupt_input() {
        let decoded = decode_icon(include_bytes!("../assets/logo-64.png"))
            .expect("bundled logo should decode");
        assert_eq!((decoded.1, decoded.2), (64, 64));
        assert_eq!(decoded.0.len(), 64 * 64 * 4);
        assert!(decode_icon(b"not a png").is_none());
        assert!(decode_icon(&[]).is_none());
    }

    #[test]
    fn mem_report_json_is_parseable() {
        let stats = MemStats {
            vm_rss_kb: 1234,
            vm_hwm_kb: Some(5678),
        };
        let parsed: serde_json::Value =
            serde_json::from_str(&format_mem_report(&stats)).expect("valid json");
        assert_eq!(parsed["vmRssKb"].as_u64(), Some(1234));
        assert_eq!(parsed["vmHwmKb"].as_u64(), Some(5678));

        if cfg!(target_os = "linux") {
            let live = read_mem_stats().expect("/proc/self/status readable on linux");
            let parsed: serde_json::Value =
                serde_json::from_str(&format_mem_report(&live)).expect("valid json");
            assert!(parsed["vmRssKb"].as_u64().unwrap_or(0) > 0);
        }
    }
}
