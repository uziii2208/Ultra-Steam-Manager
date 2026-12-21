//! System tray icon creation and menu action polling.
//!
//! Uses `tray-icon` 0.28 with its `ksni` (StatusNotifierItem) backend on Linux,
//! which runs its D-Bus service on a worker thread and does not require a GTK
//! event loop. All failures are reported as `Err` — creation never panics and
//! never aborts the app; callers fall back to minimizing the window instead of
//! hiding it.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tray_icon::menu::accelerator::Accelerator;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

type WakeCallback = Arc<dyn Fn() + Send + Sync>;

static NEXT_TRAY_SEQ: AtomicU64 = AtomicU64::new(1);

/// Action chosen from the tray context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    Hide,
    Quit,
}

/// Keeps the OS tray icon and its menu-event listener alive.
pub struct TrayHandle {
    _icon: TrayIcon,
    stop: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
    waker: Arc<Mutex<Option<WakeCallback>>>,
}

impl TrayHandle {
    /// Install a callback invoked (from the listener thread) whenever a tray
    /// action is queued, typically `ctx.request_repaint()` so a hidden window
    /// wakes up to process the action.
    pub fn set_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        let mut guard = self
            .waker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(wake);
    }
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.listener.take() {
            let _ = handle.join();
        }
    }
}

/// Decode `png_bytes` into a tray icon, create the tray with `Open` / `Hide` /
/// `Quit` menu items and return a handle plus a receiver of menu actions.
pub fn create_tray_icon(png_bytes: &[u8]) -> Result<(TrayHandle, Receiver<TrayAction>), String> {
    let decoded = image::load_from_memory(png_bytes)
        .map_err(|err| format!("Không thể giải mã biểu tượng khay: {err}"))?;
    let rgba = decoded.to_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return Err("Biểu tượng khay không hợp lệ.".to_string());
    }
    let icon = Icon::from_rgba(rgba.into_raw(), width, height)
        .map_err(|err| format!("Biểu tượng khay không hợp lệ: {err}"))?;

    let seq = NEXT_TRAY_SEQ.fetch_add(1, Ordering::SeqCst);
    let open_id = format!("usm-tray-{seq}-open");
    let hide_id = format!("usm-tray-{seq}-hide");
    let quit_id = format!("usm-tray-{seq}-quit");

    let menu = Menu::new();
    let open_item = MenuItem::with_id(open_id.clone(), "Open", true, None::<Accelerator>);
    let hide_item = MenuItem::with_id(hide_id.clone(), "Hide", true, None::<Accelerator>);
    let quit_item = MenuItem::with_id(quit_id.clone(), "Quit", true, None::<Accelerator>);
    menu.append(&open_item)
        .map_err(|err| format!("Không thể tạo menu khay: {err}"))?;
    menu.append(&hide_item)
        .map_err(|err| format!("Không thể tạo menu khay: {err}"))?;
    menu.append(&quit_item)
        .map_err(|err| format!("Không thể tạo menu khay: {err}"))?;

    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("Ultra Steam Manager")
        .with_menu(Box::new(menu))
        .build()
        .map_err(|err| format!("Không thể tạo biểu tượng khay: {err}"))?;

    let (tx, rx) = std::sync::mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let waker: Arc<Mutex<Option<WakeCallback>>> = Arc::new(Mutex::new(None));
    let waker_thread = Arc::clone(&waker);

    let listener = thread::Builder::new()
        .name("usm-tray-menu".to_string())
        .spawn(move || {
            listen_menu_events(tx, stop_thread, waker_thread, open_id, hide_id, quit_id);
        })
        .map_err(|err| format!("Không thể khởi động bộ lắng nghe khay: {err}"))?;

    Ok((
        TrayHandle {
            _icon: tray,
            stop,
            listener: Some(listener),
            waker,
        },
        rx,
    ))
}

fn listen_menu_events(
    tx: Sender<TrayAction>,
    stop: Arc<AtomicBool>,
    waker: Arc<Mutex<Option<WakeCallback>>>,
    open_id: String,
    hide_id: String,
    quit_id: String,
) {
    let receiver = MenuEvent::receiver();
    while !stop.load(Ordering::SeqCst) {
        let Ok(event) = receiver.recv_timeout(Duration::from_millis(50)) else {
            continue;
        };
        let event_id = event.id().0.as_str();
        let action = if event_id == open_id {
            Some(TrayAction::Open)
        } else if event_id == hide_id {
            Some(TrayAction::Hide)
        } else if event_id == quit_id {
            Some(TrayAction::Quit)
        } else {
            None
        };
        if let Some(action) = action {
            if tx.send(action).is_err() {
                break;
            }
            let callback = waker
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if let Some(callback) = callback {
                callback();
            }
        }
    }
}

/// Drain all pending tray actions without blocking.
pub fn poll_actions(rx: &Receiver<TrayAction>) -> Vec<TrayAction> {
    rx.try_iter().collect()
}

/// Embedded 64×64 PNG application logo used for the tray icon.
pub fn tray_asset_png() -> &'static [u8] {
    include_bytes!("../../assets/logo-64.png")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_asset_is_a_decodable_png() {
        let bytes = tray_asset_png();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let image = image::load_from_memory(bytes).expect("decode tray logo");
        assert_eq!(image.width(), 64);
        assert_eq!(image.height(), 64);
    }

    #[test]
    fn poll_actions_drains_all_queued_actions() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(TrayAction::Open).expect("send open");
        tx.send(TrayAction::Hide).expect("send hide");
        tx.send(TrayAction::Quit).expect("send quit");
        assert_eq!(
            poll_actions(&rx),
            vec![TrayAction::Open, TrayAction::Hide, TrayAction::Quit]
        );
        assert!(poll_actions(&rx).is_empty());
        drop(tx);
        assert!(poll_actions(&rx).is_empty());
    }

    #[test]
    fn create_tray_icon_rejects_invalid_png_without_panicking() {
        assert!(create_tray_icon(b"not a png").is_err());
        assert!(create_tray_icon(&[]).is_err());
    }

    #[test]
    fn create_tray_icon_never_panics_in_headless_environment() {
        // Desktop sessions without a StatusNotifierItem watcher may return Err;
        // either outcome is acceptable as long as creation does not panic.
        match create_tray_icon(tray_asset_png()) {
            Ok((handle, rx)) => {
                let actions = poll_actions(&rx);
                assert!(actions.is_empty());
                drop(handle);
            }
            Err(message) => {
                assert!(!message.is_empty());
            }
        }
    }
}
