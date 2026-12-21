//! Settings overlay: General, Appearance, Discord RPC, Steam API & Cookies,
//! FAQ and About tabs.

use std::cell::Cell;
use std::sync::OnceLock;
use std::time::Instant;

use eframe::egui::{self, Color32, CornerRadius, FontId, RichText, Sense, Stroke, StrokeKind, Ui};

use crate::app::commands::PreferencesPatch;
use crate::app::{Command, ToastKind};
use crate::models::GameItem;
use crate::services::search::filter_games;
use crate::ui::ambient::{
    decide_repaint, paint_background, AmbientConfig, AmbientDecision, AmbientGating,
};
use crate::ui::background::{
    pick_background_file, process_background_file, resolve_background_path,
};
use crate::ui::fonts::{all_fonts, resolve_font, FontOption};
use crate::ui::i18n::{faq_items, lang_code, language_options, pillars, t, Language};
use crate::ui::state::TOAST_DURATION;
use crate::ui::theme::{animated_presets, color_presets, get_theme, ThemeId, ThemePreset};
use crate::ui::views::{SettingsTab, ViewCtx};
use crate::ui::widgets::{self, button, toggle_switch, ButtonVariant};

const DISCORD_DEVELOPER_PORTAL_URL: &str = "https://discord.com/developers/applications";
const STEAM_API_KEY_URL: &str = "https://steamcommunity.com/dev/apikey";
const AUTHOR_GITHUB_URL: &str = "https://github.com/uziii2208";
const DEFAULT_DISCORD_STATE: &str = "Đang chơi trên Steam";

/// Local UI state for the settings overlay.
#[derive(Default)]
pub struct SettingsState {
    pub api_key_draft: String,
    pub session_id_draft: String,
    pub login_secure_draft: String,
    pub clear_secrets_requested: bool,
    pub discord_state_draft: String,
    pub discord_client_id_draft: String,
    pub discord_game_query: String,
    pub open_faq_idx: usize,
    pub hovered_theme: Option<ThemeId>,
    pub intensity_draft: f32,
    pub background_error: Option<String>,
    pub drafts_initialized_for: Option<String>,
}

/// Build a preferences patch for the Steam API key and community cookies.
///
/// With `clear == true` all three secret prefs are cleared. Otherwise blank
/// drafts preserve the stored value and non-blank drafts are trimmed and set.
pub fn build_steam_api_patch(
    api_key_draft: &str,
    session_draft: &str,
    login_secure_draft: &str,
    clear: bool,
) -> PreferencesPatch {
    if clear {
        return PreferencesPatch {
            steam_web_api_key: Some(None),
            steam_session_id_cookie: Some(None),
            steam_login_secure_cookie: Some(None),
            ..PreferencesPatch::default()
        };
    }

    let draft_value = |draft: &str| -> Option<Option<String>> {
        let trimmed = draft.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(Some(trimmed.to_string()))
        }
    };

    PreferencesPatch {
        steam_web_api_key: draft_value(api_key_draft),
        steam_session_id_cookie: draft_value(session_draft),
        steam_login_secure_cookie: draft_value(login_secure_draft),
        ..PreferencesPatch::default()
    }
}

/// Build a preferences patch for the Discord RPC settings form.
pub fn build_discord_patch(
    enabled: bool,
    mode: &str,
    custom_app_id: Option<i32>,
    custom_state: &str,
    show_button: bool,
    client_id: &str,
) -> PreferencesPatch {
    let mode_patch = match mode {
        "auto" | "custom" => Some(mode.to_string()),
        _ => None,
    };
    let optional_text = |value: &str| -> Option<Option<String>> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            Some(None)
        } else {
            Some(Some(trimmed.to_string()))
        }
    };

    PreferencesPatch {
        discord_rpc_enabled: Some(enabled),
        discord_rpc_mode: mode_patch,
        discord_rpc_custom_app_id: custom_app_id.filter(|id| *id > 0).map(Some),
        discord_rpc_custom_state: optional_text(custom_state),
        discord_rpc_show_button: Some(show_button),
        discord_rpc_client_id: optional_text(client_id),
        ..PreferencesPatch::default()
    }
}

/// Resolve which theme the Appearance preview stage should render.
pub fn preview_theme_id(current: &str, hovered: Option<ThemeId>) -> ThemeId {
    hovered.unwrap_or_else(|| ThemeId::parse(current).unwrap_or(ThemeId::Default))
}

static SETTINGS_TAB_LABELS_VI: OnceLock<[String; 6]> = OnceLock::new();
static SETTINGS_TAB_LABELS_EN: OnceLock<[String; 6]> = OnceLock::new();

const SETTINGS_TAB_KEYS: [&str; 6] = [
    "settings.tabs.general",
    "settings.tabs.appearance",
    "settings.tabs.discord",
    "settings.tabs.steamApi",
    "settings.tabs.faq",
    "settings.tabs.about",
];

/// Localized labels of the six settings tabs, in display order.
pub fn settings_tab_labels(lang: Language) -> [&'static str; 6] {
    let cache = match lang {
        Language::Vi => &SETTINGS_TAB_LABELS_VI,
        Language::En => &SETTINGS_TAB_LABELS_EN,
    };
    let labels = cache.get_or_init(|| SETTINGS_TAB_KEYS.map(|key| t(lang, key)));
    [
        labels[0].as_str(),
        labels[1].as_str(),
        labels[2].as_str(),
        labels[3].as_str(),
        labels[4].as_str(),
        labels[5].as_str(),
    ]
}

/// Status text for a stored secret without ever exposing its value.
pub fn mask_secret_indicator(set: bool, lang: Language) -> String {
    if set {
        format!("{} • ••••••••", t(lang, "common.saved"))
    } else {
        t(lang, "common.none")
    }
}

fn tab_index(tab: SettingsTab) -> usize {
    match tab {
        SettingsTab::General => 0,
        SettingsTab::Appearance => 1,
        SettingsTab::Discord => 2,
        SettingsTab::SteamApi => 3,
        SettingsTab::Faq => 4,
        SettingsTab::About => 5,
    }
}

fn tab_from_index(index: usize) -> SettingsTab {
    match index {
        0 => SettingsTab::General,
        1 => SettingsTab::Appearance,
        2 => SettingsTab::Discord,
        3 => SettingsTab::SteamApi,
        4 => SettingsTab::Faq,
        _ => SettingsTab::About,
    }
}

fn clear_secret_drafts(state: &mut SettingsState) {
    state.api_key_draft.clear();
    state.session_id_draft.clear();
    state.login_secure_draft.clear();
}

fn initialize_drafts(ctx: &ViewCtx<'_>, state: &mut SettingsState) {
    let scope = ctx
        .state
        .active_account
        .as_ref()
        .map(|account| account.key.clone())
        .unwrap_or_default();
    if state.drafts_initialized_for.as_deref() == Some(scope.as_str()) {
        return;
    }

    let prefs = &ctx.state.preferences;
    state.discord_state_draft = prefs
        .discord_rpc_custom_state
        .clone()
        .unwrap_or_else(|| DEFAULT_DISCORD_STATE.to_string());
    state.discord_client_id_draft = prefs.discord_rpc_client_id.clone().unwrap_or_default();
    state.intensity_draft = (prefs.ambient_intensity as f32).clamp(0.0, 1.0);
    state.discord_game_query.clear();
    state.clear_secrets_requested = false;
    state.background_error = None;
    state.hovered_theme = None;
    clear_secret_drafts(state);
    state.drafts_initialized_for = Some(scope);
}

/// Settings overlay entry point.
pub fn show(ui: &mut egui::Ui, ctx: &mut ViewCtx<'_>, state: &mut SettingsState) {
    let egui_ctx = ui.ctx().clone();
    let lang = ctx.lang;
    initialize_drafts(ctx, state);

    if !matches!(ctx.open_settings, Some(SettingsTab::Appearance)) {
        state.hovered_theme = None;
    }

    let close_requested = Cell::new(false);
    // While the clear-secrets confirmation modal is open, Escape belongs to
    // that inner confirm modal (cancel confirm), not the whole overlay. Consume
    // it up front so neither the overlay modal's own Escape handling nor its
    // close callback can close the whole settings overlay.
    let mut escape_cancelled_confirm = false;
    if state.clear_secrets_requested
        && egui_ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        state.clear_secrets_requested = false;
        escape_cancelled_confirm = true;
    }
    if !escape_cancelled_confirm
        && !state.clear_secrets_requested
        && egui_ctx.input(|input| input.key_pressed(egui::Key::Escape))
    {
        close_requested.set(true);
    }

    let title = t(lang, "settings.title");
    widgets::modal(
        &egui_ctx,
        "settings-overlay",
        &title,
        || close_requested.set(true),
        |ui| {
            ui.set_min_width(480.0);
            ui.label(RichText::new(t(lang, "settings.subtitle")).small().weak());
            ui.add_space(8.0);

            let mut active_tab = ctx.open_settings.unwrap_or(SettingsTab::General);
            let labels = settings_tab_labels(lang);
            let mut tab_idx = tab_index(active_tab);
            let changed = egui::ScrollArea::horizontal()
                .id_salt("settings-tabs-scroll")
                .show(ui, |ui| widgets::tabs(ui, &mut tab_idx, &labels))
                .inner;
            if changed {
                active_tab = tab_from_index(tab_idx);
                *ctx.open_settings = Some(active_tab);
            }
            ui.separator();

            egui::ScrollArea::vertical()
                .id_salt("settings-content-scroll")
                .max_height(480.0)
                .show(ui, |ui| match active_tab {
                    SettingsTab::General => render_general(ui, ctx, state),
                    SettingsTab::Appearance => render_appearance(ui, ctx, state),
                    SettingsTab::Discord => render_discord(ui, ctx, state),
                    SettingsTab::SteamApi => render_steam_api(ui, ctx, state),
                    SettingsTab::Faq => render_faq(ui, state, lang),
                    SettingsTab::About => render_about(ui, ctx, lang),
                });

            ui.separator();
            if button(ui, &t(lang, "common.close"), ButtonVariant::Secondary, true).clicked() {
                close_requested.set(true);
            }
        },
    );

    if close_requested.get() {
        *ctx.open_settings = None;
        clear_secret_drafts(state);
        state.clear_secrets_requested = false;
        state.background_error = None;
        state.hovered_theme = None;
        state.drafts_initialized_for = None;
    }
}

fn card_frame(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let visuals = ui.visuals().clone();
    egui::Frame::new()
        .fill(visuals.widgets.inactive.weak_bg_fill)
        .stroke(Stroke::new(1.0, visuals.widgets.inactive.bg_stroke.color))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(12))
        .show(ui, contents);
    ui.add_space(8.0);
}

fn text_field(ui: &mut Ui, id: &str, value: &mut String, hint: &str) -> egui::Response {
    let width = ui.available_width().max(120.0);
    ui.add(
        egui::TextEdit::singleline(value)
            .id_salt(id)
            .hint_text(hint.to_string())
            .desired_width(width),
    )
}

fn password_field(ui: &mut Ui, id: &str, value: &mut String, hint: &str) -> egui::Response {
    let width = ui.available_width().max(120.0);
    ui.add(
        egui::TextEdit::singleline(value)
            .id_salt(id)
            .password(true)
            .hint_text(hint.to_string())
            .desired_width(width),
    )
}

fn choice_button(ui: &mut Ui, label: &str, selected: bool) -> bool {
    let variant = if selected {
        ButtonVariant::Primary
    } else {
        ButtonVariant::Secondary
    };
    button(ui, label, variant, true).clicked()
}

fn render_general(ui: &mut Ui, ctx: &mut ViewCtx<'_>, _state: &mut SettingsState) {
    let lang = ctx.lang;
    let current_lang = lang_code(ctx.lang);
    card_frame(ui, |ui| {
        ui.label(RichText::new(t(lang, "settings.general.languageLabel")).strong());
        ui.label(
            RichText::new(t(lang, "settings.general.languageDesc"))
                .small()
                .weak(),
        );
        ui.horizontal_wrapped(|ui| {
            for option in language_options() {
                let selected = current_lang == option.id;
                if choice_button(ui, option.native_label, selected) && !selected {
                    ctx.core.send(Command::UpdatePreferences {
                        patch: PreferencesPatch {
                            language: Some(option.id.to_string()),
                            ..PreferencesPatch::default()
                        },
                    });
                }
            }
        });
    });

    let card_style = ctx.state.preferences.card_style.clone();
    card_frame(ui, |ui| {
        ui.label(RichText::new(t(lang, "settings.general.cardStyleLabel")).strong());
        ui.label(
            RichText::new(t(lang, "settings.general.cardStyleDesc"))
                .small()
                .weak(),
        );
        ui.horizontal_wrapped(|ui| {
            for (value, key) in [
                ("cover", "settings.general.cardStyleCover"),
                ("banner", "settings.general.cardStyleBanner"),
            ] {
                let selected = card_style == value;
                if choice_button(ui, &t(lang, key), selected) && !selected {
                    ctx.core.send(Command::UpdatePreferences {
                        patch: PreferencesPatch {
                            card_style: Some(value.to_string()),
                            ..PreferencesPatch::default()
                        },
                    });
                }
            }
        });
    });

    let anti_away = ctx.state.preferences.anti_away;
    let close_to_tray = ctx.state.preferences.close_to_tray;
    let start_minimized = ctx.state.preferences.start_minimized;
    let disable_tooltips = ctx.state.preferences.disable_tooltips;
    card_frame(ui, |ui| {
        if toggle_switch(
            ui,
            anti_away,
            &t(lang, "settings.general.antiAwayLabel"),
            Some(&t(lang, "settings.general.antiAwayDesc")),
        ) {
            ctx.core.send(Command::UpdatePreferences {
                patch: PreferencesPatch {
                    anti_away: Some(!anti_away),
                    ..PreferencesPatch::default()
                },
            });
        }
        ui.separator();
        if toggle_switch(
            ui,
            close_to_tray,
            &t(lang, "settings.general.closeToTrayLabel"),
            Some(&t(lang, "settings.general.closeToTrayDesc")),
        ) {
            ctx.core.send(Command::UpdatePreferences {
                patch: PreferencesPatch {
                    close_to_tray: Some(!close_to_tray),
                    ..PreferencesPatch::default()
                },
            });
        }
        ui.separator();
        if toggle_switch(
            ui,
            start_minimized,
            &t(lang, "settings.general.startMinimizedLabel"),
            Some(&t(lang, "settings.general.startMinimizedDesc")),
        ) {
            ctx.core.send(Command::UpdatePreferences {
                patch: PreferencesPatch {
                    start_minimized: Some(!start_minimized),
                    ..PreferencesPatch::default()
                },
            });
        }
        ui.separator();
        if toggle_switch(
            ui,
            disable_tooltips,
            &t(lang, "settings.general.disableTooltipsLabel"),
            Some(&t(lang, "settings.general.disableTooltipsDesc")),
        ) {
            ctx.core.send(Command::UpdatePreferences {
                patch: PreferencesPatch {
                    disable_tooltips: Some(!disable_tooltips),
                    ..PreferencesPatch::default()
                },
            });
        }
    });
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let lerp = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}

fn sample_three(colors: &[Color32; 3], t: f32) -> Color32 {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if t < 0.5 {
        lerp_color(colors[0], colors[1], t * 2.0)
    } else {
        lerp_color(colors[1], colors[2], (t - 0.5) * 2.0)
    }
}

fn paint_swatch_gradient(
    painter: &egui::Painter,
    rect: egui::Rect,
    colors: [Color32; 3],
    radius: CornerRadius,
) {
    if !rect.is_positive() {
        return;
    }
    let clip = painter.with_clip_rect(rect);
    let strips = 24usize;
    for i in 0..strips {
        let start = i as f32 / strips as f32;
        let end = (i + 1) as f32 / strips as f32;
        let color = sample_three(&colors, (start + end) * 0.5);
        let strip = egui::Rect::from_min_max(
            egui::pos2(rect.left() + rect.width() * start, rect.top()),
            egui::pos2(rect.left() + rect.width() * end, rect.bottom()),
        );
        clip.rect_filled(strip, CornerRadius::ZERO, color);
    }
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, Color32::from_white_alpha(24)),
        StrokeKind::Inside,
    );
}

fn localized_theme_name(preset: &ThemePreset, lang: Language) -> &'static str {
    match lang {
        Language::Vi => preset.name_vi,
        Language::En => preset.name_en,
    }
}

fn localized_theme_desc(preset: &ThemePreset, lang: Language) -> &'static str {
    match lang {
        Language::Vi => preset.description_vi,
        Language::En => preset.description_en,
    }
}

fn theme_card(
    ui: &mut Ui,
    preset: &ThemePreset,
    selected: bool,
    lang: Language,
    width: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 86.0), Sense::click());
    let visuals = ui.visuals().clone();
    let fill = if selected {
        visuals.selection.bg_fill.gamma_multiply(0.22)
    } else if response.hovered() {
        visuals.widgets.hovered.weak_bg_fill
    } else {
        visuals.widgets.inactive.weak_bg_fill
    };
    let stroke_color = if selected {
        visuals.selection.bg_fill
    } else {
        visuals.widgets.inactive.bg_stroke.color
    };
    let painter = ui.painter_at(rect);
    let corner = CornerRadius::same(10);
    painter.rect_filled(rect, corner, fill);
    painter.rect_stroke(
        rect,
        corner,
        Stroke::new(1.0, stroke_color),
        StrokeKind::Inside,
    );

    let swatch_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 8.0, rect.top() + 8.0),
        egui::pos2(rect.right() - 8.0, rect.top() + 32.0),
    );
    paint_swatch_gradient(&painter, swatch_rect, preset.swatch, CornerRadius::same(6));

    if selected {
        painter.text(
            egui::pos2(rect.right() - 14.0, rect.top() + 38.0),
            egui::Align2::RIGHT_TOP,
            "✓",
            FontId::proportional(14.0),
            visuals.selection.bg_fill,
        );
    }

    let text_painter = painter.with_clip_rect(rect);
    text_painter.text(
        egui::pos2(rect.left() + 10.0, rect.top() + 39.0),
        egui::Align2::LEFT_TOP,
        localized_theme_name(preset, lang),
        FontId::proportional(12.0),
        visuals.strong_text_color(),
    );
    let desc_galley = text_painter.layout(
        localized_theme_desc(preset, lang).to_string(),
        FontId::proportional(10.0),
        visuals.weak_text_color(),
        (width - 20.0).max(20.0),
    );
    text_painter.galley(
        egui::pos2(rect.left() + 10.0, rect.top() + 56.0),
        desc_galley,
        visuals.weak_text_color(),
    );

    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn font_card(
    ui: &mut Ui,
    option: &FontOption,
    selected: bool,
    sample: &str,
    width: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 48.0), Sense::click());
    let visuals = ui.visuals().clone();
    let fill = if selected {
        visuals.selection.bg_fill.gamma_multiply(0.22)
    } else if response.hovered() {
        visuals.widgets.hovered.weak_bg_fill
    } else {
        visuals.widgets.inactive.weak_bg_fill
    };
    let stroke_color = if selected {
        visuals.selection.bg_fill
    } else {
        visuals.widgets.inactive.bg_stroke.color
    };
    let painter = ui.painter_at(rect);
    let corner = CornerRadius::same(10);
    painter.rect_filled(rect, corner, fill);
    painter.rect_stroke(
        rect,
        corner,
        Stroke::new(1.0, stroke_color),
        StrokeKind::Inside,
    );

    let text_painter = painter.with_clip_rect(rect);
    text_painter.text(
        egui::pos2(rect.left() + 10.0, rect.top() + 8.0),
        egui::Align2::LEFT_TOP,
        option.label,
        FontId::proportional(12.0),
        visuals.strong_text_color(),
    );
    text_painter.text(
        egui::pos2(rect.left() + 10.0, rect.top() + 27.0),
        egui::Align2::LEFT_TOP,
        sample,
        FontId::proportional(10.0),
        visuals.weak_text_color(),
    );
    if selected {
        text_painter.text(
            egui::pos2(rect.right() - 12.0, rect.top() + 8.0),
            egui::Align2::RIGHT_TOP,
            "✓",
            FontId::proportional(13.0),
            visuals.selection.bg_fill,
        );
    }
    let _ = width;
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn render_theme_section(
    ui: &mut Ui,
    ctx: &mut ViewCtx<'_>,
    presets: &[&'static ThemePreset],
    current_theme: &str,
    lang: Language,
    track_hover: bool,
    hovered_now: &mut Option<ThemeId>,
) {
    let avail = ui.available_width().max(220.0);
    let card_w = ((avail - 10.0) / 2.0).max(170.0);
    ui.horizontal_wrapped(|ui| {
        for preset in presets {
            let selected = current_theme == preset.id.as_str();
            let response = theme_card(ui, preset, selected, lang, card_w);
            if track_hover && response.hovered() {
                *hovered_now = Some(preset.id);
            }
            if response.clicked() && !selected {
                ctx.core.send(Command::UpdatePreferences {
                    patch: PreferencesPatch {
                        theme: Some(preset.id.as_str().to_string()),
                        ..PreferencesPatch::default()
                    },
                });
            }
        }
    });
}

fn preview_fps(prefs_fps: i32) -> u32 {
    match prefs_fps {
        24 | 30 | 60 => prefs_fps as u32,
        _ => 30,
    }
}

fn preview_gating(ui: &Ui) -> AmbientGating {
    let (focused, minimized, occluded) = ui.input(|input| {
        let viewport = input.viewport();
        (
            viewport.focused.unwrap_or(true),
            viewport.minimized.unwrap_or(false),
            viewport.occluded.unwrap_or(false),
        )
    });
    AmbientGating {
        focused,
        minimized,
        hidden: occluded,
    }
}

/// Repaint cadence for the animated Appearance preview, gated on viewport
/// focus/minimized/visibility so the preview never wakes a minimized/hidden
/// window.
fn preview_repaint_delay(
    config: &AmbientConfig,
    gating: AmbientGating,
) -> Option<std::time::Duration> {
    match decide_repaint(config, gating) {
        AmbientDecision::Paint { repaint_after } => Some(repaint_after),
        AmbientDecision::StaticNoRepaint => None,
    }
}

fn render_preview_stage(
    ui: &mut Ui,
    ctx: &mut ViewCtx<'_>,
    state: &mut SettingsState,
    preview_id: ThemeId,
    lang: Language,
) {
    let width = ui.available_width().max(200.0);
    let (rect, _response) = ui.allocate_exact_size(egui::vec2(width, 140.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let preset = get_theme(preview_id.as_str());
    let custom_bg = ctx
        .state
        .preferences
        .custom_background_data_url
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty());
    let fps = preview_fps(ctx.state.preferences.ambient_fps);

    if let Some(shader) = preview_id.shader_id() {
        let config = AmbientConfig {
            theme: preview_id,
            shader: Some(shader),
            intensity: state.intensity_draft.clamp(0.0, 1.0),
            fps,
            interactive: ctx.state.preferences.ambient_interactive,
            force_motion: true,
            has_custom_background: custom_bg,
        };
        let time = ui.input(|input| input.time) as f32;
        let pointer = ui
            .input(|input| input.pointer.hover_pos())
            .map(|pos| {
                let rel = pos - rect.min;
                egui::vec2(
                    (rel.x / rect.width().max(1.0)).clamp(0.0, 1.0),
                    1.0 - (rel.y / rect.height().max(1.0)).clamp(0.0, 1.0),
                )
            })
            .unwrap_or(egui::Vec2::splat(0.5));
        paint_background(
            &painter,
            rect,
            shader,
            time,
            config.intensity,
            pointer,
            config.interactive,
        );
        if let Some(delay) = preview_repaint_delay(&config, preview_gating(ui)) {
            ui.ctx().request_repaint_after(delay);
        }
    } else {
        let colors = [
            preset.tokens.bg_canvas,
            preset.swatch[1],
            preset.tokens.accent,
        ];
        paint_swatch_gradient(&painter, rect, colors, CornerRadius::same(10));
    }

    let band = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 58.0), rect.max);
    let clipped = painter.with_clip_rect(rect);
    clipped.rect_filled(band, CornerRadius::ZERO, Color32::from_black_alpha(150));
    clipped.text(
        egui::pos2(rect.left() + 12.0, rect.top() + 10.0),
        egui::Align2::LEFT_TOP,
        t(lang, "settings.appearance.previewStageBadge"),
        FontId::proportional(11.0),
        Color32::from_white_alpha(220),
    );
    clipped.text(
        egui::pos2(rect.right() - 12.0, rect.top() + 10.0),
        egui::Align2::RIGHT_TOP,
        t(lang, "settings.appearance.previewCursorHint"),
        FontId::proportional(10.0),
        Color32::from_white_alpha(200),
    );
    clipped.text(
        egui::pos2(rect.left() + 12.0, rect.bottom() - 34.0),
        egui::Align2::LEFT_BOTTOM,
        localized_theme_name(preset, lang),
        FontId::proportional(15.0),
        Color32::WHITE,
    );
    clipped.text(
        egui::pos2(rect.left() + 12.0, rect.bottom() - 12.0),
        egui::Align2::LEFT_BOTTOM,
        localized_theme_desc(preset, lang),
        FontId::proportional(11.0),
        Color32::from_white_alpha(205),
    );
}

fn render_appearance(ui: &mut Ui, ctx: &mut ViewCtx<'_>, state: &mut SettingsState) {
    let lang = ctx.lang;
    let current_theme = ctx.state.preferences.theme.clone();
    let current_font = ctx.state.preferences.font.clone();
    let ambient_intensity = ctx.state.preferences.ambient_intensity.clamp(0.0, 1.0) as f32;
    let ambient_fps = ctx.state.preferences.ambient_fps;
    let ambient_interactive = ctx.state.preferences.ambient_interactive;

    card_frame(ui, |ui| {
        ui.label(
            RichText::new(t(lang, "settings.appearance.freeBanner"))
                .strong()
                .color(ctx.theme.tokens.success),
        );
    });

    ui.label(RichText::new(t(lang, "settings.appearance.animatedThemesTitle")).strong());
    ui.add_space(4.0);

    let hovered_for_preview = state.hovered_theme.filter(|theme| theme.is_animated());
    let preview_id = preview_theme_id(
        &current_theme,
        hovered_for_preview
            .or_else(|| ThemeId::parse(&current_theme).filter(|theme| theme.is_animated())),
    );
    render_preview_stage(ui, ctx, state, preview_id, lang);
    ui.add_space(8.0);

    card_frame(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t(lang, "settings.appearance.intensityLabel")).strong());
            let slider = egui::Slider::new(&mut state.intensity_draft, 0.0..=1.0)
                .show_value(false)
                .fixed_decimals(2);
            let response = ui.add(slider);
            let intensity = state.intensity_draft.clamp(0.0, 1.0);
            state.intensity_draft = intensity;
            ui.label(RichText::new(format!("{}%", (intensity * 100.0).round() as i32)).monospace());
            let release_commit = response.drag_stopped()
                || response.lost_focus()
                || (response.changed() && !response.dragged());
            if release_commit && (intensity - ambient_intensity).abs() > 0.001 {
                ctx.core.send(Command::UpdatePreferences {
                    patch: PreferencesPatch {
                        ambient_intensity: Some(f64::from(intensity)),
                        ..PreferencesPatch::default()
                    },
                });
            }
        });

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t(lang, "settings.appearance.fpsLabel")).strong());
            for (fps, key) in [
                (24, "settings.appearance.fpsEco"),
                (30, "settings.appearance.fpsBalanced"),
                (60, "settings.appearance.fpsUltra"),
            ] {
                let selected = ambient_fps == fps;
                if choice_button(ui, &t(lang, key), selected) && !selected {
                    ctx.core.send(Command::UpdatePreferences {
                        patch: PreferencesPatch {
                            ambient_fps: Some(fps),
                            ..PreferencesPatch::default()
                        },
                    });
                }
            }
        });

        if toggle_switch(
            ui,
            ambient_interactive,
            &t(lang, "settings.appearance.mouseParallaxLabel"),
            None,
        ) {
            ctx.core.send(Command::UpdatePreferences {
                patch: PreferencesPatch {
                    ambient_interactive: Some(!ambient_interactive),
                    ..PreferencesPatch::default()
                },
            });
        }
    });

    let mut hovered_now: Option<ThemeId> = None;
    let animated: Vec<&'static ThemePreset> = animated_presets().collect();
    render_theme_section(
        ui,
        ctx,
        &animated,
        &current_theme,
        lang,
        true,
        &mut hovered_now,
    );
    state.hovered_theme = hovered_now;
    ui.add_space(8.0);

    ui.label(RichText::new(t(lang, "settings.appearance.colorThemesTitle")).strong());
    ui.add_space(4.0);
    let mut static_hover = None;
    let static_themes: Vec<&'static ThemePreset> = color_presets().collect();
    render_theme_section(
        ui,
        ctx,
        &static_themes,
        &current_theme,
        lang,
        false,
        &mut static_hover,
    );
    ui.add_space(8.0);

    ui.label(RichText::new(t(lang, "settings.appearance.fontTitle")).strong());
    ui.label(
        RichText::new(t(lang, "settings.appearance.fontDesc"))
            .small()
            .weak(),
    );
    ui.add_space(4.0);
    let active_font = resolve_font(&current_font);
    let sample = t(lang, "brand.tagline");
    let avail = ui.available_width().max(220.0);
    let font_card_w = ((avail - 10.0) / 2.0).max(170.0);
    ui.horizontal_wrapped(|ui| {
        for option in all_fonts() {
            let selected = option.id == active_font.id;
            let response = font_card(ui, option, selected, &sample, font_card_w);
            if response.clicked() && !selected {
                ctx.core.send(Command::UpdatePreferences {
                    patch: PreferencesPatch {
                        font: Some(option.id_str.to_string()),
                        ..PreferencesPatch::default()
                    },
                });
            }
        }
    });
    ui.add_space(8.0);

    let custom_bg_pref = ctx.state.preferences.custom_background_data_url.clone();
    let custom_bg_present = custom_bg_pref
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty());
    card_frame(ui, |ui| {
        ui.label(RichText::new(t(lang, "settings.appearance.customBgTitle")).strong());
        ui.label(
            RichText::new(t(lang, "settings.appearance.customBgDesc"))
                .small()
                .weak(),
        );
        if let Some(path) = resolve_background_path(custom_bg_pref.as_deref(), ctx.data_dir) {
            ui.label(
                RichText::new(path.display().to_string())
                    .small()
                    .monospace()
                    .weak(),
            );
        } else if custom_bg_pref
            .as_deref()
            .is_some_and(|value| value.trim().starts_with("data:"))
        {
            ui.label(
                RichText::new("data:image (embedded)")
                    .small()
                    .monospace()
                    .weak(),
            );
        } else if custom_bg_present {
            ui.label(RichText::new(t(lang, "common.none")).small().weak());
        }
        if let Some(error) = &state.background_error {
            ui.label(
                RichText::new(error)
                    .small()
                    .color(ui.visuals().error_fg_color),
            );
        }
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                &t(lang, "settings.appearance.uploadBgButton"),
                ButtonVariant::Secondary,
                true,
            )
            .clicked()
            {
                if let Some(source) = pick_background_file() {
                    match process_background_file(&source, ctx.data_dir) {
                        Ok(value) => {
                            state.background_error = None;
                            ctx.core.send(Command::UpdatePreferences {
                                patch: PreferencesPatch {
                                    custom_background_data_url: Some(Some(value)),
                                    ..PreferencesPatch::default()
                                },
                            });
                        }
                        Err(error) => {
                            state.background_error = Some(error.clone());
                            ctx.toasts.push(
                                ToastKind::Error,
                                None,
                                error,
                                Instant::now(),
                                TOAST_DURATION,
                            );
                        }
                    }
                }
            }
            if custom_bg_present
                && button(
                    ui,
                    &t(lang, "settings.appearance.clearBgButton"),
                    ButtonVariant::DangerSoft,
                    true,
                )
                .clicked()
            {
                state.background_error = None;
                ctx.core.send(Command::UpdatePreferences {
                    patch: PreferencesPatch {
                        custom_background_data_url: Some(None),
                        ..PreferencesPatch::default()
                    },
                });
            }
        });
    });
}

fn render_discord(ui: &mut Ui, ctx: &mut ViewCtx<'_>, state: &mut SettingsState) {
    let lang = ctx.lang;
    let enabled = ctx.state.preferences.discord_rpc_enabled;
    let mode = ctx.state.preferences.discord_rpc_mode.clone();
    let show_button = ctx.state.preferences.discord_rpc_show_button;
    let custom_app_id = ctx.state.preferences.discord_rpc_custom_app_id;
    let rpc = ctx.state.discord_rpc.clone();

    card_frame(ui, |ui| {
        ui.label(RichText::new(t(lang, "discord.title")).strong());
        ui.label(RichText::new(t(lang, "discord.subtitle")).small().weak());
        let status_message = if rpc.status_message.trim().is_empty() {
            t(lang, "common.disabled")
        } else {
            rpc.status_message.clone()
        };
        let connection_label = if rpc.connected {
            t(lang, "common.online")
        } else {
            t(lang, "common.offline")
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(status_message).strong());
            ui.label(RichText::new(connection_label).monospace());
            if let Some(name) = rpc.active_game_name.as_deref() {
                let detail = match rpc.active_game_app_id {
                    Some(app_id) => format!("#{app_id} • {name}"),
                    None => name.to_string(),
                };
                ui.label(RichText::new(detail).small().weak());
            } else if let Some(app_id) = rpc.active_game_app_id {
                ui.label(RichText::new(format!("#{app_id}")).small().weak());
            }
            if !rpc.enabled {
                ui.label(RichText::new(t(lang, "common.disabled")).small().weak());
            }
        });
    });

    card_frame(ui, |ui| {
        if toggle_switch(
            ui,
            enabled,
            &t(lang, "discord.enableLabel"),
            Some(&t(lang, "discord.enableDesc")),
        ) {
            ctx.core.send(Command::UpdatePreferences {
                patch: PreferencesPatch {
                    discord_rpc_enabled: Some(!enabled),
                    ..PreferencesPatch::default()
                },
            });
            ctx.core.send(Command::SyncDiscord);
        }
        ui.separator();
        if toggle_switch(ui, show_button, &t(lang, "discord.showButtonLabel"), None) {
            ctx.core.send(Command::UpdatePreferences {
                patch: PreferencesPatch {
                    discord_rpc_show_button: Some(!show_button),
                    ..PreferencesPatch::default()
                },
            });
        }
    });

    card_frame(ui, |ui| {
        ui.label(RichText::new(t(lang, "discord.modeLabel")).strong());
        ui.horizontal_wrapped(|ui| {
            for (value, key) in [
                ("auto", "discord.modeAuto"),
                ("custom", "discord.modeCustom"),
            ] {
                let selected = mode == value;
                if choice_button(ui, &t(lang, key), selected) && !selected {
                    ctx.core.send(Command::UpdatePreferences {
                        patch: PreferencesPatch {
                            discord_rpc_mode: Some(value.to_string()),
                            ..PreferencesPatch::default()
                        },
                    });
                    ctx.core.send(Command::SyncDiscord);
                }
            }
        });
    });

    if mode == "custom" {
        card_frame(ui, |ui| {
            ui.label(RichText::new(t(lang, "discord.pickGameLabel")).strong());
            let placeholder = t(lang, "discord.pickGamePlaceholder");
            widgets::search_input(
                ui,
                "settings-discord-game-query",
                &mut state.discord_game_query,
                &placeholder,
            );
            let games: Vec<GameItem> = {
                let snapshot_games = ctx.state.games.clone();
                filter_games(&state.discord_game_query, &snapshot_games)
                    .into_iter()
                    .take(12)
                    .cloned()
                    .collect()
            };
            for game in games {
                let selected = custom_app_id == Some(game.app_id);
                let label = format!("{}  #{}", game.name, game.app_id);
                if ui.selectable_label(selected, label).clicked() {
                    ctx.core.send(Command::UpdatePreferences {
                        patch: PreferencesPatch {
                            discord_rpc_enabled: Some(true),
                            discord_rpc_mode: Some("custom".to_string()),
                            discord_rpc_custom_app_id: Some(Some(game.app_id)),
                            ..PreferencesPatch::default()
                        },
                    });
                    ctx.core.send(Command::SyncDiscord);
                }
            }
        });
    }

    card_frame(ui, |ui| {
        ui.label(RichText::new(t(lang, "discord.customStateLabel")).strong());
        let state_hint = t(lang, "discord.customStatePlaceholder");
        text_field(
            ui,
            "settings-discord-custom-state",
            &mut state.discord_state_draft,
            &state_hint,
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t(lang, "discord.clientIdLabel")).strong());
            if button(
                ui,
                &t(lang, "discord.openDevPortal"),
                ButtonVariant::Ghost,
                true,
            )
            .clicked()
            {
                ctx.core.send(Command::OpenUrl {
                    url: DISCORD_DEVELOPER_PORTAL_URL.to_string(),
                });
            }
        });
        ui.label(
            RichText::new(t(lang, "discord.clientIdDesc"))
                .small()
                .weak(),
        );
        let client_hint = t(lang, "discord.clientIdPlaceholder");
        text_field(
            ui,
            "settings-discord-client-id",
            &mut state.discord_client_id_draft,
            &client_hint,
        );
        ui.add_space(8.0);
        if button(
            ui,
            &t(lang, "discord.saveButton"),
            ButtonVariant::Primary,
            true,
        )
        .clicked()
        {
            let patch = build_discord_patch(
                enabled,
                &mode,
                custom_app_id,
                &state.discord_state_draft,
                show_button,
                &state.discord_client_id_draft,
            );
            ctx.core.send(Command::UpdatePreferences { patch });
            ctx.core.send(Command::SyncDiscord);
        }
    });
}

fn render_steam_api(ui: &mut Ui, ctx: &mut ViewCtx<'_>, state: &mut SettingsState) {
    let lang = ctx.lang;
    let web_api_set = ctx.state.web_api_key_set;
    let cookies_set = ctx.state.community_cookies_set;

    card_frame(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t(lang, "settings.steamApi.webApiTitle")).strong());
            ui.label(
                RichText::new(mask_secret_indicator(web_api_set, lang))
                    .small()
                    .monospace(),
            );
            if button(
                ui,
                "steamcommunity.com/dev/apikey",
                ButtonVariant::Ghost,
                true,
            )
            .clicked()
            {
                ctx.core.send(Command::OpenUrl {
                    url: STEAM_API_KEY_URL.to_string(),
                });
            }
        });
        ui.label(
            RichText::new(t(lang, "settings.steamApi.webApiDesc"))
                .small()
                .weak(),
        );
        let hint = t(lang, "settings.steamApi.webApiPlaceholder");
        password_field(ui, "settings-web-api-key", &mut state.api_key_draft, &hint);
    });

    card_frame(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t(lang, "settings.steamApi.cookiesTitle")).strong());
            ui.label(
                RichText::new(mask_secret_indicator(cookies_set, lang))
                    .small()
                    .monospace(),
            );
        });
        ui.label(
            RichText::new(t(lang, "settings.steamApi.cookiesDesc"))
                .small()
                .weak(),
        );
        ui.label(RichText::new(t(lang, "settings.steamApi.sessionIdLabel")).small());
        let session_hint = t(lang, "settings.steamApi.sessionIdPlaceholder");
        password_field(
            ui,
            "settings-session-id",
            &mut state.session_id_draft,
            &session_hint,
        );
        ui.label(RichText::new(t(lang, "settings.steamApi.loginSecureLabel")).small());
        let secure_hint = t(lang, "settings.steamApi.loginSecurePlaceholder");
        password_field(
            ui,
            "settings-login-secure",
            &mut state.login_secure_draft,
            &secure_hint,
        );
    });

    ui.horizontal_wrapped(|ui| {
        if button(
            ui,
            &t(lang, "settings.steamApi.saveButton"),
            ButtonVariant::Primary,
            true,
        )
        .clicked()
        {
            let patch = build_steam_api_patch(
                &state.api_key_draft,
                &state.session_id_draft,
                &state.login_secure_draft,
                false,
            );
            ctx.core.send(Command::UpdatePreferences { patch });
            clear_secret_drafts(state);
            state.clear_secrets_requested = false;
        }
        if !state.clear_secrets_requested
            && button(
                ui,
                &t(lang, "settings.steamApi.clearButton"),
                ButtonVariant::DangerSoft,
                true,
            )
            .clicked()
        {
            state.clear_secrets_requested = true;
        }
    });

    if state.clear_secrets_requested {
        let ui_ctx = ui.ctx().clone();
        let outcome = widgets::confirm_modal(
            &ui_ctx,
            "settings-clear-secrets-confirm",
            &t(lang, "settings.steamApi.clearButton"),
            |ui| {
                ui.label(
                    RichText::new(t(lang, "settings.steamApi.cookiesTitle"))
                        .small()
                        .weak(),
                );
            },
            &t(lang, "common.confirm"),
            &t(lang, "common.cancel"),
        );
        if let Some(proceed) = outcome {
            state.clear_secrets_requested = false;
            if proceed {
                let patch = build_steam_api_patch("", "", "", true);
                ctx.core.send(Command::UpdatePreferences { patch });
                clear_secret_drafts(state);
            }
        }
    }
}

fn render_faq(ui: &mut Ui, state: &mut SettingsState, lang: Language) {
    for (index, item) in faq_items(lang).iter().enumerate() {
        let open = state.open_faq_idx == index;
        card_frame(ui, |ui| {
            if ui
                .selectable_label(open, RichText::new(item.q).strong())
                .clicked()
            {
                state.open_faq_idx = if open { usize::MAX } else { index };
            }
            if open {
                ui.separator();
                ui.label(RichText::new(item.a).weak());
            }
        });
    }
}

fn render_about(ui: &mut Ui, ctx: &mut ViewCtx<'_>, lang: Language) {
    let version = if crate::APP_VERSION
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_digit())
    {
        format!("v{}", crate::APP_VERSION)
    } else {
        crate::APP_VERSION.to_string()
    };

    card_frame(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading(t(lang, "brand.name"));
            ui.label(RichText::new(version).monospace().strong());
        });
        ui.label(RichText::new(t(lang, "settings.about.author")).strong());
        if button(
            ui,
            &format!("{} • github.com/uziii2208", t(lang, "brand.authorHandle")),
            ButtonVariant::Ghost,
            true,
        )
        .clicked()
        {
            ctx.core.send(Command::OpenUrl {
                url: AUTHOR_GITHUB_URL.to_string(),
            });
        }
        ui.add_space(6.0);
        ui.label(RichText::new(t(lang, "settings.about.title")).strong());
        ui.label(t(lang, "settings.about.description"));
        ui.add_space(6.0);
        for pillar in pillars(lang) {
            ui.label(format!("• {pillar}"));
        }
        ui.separator();
        ui.label(
            RichText::new(t(lang, "settings.about.licenseBadge"))
                .small()
                .monospace(),
        );
        ui.label(RichText::new(t(lang, "brand.freeForever")).small().weak());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, CoreConfig, CoreHandle};
    use crate::models::AppPreferences;
    use crate::ui::i18n::Language;
    use crate::ui::texture_cache::{TextureCache, MAX_TEXTURES};
    use crate::ui::theme::get_theme;
    use crate::ui::views::AppRoute;
    use crate::ui::widgets::ToastStack;
    use egui::{Context, Event, Key, Modifiers, Pos2, RawInput, Rect};
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    fn game(app_id: i32, name: &str) -> GameItem {
        GameItem {
            app_id,
            name: name.to_string(),
            playtime_minutes: 120,
            ..GameItem::default()
        }
    }

    #[test]
    fn build_steam_api_patch_preserves_sets_and_clears() {
        let empty = build_steam_api_patch("", "   ", "\t", false);
        assert!(empty.steam_web_api_key.is_none());
        assert!(empty.steam_session_id_cookie.is_none());
        assert!(empty.steam_login_secure_cookie.is_none());
        assert!(empty.discord_rpc_enabled.is_none());

        let set = build_steam_api_patch("  api-key  ", " sid ", " secure\n", false);
        assert_eq!(set.steam_web_api_key, Some(Some("api-key".to_string())));
        assert_eq!(set.steam_session_id_cookie, Some(Some("sid".to_string())));
        assert_eq!(
            set.steam_login_secure_cookie,
            Some(Some("secure".to_string()))
        );

        let mixed = build_steam_api_patch("key", "", "secure", false);
        assert_eq!(mixed.steam_web_api_key, Some(Some("key".to_string())));
        assert!(mixed.steam_session_id_cookie.is_none());
        assert_eq!(
            mixed.steam_login_secure_cookie,
            Some(Some("secure".to_string()))
        );

        let cleared = build_steam_api_patch("key", "sid", "secure", true);
        assert_eq!(cleared.steam_web_api_key, Some(None));
        assert_eq!(cleared.steam_session_id_cookie, Some(None));
        assert_eq!(cleared.steam_login_secure_cookie, Some(None));
    }

    #[test]
    fn build_discord_patch_handles_modes_blanks_and_app_id() {
        let set = build_discord_patch(
            true,
            "custom",
            Some(42),
            "  Playing something  ",
            true,
            "  client-123  ",
        );
        assert_eq!(set.discord_rpc_enabled, Some(true));
        assert_eq!(set.discord_rpc_mode, Some("custom".to_string()));
        assert_eq!(set.discord_rpc_custom_app_id, Some(Some(42)));
        assert_eq!(
            set.discord_rpc_custom_state,
            Some(Some("Playing something".to_string()))
        );
        assert_eq!(set.discord_rpc_show_button, Some(true));
        assert_eq!(
            set.discord_rpc_client_id,
            Some(Some("client-123".to_string()))
        );

        let blanks = build_discord_patch(false, "auto", None, "   ", false, "  ");
        assert_eq!(blanks.discord_rpc_enabled, Some(false));
        assert_eq!(blanks.discord_rpc_mode, Some("auto".to_string()));
        assert!(blanks.discord_rpc_custom_app_id.is_none());
        assert_eq!(blanks.discord_rpc_custom_state, Some(None));
        assert_eq!(blanks.discord_rpc_show_button, Some(false));
        assert_eq!(blanks.discord_rpc_client_id, Some(None));

        let invalid_mode = build_discord_patch(true, "manual", Some(0), "state", true, "client");
        assert!(invalid_mode.discord_rpc_mode.is_none());
        assert!(invalid_mode.discord_rpc_custom_app_id.is_none());

        let negative_id = build_discord_patch(true, "custom", Some(-5), "state", true, "client");
        assert!(negative_id.discord_rpc_custom_app_id.is_none());
    }

    #[test]
    fn preview_theme_id_prefers_hover_then_parses_current_then_default() {
        assert_eq!(preview_theme_id("blue", None), ThemeId::Blue);
        assert_eq!(
            preview_theme_id("blue", Some(ThemeId::Aurora)),
            ThemeId::Aurora
        );
        assert_eq!(preview_theme_id("", None), ThemeId::Default);
        assert_eq!(preview_theme_id("not-a-theme", None), ThemeId::Default);
        assert_eq!(
            preview_theme_id("not-a-theme", Some(ThemeId::Synthwave)),
            ThemeId::Synthwave
        );
    }

    #[test]
    fn settings_tab_labels_match_i18n_vi_and_en() {
        let vi = settings_tab_labels(Language::Vi);
        let en = settings_tab_labels(Language::En);
        assert_eq!(vi.len(), 6);
        assert_eq!(en.len(), 6);
        assert_eq!(
            vi,
            [
                "Chung",
                "Giao diện & Phông chữ",
                "Discord RPC",
                "Steam API & Cookie",
                "Hỏi đáp (FAQ)",
                "Giới thiệu",
            ]
        );
        assert_eq!(
            en,
            [
                "General",
                "Themes & Fonts",
                "Discord RPC",
                "Steam API & Cookies",
                "FAQ",
                "About",
            ]
        );
        for (index, key) in SETTINGS_TAB_KEYS.iter().enumerate() {
            assert_eq!(vi[index], t(Language::Vi, key));
            assert_eq!(en[index], t(Language::En, key));
        }
    }

    #[test]
    fn mask_secret_indicator_reports_status_only() {
        let vi_set = mask_secret_indicator(true, Language::Vi);
        let vi_unset = mask_secret_indicator(false, Language::Vi);
        let en_set = mask_secret_indicator(true, Language::En);
        let en_unset = mask_secret_indicator(false, Language::En);
        assert!(!vi_set.is_empty());
        assert!(!en_set.is_empty());
        assert_ne!(vi_set, vi_unset);
        assert_ne!(en_set, en_unset);
        for text in [&vi_set, &vi_unset, &en_set, &en_unset] {
            assert!(!text.contains("api-key"));
            assert!(!text.contains("sessionid"));
            assert!(!text.contains("steamLoginSecure"));
            assert!(!text.contains("SECRET"));
        }
        assert!(!vi_set.contains("secret"));
        assert!(!en_set.contains("secret"));
    }

    fn raw_input() -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 820.0))),
            ..RawInput::default()
        }
    }

    fn escape_input() -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 820.0))),
            events: vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..RawInput::default()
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

    #[allow(clippy::too_many_arguments)]
    fn render_settings(
        egui_ctx: &Context,
        core: &CoreHandle,
        data_dir: &Path,
        snapshot: &AppState,
        lang: Language,
        tab: SettingsTab,
        state: &mut SettingsState,
        input: RawInput,
    ) -> Option<SettingsTab> {
        let theme = get_theme("default");
        let mut textures = TextureCache::new(MAX_TEXTURES);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = Some(tab);
        let mut open_sam = None;
        let mut route = AppRoute::Games;
        let mut search_open = false;
        let mut quit_requested = false;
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
        let output = egui_ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show(ui, &mut view, state);
            });
        });
        assert!(!output.shapes.is_empty());
        output.drop_without_applying_deltas();
        open_settings
    }

    #[test]
    fn show_renders_all_six_tabs_headless() {
        let (dir, core) = spawn_core();
        let egui_ctx = Context::default();
        let snapshot = AppState::default();
        let tabs = [
            SettingsTab::General,
            SettingsTab::Appearance,
            SettingsTab::Discord,
            SettingsTab::SteamApi,
            SettingsTab::Faq,
            SettingsTab::About,
        ];
        for tab in tabs {
            let mut state = SettingsState::default();
            let open = render_settings(
                &egui_ctx,
                &core,
                dir.path(),
                &snapshot,
                Language::En,
                tab,
                &mut state,
                raw_input(),
            );
            assert_eq!(open, Some(tab));
        }
        shutdown_core(core);
    }

    #[test]
    fn show_renders_populated_tabs_and_animated_preview_headless() {
        let (dir, core) = spawn_core();
        let egui_ctx = Context::default();
        let bg_path = dir.path().join("custom-background.png");
        let snapshot = AppState {
            preferences: AppPreferences {
                language: "vi-VN".to_string(),
                theme: "aurora".to_string(),
                font: "chakraPetch".to_string(),
                card_style: "banner".to_string(),
                custom_background_data_url: Some(format!("file:{}", bg_path.display())),
                discord_rpc_enabled: true,
                discord_rpc_mode: "custom".to_string(),
                discord_rpc_custom_app_id: Some(730),
                discord_rpc_custom_state: Some("Đang chơi Custom".to_string()),
                discord_rpc_client_id: Some("client-42".to_string()),
                ambient_fps: 60,
                ambient_intensity: 0.75,
                ambient_interactive: true,
                // Secrets should never be copied into UI drafts.
                steam_web_api_key: Some("TOP-SECRET-API".to_string()),
                steam_session_id_cookie: Some("TOP-SECRET-SESSION".to_string()),
                steam_login_secure_cookie: Some("TOP-SECRET-SECURE".to_string()),
                ..AppPreferences::default()
            },
            web_api_key_set: true,
            community_cookies_set: true,
            discord_rpc: crate::models::DiscordRpcStatus {
                enabled: true,
                connected: true,
                active_game_app_id: Some(730),
                active_game_name: Some("Counter-Strike 2".to_string()),
                status_message: "Connected".to_string(),
            },
            games: Arc::new(vec![
                game(730, "Counter-Strike 2"),
                game(10, "Cyberpunk 2077"),
            ]),
            ..AppState::default()
        };

        for tab in [
            SettingsTab::Appearance,
            SettingsTab::Discord,
            SettingsTab::SteamApi,
            SettingsTab::Faq,
            SettingsTab::About,
        ] {
            let mut state = SettingsState::default();
            if tab == SettingsTab::Appearance {
                state.hovered_theme = Some(ThemeId::Synthwave);
            }
            if tab == SettingsTab::SteamApi {
                // Exercises the clear-credentials confirmation modal branch.
                state.clear_secrets_requested = true;
            }
            let open = render_settings(
                &egui_ctx,
                &core,
                dir.path(),
                &snapshot,
                Language::Vi,
                tab,
                &mut state,
                raw_input(),
            );
            assert_eq!(open, Some(tab));
            assert!(state.api_key_draft.is_empty());
            assert!(state.session_id_draft.is_empty());
            assert!(state.login_secure_draft.is_empty());
            assert_eq!(state.discord_state_draft, "Đang chơi Custom");
            assert_eq!(state.discord_client_id_draft, "client-42");
            assert!((state.intensity_draft - 0.75).abs() < 0.001);
        }
        shutdown_core(core);
    }

    #[test]
    fn preview_repaint_respects_focus_minimized_and_hidden() {
        let shader = ThemeId::Aurora
            .shader_id()
            .expect("aurora has an animated shader");
        let config = AmbientConfig {
            theme: ThemeId::Aurora,
            shader: Some(shader),
            intensity: 0.5,
            fps: 60,
            interactive: true,
            force_motion: true,
            has_custom_background: false,
        };
        let focused = AmbientGating {
            focused: true,
            minimized: false,
            hidden: false,
        };
        assert_eq!(
            preview_repaint_delay(&config, focused),
            Some(Duration::from_secs_f32(1.0 / 60.0))
        );
        // force_motion keeps preview animating while unfocused.
        assert_eq!(
            preview_repaint_delay(
                &config,
                AmbientGating {
                    focused: false,
                    minimized: false,
                    hidden: false,
                }
            ),
            Some(Duration::from_secs_f32(1.0 / 60.0))
        );
        // Minimized or hidden windows must not be woken for the preview.
        assert_eq!(
            preview_repaint_delay(
                &config,
                AmbientGating {
                    focused: true,
                    minimized: true,
                    hidden: false,
                }
            ),
            None
        );
        assert_eq!(
            preview_repaint_delay(
                &config,
                AmbientGating {
                    focused: true,
                    minimized: false,
                    hidden: true,
                }
            ),
            None
        );
    }

    #[test]
    fn escape_with_clear_secrets_confirm_open_only_cancels_confirm() {
        let (dir, core) = spawn_core();
        let egui_ctx = Context::default();
        let snapshot = AppState::default();
        let mut state = SettingsState::default();

        // First frame initializes drafts; then arm the clear-secrets confirm
        // and render one frame so both modals are open.
        let open = render_settings(
            &egui_ctx,
            &core,
            dir.path(),
            &snapshot,
            Language::En,
            SettingsTab::SteamApi,
            &mut state,
            raw_input(),
        );
        assert_eq!(open, Some(SettingsTab::SteamApi));
        state.clear_secrets_requested = true;
        let open = render_settings(
            &egui_ctx,
            &core,
            dir.path(),
            &snapshot,
            Language::En,
            SettingsTab::SteamApi,
            &mut state,
            raw_input(),
        );
        assert_eq!(open, Some(SettingsTab::SteamApi));
        assert!(state.clear_secrets_requested);

        // Escape is consumed by the inner confirm modal; the settings overlay
        // stays open and only the confirmation is dismissed.
        let open = render_settings(
            &egui_ctx,
            &core,
            dir.path(),
            &snapshot,
            Language::En,
            SettingsTab::SteamApi,
            &mut state,
            escape_input(),
        );
        assert_eq!(open, Some(SettingsTab::SteamApi));
        assert!(!state.clear_secrets_requested);
        shutdown_core(core);
    }

    #[test]
    fn drafts_persist_while_open_and_clear_on_escape_close() {
        let (dir, core) = spawn_core();
        let egui_ctx = Context::default();
        let snapshot = AppState::default();
        let mut state = SettingsState::default();

        let first = render_settings(
            &egui_ctx,
            &core,
            dir.path(),
            &snapshot,
            Language::En,
            SettingsTab::SteamApi,
            &mut state,
            raw_input(),
        );
        assert_eq!(first, Some(SettingsTab::SteamApi));
        assert_eq!(
            state.discord_state_draft,
            crate::models::AppPreferences::default()
                .discord_rpc_custom_state
                .unwrap()
        );
        state.api_key_draft = "typed-api-key".to_string();
        state.session_id_draft = "typed-session".to_string();
        state.login_secure_draft = "typed-secure".to_string();

        // A second frame must not overwrite user drafts.
        let second = render_settings(
            &egui_ctx,
            &core,
            dir.path(),
            &snapshot,
            Language::En,
            SettingsTab::SteamApi,
            &mut state,
            raw_input(),
        );
        assert_eq!(second, Some(SettingsTab::SteamApi));
        assert_eq!(state.api_key_draft, "typed-api-key");
        assert_eq!(state.session_id_draft, "typed-session");
        assert_eq!(state.login_secure_draft, "typed-secure");

        // Escape closes the modal and clears all secret drafts.
        let closed = render_settings(
            &egui_ctx,
            &core,
            dir.path(),
            &snapshot,
            Language::En,
            SettingsTab::SteamApi,
            &mut state,
            escape_input(),
        );
        assert!(closed.is_none());
        assert!(state.api_key_draft.is_empty());
        assert!(state.session_id_draft.is_empty());
        assert!(state.login_secure_draft.is_empty());
        assert!(state.drafts_initialized_for.is_none());
        shutdown_core(core);
    }
}
