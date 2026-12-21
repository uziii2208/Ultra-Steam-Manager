//! The `eframe::App` shell: event ingestion, preferences sync, background
//! rendering, frameless chrome, route rendering, overlays, tray actions and
//! close-to-tray / graceful shutdown handling.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Vec2};

use crate::app::{AppState, CoreHandle, ToastKind};
use crate::models::AppPreferences;
use crate::ui::ambient::{self, AmbientAnimator, AmbientConfig, AmbientGating};
use crate::ui::background::{load_background, resolve_background_path};
use crate::ui::fonts::{apply_font, resolve_font, FontId};
use crate::ui::global_search;
use crate::ui::i18n::{resolve_language, t, Language};
use crate::ui::shell::{
    self, decide_close, startup_window_state, CloseAction, StartupWindowState, TITLEBAR_HEIGHT,
};
use crate::ui::state::{ingest_event, AppRoute, SamTarget, SettingsTab, UiState, TOAST_DURATION};
use crate::ui::texture_cache::TextureCache;
use crate::ui::theme::{apply_theme, get_theme, ThemeId, ThemePreset};
use crate::ui::tray::{create_tray_icon, poll_actions, tray_asset_png, TrayAction, TrayHandle};
use crate::ui::views::{self, ViewCtx};
use crate::ui::widgets::{self, ToastStack};

/// Minimum interval between filesystem stamp checks for a `file:` background.
const BACKGROUND_STAMP_INTERVAL: Duration = Duration::from_secs(1);

/// Uploaded custom background texture and its pixel dimensions.
pub struct TexturedBackground {
    pub handle: egui::TextureHandle,
    pub width: u32,
    pub height: u32,
}

/// Application shell owning the Core handle, UI state and GPU textures.
pub struct UltraApp {
    core: CoreHandle,
    ui_state: UiState,
    textures: TextureCache,
    toasts: ToastStack,
    current_snapshot: Arc<AppState>,
    tray: Option<TrayHandle>,
    tray_rx: Option<Receiver<TrayAction>>,
    tray_available: bool,
    background: Option<TexturedBackground>,
    applied_theme: Option<(ThemeId, bool)>,
    applied_font: Option<FontId>,
    applied_lang: Option<Language>,
    ambient: AmbientAnimator,
    last_tick: Instant,
    data_dir: PathBuf,
    background_pref_initialized: bool,
    applied_background_pref: Option<String>,
    applied_background_stamp: Option<(u64, Option<SystemTime>)>,
    last_background_scan: Instant,
    startup_handled: bool,
    window_hidden: bool,
    shutdown_complete: bool,
    quit_sent: bool,
    quit_requested: bool,
    last_logic_pass: Option<u64>,
    last_active_account_key: Option<String>,
    /// Pass number when the deferred tray-fallback notice was queued. Used to
    /// avoid showing it in the same visible pass that issues `Minimized(true)`.
    pending_fallback_notice_pass: Option<u64>,
}

impl UltraApp {
    /// Create the application shell using the default data directory.
    pub fn new(cc: &eframe::CreationContext<'_>, core: CoreHandle) -> Self {
        Self::new_with_data_dir(cc, core, crate::storage::default_data_dir())
    }

    /// Create the application shell with an explicit data directory.
    ///
    /// Call this from `main` whenever Core is configured with a `--data-dir`
    /// override (Task 10) so custom-background file paths and
    /// [`ViewCtx::data_dir`] match Core storage. [`Self::new`] delegates to
    /// `storage::default_data_dir()` (honouring `USM_DATA_DIR`/XDG).
    pub fn new_with_data_dir(
        cc: &eframe::CreationContext<'_>,
        core: CoreHandle,
        data_dir: PathBuf,
    ) -> Self {
        let snapshot = core.snapshot();
        let initial_account_key = snapshot
            .active_account
            .as_ref()
            .map(|account| account.key.clone());
        let (tray, tray_rx, tray_available) = match create_tray_icon(tray_asset_png()) {
            Ok((handle, rx)) => {
                let ctx = cc.egui_ctx.clone();
                handle.set_wake(Arc::new(move || ctx.request_repaint()));
                (Some(handle), Some(rx), true)
            }
            Err(_) => (None, None, false),
        };
        let now = Instant::now();
        let mut app = Self {
            core,
            ui_state: UiState::default(),
            textures: TextureCache::default(),
            toasts: ToastStack::default(),
            current_snapshot: snapshot,
            tray,
            tray_rx,
            tray_available,
            background: None,
            applied_theme: None,
            applied_font: None,
            applied_lang: None,
            ambient: AmbientAnimator::new(),
            last_tick: now,
            data_dir,
            background_pref_initialized: false,
            applied_background_pref: None,
            applied_background_stamp: None,
            last_background_scan: now,
            startup_handled: false,
            window_hidden: false,
            shutdown_complete: false,
            quit_sent: false,
            quit_requested: false,
            last_logic_pass: None,
            last_active_account_key: initial_account_key,
            pending_fallback_notice_pass: None,
        };
        let snapshot = Arc::clone(&app.current_snapshot);
        app.sync_visual_preferences(&cc.egui_ctx, &snapshot, now);
        app
    }

    fn close_search(&mut self) {
        self.ui_state.search_open = false;
        self.ui_state.global_search.query.clear();
        self.ui_state.global_search.focus_requested = false;
    }

    fn request_quit(&mut self) {
        if !self.quit_sent {
            self.core.request_quit();
            self.quit_sent = true;
        }
        self.quit_requested = true;
    }

    fn sync_visual_preferences(&mut self, ctx: &egui::Context, snapshot: &AppState, now: Instant) {
        let prefs = &snapshot.preferences;
        let pref_changed = !self.background_pref_initialized
            || self.applied_background_pref.as_deref()
                != prefs.custom_background_data_url.as_deref();
        let scan_due = pref_changed
            || now.saturating_duration_since(self.last_background_scan)
                >= BACKGROUND_STAMP_INTERVAL;
        if scan_due {
            self.last_background_scan = now;
            let stamp =
                background_stamp(prefs.custom_background_data_url.as_deref(), &self.data_dir);
            if pref_changed || stamp != self.applied_background_stamp {
                self.reload_background(ctx, prefs.custom_background_data_url.as_deref(), now);
                self.applied_background_pref = prefs.custom_background_data_url.clone();
                self.applied_background_stamp = stamp;
                self.background_pref_initialized = true;
            }
        }

        let preset = get_theme(&prefs.theme);
        let has_custom_background = self.background.is_some();
        let theme_pair = (preset.id, has_custom_background);
        if self.applied_theme != Some(theme_pair) {
            let theme_changed = self
                .applied_theme
                .is_none_or(|(previous_id, _)| previous_id != preset.id);
            apply_theme(ctx, preset, has_custom_background);
            self.applied_theme = Some(theme_pair);
            if theme_changed {
                self.ambient.reset_clock();
            }
        }

        let font_id = resolve_font(&prefs.font).id;
        if self.applied_font != Some(font_id) {
            apply_font(ctx, &prefs.font);
            self.applied_font = Some(font_id);
        }

        let lang = resolve_language(&prefs.language);
        if self.applied_lang != Some(lang) {
            self.applied_lang = Some(lang);
        }
    }

    fn reload_background(&mut self, ctx: &egui::Context, pref: Option<&str>, now: Instant) {
        let previous = self.background.take();
        let (background, error) = load_background_texture(ctx, pref, &self.data_dir);
        self.background = background;
        drop(previous);
        self.ambient.reset_clock();
        if let Some(message) = error {
            self.toasts
                .push(ToastKind::Warning, None, message, now, TOAST_DURATION);
        }
    }

    fn tick(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.last_tick = now;

        let mut shutdown_event = false;
        for event in self.core.drain_events() {
            let effects = ingest_event(event, ctx, &mut self.textures, &mut self.toasts, now);
            if let Some(app_id) = effects.claim_store_app_id {
                self.ui_state.free_games.pending_open_store_app_id = Some(app_id);
            }
            if effects.shutdown_complete {
                shutdown_event = true;
            }
        }

        self.current_snapshot = self.core.snapshot();
        let snapshot = Arc::clone(&self.current_snapshot);
        self.sync_visual_preferences(ctx, &snapshot, now);
        update_account_transition(
            &mut self.last_active_account_key,
            &snapshot,
            &mut self.ui_state.sign_in,
        );
        let lang = resolve_language(&snapshot.preferences.language);

        if let Some(rx) = &self.tray_rx {
            for action in poll_actions(rx) {
                match action {
                    TrayAction::Open => {
                        self.window_hidden = false;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    TrayAction::Hide => {
                        self.window_hidden = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    }
                    TrayAction::Quit => self.request_quit(),
                }
            }
        }

        let tray_available = self.tray_available && self.tray.is_some();
        if !self.startup_handled && (snapshot.engine_ready || snapshot.last_error.is_some()) {
            self.startup_handled = true;
            match resolve_startup_window_state(
                snapshot.preferences.start_minimized,
                tray_available,
                snapshot.last_error.is_some(),
            ) {
                StartupWindowState::Visible => {}
                StartupWindowState::HiddenInTray => {
                    self.window_hidden = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                }
                StartupWindowState::VisibleTrayFallbackToast => {
                    self.toasts.push(
                        ToastKind::Warning,
                        Some(t(lang, "toasts.trayUnavailableTitle")),
                        t(lang, "toasts.trayUnavailableDesc"),
                        now,
                        TOAST_DURATION,
                    );
                }
            }
        }

        if shutdown_event {
            self.shutdown_complete = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if close_requested && !self.shutdown_complete && !self.quit_sent {
            match decide_close(snapshot.preferences.close_to_tray, tray_available) {
                CloseAction::HideToTray => {
                    self.window_hidden = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                }
                CloseAction::MinimizeFallback => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    // While minimized eframe skips rendering and the toast
                    // would expire unseen; defer it until a later visible pass
                    // (not this same pass, which still reports unminimized).
                    self.pending_fallback_notice_pass = Some(ctx.cumulative_pass_nr());
                }
                CloseAction::Exit => self.request_quit(),
            }
        }

        if snapshot.active_account.is_some() {
            let shortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::K);
            if ctx.input_mut(|input| input.consume_shortcut(&shortcut)) {
                if self.ui_state.search_open {
                    self.close_search();
                } else {
                    self.ui_state.search_open = true;
                }
            }
        } else {
            self.close_search();
            self.ui_state.sam_target = None;
        }

        if !self.shutdown_complete {
            let gating = self.ambient_gating(ctx);
            let preset = get_theme(&snapshot.preferences.theme);
            let config = ambient_config(preset, &snapshot.preferences, self.background.is_some());
            let (raw_pointer, viewport_size) = ctx.input(|i| {
                (
                    i.pointer.hover_pos().map(|pos| pos.to_vec2()),
                    i.content_rect().size(),
                )
            });
            if let Some(after) =
                self.ambient
                    .update(&config, gating, now, raw_pointer, viewport_size)
            {
                ctx.request_repaint_after(after);
            }
        }

        let has_file_pref = resolve_background_path(
            snapshot.preferences.custom_background_data_url.as_deref(),
            &self.data_dir,
        )
        .is_some();
        if has_file_pref {
            let elapsed = now.saturating_duration_since(self.last_background_scan);
            let remaining = BACKGROUND_STAMP_INTERVAL.saturating_sub(elapsed);
            if !remaining.is_zero() {
                ctx.request_repaint_after(remaining);
            }
        }

        self.toasts.prune(now);
        schedule_toast_repaint(&self.toasts, ctx, Instant::now());

        self.last_logic_pass = Some(ctx.cumulative_pass_nr());
    }

    fn ambient_gating(&self, ctx: &egui::Context) -> AmbientGating {
        let (focused, minimized, occluded) = ctx.input(|i| {
            let viewport = i.viewport();
            (
                viewport.focused.unwrap_or(true),
                viewport.minimized.unwrap_or(false),
                viewport.occluded.unwrap_or(false),
            )
        });
        AmbientGating {
            focused,
            minimized,
            hidden: occluded || self.window_hidden,
        }
    }

    fn paint_background(&self, ui: &mut egui::Ui, snapshot: &AppState, preset: &ThemePreset) {
        let rect = ui.max_rect();
        if let Some(background) = &self.background {
            let uv = cover_uv(rect.size(), background.width, background.height);
            ui.painter()
                .image(background.handle.id(), rect, uv, Color32::WHITE);
            return;
        }
        if let Some(shader) = preset.shader_id {
            let config = ambient_config(preset, &snapshot.preferences, false);
            ambient::paint_background(
                ui.painter(),
                rect,
                shader,
                self.ambient.time,
                config.intensity,
                self.ambient.pointer_smooth,
                config.interactive,
            );
        } else {
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, preset.tokens.bg_canvas);
        }
    }

    fn render(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let snapshot = Arc::clone(&self.current_snapshot);
        let lang = resolve_language(&snapshot.preferences.language);
        let preset = get_theme(&snapshot.preferences.theme);
        let is_authenticated = snapshot.active_account.is_some();
        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let now = self.last_tick;

        self.paint_background(ui, &snapshot, preset);

        let mut route = self.ui_state.route;
        let mut open_settings = self.ui_state.settings_tab;
        if self.ui_state.show_settings && open_settings.is_none() {
            open_settings = Some(SettingsTab::General);
        }
        let mut open_sam: Option<SamTarget> = self.ui_state.sam_target.clone();
        let mut search_open = self.ui_state.search_open;
        let mut quit_requested = self.quit_requested;
        let data_dir = self.data_dir.clone();

        let mut view = ViewCtx {
            core: &self.core,
            state: snapshot.as_ref(),
            lang,
            theme: preset,
            textures: &mut self.textures,
            toasts: &mut self.toasts,
            open_settings: &mut open_settings,
            open_sam: &mut open_sam,
            route: &mut route,
            search_open: &mut search_open,
            quit_requested: &mut quit_requested,
            data_dir: &data_dir,
        };

        egui::Panel::top("usm-titlebar")
            .exact_size(TITLEBAR_HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                shell::titlebar(ui, ctx, &mut view, &mut self.ui_state, is_maximized);
            });

        if is_authenticated {
            let collapsed = self.ui_state.sidebar_collapsed;
            let sidebar_width = if collapsed {
                shell::SIDEBAR_COLLAPSED_WIDTH
            } else {
                shell::SIDEBAR_EXPANDED_WIDTH
            };
            egui::Panel::left("usm-sidebar")
                .exact_size(sidebar_width)
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    shell::sidebar(ui, ctx, &mut view, &mut self.ui_state);
                });
        }

        egui::CentralPanel::no_frame().show(ui, |ui| {
            if is_authenticated {
                let current_route = *view.route;
                match current_route {
                    AppRoute::Games | AppRoute::Favorites => {
                        views::library::show(ui, &mut view, &mut self.ui_state.library)
                    }
                    AppRoute::FreeGames => {
                        views::free_games::show(ui, &mut view, &mut self.ui_state.free_games)
                    }
                    AppRoute::Idling => {
                        views::idling::show(ui, &mut view, &mut self.ui_state.idling)
                    }
                    AppRoute::CardFarming => {
                        views::card_farmer::show(ui, &mut view, &mut self.ui_state.card_farmer)
                    }
                    AppRoute::TimedUnlocker => views::timed_unlocker::show(
                        ui,
                        &mut view,
                        &mut self.ui_state.timed_unlocker,
                    ),
                    AppRoute::AutoIdle => {
                        views::auto_idle::show(ui, &mut view, &mut self.ui_state.auto_idle)
                    }
                }
            } else {
                views::sign_in::show(ui, &mut view, &mut self.ui_state.sign_in);
            }

            if is_authenticated && *view.search_open {
                global_search::show(ui.ctx(), &mut view, &mut self.ui_state.global_search);
            }

            if view.open_sam.is_some() {
                views::sam::show(ui, &mut view, &mut self.ui_state.sam);
            }

            let settings_open = view.open_settings.is_some() || self.ui_state.show_settings;
            if settings_open {
                if view.open_settings.is_none() {
                    *view.open_settings = Some(SettingsTab::General);
                }
                views::settings::show(ui, &mut view, &mut self.ui_state.settings);
            }

            let toast_ctx = ui.ctx().clone();
            egui::Area::new(egui::Id::unique("usm-toasts"))
                .order(egui::Order::Foreground)
                .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -16.0))
                .interactable(true)
                .show(&toast_ctx, |ui| {
                    widgets::render(ui, view.toasts, now, |_| {});
                });
        });

        let new_route = *view.route;
        let new_search_open = *view.search_open;
        let new_quit_requested = *view.quit_requested;
        let new_settings = *view.open_settings;
        let new_sam = view.open_sam.clone();

        self.ui_state.route = new_route;
        self.ui_state.search_open = new_search_open;
        self.quit_requested = new_quit_requested;
        self.ui_state.settings_tab = new_settings;
        self.ui_state.show_settings = new_settings.is_some();
        self.ui_state.sam_target = new_sam;
        if self.quit_requested {
            self.request_quit();
        }
    }
}

impl eframe::App for UltraApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.last_logic_pass != Some(ctx.cumulative_pass_nr()) {
            self.tick(&ctx);
        }
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        if take_pending_fallback_notice(
            &mut self.pending_fallback_notice_pass,
            ctx.cumulative_pass_nr(),
            minimized,
        ) {
            let lang = resolve_language(&self.current_snapshot.preferences.language);
            self.toasts.push(
                ToastKind::Warning,
                Some(t(lang, "toasts.trayUnavailableTitle")),
                t(lang, "toasts.trayUnavailableDesc"),
                Instant::now(),
                TOAST_DURATION,
            );
        }
        self.render(ui, &ctx);
        schedule_toast_repaint(&self.toasts, &ctx, Instant::now());
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.core.shutdown(Duration::from_secs(3));
    }
}

/// Startup window state, keeping the window visible when Core initialization
/// failed so the error message is not hidden in the tray.
fn resolve_startup_window_state(
    start_minimized: bool,
    tray_available: bool,
    init_error: bool,
) -> StartupWindowState {
    if init_error {
        StartupWindowState::Visible
    } else {
        startup_window_state(start_minimized, tray_available)
    }
}

/// Consume the deferred tray-fallback notice on a later visible pass (not the
/// pass that issued `Minimized(true)`, and not while minimized). Returns
/// `true` on the frame the toast should be pushed.
fn take_pending_fallback_notice(
    pending_pass: &mut Option<u64>,
    current_pass: u64,
    minimized: bool,
) -> bool {
    let ready = pending_pass.is_some_and(|issued| current_pass > issued);
    if ready && !minimized {
        *pending_pass = None;
        true
    } else {
        false
    }
}

/// Reset the sign-in view once when `active_account` transitions
/// `Some` → `None`, clear sensitive sign-in drafts on `None` → `Some`, and
/// remember the latest active account key.
fn update_account_transition(
    last_active_account_key: &mut Option<String>,
    snapshot: &AppState,
    sign_in: &mut crate::ui::views::sign_in::SignInState,
) {
    let current_key = snapshot
        .active_account
        .as_ref()
        .map(|account| account.key.clone());
    let was_active = last_active_account_key.is_some();
    let is_active = current_key.is_some();
    if was_active && !is_active {
        crate::ui::views::sign_in::reset_after_logout(sign_in);
    } else if !was_active && is_active {
        crate::ui::views::sign_in::clear_secrets_on_login(sign_in);
    }
    *last_active_account_key = current_key;
}

/// Time until the earliest visible toast expires (saturates to zero for
/// already-expired toasts).
fn next_toast_repaint(toasts: &ToastStack, now: Instant) -> Option<Duration> {
    toasts
        .items()
        .iter()
        .map(|toast| toast.expires_at)
        .min()
        .map(|expires_at| expires_at.saturating_duration_since(now))
}

/// Ask egui to wake up when the earliest toast expires so toasts disappear on
/// time even when no animation/input/Core events schedule repaints.
fn schedule_toast_repaint(toasts: &ToastStack, ctx: &egui::Context, now: Instant) {
    if let Some(delay) = next_toast_repaint(toasts, now) {
        ctx.request_repaint_after(delay);
    }
}

fn background_stamp(pref: Option<&str>, data_dir: &Path) -> Option<(u64, Option<SystemTime>)> {
    let path = resolve_background_path(pref, data_dir)?;
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()))
}

fn load_background_texture(
    ctx: &egui::Context,
    pref: Option<&str>,
    data_dir: &Path,
) -> (Option<TexturedBackground>, Option<String>) {
    match load_background(pref, data_dir) {
        Ok(Some(image)) => {
            let expected = (image.width as usize)
                .checked_mul(image.height as usize)
                .and_then(|pixels| pixels.checked_mul(4));
            if image.width == 0 || image.height == 0 || expected != Some(image.rgba.len()) {
                return (None, Some("Dữ liệu ảnh nền không hợp lệ.".to_string()));
            }
            let color_image = egui::ColorImage::from_rgba_unmultiplied(
                [image.width as usize, image.height as usize],
                &image.rgba,
            );
            let handle = ctx.load_texture(
                "usm-custom-background",
                color_image,
                egui::TextureOptions::LINEAR,
            );
            (
                Some(TexturedBackground {
                    handle,
                    width: image.width,
                    height: image.height,
                }),
                None,
            )
        }
        Ok(None) => {
            let had_pref = pref.map(str::trim).is_some_and(|value| !value.is_empty());
            if had_pref {
                (None, Some("Không tìm thấy ảnh nền tùy chỉnh.".to_string()))
            } else {
                (None, None)
            }
        }
        Err(err) => (None, Some(err)),
    }
}

fn ambient_config(
    preset: &ThemePreset,
    prefs: &AppPreferences,
    has_custom_background: bool,
) -> AmbientConfig {
    let intensity = if prefs.ambient_intensity.is_finite() {
        prefs.ambient_intensity.clamp(0.0, 1.0) as f32
    } else {
        0.9
    };
    AmbientConfig {
        theme: preset.id,
        shader: preset.shader_id,
        intensity,
        fps: prefs.ambient_fps.max(0) as u32,
        interactive: prefs.ambient_interactive,
        force_motion: prefs.ambient_force_motion,
        has_custom_background,
    }
}

fn cover_uv(viewport: Vec2, width: u32, height: u32) -> Rect {
    if width == 0
        || height == 0
        || !viewport.x.is_finite()
        || !viewport.y.is_finite()
        || viewport.x <= 0.0
        || viewport.y <= 0.0
    {
        return Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
    }
    let image_aspect = width as f32 / height as f32;
    let viewport_aspect = viewport.x / viewport.y;
    if image_aspect > viewport_aspect {
        let visible = viewport_aspect / image_aspect;
        let margin = (1.0 - visible) * 0.5;
        Rect::from_min_max(Pos2::new(margin, 0.0), Pos2::new(1.0 - margin, 1.0))
    } else {
        let visible = image_aspect / viewport_aspect;
        let margin = (1.0 - visible) * 0.5;
        Rect::from_min_max(Pos2::new(0.0, margin), Pos2::new(1.0, 1.0 - margin))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AccountProfile;
    use crate::ui::ambient::{decide_repaint, AmbientDecision};
    use crate::ui::background::process_background_file;
    use crate::ui::views::sign_in::{AuthTab, SignInState};
    use eframe::App as _;
    use image::{DynamicImage, ImageFormat, RgbaImage};
    use std::io::Cursor;

    fn encode_png(width: u32, height: u32) -> Vec<u8> {
        let mut image = RgbaImage::new(width, height);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = image::Rgba([(x % 251) as u8, (y % 251) as u8, 128, 255]);
        }
        let mut cursor = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(image)
            .write_to(&mut cursor, ImageFormat::Png)
            .expect("encode png");
        cursor.into_inner()
    }

    fn spawn_core() -> (tempfile::TempDir, CoreHandle) {
        let dir = tempfile::tempdir().expect("tempdir");
        let core = CoreHandle::spawn(crate::app::CoreConfig {
            data_dir: dir.path().to_path_buf(),
            repaint: Arc::new(|| {}),
            auto_resume: false,
            force_file_vault: true,
        });
        (dir, core)
    }

    #[test]
    fn custom_background_texture_falls_back_on_missing_and_corrupt() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().expect("tempdir");

        let (background, error) = load_background_texture(&ctx, None, dir.path());
        assert!(background.is_none());
        assert!(error.is_none());

        let missing = format!("file:{}", dir.path().join("missing.png").display());
        let (background, error) = load_background_texture(&ctx, Some(&missing), dir.path());
        assert!(background.is_none());
        assert!(error.is_some());

        let corrupt = dir.path().join("corrupt.png");
        std::fs::write(&corrupt, b"not an image").expect("write corrupt");
        let corrupt_pref = format!("file:{}", corrupt.display());
        let (background, error) = load_background_texture(&ctx, Some(&corrupt_pref), dir.path());
        assert!(background.is_none());
        assert!(error.is_some());

        let source = dir.path().join("source.png");
        std::fs::write(&source, encode_png(32, 18)).expect("write source");
        let pref = process_background_file(&source, dir.path()).expect("process background");
        let (background, error) = load_background_texture(&ctx, Some(&pref), dir.path());
        assert!(error.is_none());
        let background = background.expect("background texture");
        assert_eq!((background.width, background.height), (32, 18));
    }

    #[test]
    fn background_stamp_changes_when_file_is_replaced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = dir.path().join("source.png");
        std::fs::write(&source, encode_png(8, 8)).expect("write source");
        let pref = process_background_file(&source, dir.path()).expect("process background");
        let first = super::background_stamp(Some(&pref), dir.path());
        assert!(first.is_some());

        // Re-importing a different image to the same target path must change
        // the stamp so the shell reloads the texture even though the pref
        // string is identical.
        std::fs::write(&source, encode_png(16, 16)).expect("write source 2");
        let pref2 = process_background_file(&source, dir.path()).expect("process background 2");
        assert_eq!(pref, pref2);
        let second = super::background_stamp(Some(&pref2), dir.path());
        assert!(second.is_some());
        assert_ne!(first, second);

        assert!(super::background_stamp(None, dir.path()).is_none());
        assert!(super::background_stamp(Some("file:"), dir.path()).is_none());
        assert!(super::background_stamp(
            Some(&format!(
                "file:{}",
                dir.path().join("missing.png").display()
            )),
            dir.path()
        )
        .is_none());
    }

    #[test]
    fn ambient_config_static_vs_animated_and_gating() {
        let prefs = AppPreferences::default();
        let static_theme = get_theme("default");
        let static_cfg = ambient_config(static_theme, &prefs, false);
        assert!(matches!(
            decide_repaint(
                &static_cfg,
                AmbientGating {
                    focused: true,
                    minimized: false,
                    hidden: false,
                }
            ),
            AmbientDecision::StaticNoRepaint
        ));

        let animated_theme = get_theme("aurora");
        let animated_cfg = ambient_config(animated_theme, &prefs, false);
        assert!(animated_theme.shader_id.is_some());
        assert!(matches!(
            decide_repaint(
                &animated_cfg,
                AmbientGating {
                    focused: true,
                    minimized: false,
                    hidden: false,
                }
            ),
            AmbientDecision::Paint { .. }
        ));
        // Custom background always pauses the animated shader.
        let custom_cfg = ambient_config(animated_theme, &prefs, true);
        assert!(matches!(
            decide_repaint(
                &custom_cfg,
                AmbientGating {
                    focused: true,
                    minimized: false,
                    hidden: false,
                }
            ),
            AmbientDecision::StaticNoRepaint
        ));
        // Hidden / minimized windows never repaint even with force_motion.
        let mut forced = prefs.clone();
        forced.ambient_force_motion = true;
        let forced_cfg = ambient_config(animated_theme, &forced, false);
        assert!(matches!(
            decide_repaint(
                &forced_cfg,
                AmbientGating {
                    focused: false,
                    minimized: true,
                    hidden: false,
                }
            ),
            AmbientDecision::StaticNoRepaint
        ));
        assert!(matches!(
            decide_repaint(
                &forced_cfg,
                AmbientGating {
                    focused: false,
                    minimized: false,
                    hidden: true,
                }
            ),
            AmbientDecision::StaticNoRepaint
        ));
    }

    #[test]
    fn cover_uv_crops_wide_and_tall_images_without_out_of_bounds() {
        let unit = cover_uv(Vec2::new(16.0, 9.0), 16, 9);
        assert!((unit.left() - 0.0).abs() < 1e-6);
        assert!((unit.right() - 1.0).abs() < 1e-6);

        let wide = cover_uv(Vec2::new(1.0, 1.0), 200, 100);
        assert!(wide.left() > 0.0 && wide.right() < 1.0);
        assert!((wide.top() - 0.0).abs() < 1e-6);

        let tall = cover_uv(Vec2::new(1.0, 1.0), 100, 200);
        assert!(tall.top() > 0.0 && tall.bottom() < 1.0);
        assert!((tall.left() - 0.0).abs() < 1e-6);

        let fallback = cover_uv(Vec2::new(0.0, 0.0), 0, 0);
        assert_eq!(
            fallback,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0))
        );
    }

    #[test]
    fn toast_repaint_uses_earliest_expiry_and_saturates() {
        let mut toasts = ToastStack::new(3);
        let now = Instant::now();
        assert_eq!(super::next_toast_repaint(&toasts, now), None);

        toasts.push(ToastKind::Info, None, "five", now, Duration::from_secs(5));
        toasts.push(ToastKind::Warning, None, "two", now, Duration::from_secs(2));
        let delay = super::next_toast_repaint(&toasts, now).expect("scheduled");
        assert!(delay >= Duration::from_secs(1));
        assert!(delay <= Duration::from_secs(2));
        assert_eq!(
            super::next_toast_repaint(&toasts, now + Duration::from_secs(10)),
            Some(Duration::ZERO)
        );

        toasts.prune(now + Duration::from_secs(10));
        assert!(toasts.items().is_empty());
        assert_eq!(
            super::next_toast_repaint(&toasts, now + Duration::from_secs(10)),
            None
        );
    }

    #[test]
    fn account_transition_resets_sign_in_once_on_logout() {
        let mut last_key = Some("key-1".to_string());
        let mut sign_in = SignInState {
            active_tab: AuthTab::Credentials,
            username: "alice".to_string(),
            password: "secret".to_string(),
            ..SignInState::default()
        };

        // Some -> Some (including account switch) does not reset the form.
        let switched = AppState {
            active_account: Some(AccountProfile {
                key: "key-2".to_string(),
                ..AccountProfile::default()
            }),
            ..AppState::default()
        };
        update_account_transition(&mut last_key, &switched, &mut sign_in);
        assert_eq!(last_key.as_deref(), Some("key-2"));
        assert_eq!(sign_in.username, "alice");
        assert_eq!(sign_in.active_tab, AuthTab::Credentials);

        // Some -> None resets sign-in and updates the tracked key.
        let logged_out = AppState::default();
        update_account_transition(&mut last_key, &logged_out, &mut sign_in);
        assert!(last_key.is_none());
        assert!(sign_in.username.is_empty());
        assert!(sign_in.password.is_empty());
        assert_eq!(sign_in.active_tab, AuthTab::default());

        // None -> None is a no-op (dirty state is not repeatedly reset).
        sign_in.username = "typed-again".to_string();
        update_account_transition(&mut last_key, &logged_out, &mut sign_in);
        assert_eq!(sign_in.username, "typed-again");
    }

    #[test]
    fn pending_tray_fallback_notice_waits_for_visible_and_fires_once() {
        let mut pending_pass = Some(5);
        // Same pass that issued minimize must not consume the notice.
        assert!(!take_pending_fallback_notice(&mut pending_pass, 5, false));
        assert!(pending_pass.is_some());
        // Minimized frames must not consume/expire the notice.
        assert!(!take_pending_fallback_notice(&mut pending_pass, 6, true));
        assert!(pending_pass.is_some());
        assert!(!take_pending_fallback_notice(&mut pending_pass, 7, true));
        assert!(pending_pass.is_some());
        // First later visible pass emits it and clears the flag.
        assert!(take_pending_fallback_notice(&mut pending_pass, 8, false));
        assert!(pending_pass.is_none());
        assert!(!take_pending_fallback_notice(&mut pending_pass, 9, false));
        // Nothing pending: never emits.
        let mut idle: Option<u64> = None;
        assert!(!take_pending_fallback_notice(&mut idle, 10, false));
    }

    #[test]
    fn startup_window_stays_visible_when_core_init_errored() {
        for start_minimized in [false, true] {
            for tray_available in [false, true] {
                assert_eq!(
                    resolve_startup_window_state(start_minimized, tray_available, true),
                    StartupWindowState::Visible
                );
                assert_eq!(
                    resolve_startup_window_state(start_minimized, tray_available, false),
                    startup_window_state(start_minimized, tray_available)
                );
            }
        }
    }

    #[test]
    fn account_transition_clears_sign_in_secrets_on_login() {
        let mut last_key = None;
        let mut sign_in = SignInState {
            active_tab: AuthTab::Credentials,
            username: "alice".to_string(),
            password: "secret".to_string(),
            guard_code: "ABCDE".to_string(),
            cred_error: Some("bad".to_string()),
            local_error: Some("local".to_string()),
            cred_submitting: true,
            guard_submitting: true,
            ..SignInState::default()
        };
        let logged_in = AppState {
            active_account: Some(AccountProfile {
                key: "key-1".to_string(),
                ..AccountProfile::default()
            }),
            ..AppState::default()
        };
        update_account_transition(&mut last_key, &logged_in, &mut sign_in);
        assert_eq!(last_key.as_deref(), Some("key-1"));
        assert!(sign_in.password.is_empty());
        assert!(sign_in.guard_code.is_empty());
        assert!(sign_in.cred_error.is_none());
        assert!(sign_in.local_error.is_none());
        assert!(!sign_in.cred_submitting);
        assert!(!sign_in.guard_submitting);
        assert_eq!(sign_in.username, "alice");

        // None -> None does not touch drafts.
        let mut last_key = None;
        sign_in.password = "draft".to_string();
        update_account_transition(&mut last_key, &AppState::default(), &mut sign_in);
        assert_eq!(sign_in.password, "draft");
    }

    #[test]
    fn ultra_app_runs_logic_and_ui_frames_headless() {
        let (dir, core) = spawn_core();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = UltraApp::new_with_data_dir(&cc, core, dir.path().to_path_buf());
        assert_eq!(app.data_dir, dir.path());
        let mut frame = eframe::Frame::_new_kittest();

        app.logic(&ctx, &mut frame);
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 768.0))),
                ..egui::RawInput::default()
            },
            |ui| app.ui(ui, &mut frame),
        );
        output.drop_without_applying_deltas();

        assert_eq!(app.ui_state.route, AppRoute::Games);
        app.ui_state.open_settings(SettingsTab::Appearance);
        assert!(app.ui_state.show_settings);
        app.on_exit(None);
    }
}
