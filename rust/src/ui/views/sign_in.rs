//! Sign-in view: Local Steam client, QR code, credentials and Steam Guard.
//!
//! The view is rendered full-screen whenever no account is active. It reads
//! the latest [`AppState`] snapshot and only talks to Core through
//! [`crate::app::Command`]; all network/Steam work happens in Core.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui,
    Vec2,
};

use crate::app::{AppState, Command, CoreHandle};
use crate::models::{AccountProfile, AUTH_MODE_LOCAL};
use crate::steam::engine::QrLoginState;
use crate::ui::i18n::{hero_words, t, tf, Language};
use crate::ui::images::{render_qr_rgba, url_hash};
use crate::ui::theme::ThemeTokens;
use crate::ui::views::ViewCtx;
use crate::ui::widgets::{self, ButtonVariant};

/// Width of the left authentication rail.
const RAIL_WIDTH: f32 = 480.0;
/// Minimum available width required to show the hero pane beside the rail.
const HERO_MIN_WIDTH: f32 = 760.0;
/// Pixel scale passed to `render_qr_rgba`.
const QR_TEXTURE_SCALE: u32 = 4;
/// Displayed QR square size in logical points.
const QR_DISPLAY_SIZE: f32 = 208.0;
/// Engine message for an empty Steam Guard code (`EMPTY_CODE_MESSAGE`).
const EMPTY_GUARD_CODE_MESSAGE: &str = "Vui lòng nhập mã Steam Guard.";
/// How long the local-account refresh spinner may stay active without a state
/// change before it is considered finished.
const LOCAL_REFRESH_TIMEOUT: Duration = Duration::from_millis(1500);

/// Tabs of the authentication panel, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuthTab {
    Local,
    Qr,
    Credentials,
}

// Brief requires a manual `Default` (Qr) rather than a `#[default]` derive.
#[allow(clippy::derivable_impls)]
impl Default for AuthTab {
    fn default() -> Self {
        Self::Qr
    }
}

/// Display order of the authentication tabs.
const TAB_ORDER: [AuthTab; 3] = [AuthTab::Local, AuthTab::Qr, AuthTab::Credentials];

fn tab_index(tab: AuthTab) -> usize {
    TAB_ORDER
        .iter()
        .position(|candidate| *candidate == tab)
        .unwrap_or(1)
}

fn tab_label_key(tab: AuthTab) -> &'static str {
    match tab {
        AuthTab::Local => "signIn.tabs.local",
        AuthTab::Qr => "signIn.tabs.qr",
        AuthTab::Credentials => "signIn.tabs.credentials",
    }
}

/// UI-local state for the sign-in view.
#[derive(Default)]
pub struct SignInState {
    pub active_tab: AuthTab,
    pub username: String,
    pub password: String,
    pub remember: bool,
    pub cred_submitting: bool,
    pub cred_error: Option<String>,
    pub guard_code: String,
    pub guard_submitting: bool,
    pub qr_texture: Option<egui::TextureHandle>,
    pub qr_texture_url: Option<String>,
    pub qr_starting: bool,
    pub local_loading: bool,
    pub connecting_local: bool,
    pub local_error: Option<String>,
    pub hero_idx: usize,
    pub last_guard_sequence: Option<u64>,
}

/// Compute the payload to send for a Steam Guard submission.
///
/// * `device_confirm` never takes input, so it always submits `Some(None)`.
/// * Code-based prompts trim the code and suppress empty submissions (`None`).
/// * Unknown kinds are treated like `device_code`.
pub fn submit_guard_payload(guard_kind: &str, code: &str) -> Option<Option<String>> {
    if guard_kind == "device_confirm" {
        return Some(None);
    }
    let trimmed = code.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(Some(trimmed.to_string()))
    }
}

/// Whether the QR tab should automatically request a new login session.
pub fn qr_should_auto_start(tab: AuthTab, has_session: bool, starting: bool) -> bool {
    tab == AuthTab::Qr && !has_session && !starting
}

/// Whether a QR login state is terminal (no further polling expected).
pub fn qr_is_terminal(state: &QrLoginState) -> bool {
    matches!(
        state,
        QrLoginState::Approved { .. } | QrLoginState::Expired { .. } | QrLoginState::Error { .. }
    )
}

/// i18n key for the description of a Steam Guard prompt kind.
pub fn guard_desc_key(guard_kind: &str) -> &'static str {
    match guard_kind {
        "email_code" => "signIn.guard.emailCodeDesc",
        "device_confirm" => "signIn.guard.deviceConfirmDesc",
        _ => "signIn.guard.deviceCodeDesc",
    }
}

/// Reconcile UI-local sign-in state with the latest Core snapshot.
///
/// This creates/swaps/drops the QR texture from the snapshot's challenge URL,
/// resets QR auto-start bookkeeping, clears a stale Steam Guard draft when the
/// prompt sequence changes, and resets submitting flags when Core reports an
/// error, a new guard prompt or a completed login.
pub fn sync_from_snapshot(state: &mut SignInState, snapshot: &AppState, ui_ctx: &egui::Context) {
    // --- QR texture lifecycle ---
    let active_url = if state.active_tab == AuthTab::Qr {
        match snapshot.qr_state.as_ref() {
            Some(QrLoginState::Waiting { challenge_url })
            | Some(QrLoginState::Scanned { challenge_url }) => {
                let trimmed = challenge_url.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            }
            _ => None,
        }
    } else {
        None
    };

    match active_url {
        Some(url) => {
            if state.qr_texture_url.as_deref() != Some(url.as_str()) {
                state.qr_texture = None;
                state.qr_texture_url = Some(url.clone());
                if let Ok(decoded) = render_qr_rgba(&url, QR_TEXTURE_SCALE) {
                    if decoded.width > 0 && decoded.height > 0 {
                        let expected = (decoded.width as usize)
                            .checked_mul(decoded.height as usize)
                            .and_then(|pixels| pixels.checked_mul(4));
                        if expected == Some(decoded.rgba.len()) {
                            let image = egui::ColorImage::from_rgba_unmultiplied(
                                [decoded.width as usize, decoded.height as usize],
                                &decoded.rgba,
                            );
                            let handle = ui_ctx.load_texture(
                                format!("usm-signin-qr-{}", url_hash(&url)),
                                image,
                                egui::TextureOptions::LINEAR,
                            );
                            state.qr_texture = Some(handle);
                        }
                    }
                }
            }
        }
        None => {
            state.qr_texture = None;
            state.qr_texture_url = None;
        }
    }

    if state.active_tab != AuthTab::Qr {
        state.qr_starting = false;
    } else if state.qr_starting {
        let has_qr_state = snapshot.qr_session_id.is_some() || snapshot.qr_state.is_some();
        if has_qr_state || snapshot.last_error.is_some() {
            state.qr_starting = false;
        }
    }

    // --- Errors surfaced by Core ---
    let was_submitting = state.cred_submitting || state.guard_submitting;
    if let Some(err) = snapshot.last_error.as_deref() {
        state.cred_submitting = false;
        state.guard_submitting = false;
        state.connecting_local = false;
        if was_submitting
            || state.active_tab == AuthTab::Credentials
            || snapshot.guard_prompt.is_some()
        {
            state.cred_error = Some(err.to_string());
        }
        if state.active_tab == AuthTab::Local || state.local_loading {
            state.local_error = Some(err.to_string());
        }
    }

    if state.local_loading {
        let timed_out = ui_ctx
            .data(|data| data.get_temp::<Instant>(local_refresh_at_id()))
            .is_some_and(|at| at.elapsed() >= LOCAL_REFRESH_TIMEOUT);
        if timed_out || snapshot.last_error.is_some() {
            state.local_loading = false;
        }
    }

    // --- Steam Guard prompt bookkeeping ---
    let prompt_seq = snapshot.guard_prompt.as_ref().map(|prompt| prompt.sequence);
    if prompt_seq != state.last_guard_sequence {
        state.last_guard_sequence = prompt_seq;
        state.guard_code.clear();
        state.guard_submitting = false;
        state.cred_error = None;
        if prompt_seq.is_some() {
            state.cred_submitting = false;
        }
    }

    if snapshot.guard_prompt.is_some() {
        state.cred_submitting = false;
    } else {
        state.guard_submitting = false;
        if state.last_guard_sequence.is_some() {
            state.last_guard_sequence = None;
            state.guard_code.clear();
        }
    }

    if snapshot.active_account.is_some() {
        state.cred_submitting = false;
        state.guard_submitting = false;
        state.connecting_local = false;
        state.cred_error = None;
        state.local_error = None;
        state.password.clear();
        state.guard_code.clear();
        state.last_guard_sequence = None;
        state.qr_starting = false;
    }
}

// ---------------------------------------------------------------------------
// Temporary (per-egui-context) UI memory helpers
// ---------------------------------------------------------------------------

fn qr_suppressed_id() -> egui::Id {
    egui::Id::unique("usm-signin-qr-auto-suppressed")
}

fn qr_cancelled_id() -> egui::Id {
    egui::Id::unique("usm-signin-qr-last-cancelled")
}

fn local_refreshed_id() -> egui::Id {
    egui::Id::unique("usm-signin-local-refreshed")
}

fn local_refresh_at_id() -> egui::Id {
    egui::Id::unique("usm-signin-local-refresh-at")
}

fn local_selected_id() -> egui::Id {
    egui::Id::unique("usm-signin-local-selected")
}

fn qr_is_suppressed(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(qr_suppressed_id()))
        .unwrap_or(false)
}

fn set_qr_suppressed(ctx: &egui::Context, value: bool) {
    ctx.data_mut(|data| data.insert_temp(qr_suppressed_id(), value));
}

fn clear_qr_cancelled(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove_temp::<String>(qr_cancelled_id()));
}

fn local_refreshed(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(local_refreshed_id()))
        .unwrap_or(false)
}

fn set_local_refreshed(ctx: &egui::Context, value: bool) {
    ctx.data_mut(|data| data.insert_temp(local_refreshed_id(), value));
}

fn mark_local_refresh(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.insert_temp(local_refreshed_id(), true);
        data.insert_temp(local_refresh_at_id(), Instant::now());
    });
}

fn local_selected(ctx: &egui::Context) -> String {
    ctx.data(|data| data.get_temp::<String>(local_selected_id()))
        .unwrap_or_default()
}

fn set_local_selected(ctx: &egui::Context, steam_id: &str) {
    ctx.data_mut(|data| data.insert_temp(local_selected_id(), steam_id.to_string()));
}

/// Send `CancelQrLogin` at most once per session id for this egui context.
fn cancel_qr_once(ctx: &egui::Context, core: &CoreHandle, session_id: &str) {
    let last = ctx.data(|data| data.get_temp::<String>(qr_cancelled_id()));
    if last.as_deref() == Some(session_id) {
        return;
    }
    ctx.data_mut(|data| data.insert_temp(qr_cancelled_id(), session_id.to_string()));
    core.send(Command::CancelQrLogin {
        session_id: session_id.to_string(),
    });
}

// ---------------------------------------------------------------------------
// View rendering
// ---------------------------------------------------------------------------

struct SignInEnv<'a> {
    snapshot: &'a AppState,
    core: &'a CoreHandle,
    egui_ctx: &'a egui::Context,
    lang: Language,
    tokens: ThemeTokens,
}

/// Render the full sign-in experience.
pub fn show(ui: &mut Ui, ctx: &mut ViewCtx<'_>, state: &mut SignInState) {
    let egui_ctx = ui.ctx().clone();
    sync_from_snapshot(state, ctx.state, &egui_ctx);

    let env = SignInEnv {
        snapshot: ctx.state,
        core: ctx.core,
        egui_ctx: &egui_ctx,
        lang: ctx.lang,
        tokens: ctx.theme.tokens,
    };

    let available = ui.available_size();
    let rail_width = RAIL_WIDTH.min(available.x.max(1.0));
    let show_hero = available.x >= HERO_MIN_WIDTH;

    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(rail_width, available.y.max(1.0)),
            Layout::top_down(egui::Align::Min),
            |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        render_rail(ui, &env, state);
                    });
            },
        );
        if show_hero {
            let hero_width = ui.available_width().max(1.0);
            ui.allocate_ui_with_layout(
                Vec2::new(hero_width, available.y.max(1.0)),
                Layout::top_down(egui::Align::Min),
                |ui| {
                    render_hero(ui, state, env.lang, env.tokens);
                },
            );
        }
    });
}

fn render_rail(ui: &mut Ui, env: &SignInEnv<'_>, state: &mut SignInState) {
    let lang = env.lang;
    let tokens = env.tokens;

    ui.add_space(8.0);
    ui.label(
        RichText::new(t(lang, "brand.freeForever"))
            .size(11.0)
            .color(tokens.success),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new(t(lang, "signIn.title"))
            .size(24.0)
            .strong()
            .color(tokens.fg_primary),
    );
    ui.label(
        RichText::new(t(lang, "signIn.subtitle"))
            .size(12.0)
            .color(tokens.fg_muted),
    );

    if !env.snapshot.engine_ready {
        ui.add_space(8.0);
        section_frame(ui, tokens, |ui| {
            ui.label(
                RichText::new(t(lang, "window.engineOffline"))
                    .strong()
                    .color(tokens.warning),
            );
        });
    }

    ui.add_space(10.0);
    render_saved_accounts(ui, env);

    ui.add_space(10.0);
    render_tabs(ui, env, state);

    if state.active_tab != AuthTab::Qr {
        state.qr_texture = None;
        state.qr_texture_url = None;
        state.qr_starting = false;
        if let Some(session_id) = env
            .snapshot
            .qr_session_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            cancel_qr_once(env.egui_ctx, env.core, session_id);
        }
    }

    ui.add_space(10.0);
    match state.active_tab {
        AuthTab::Local => render_local_tab(ui, env, state),
        AuthTab::Qr => render_qr_tab(ui, env, state),
        AuthTab::Credentials => render_credentials_tab(ui, env, state),
    }

    ui.add_space(12.0);
    ui.separator();
    ui.label(
        RichText::new(t(lang, "signIn.securityNote"))
            .size(11.0)
            .color(tokens.fg_muted),
    );
}

fn section_frame(ui: &mut Ui, tokens: ThemeTokens, contents: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(tokens.bg_surface)
        .stroke(Stroke::new(1.0, tokens.border_default))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui);
        });
}

fn render_saved_accounts(ui: &mut Ui, env: &SignInEnv<'_>) {
    let lang = env.lang;
    let tokens = env.tokens;
    if env.snapshot.saved_accounts.is_empty() {
        return;
    }
    section_frame(ui, tokens, |ui| {
        ui.label(
            RichText::new(t(lang, "signIn.savedAccounts.title"))
                .size(11.0)
                .strong()
                .color(tokens.fg_muted),
        );
        for account in &env.snapshot.saved_accounts {
            render_saved_account_row(ui, env, account);
            ui.add_space(4.0);
        }
    });
}

fn render_saved_account_row(ui: &mut Ui, env: &SignInEnv<'_>, account: &AccountProfile) {
    let lang = env.lang;
    let tokens = env.tokens;
    let display_name = if !account.persona_name.trim().is_empty() {
        account.persona_name.as_str()
    } else if !account.username.trim().is_empty() {
        account.username.as_str()
    } else {
        account.steam_id.as_str()
    };
    let mode_label = if account.mode == AUTH_MODE_LOCAL {
        "Local"
    } else {
        "Steam CM"
    };
    ui.label(
        RichText::new(display_name)
            .strong()
            .color(tokens.fg_primary),
    );
    ui.label(
        RichText::new(format!("{mode_label} • {}", account.steam_id))
            .size(10.0)
            .color(tokens.fg_muted),
    );
    ui.horizontal_wrapped(|ui| {
        if widgets::button(
            ui,
            &t(lang, "signIn.savedAccounts.switch"),
            ButtonVariant::Secondary,
            true,
        )
        .clicked()
        {
            env.core.send(Command::SwitchAccount {
                key: account.key.clone(),
            });
        }
        if widgets::button(
            ui,
            &t(lang, "signIn.savedAccounts.signOut"),
            ButtonVariant::DangerSoft,
            true,
        )
        .clicked()
        {
            env.core.send(Command::Logout {
                key: Some(account.key.clone()),
            });
        }
        if widgets::button(
            ui,
            &t(lang, "signIn.savedAccounts.remove"),
            ButtonVariant::Ghost,
            true,
        )
        .clicked()
        {
            env.core.send(Command::RemoveSavedAccount {
                key: account.key.clone(),
            });
        }
    });
}

fn render_tabs(ui: &mut Ui, env: &SignInEnv<'_>, state: &mut SignInState) {
    let previous = state.active_tab;
    let labels: Vec<String> = TAB_ORDER
        .iter()
        .map(|tab| t(env.lang, tab_label_key(*tab)))
        .collect();
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let mut index = tab_index(previous);
    if widgets::tabs(ui, &mut index, &label_refs) {
        state.active_tab = TAB_ORDER.get(index).copied().unwrap_or_default();
    }
    let next = state.active_tab;
    if previous != next {
        handle_tab_change(env, state, previous, next);
    }
}

fn handle_tab_change(
    env: &SignInEnv<'_>,
    state: &mut SignInState,
    previous: AuthTab,
    next: AuthTab,
) {
    if previous == AuthTab::Qr && next != AuthTab::Qr {
        let session_id = env
            .snapshot
            .qr_session_id
            .as_deref()
            .map(str::trim)
            .unwrap_or_default();
        if !session_id.is_empty() || state.qr_starting {
            cancel_qr_once(env.egui_ctx, env.core, session_id);
        }
        state.qr_texture = None;
        state.qr_texture_url = None;
        state.qr_starting = false;
        set_qr_suppressed(env.egui_ctx, false);
        clear_qr_cancelled(env.egui_ctx);
    }
    if previous != AuthTab::Qr && next == AuthTab::Qr {
        set_qr_suppressed(env.egui_ctx, false);
        clear_qr_cancelled(env.egui_ctx);
    }
    if previous == AuthTab::Local && next != AuthTab::Local {
        set_local_refreshed(env.egui_ctx, false);
        state.local_loading = false;
        state.connecting_local = false;
    }
}

fn render_hero(ui: &mut Ui, state: &mut SignInState, lang: Language, tokens: ThemeTokens) {
    let (rect, _) =
        ui.allocate_exact_size(ui.available_size().max(Vec2::new(1.0, 1.0)), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(18), tokens.bg_surface);
    painter.rect_stroke(
        rect,
        CornerRadius::same(18),
        Stroke::new(1.0, tokens.border_subtle),
        egui::StrokeKind::Inside,
    );

    let words = hero_words(lang);
    if words.is_empty() {
        return;
    }
    let lit = state.hero_idx % words.len();
    let mut y = rect.top() + 96.0;
    for (index, word) in words.iter().enumerate() {
        let is_lit = index == lit;
        let color = if is_lit {
            tokens.accent
        } else {
            tokens.fg_muted.gamma_multiply(0.55)
        };
        let font = FontId::proportional(if is_lit { 46.0 } else { 38.0 });
        painter.text(
            Pos2::new(rect.left() + 48.0, y),
            Align2::LEFT_CENTER,
            *word,
            font,
            color,
        );
        y += 60.0;
    }
    let caption = t(lang, "signIn.heroCaption");
    painter.text(
        Pos2::new(rect.left() + 48.0, y + 12.0),
        Align2::LEFT_TOP,
        caption,
        FontId::proportional(13.0),
        tokens.fg_muted,
    );
}

fn render_local_tab(ui: &mut Ui, env: &SignInEnv<'_>, state: &mut SignInState) {
    let lang = env.lang;
    let tokens = env.tokens;
    let snapshot = env.snapshot;

    if snapshot.engine_ready && !local_refreshed(env.egui_ctx) {
        mark_local_refresh(env.egui_ctx);
        state.local_loading = true;
        state.local_error = None;
        env.core.send(Command::RefreshLocalAccounts);
    }

    section_frame(ui, tokens, |ui| {
        ui.label(
            RichText::new(t(lang, "signIn.local.title"))
                .strong()
                .color(tokens.fg_primary),
        );
        ui.label(
            RichText::new(t(lang, "signIn.local.subtitle"))
                .size(11.0)
                .color(tokens.fg_muted),
        );
        ui.add_space(6.0);

        let status_key = if !snapshot.is_steam_installed {
            "signIn.local.steamNotInstalled"
        } else if snapshot.is_steam_running {
            "signIn.local.steamRunning"
        } else {
            "signIn.local.steamNotRunning"
        };
        let status_color = if !snapshot.is_steam_installed {
            tokens.fg_muted
        } else if snapshot.is_steam_running {
            tokens.success
        } else {
            tokens.warning
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(t(lang, status_key))
                    .size(12.0)
                    .strong()
                    .color(status_color),
            );
            if widgets::button(
                ui,
                &t(lang, "signIn.local.refreshAccounts"),
                ButtonVariant::Secondary,
                true,
            )
            .clicked()
            {
                state.local_loading = true;
                state.local_error = None;
                mark_local_refresh(env.egui_ctx);
                env.core.send(Command::RefreshLocalAccounts);
            }
        });

        if let Some(error) = state.local_error.as_deref() {
            ui.label(RichText::new(error).size(11.0).color(tokens.danger));
        }

        let mut selected = local_selected(env.egui_ctx);
        let accounts = &snapshot.local_accounts;
        if accounts.is_empty() {
            let message = if state.local_loading {
                t(lang, "common.loading")
            } else {
                t(lang, "signIn.local.emptyAccounts")
            };
            ui.add_space(8.0);
            ui.label(RichText::new(message).size(12.0).color(tokens.fg_muted));
            ui.add_space(8.0);
        } else {
            if selected.is_empty() || !accounts.iter().any(|acc| acc.steam_id == selected) {
                selected = accounts
                    .iter()
                    .find(|acc| acc.most_recent)
                    .or_else(|| accounts.first())
                    .map(|acc| acc.steam_id.clone())
                    .unwrap_or_default();
                set_local_selected(env.egui_ctx, &selected);
            }

            egui::ScrollArea::vertical()
                .id_salt("usm-signin-local-accounts")
                .max_height(224.0)
                .show(ui, |ui| {
                    for candidate in accounts {
                        let is_selected = candidate.steam_id == selected;
                        let display_name = if !candidate.persona_name.trim().is_empty() {
                            candidate.persona_name.as_str()
                        } else {
                            candidate.account_name.as_str()
                        };
                        let detail = if candidate.account_name.trim().is_empty() {
                            candidate.steam_id.clone()
                        } else {
                            format!("{} • {}", candidate.account_name, candidate.steam_id)
                        };

                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .selectable_label(
                                    is_selected,
                                    RichText::new(display_name)
                                        .strong()
                                        .color(tokens.fg_primary),
                                )
                                .clicked()
                            {
                                selected = candidate.steam_id.clone();
                                set_local_selected(env.egui_ctx, &selected);
                            }
                            if candidate.most_recent {
                                ui.label(
                                    RichText::new(t(lang, "signIn.local.mostRecent"))
                                        .size(10.0)
                                        .strong()
                                        .color(tokens.success),
                                );
                            }
                            if candidate.timestamp > 0 {
                                ui.label(
                                    RichText::new(format_unix_timestamp(candidate.timestamp))
                                        .size(10.0)
                                        .color(tokens.fg_muted),
                                );
                            }
                        });
                        ui.label(RichText::new(detail).size(10.0).color(tokens.fg_muted));
                    }
                });
            ui.add_space(6.0);
        }

        let can_connect = !selected.is_empty() && !state.connecting_local;
        let connect_label = if state.connecting_local {
            t(lang, "common.processing")
        } else {
            t(lang, "signIn.local.connectButton")
        };
        if widgets::button(ui, &connect_label, ButtonVariant::Primary, can_connect).clicked() {
            state.connecting_local = true;
            state.local_error = None;
            env.core.send(Command::SelectLocalAccount {
                steam_id: selected.clone(),
            });
        }
    });
}

fn render_qr_tab(ui: &mut Ui, env: &SignInEnv<'_>, state: &mut SignInState) {
    let lang = env.lang;
    let tokens = env.tokens;
    let snapshot = env.snapshot;

    if let Some(qr_state) = snapshot.qr_state.as_ref() {
        if qr_is_terminal(qr_state) {
            set_qr_suppressed(env.egui_ctx, true);
            if let Some(session_id) = snapshot
                .qr_session_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
            {
                cancel_qr_once(env.egui_ctx, env.core, session_id);
            }
        }
    }

    let has_session = snapshot.qr_session_id.is_some() || snapshot.qr_state.is_some();
    if snapshot.engine_ready
        && !qr_is_suppressed(env.egui_ctx)
        && qr_should_auto_start(state.active_tab, has_session, state.qr_starting)
    {
        state.qr_starting = true;
        state.qr_texture = None;
        state.qr_texture_url = None;
        set_qr_suppressed(env.egui_ctx, true);
        env.core.send(Command::BeginQrLogin);
    }

    section_frame(ui, tokens, |ui| {
        ui.label(
            RichText::new(t(lang, "signIn.qr.title"))
                .strong()
                .color(tokens.fg_primary),
        );
        ui.label(
            RichText::new(t(lang, "signIn.qr.subtitle"))
                .size(11.0)
                .color(tokens.fg_muted),
        );
        ui.add_space(8.0);

        let qr_state = snapshot.qr_state.as_ref();
        match qr_state {
            Some(QrLoginState::Waiting { .. }) | Some(QrLoginState::Scanned { .. }) => {
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::splat(QR_DISPLAY_SIZE), Sense::hover());
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, CornerRadius::same(14), Color32::WHITE);
                if let Some(handle) = state.qr_texture.as_ref() {
                    let inner = rect.shrink(10.0);
                    painter.image(
                        handle.id(),
                        inner,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                if matches!(qr_state, Some(QrLoginState::Scanned { .. })) {
                    ui.label(
                        RichText::new(t(lang, "signIn.qr.scanned"))
                            .strong()
                            .color(tokens.success),
                    );
                } else {
                    ui.label(RichText::new(t(lang, "signIn.qr.waiting")).color(tokens.fg_muted));
                }
            }
            Some(QrLoginState::Approved { .. }) => {
                ui.label(
                    RichText::new(t(lang, "signIn.qr.approved"))
                        .strong()
                        .color(tokens.success),
                );
            }
            Some(QrLoginState::Expired { message }) => {
                let text = if message.trim().is_empty() {
                    t(lang, "signIn.qr.expired")
                } else {
                    message.clone()
                };
                ui.label(RichText::new(text).color(tokens.warning));
                render_regenerate_button(ui, env, state);
            }
            Some(QrLoginState::Error { message }) => {
                let text = if message.trim().is_empty() {
                    snapshot
                        .last_error
                        .clone()
                        .unwrap_or_else(|| t(lang, "signIn.qr.expired"))
                } else {
                    message.clone()
                };
                ui.label(RichText::new(text).color(tokens.danger));
                render_regenerate_button(ui, env, state);
            }
            None => {
                let text = if state.qr_starting || snapshot.qr_session_id.is_some() {
                    t(lang, "common.loading")
                } else if let Some(error) = snapshot.last_error.as_deref() {
                    error.to_string()
                } else {
                    t(lang, "common.loading")
                };
                ui.label(RichText::new(text).color(tokens.fg_muted));
                if snapshot.last_error.is_some() && !state.qr_starting {
                    render_regenerate_button(ui, env, state);
                }
            }
        }
    });
}

fn render_regenerate_button(ui: &mut Ui, env: &SignInEnv<'_>, state: &mut SignInState) {
    if widgets::button(
        ui,
        &t(env.lang, "signIn.qr.regenerate"),
        ButtonVariant::Primary,
        true,
    )
    .clicked()
    {
        regenerate_qr(env, state);
    }
}

fn regenerate_qr(env: &SignInEnv<'_>, state: &mut SignInState) {
    let old_session = env
        .snapshot
        .qr_session_id
        .as_deref()
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    if !old_session.is_empty() {
        cancel_qr_once(env.egui_ctx, env.core, &old_session);
    }
    state.qr_texture = None;
    state.qr_texture_url = None;
    state.qr_starting = true;
    set_qr_suppressed(env.egui_ctx, true);
    env.core.send(Command::BeginQrLogin);
}

fn render_credentials_tab(ui: &mut Ui, env: &SignInEnv<'_>, state: &mut SignInState) {
    if let Some(prompt) = env.snapshot.guard_prompt.as_ref() {
        render_guard_card(ui, env, state, prompt);
    } else {
        render_credentials_form(ui, env, state);
    }
}

fn render_credentials_form(ui: &mut Ui, env: &SignInEnv<'_>, state: &mut SignInState) {
    let lang = env.lang;
    let tokens = env.tokens;
    section_frame(ui, tokens, |ui| {
        ui.label(
            RichText::new(t(lang, "signIn.credentials.usernameLabel"))
                .size(12.0)
                .strong()
                .color(tokens.fg_primary),
        );
        ui.add(
            egui::TextEdit::singleline(&mut state.username)
                .hint_text(t(lang, "signIn.credentials.usernamePlaceholder"))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(t(lang, "signIn.credentials.passwordLabel"))
                .size(12.0)
                .strong()
                .color(tokens.fg_primary),
        );
        ui.add(
            egui::TextEdit::singleline(&mut state.password)
                .password(true)
                .hint_text(t(lang, "signIn.credentials.passwordPlaceholder"))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        ui.checkbox(
            &mut state.remember,
            t(lang, "signIn.credentials.rememberLabel"),
        );

        if let Some(error) = state.cred_error.as_deref() {
            ui.add_space(4.0);
            ui.label(RichText::new(error).size(11.0).color(tokens.danger));
        }

        ui.add_space(8.0);
        let submit_label = if state.cred_submitting {
            t(lang, "signIn.credentials.submitting")
        } else {
            t(lang, "signIn.credentials.submitButton")
        };
        let enter_pressed = ui.input(|input| input.key_pressed(egui::Key::Enter));
        let clicked = widgets::button(
            ui,
            &submit_label,
            ButtonVariant::Primary,
            !state.cred_submitting,
        )
        .clicked();
        if (clicked || enter_pressed) && !state.cred_submitting {
            let username = state.username.trim();
            if !username.is_empty() && !state.password.is_empty() {
                state.cred_submitting = true;
                state.cred_error = None;
                env.core.send(Command::LoginCredentials {
                    username: username.to_string(),
                    password: state.password.clone(),
                });
            }
        }
    });
}

fn render_guard_card(
    ui: &mut Ui,
    env: &SignInEnv<'_>,
    state: &mut SignInState,
    prompt: &crate::steam::credentials::GuardPrompt,
) {
    let lang = env.lang;
    let tokens = env.tokens;
    let guard_kind = prompt.guard_kind.as_str();
    let pending_id = env.snapshot.guard_pending_id.clone().unwrap_or_default();

    section_frame(ui, tokens, |ui| {
        ui.label(
            RichText::new(t(lang, "signIn.guard.title"))
                .strong()
                .color(tokens.fg_primary),
        );
        ui.label(
            RichText::new(t(lang, guard_desc_key(guard_kind)))
                .size(11.0)
                .color(tokens.fg_muted),
        );
        if let Some(hint) = prompt
            .hint
            .as_deref()
            .map(str::trim)
            .filter(|hint| !hint.is_empty())
        {
            ui.label(
                RichText::new(tf(lang, "signIn.guard.hintLabel", &[("hint", hint)]))
                    .size(11.0)
                    .strong()
                    .color(tokens.accent),
            );
        }

        if guard_kind != "device_confirm" {
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.guard_code)
                    .hint_text(t(lang, "signIn.guard.codePlaceholder"))
                    .char_limit(8)
                    .desired_width(f32::INFINITY),
            );
            let upper = state.guard_code.to_uppercase();
            if upper != state.guard_code {
                state.guard_code = upper;
            }
        }

        if let Some(error) = state.cred_error.as_deref() {
            ui.add_space(4.0);
            ui.label(RichText::new(error).size(11.0).color(tokens.danger));
        }

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if widgets::button(
                ui,
                &t(lang, "signIn.guard.cancelButton"),
                ButtonVariant::Secondary,
                true,
            )
            .clicked()
            {
                state.guard_code.clear();
                state.guard_submitting = false;
                state.cred_error = None;
                env.core.send(Command::CancelGuard {
                    pending_id: pending_id.clone(),
                });
            }

            let can_submit = !state.guard_submitting && !pending_id.trim().is_empty();
            if widgets::button(
                ui,
                &t(lang, "signIn.guard.submitButton"),
                ButtonVariant::Primary,
                can_submit,
            )
            .clicked()
            {
                match submit_guard_payload(guard_kind, &state.guard_code) {
                    Some(code) => {
                        state.guard_submitting = true;
                        state.cred_error = None;
                        env.core.send(Command::SubmitGuardCode {
                            pending_id: pending_id.clone(),
                            code,
                        });
                    }
                    None => {
                        state.cred_error = Some(EMPTY_GUARD_CODE_MESSAGE.to_string());
                    }
                }
            }
        });
    });
}

// ---------------------------------------------------------------------------
// Pure formatting helpers
// ---------------------------------------------------------------------------

fn format_unix_timestamp(timestamp: i64) -> String {
    if timestamp <= 0 {
        return "—".to_string();
    }
    let days = timestamp.div_euclid(86_400);
    let seconds_of_day = timestamp.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = year + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::Arc;

    use crate::app::{CoreConfig, CoreHandle};
    use crate::models::LocalSteamAccountCandidate;
    use crate::steam::credentials::GuardPrompt;
    use crate::ui::fonts::apply_font;
    use crate::ui::texture_cache::TextureCache;
    use crate::ui::theme::{apply_theme, get_theme};
    use crate::ui::views::ViewCtx;
    use crate::ui::widgets::ToastStack;

    fn sample_account() -> AccountProfile {
        AccountProfile {
            key: "key-1".to_string(),
            mode: "steamkit".to_string(),
            steam_id: "76561198000000000".to_string(),
            username: "tester".to_string(),
            persona_name: "Test Persona".to_string(),
            ..AccountProfile::default()
        }
    }

    fn spawn_core() -> (tempfile::TempDir, CoreHandle) {
        let dir = tempfile::tempdir().expect("tempdir");
        let core = CoreHandle::spawn(CoreConfig {
            data_dir: dir.path().to_path_buf(),
            repaint: Arc::new(|| {}),
            auto_resume: false,
            force_file_vault: true,
        });
        (dir, core)
    }

    fn shutdown_core(mut core: CoreHandle) {
        core.shutdown(Duration::from_secs(2));
    }

    fn raw_input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 768.0))),
            ..egui::RawInput::default()
        }
    }

    fn render_sign_in(
        ctx: &egui::Context,
        core: &CoreHandle,
        data_dir: &Path,
        snapshot: &AppState,
        state: &mut SignInState,
        lang: Language,
        frames: usize,
    ) {
        let theme = get_theme("default");
        let mut textures = TextureCache::new(4);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = None;
        let mut open_sam = None;
        let mut route = crate::ui::views::AppRoute::Games;
        let mut search_open = false;
        let mut quit_requested = false;
        for _ in 0..frames {
            let mut view = ViewCtx {
                core,
                state: snapshot,
                lang,
                theme,
                textures: &mut textures,
                toasts: &mut toasts,
                open_settings: &mut open_settings,
                open_sam: &mut open_sam,
                route: &mut route,
                search_open: &mut search_open,
                quit_requested: &mut quit_requested,
                data_dir,
            };
            let output = ctx.run_ui(raw_input(), |ui| {
                show(ui, &mut view, state);
            });
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn auth_tab_default_and_display_order() {
        assert_eq!(AuthTab::default(), AuthTab::Qr);
        assert_eq!(
            TAB_ORDER,
            [AuthTab::Local, AuthTab::Qr, AuthTab::Credentials]
        );
        assert_eq!(
            t(Language::En, tab_label_key(TAB_ORDER[0])),
            "Local Steam Client"
        );
        assert_eq!(t(Language::En, tab_label_key(TAB_ORDER[1])), "QR Code");
        assert_eq!(t(Language::En, tab_label_key(TAB_ORDER[2])), "Credentials");
        assert_eq!(
            t(Language::Vi, tab_label_key(TAB_ORDER[0])),
            "Steam trên máy"
        );
        assert_eq!(t(Language::Vi, tab_label_key(TAB_ORDER[1])), "Quét mã QR");
        assert_eq!(
            t(Language::Vi, tab_label_key(TAB_ORDER[2])),
            "Tài khoản & Mật khẩu"
        );
        assert_eq!(tab_index(AuthTab::Local), 0);
        assert_eq!(tab_index(AuthTab::Qr), 1);
        assert_eq!(tab_index(AuthTab::Credentials), 2);
    }

    #[test]
    fn guard_payload_matrix() {
        assert_eq!(submit_guard_payload("device_confirm", ""), Some(None));
        assert_eq!(
            submit_guard_payload("device_confirm", " 12345 "),
            Some(None)
        );

        assert_eq!(submit_guard_payload("device_code", ""), None);
        assert_eq!(submit_guard_payload("device_code", "   "), None);
        assert_eq!(
            submit_guard_payload("device_code", "  8K4X9 "),
            Some(Some("8K4X9".to_string()))
        );
        assert_eq!(submit_guard_payload("email_code", ""), None);
        assert_eq!(
            submit_guard_payload("email_code", "\tAB12C\n"),
            Some(Some("AB12C".to_string()))
        );
        // Unknown kind behaves like device_code.
        assert_eq!(submit_guard_payload("something_new", ""), None);
        assert_eq!(
            submit_guard_payload("something_new", " xyz "),
            Some(Some("xyz".to_string()))
        );
    }

    #[test]
    fn guard_desc_keys_cover_all_kinds() {
        assert_eq!(guard_desc_key("device_code"), "signIn.guard.deviceCodeDesc");
        assert_eq!(guard_desc_key("email_code"), "signIn.guard.emailCodeDesc");
        assert_eq!(
            guard_desc_key("device_confirm"),
            "signIn.guard.deviceConfirmDesc"
        );
        assert_eq!(
            guard_desc_key("unknown_kind"),
            "signIn.guard.deviceCodeDesc"
        );
        for key in [
            guard_desc_key("device_code"),
            guard_desc_key("email_code"),
            guard_desc_key("device_confirm"),
        ] {
            assert_ne!(t(Language::En, key), key);
            assert_ne!(t(Language::Vi, key), key);
        }
    }

    #[test]
    fn qr_should_auto_start_matrix() {
        assert!(qr_should_auto_start(AuthTab::Qr, false, false));
        assert!(!qr_should_auto_start(AuthTab::Qr, true, false));
        assert!(!qr_should_auto_start(AuthTab::Qr, false, true));
        assert!(!qr_should_auto_start(AuthTab::Local, false, false));
        assert!(!qr_should_auto_start(AuthTab::Credentials, false, false));
    }

    #[test]
    fn qr_is_terminal_covers_all_states() {
        assert!(!qr_is_terminal(&QrLoginState::Waiting {
            challenge_url: "https://s.team/q/1".to_string(),
        }));
        assert!(!qr_is_terminal(&QrLoginState::Scanned {
            challenge_url: "https://s.team/q/1".to_string(),
        }));
        assert!(qr_is_terminal(&QrLoginState::Approved {
            account: sample_account(),
        }));
        assert!(qr_is_terminal(&QrLoginState::Expired {
            message: "expired".to_string(),
        }));
        assert!(qr_is_terminal(&QrLoginState::Error {
            message: "error".to_string(),
        }));
    }

    #[test]
    fn sync_qr_texture_creates_swaps_and_drops_on_cancel() {
        let ctx = egui::Context::default();
        let mut state = SignInState::default();
        let mut snapshot = AppState {
            qr_session_id: Some("session-1".to_string()),
            qr_state: Some(QrLoginState::Waiting {
                challenge_url: "https://s.team/q/1".to_string(),
            }),
            ..AppState::default()
        };

        sync_from_snapshot(&mut state, &snapshot, &ctx);
        assert_eq!(state.qr_texture_url.as_deref(), Some("https://s.team/q/1"));
        let first_handle = state.qr_texture.as_ref().expect("qr texture created");
        let first_id = first_handle.id();

        // Same URL keeps the same texture handle.
        sync_from_snapshot(&mut state, &snapshot, &ctx);
        assert_eq!(
            state.qr_texture.as_ref().map(|handle| handle.id()),
            Some(first_id)
        );

        // URL change drops the old texture and creates a new one.
        snapshot.qr_state = Some(QrLoginState::Scanned {
            challenge_url: "https://s.team/q/2".to_string(),
        });
        sync_from_snapshot(&mut state, &snapshot, &ctx);
        assert_eq!(state.qr_texture_url.as_deref(), Some("https://s.team/q/2"));
        let second_id = state.qr_texture.as_ref().expect("replacement texture").id();
        assert_ne!(first_id, second_id);

        // Cancel / snapshot cleared drops the texture.
        snapshot.qr_session_id = None;
        snapshot.qr_state = None;
        sync_from_snapshot(&mut state, &snapshot, &ctx);
        assert!(state.qr_texture.is_none());
        assert!(state.qr_texture_url.is_none());
    }

    #[test]
    fn sync_qr_texture_drops_on_all_terminal_states() {
        let ctx = egui::Context::default();
        for terminal in [
            QrLoginState::Approved {
                account: sample_account(),
            },
            QrLoginState::Expired {
                message: "expired".to_string(),
            },
            QrLoginState::Error {
                message: "failed".to_string(),
            },
        ] {
            let mut state = SignInState::default();
            let mut snapshot = AppState {
                qr_session_id: Some("session-x".to_string()),
                qr_state: Some(QrLoginState::Waiting {
                    challenge_url: "https://s.team/q/x".to_string(),
                }),
                ..AppState::default()
            };
            sync_from_snapshot(&mut state, &snapshot, &ctx);
            assert!(state.qr_texture.is_some());

            snapshot.qr_state = Some(terminal);
            sync_from_snapshot(&mut state, &snapshot, &ctx);
            assert!(state.qr_texture.is_none());
            assert!(state.qr_texture_url.is_none());
        }
    }

    #[test]
    fn sync_qr_drops_texture_when_tab_is_not_qr() {
        let ctx = egui::Context::default();
        let mut state = SignInState {
            active_tab: AuthTab::Credentials,
            ..SignInState::default()
        };
        let snapshot = AppState {
            qr_session_id: Some("session-1".to_string()),
            qr_state: Some(QrLoginState::Waiting {
                challenge_url: "https://s.team/q/1".to_string(),
            }),
            ..AppState::default()
        };
        sync_from_snapshot(&mut state, &snapshot, &ctx);
        assert!(state.qr_texture.is_none());
        assert!(state.qr_texture_url.is_none());
    }

    #[test]
    fn sync_resets_qr_starting_on_session_or_error() {
        let ctx = egui::Context::default();

        let mut state = SignInState {
            qr_starting: true,
            ..SignInState::default()
        };
        let empty = AppState::default();
        sync_from_snapshot(&mut state, &empty, &ctx);
        assert!(state.qr_starting, "still waiting for Core to respond");

        let waiting = AppState {
            qr_session_id: Some("s1".to_string()),
            qr_state: Some(QrLoginState::Waiting {
                challenge_url: "https://s.team/q/1".to_string(),
            }),
            ..AppState::default()
        };
        sync_from_snapshot(&mut state, &waiting, &ctx);
        assert!(!state.qr_starting);

        let mut errored = SignInState {
            qr_starting: true,
            ..SignInState::default()
        };
        let error = AppState {
            last_error: Some("cannot connect".to_string()),
            ..AppState::default()
        };
        sync_from_snapshot(&mut errored, &error, &ctx);
        assert!(!errored.qr_starting);
    }

    #[test]
    fn sync_clears_guard_code_on_new_sequence_and_resets_submitting() {
        let ctx = egui::Context::default();
        let mut state = SignInState {
            active_tab: AuthTab::Credentials,
            guard_code: "OLD".to_string(),
            guard_submitting: true,
            cred_submitting: true,
            last_guard_sequence: Some(1),
            ..SignInState::default()
        };
        let snapshot = AppState {
            guard_prompt: Some(GuardPrompt {
                guard_kind: "email_code".to_string(),
                hint: Some("t***@example.com".to_string()),
                sequence: 2,
            }),
            guard_pending_id: Some("pending-2".to_string()),
            ..AppState::default()
        };
        sync_from_snapshot(&mut state, &snapshot, &ctx);
        assert_eq!(state.last_guard_sequence, Some(2));
        assert!(state.guard_code.is_empty());
        assert!(!state.guard_submitting);
        assert!(!state.cred_submitting);

        // Same sequence keeps the user's draft.
        state.guard_code = "NEW".to_string();
        sync_from_snapshot(&mut state, &snapshot, &ctx);
        assert_eq!(state.guard_code, "NEW");
    }

    #[test]
    fn sync_resets_submitting_and_surfaces_credentials_error() {
        let ctx = egui::Context::default();
        let mut state = SignInState {
            active_tab: AuthTab::Credentials,
            cred_submitting: true,
            password: "secret".to_string(),
            ..SignInState::default()
        };
        let snapshot = AppState {
            last_error: Some("Invalid credentials".to_string()),
            ..AppState::default()
        };
        sync_from_snapshot(&mut state, &snapshot, &ctx);
        assert!(!state.cred_submitting);
        assert_eq!(state.cred_error.as_deref(), Some("Invalid credentials"));
        // Password is kept for a retry (only cleared after authentication).
        assert_eq!(state.password, "secret");

        // Guard prompt disappearing resets guard submitting and draft.
        let mut guard_state = SignInState {
            active_tab: AuthTab::Credentials,
            guard_code: "ABC".to_string(),
            guard_submitting: true,
            last_guard_sequence: Some(4),
            ..SignInState::default()
        };
        let cleared = AppState::default();
        sync_from_snapshot(&mut guard_state, &cleared, &ctx);
        assert!(!guard_state.guard_submitting);
        assert!(guard_state.guard_code.is_empty());
        assert_eq!(guard_state.last_guard_sequence, None);
    }

    #[test]
    fn sync_clears_password_after_authentication() {
        let ctx = egui::Context::default();
        let mut state = SignInState {
            active_tab: AuthTab::Credentials,
            username: "tester".to_string(),
            password: "secret".to_string(),
            cred_submitting: true,
            cred_error: Some("old".to_string()),
            ..SignInState::default()
        };
        let snapshot = AppState {
            active_account: Some(sample_account()),
            ..AppState::default()
        };
        sync_from_snapshot(&mut state, &snapshot, &ctx);
        assert!(state.password.is_empty());
        assert!(!state.cred_submitting);
        assert!(state.cred_error.is_none());
    }

    #[test]
    fn format_unix_timestamp_is_utc() {
        assert_eq!(format_unix_timestamp(0), "—");
        assert_eq!(format_unix_timestamp(-5), "—");
        assert_eq!(format_unix_timestamp(1_700_000_000), "2023-11-14 22:13 UTC");
    }

    #[test]
    fn headless_show_renders_default_unauthenticated_snapshot() {
        let (dir, core) = spawn_core();
        let ctx = egui::Context::default();
        let theme = get_theme("default");
        apply_theme(&ctx, theme, false);
        apply_font(&ctx, "be-vietnam-pro");

        let snapshot = AppState::default();
        let mut state = SignInState::default();
        render_sign_in(
            &ctx,
            &core,
            dir.path(),
            &snapshot,
            &mut state,
            Language::Vi,
            2,
        );
        // Engine is offline in the default snapshot, so no QR command was sent.
        assert!(!state.qr_starting);
        assert!(state.qr_texture.is_none());
        shutdown_core(core);
    }

    #[test]
    fn headless_show_renders_local_accounts_with_most_recent_badge() {
        let (dir, core) = spawn_core();
        let ctx = egui::Context::default();
        let theme = get_theme("default");
        apply_theme(&ctx, theme, false);
        apply_font(&ctx, "be-vietnam-pro");

        let snapshot = AppState {
            engine_ready: false,
            is_steam_installed: true,
            is_steam_running: true,
            local_accounts: vec![
                LocalSteamAccountCandidate {
                    steam_id: "76561198000000001".to_string(),
                    account_name: "recent".to_string(),
                    persona_name: "Recent Persona".to_string(),
                    avatar_url: None,
                    most_recent: true,
                    timestamp: 1_700_000_000,
                },
                LocalSteamAccountCandidate {
                    steam_id: "76561198000000002".to_string(),
                    account_name: "older".to_string(),
                    persona_name: "Older Persona".to_string(),
                    avatar_url: None,
                    most_recent: false,
                    timestamp: 1_600_000_000,
                },
            ],
            ..AppState::default()
        };
        let mut state = SignInState {
            active_tab: AuthTab::Local,
            ..SignInState::default()
        };
        render_sign_in(
            &ctx,
            &core,
            dir.path(),
            &snapshot,
            &mut state,
            Language::En,
            2,
        );
        // Default selection prefers the most recent candidate.
        assert_eq!(local_selected(&ctx), "76561198000000001");
        shutdown_core(core);
    }

    #[test]
    fn headless_show_renders_qr_waiting_snapshot() {
        let (dir, core) = spawn_core();
        let ctx = egui::Context::default();
        let theme = get_theme("default");
        apply_theme(&ctx, theme, false);
        apply_font(&ctx, "be-vietnam-pro");

        let snapshot = AppState {
            engine_ready: false,
            qr_session_id: Some("qr-session".to_string()),
            qr_state: Some(QrLoginState::Waiting {
                challenge_url: "https://s.team/q/1234567890".to_string(),
            }),
            ..AppState::default()
        };
        let mut state = SignInState::default();
        render_sign_in(
            &ctx,
            &core,
            dir.path(),
            &snapshot,
            &mut state,
            Language::Vi,
            2,
        );
        assert!(state.qr_texture.is_some());
        assert_eq!(
            state.qr_texture_url.as_deref(),
            Some("https://s.team/q/1234567890")
        );
        shutdown_core(core);
    }

    #[test]
    fn headless_show_renders_guard_prompt_variants() {
        let (dir, core) = spawn_core();
        for guard_kind in ["device_code", "email_code", "device_confirm"] {
            let ctx = egui::Context::default();
            let theme = get_theme("default");
            apply_theme(&ctx, theme, false);
            apply_font(&ctx, "be-vietnam-pro");

            let snapshot = AppState {
                guard_prompt: Some(GuardPrompt {
                    guard_kind: guard_kind.to_string(),
                    hint: Some("a***@example.com".to_string()),
                    sequence: 1,
                }),
                guard_pending_id: Some("pending-1".to_string()),
                ..AppState::default()
            };
            let mut state = SignInState {
                active_tab: AuthTab::Credentials,
                guard_code: "DRAFT".to_string(),
                ..SignInState::default()
            };
            render_sign_in(
                &ctx,
                &core,
                dir.path(),
                &snapshot,
                &mut state,
                Language::En,
                2,
            );
            assert_eq!(state.last_guard_sequence, Some(1));
            // The initial sync clears any stale draft for a new prompt sequence.
            assert!(state.guard_code.is_empty());
        }
        shutdown_core(core);
    }

    #[test]
    fn headless_show_renders_saved_accounts() {
        let (dir, core) = spawn_core();
        let ctx = egui::Context::default();
        let theme = get_theme("default");
        apply_theme(&ctx, theme, false);
        apply_font(&ctx, "be-vietnam-pro");

        let snapshot = AppState {
            saved_accounts: vec![sample_account()],
            ..AppState::default()
        };
        let mut state = SignInState::default();
        render_sign_in(
            &ctx,
            &core,
            dir.path(),
            &snapshot,
            &mut state,
            Language::En,
            1,
        );
        shutdown_core(core);
    }
}
