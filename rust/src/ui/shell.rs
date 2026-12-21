//! Frameless titlebar, collapsible sidebar and pure window-policy helpers.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};

use crate::app::{Command, PreferencesPatch};
use crate::models::AppPreferences;
use crate::ui::i18n::{lang_code, t, Language};
use crate::ui::state::{AppRoute, SettingsTab, UiState};
use crate::ui::theme::ThemePreset;
use crate::ui::views::ViewCtx;
use crate::ui::widgets::{self, ButtonVariant};

/// Minimum window size (logical points) enforced by the native viewport.
pub const MIN_WINDOW_SIZE: [f32; 2] = [960.0, 640.0];
/// Default window size (logical points) used unless persisted otherwise.
pub const DEFAULT_WINDOW_SIZE: [f32; 2] = [1200.0, 780.0];
/// Height of the custom frameless titlebar.
pub const TITLEBAR_HEIGHT: f32 = 56.0;
/// Width of the expanded sidebar.
pub const SIDEBAR_EXPANDED_WIDTH: f32 = 256.0;
/// Width of the collapsed sidebar rail.
pub const SIDEBAR_COLLAPSED_WIDTH: f32 = 64.0;

/// What should happen when the window close button / OS close is requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    HideToTray,
    MinimizeFallback,
    Exit,
}

/// What should happen on the very first frame after startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupWindowState {
    Visible,
    HiddenInTray,
    VisibleTrayFallbackToast,
}

/// Decide the close-button behavior from preferences and tray availability.
pub fn decide_close(close_to_tray: bool, tray_available: bool) -> CloseAction {
    if close_to_tray {
        if tray_available {
            CloseAction::HideToTray
        } else {
            CloseAction::MinimizeFallback
        }
    } else {
        CloseAction::Exit
    }
}

/// Decide the startup window visibility from preferences and tray availability.
pub fn startup_window_state(start_minimized: bool, tray_available: bool) -> StartupWindowState {
    if start_minimized {
        if tray_available {
            StartupWindowState::HiddenInTray
        } else {
            StartupWindowState::VisibleTrayFallbackToast
        }
    } else {
        StartupWindowState::Visible
    }
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn ambient_active(preset: &ThemePreset, prefs: &AppPreferences) -> bool {
    preset.shader_id.is_some()
        || prefs
            .custom_background_data_url
            .as_deref()
            .map(str::trim)
            .is_some_and(|value| !value.is_empty())
}

fn chrome_fill(preset: &ThemePreset, ambient: bool) -> Color32 {
    let chrome = preset.tokens.bg_chrome;
    if ambient {
        with_alpha(chrome, 200)
    } else {
        chrome
    }
}

fn logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique("usm-shell-logo-texture");
    if let Some(handle) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return Some(handle);
    }
    let decoded = image::load_from_memory(crate::ui::tray::tray_asset_png())
        .ok()?
        .to_rgba8();
    let (width, height) = decoded.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let color_image = egui::ColorImage::from_rgba_unmultiplied(
        [width as usize, height as usize],
        decoded.as_raw(),
    );
    let handle = ctx.load_texture("usm-shell-logo", color_image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
    Some(handle)
}

fn titlebar_tooltip(enabled: bool, response: egui::Response, text: &str) -> egui::Response {
    widgets::tooltip(enabled, response, text)
}

fn paint_logo(painter: &egui::Painter, ctx: &egui::Context, rect: Rect, accent: Color32) {
    if let Some(handle) = logo_texture(ctx) {
        painter.image(
            handle.id(),
            rect,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.rect_filled(rect, CornerRadius::same(8), accent);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "U",
            FontId::proportional(rect.height() * 0.55),
            Color32::WHITE,
        );
    }
}

// ---------------------------------------------------------------------------
// Titlebar
// ---------------------------------------------------------------------------

/// Render the custom frameless titlebar inside the given `ui`.
///
/// The whole strip acts as a drag handle (`ViewportCommand::StartDrag`) and
/// double-click toggles maximization, except when the pointer is over an
/// interactive control.
pub fn titlebar(
    ui: &mut Ui,
    ctx: &egui::Context,
    view: &mut ViewCtx<'_>,
    ui_state: &mut UiState,
    is_maximized: bool,
) {
    let lang = view.lang;
    let state = view.state;
    let tokens = view.theme.tokens;
    let hide_tooltips = state.preferences.disable_tooltips;
    let authenticated = state.active_account.is_some();
    let collapsed = ui_state.sidebar_collapsed;
    let ambient = ambient_active(view.theme, &state.preferences);
    let chrome = chrome_fill(view.theme, ambient);
    let accent = view.theme.tokens.accent;

    let max_rect = ui.max_rect();
    let width = max_rect.width();
    let height = TITLEBAR_HEIGHT.min(max_rect.height()).max(1.0);
    let rect = Rect::from_min_size(max_rect.min, Vec2::new(width, height));

    let painter = ui.painter().clone();
    painter.rect_filled(rect, CornerRadius::ZERO, chrome);
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.right(), rect.bottom()),
        ],
        Stroke::new(1.0, tokens.border_subtle),
    );

    let drag_id = ui.scope_id().with("usm-titlebar-drag");
    let bg_response = ui.interact(rect, drag_id, Sense::click_and_drag());
    let mut interactive: Vec<Rect> = Vec::new();
    let center_y = rect.center().y;

    // Brand column (aligns with sidebar width when authenticated).
    let brand_w = if authenticated {
        if collapsed {
            SIDEBAR_COLLAPSED_WIDTH
        } else {
            SIDEBAR_EXPANDED_WIDTH
        }
    } else {
        180.0
    }
    .min(width.max(1.0));
    let brand_content_w = if authenticated && collapsed {
        36.0
    } else {
        (brand_w - 20.0).max(36.0)
    };
    let brand_x = if authenticated && collapsed {
        rect.left() + (SIDEBAR_COLLAPSED_WIDTH - 36.0).max(0.0) * 0.5
    } else {
        rect.left() + 12.0
    };
    let brand_rect = Rect::from_min_size(
        Pos2::new(brand_x, center_y - 18.0),
        Vec2::new(brand_content_w.min(rect.width()), 36.0),
    );
    let brand_response = ui.interact(
        brand_rect,
        ui.scope_id().with("usm-titlebar-brand"),
        Sense::click(),
    );
    interactive.push(brand_rect);
    let logo_rect = Rect::from_min_size(
        Pos2::new(brand_rect.left(), brand_rect.center().y - 14.0),
        Vec2::new(28.0, 28.0),
    );
    paint_logo(&painter, ctx, logo_rect, accent);
    let show_brand_text = !(authenticated && collapsed);
    if show_brand_text {
        let text_x = logo_rect.right() + 8.0;
        let text_rect = painter.text(
            Pos2::new(text_x, brand_rect.center().y),
            Align2::LEFT_CENTER,
            "Ultra",
            FontId::proportional(15.0),
            tokens.fg_primary,
        );
        let badge_font = FontId::proportional(10.0);
        let badge_galley = painter.layout_no_wrap("SAM".to_string(), badge_font, accent);
        let badge_w = badge_galley.size().x + 12.0;
        let badge_rect = Rect::from_min_size(
            Pos2::new(text_rect.right() + 4.0, brand_rect.center().y - 9.0),
            Vec2::new(badge_w, 18.0),
        );
        if badge_rect.right() <= brand_rect.right() + 24.0 {
            painter.rect_filled(badge_rect, CornerRadius::same(9), with_alpha(accent, 36));
            painter.rect_stroke(
                badge_rect,
                CornerRadius::same(9),
                Stroke::new(1.0, with_alpha(accent, 120)),
                StrokeKind::Inside,
            );
            painter.galley(
                badge_rect.center() - badge_galley.size() * 0.5,
                badge_galley,
                accent,
            );
        }
    }
    let brand_tip = format!(
        "{} • Open Beta Version ({})",
        t(lang, "brand.name"),
        t(lang, "brand.author")
    );
    let brand_response = titlebar_tooltip(!hide_tooltips, brand_response, &brand_tip)
        .on_hover_cursor(CursorIcon::PointingHand);
    if brand_response.clicked() {
        *view.open_settings = Some(SettingsTab::About);
    }

    // Right-side controls laid out from the right edge.
    let spacing = 4.0;
    let window_control_w = 44.0;
    let min_rect = Rect::from_min_max(
        Pos2::new(rect.right() - window_control_w * 3.0, rect.top()),
        Pos2::new(rect.right() - window_control_w * 2.0, rect.bottom()),
    );
    let max_rect_btn = Rect::from_min_max(
        Pos2::new(rect.right() - window_control_w * 2.0, rect.top()),
        Pos2::new(rect.right() - window_control_w, rect.bottom()),
    );
    let close_rect = Rect::from_min_max(
        Pos2::new(rect.right() - window_control_w, rect.top()),
        Pos2::new(rect.right(), rect.bottom()),
    );

    let mut utility_items: Vec<(&str, f32)> = vec![("engine", 64.0), ("lang", 88.0)];
    if authenticated {
        utility_items.push(("refresh", 36.0));
    }
    utility_items.push(("palette", 36.0));
    utility_items.push(("settings", 36.0));
    let utility_total: f32 = utility_items.iter().map(|(_, w)| *w).sum::<f32>()
        + spacing * (utility_items.len().saturating_sub(1)) as f32;
    let utility_start =
        (rect.right() - window_control_w * 3.0 - 8.0 - utility_total).max(rect.left());
    let mut cursor_x = utility_start;
    let mut engine_rect = Rect::NOTHING;
    let mut lang_rect = Rect::NOTHING;
    let mut refresh_rect = Rect::NOTHING;
    let mut palette_rect = Rect::NOTHING;
    let mut settings_rect = Rect::NOTHING;
    for (name, item_w) in &utility_items {
        let item_h = 32.0;
        let item_rect = Rect::from_min_size(
            Pos2::new(cursor_x, center_y - item_h * 0.5),
            Vec2::new(*item_w, item_h),
        );
        match *name {
            "engine" => engine_rect = item_rect,
            "lang" => lang_rect = item_rect,
            "refresh" => refresh_rect = item_rect,
            "palette" => palette_rect = item_rect,
            "settings" => settings_rect = item_rect,
            _ => {}
        }
        cursor_x += *item_w + spacing;
    }

    // Center quick-search trigger (authenticated only).
    let brand_end = brand_rect.right().max(rect.left() + brand_w);
    let search_area = (utility_start - brand_end - 24.0).max(0.0);
    if authenticated && search_area >= 80.0 {
        let search_w = search_area.min(448.0);
        let search_x = brand_end + 12.0 + (search_area - search_w) * 0.5;
        let search_rect = Rect::from_min_size(
            Pos2::new(search_x, center_y - 18.0),
            Vec2::new(search_w, 36.0),
        );
        let search_response = ui.interact(
            search_rect,
            ui.scope_id().with("usm-titlebar-search"),
            Sense::click(),
        );
        interactive.push(search_rect);
        let visuals = ui.visuals().clone();
        let fill = if search_response.hovered() {
            visuals.widgets.hovered.weak_bg_fill
        } else {
            visuals.widgets.inactive.weak_bg_fill
        };
        let stroke = if search_response.hovered() {
            with_alpha(accent, 140)
        } else {
            tokens.border_default
        };
        let search_painter = ui.painter_at(search_rect);
        search_painter.rect_filled(search_rect, CornerRadius::same(18), fill);
        search_painter.rect_stroke(
            search_rect,
            CornerRadius::same(18),
            Stroke::new(1.0, stroke),
            StrokeKind::Inside,
        );
        let glyph_color = if search_response.hovered() {
            accent
        } else {
            tokens.fg_muted
        };
        search_painter.text(
            Pos2::new(search_rect.left() + 14.0, search_rect.center().y),
            Align2::LEFT_CENTER,
            "⌕",
            FontId::proportional(15.0),
            glyph_color,
        );
        let label = format!("{}...", t(lang, "nav.quickSearch"));
        search_painter.text(
            Pos2::new(search_rect.left() + 32.0, search_rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.0),
            tokens.fg_muted,
        );
        let shortcut = t(lang, "nav.quickSearchShortcut");
        let kbd_galley =
            search_painter.layout_no_wrap(shortcut, FontId::proportional(10.0), tokens.fg_muted);
        let kbd_size = Vec2::new(kbd_galley.size().x + 10.0, 18.0);
        let kbd_rect = Rect::from_min_size(
            Pos2::new(
                search_rect.right() - 10.0 - kbd_size.x,
                search_rect.center().y - kbd_size.y * 0.5,
            ),
            kbd_size,
        );
        search_painter.rect_filled(kbd_rect, CornerRadius::same(5), tokens.bg_surface);
        search_painter.rect_stroke(
            kbd_rect,
            CornerRadius::same(5),
            Stroke::new(1.0, tokens.border_default),
            StrokeKind::Inside,
        );
        search_painter.galley(
            kbd_rect.center() - kbd_galley.size() * 0.5,
            kbd_galley,
            tokens.fg_muted,
        );
        let search_tip = format!(
            "{} ({})",
            t(lang, "nav.quickSearch"),
            t(lang, "nav.quickSearchShortcut")
        );
        let search_response = titlebar_tooltip(!hide_tooltips, search_response, &search_tip)
            .on_hover_cursor(CursorIcon::PointingHand);
        if search_response.clicked() {
            *view.search_open = true;
        }
    }

    // Engine status pill.
    if engine_rect.is_positive() {
        let engine_response = ui.interact(
            engine_rect,
            ui.scope_id().with("usm-titlebar-engine"),
            Sense::hover(),
        );
        interactive.push(engine_rect);
        let pill_painter = ui.painter_at(engine_rect);
        pill_painter.rect_filled(
            engine_rect,
            CornerRadius::same(16),
            ui.visuals().widgets.inactive.weak_bg_fill,
        );
        pill_painter.rect_stroke(
            engine_rect,
            CornerRadius::same(16),
            Stroke::new(1.0, tokens.border_default),
            StrokeKind::Inside,
        );
        let dot_color = if state.engine_ready && !state.is_bootstrapping {
            Color32::from_rgb(52, 211, 153)
        } else {
            tokens.warning
        };
        pill_painter.circle_filled(
            Pos2::new(engine_rect.left() + 14.0, engine_rect.center().y),
            4.0,
            dot_color,
        );
        let (engine_label, engine_key) = if state.is_bootstrapping {
            ("...", "window.engineReconnecting")
        } else if state.engine_ready {
            ("OK", "window.engineOnline")
        } else {
            ("!", "window.engineOffline")
        };
        pill_painter.text(
            Pos2::new(engine_rect.left() + 24.0, engine_rect.center().y),
            Align2::LEFT_CENTER,
            engine_label,
            FontId::proportional(11.0),
            if state.engine_ready && !state.is_bootstrapping {
                tokens.fg_muted
            } else {
                tokens.warning
            },
        );
        let tip = t(lang, engine_key);
        let _ = titlebar_tooltip(!hide_tooltips, engine_response, &tip);
    }

    // Language toggle pill VI <-> EN.
    if lang_rect.is_positive() {
        let lang_response = ui.interact(
            lang_rect,
            ui.scope_id().with("usm-titlebar-lang"),
            Sense::click(),
        );
        interactive.push(lang_rect);
        let pill_painter = ui.painter_at(lang_rect);
        let fill = if lang_response.hovered() {
            ui.visuals().widgets.hovered.weak_bg_fill
        } else {
            ui.visuals().widgets.inactive.weak_bg_fill
        };
        pill_painter.rect_filled(lang_rect, CornerRadius::same(16), fill);
        pill_painter.rect_stroke(
            lang_rect,
            CornerRadius::same(16),
            Stroke::new(
                1.0,
                if lang_response.hovered() {
                    with_alpha(accent, 140)
                } else {
                    tokens.border_default
                },
            ),
            StrokeKind::Inside,
        );
        let label = match lang {
            Language::Vi => "Tiếng Việt",
            Language::En => "English",
        };
        pill_painter.text(
            lang_rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.0),
            tokens.fg_primary,
        );
        let tip = t(lang, "settings.general.languageLabel");
        let lang_response = titlebar_tooltip(!hide_tooltips, lang_response, &tip)
            .on_hover_cursor(CursorIcon::PointingHand);
        if lang_response.clicked() {
            let next = match lang {
                Language::Vi => Language::En,
                Language::En => Language::Vi,
            };
            view.core.send(Command::UpdatePreferences {
                patch: PreferencesPatch {
                    language: Some(lang_code(next).to_string()),
                    ..PreferencesPatch::default()
                },
            });
        }
    }

    if authenticated && refresh_rect.is_positive() {
        let response = icon_button(
            ui,
            "usm-titlebar-refresh",
            refresh_rect,
            "↻",
            !hide_tooltips,
            &t(lang, "games.refreshLibrary"),
        );
        interactive.push(refresh_rect);
        if response.clicked() {
            view.core.send(Command::RefreshLibrary { refresh: true });
        }
    }
    if palette_rect.is_positive() {
        let response = icon_button(
            ui,
            "usm-titlebar-palette",
            palette_rect,
            "◐",
            !hide_tooltips,
            &t(lang, "settings.tabs.appearance"),
        );
        interactive.push(palette_rect);
        if response.clicked() {
            *view.open_settings = Some(SettingsTab::Appearance);
        }
    }
    if settings_rect.is_positive() {
        let response = icon_button(
            ui,
            "usm-titlebar-settings",
            settings_rect,
            "⚙",
            !hide_tooltips,
            &t(lang, "nav.settings"),
        );
        interactive.push(settings_rect);
        if response.clicked() {
            *view.open_settings = Some(SettingsTab::General);
        }
    }

    // Window controls.
    let min_response = window_button(
        ui,
        "usm-titlebar-min",
        min_rect,
        "─",
        !hide_tooltips,
        &t(lang, "window.minimize"),
    );
    interactive.push(min_rect);
    if min_response.clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }
    let max_response = window_button(
        ui,
        "usm-titlebar-max",
        max_rect_btn,
        if is_maximized { "❐" } else { "□" },
        !hide_tooltips,
        &t(lang, "window.maximize"),
    );
    interactive.push(max_rect_btn);
    if max_response.clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
    }
    let close_response = window_button(
        ui,
        "usm-titlebar-close",
        close_rect,
        "✕",
        !hide_tooltips,
        &t(lang, "window.close"),
    );
    interactive.push(close_rect);
    if close_response.clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    // Drag / double-click maximize only on empty titlebar space.
    let over_interactive = ctx
        .pointer_interact_pos()
        .map(|pos| interactive.iter().any(|rect| rect.contains(pos)))
        .unwrap_or(false);
    if !over_interactive {
        if bg_response.double_clicked_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
        } else if bg_response.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }
}

fn icon_button(
    ui: &mut Ui,
    id_salt: &str,
    rect: Rect,
    glyph: &str,
    tooltip_enabled: bool,
    tooltip_text: &str,
) -> egui::Response {
    let response = ui.interact(rect, ui.scope_id().with(id_salt), Sense::click());
    let visuals = ui.visuals().clone();
    let painter = ui.painter_at(rect);
    if response.hovered() {
        painter.rect_filled(
            rect,
            CornerRadius::same(8),
            visuals.widgets.hovered.weak_bg_fill,
        );
    }
    let color = if response.hovered() {
        visuals.strong_text_color()
    } else {
        visuals.widgets.inactive.fg_stroke.color
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(15.0),
        color,
    );
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    titlebar_tooltip(tooltip_enabled, response, tooltip_text)
}

fn window_button(
    ui: &mut Ui,
    id_salt: &str,
    rect: Rect,
    glyph: &str,
    tooltip_enabled: bool,
    tooltip_text: &str,
) -> egui::Response {
    let response = ui.interact(rect, ui.scope_id().with(id_salt), Sense::click());
    let visuals = ui.visuals().clone();
    let painter = ui.painter_at(rect);
    let is_close = id_salt.ends_with("close");
    if response.hovered() {
        let fill = if is_close {
            Color32::from_rgb(239, 68, 68)
        } else {
            visuals.widgets.hovered.weak_bg_fill
        };
        painter.rect_filled(rect, CornerRadius::ZERO, fill);
    }
    let color = if response.hovered() {
        if is_close {
            Color32::WHITE
        } else {
            visuals.strong_text_color()
        }
    } else {
        visuals.widgets.inactive.fg_stroke.color
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(14.0),
        color,
    );
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    titlebar_tooltip(tooltip_enabled, response, tooltip_text)
}

// ---------------------------------------------------------------------------
// Sidebar
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct AccountMenuState {
    open: bool,
    custom_status: String,
    for_key: Option<String>,
}

struct NavItem<'a> {
    collapsed: bool,
    active: bool,
    running: bool,
    glyph: &'a str,
    label: &'a str,
    badge: Option<String>,
    tooltip_enabled: bool,
}

const PERSONA_STATES: [&str; 6] = [
    "Online",
    "Away",
    "Busy",
    "LookingToPlay",
    "LookingToTrade",
    "Invisible",
];

/// Render the collapsible navigation sidebar inside the given `ui`.
pub fn sidebar(ui: &mut Ui, ctx: &egui::Context, view: &mut ViewCtx<'_>, ui_state: &mut UiState) {
    let lang = view.lang;
    let state = view.state;
    let tokens = view.theme.tokens;
    let hide_tooltips = state.preferences.disable_tooltips;
    let collapsed = ui_state.sidebar_collapsed;
    let ambient = ambient_active(view.theme, &state.preferences);
    let accent = tokens.accent;

    let max_rect = ui.max_rect();
    let sidebar_width = if collapsed {
        SIDEBAR_COLLAPSED_WIDTH
    } else {
        SIDEBAR_EXPANDED_WIDTH
    }
    .min(max_rect.width().max(1.0));
    let paint_rect = Rect::from_min_size(max_rect.min, Vec2::new(sidebar_width, max_rect.height()));
    let painter = ui.painter().clone();
    painter.rect_filled(
        paint_rect,
        CornerRadius::ZERO,
        chrome_fill(view.theme, ambient),
    );
    painter.line_segment(
        [
            Pos2::new(paint_rect.right() - 0.5, paint_rect.top()),
            Pos2::new(paint_rect.right() - 0.5, paint_rect.bottom()),
        ],
        Stroke::new(1.0, tokens.border_subtle),
    );

    let inner_rect = Rect::from_min_max(
        Pos2::new(paint_rect.left() + 8.0, paint_rect.top() + 8.0),
        Pos2::new(paint_rect.right() - 8.0, paint_rect.bottom() - 8.0),
    );
    let mut content = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(Layout::top_down(egui::Align::Min)),
    );

    // Collapse / expand toggle.
    content.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
            let glyph = if collapsed { "›" } else { "‹" };
            let tip_key = if collapsed {
                "nav.expandSidebar"
            } else {
                "nav.collapseSidebar"
            };
            let response = widgets::button(ui, glyph, ButtonVariant::Ghost, true);
            let response = widgets::tooltip(!hide_tooltips, response, &t(lang, tip_key));
            if response.clicked() {
                ui_state.sidebar_collapsed = !ui_state.sidebar_collapsed;
            }
        });
    });

    // Quick search shortcut.
    let search_label = t(lang, "nav.quickSearch");
    let search_item = NavItem {
        collapsed,
        active: false,
        running: false,
        glyph: "⌕",
        label: &search_label,
        badge: Some(t(lang, "nav.quickSearchShortcut")),
        tooltip_enabled: !hide_tooltips,
    };
    if nav_item(&mut content, search_item).clicked() {
        *view.search_open = true;
    }
    content.add_space(4.0);

    let idling_count = state.idling.active_app_ids.len();
    let is_idling = idling_count > 0;
    let is_farming = state.card_farmer.is_running;
    let is_unlocking = state.timed_unlocker.is_running;
    let is_discord_active = state.discord_rpc.enabled && state.discord_rpc.connected;
    let favorites_count = state.favorites.len();
    let free_count = state.free_giveaway_count.max(0) as usize;

    let footer_height = if collapsed { 96.0 } else { 64.0 };
    let nav_height = (content.available_height() - footer_height - 8.0).max(120.0);

    egui::ScrollArea::vertical()
        .id_salt("usm-sidebar-nav")
        .max_height(nav_height)
        .auto_shrink([false, false])
        .show(&mut content, |ui| {
            let route = *view.route;
            let games_label = t(lang, "nav.games");
            let free_label = t(lang, "nav.freeGames");
            let idling_label = t(lang, "nav.idling");
            let favorites_label = t(lang, "nav.favorites");
            let farming_label = t(lang, "nav.cardFarming");
            let unlocker_label = t(lang, "nav.timedUnlocker");
            let auto_label = t(lang, "nav.autoIdle");

            let items = [
                (AppRoute::Games, games_label.as_str(), "G", false, None),
                (
                    AppRoute::FreeGames,
                    free_label.as_str(),
                    "F",
                    free_count > 0,
                    (free_count > 0).then(|| free_count.to_string()),
                ),
                (
                    AppRoute::Idling,
                    idling_label.as_str(),
                    "▶",
                    is_idling,
                    is_idling.then(|| idling_count.to_string()),
                ),
                (
                    AppRoute::Favorites,
                    favorites_label.as_str(),
                    "★",
                    false,
                    (favorites_count > 0).then(|| favorites_count.to_string()),
                ),
            ];
            for (item_route, label, glyph, running, badge) in items {
                let response = nav_item(
                    ui,
                    NavItem {
                        collapsed,
                        active: route == item_route,
                        running,
                        glyph,
                        label,
                        badge,
                        tooltip_enabled: !hide_tooltips,
                    },
                );
                if response.clicked() {
                    *view.route = item_route;
                }
            }
            ui.add_space(12.0);
            let automation = [
                (
                    AppRoute::CardFarming,
                    farming_label.as_str(),
                    "C",
                    is_farming,
                ),
                (
                    AppRoute::TimedUnlocker,
                    unlocker_label.as_str(),
                    "T",
                    is_unlocking,
                ),
                (AppRoute::AutoIdle, auto_label.as_str(), "∞", false),
            ];
            for (item_route, label, glyph, running) in automation {
                let response = nav_item(
                    ui,
                    NavItem {
                        collapsed,
                        active: route == item_route,
                        running,
                        glyph,
                        label,
                        badge: None,
                        tooltip_enabled: !hide_tooltips,
                    },
                );
                if response.clicked() {
                    *view.route = item_route;
                }
            }

            if !collapsed && (is_idling || is_farming || is_unlocking || is_discord_active) {
                ui.add_space(12.0);
                let success = tokens.success;
                egui::Frame::new()
                    .fill(with_alpha(success, 20))
                    .stroke(Stroke::new(1.0, with_alpha(success, 85)))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (dot_rect, _) =
                                ui.allocate_exact_size(Vec2::new(10.0, 10.0), Sense::hover());
                            ui.painter().circle_filled(dot_rect.center(), 3.5, success);
                            ui.label(
                                egui::RichText::new(t(lang, "common.active").to_uppercase())
                                    .size(10.0)
                                    .strong()
                                    .color(success),
                            );
                        });
                        if is_idling
                            && status_link(ui, &idling_label, Some(&idling_count.to_string()))
                                .clicked()
                        {
                            *view.route = AppRoute::Idling;
                        }
                        if is_farming && status_link(ui, &farming_label, None).clicked() {
                            *view.route = AppRoute::CardFarming;
                        }
                        if is_unlocking && status_link(ui, &unlocker_label, None).clicked() {
                            *view.route = AppRoute::TimedUnlocker;
                        }
                        if is_discord_active {
                            let discord_label = state
                                .discord_rpc
                                .active_game_name
                                .clone()
                                .unwrap_or_else(|| "Discord RPC".to_string());
                            if status_link(ui, &discord_label, None).clicked() {
                                *view.open_settings = Some(SettingsTab::Discord);
                            }
                        }
                        if is_idling {
                            ui.add_space(4.0);
                            let stop_label = t(lang, "nav.stopAllIdling");
                            let stop_enabled = true;
                            if widgets::button(
                                ui,
                                &stop_label,
                                ButtonVariant::DangerSoft,
                                stop_enabled,
                            )
                            .clicked()
                            {
                                view.core.send(Command::IdleStopAll);
                            }
                        }
                    });
            }
        });

    // Account footer anchored to the bottom of the sidebar.
    let account = state.active_account.as_ref();
    let menu_id = egui::Id::unique("usm-sidebar-account-menu");
    let mut menu = ctx
        .data(|data| data.get_temp::<AccountMenuState>(menu_id))
        .unwrap_or_default();
    if let Some(account) = account {
        if menu.for_key.as_deref() != Some(account.key.as_str()) {
            menu = AccountMenuState {
                open: false,
                custom_status: account.custom_status.clone().unwrap_or_default(),
                for_key: Some(account.key.clone()),
            };
        }
    } else {
        menu.open = false;
    }

    let footer_rect = Rect::from_min_max(
        Pos2::new(paint_rect.left(), inner_rect.bottom() - footer_height),
        Pos2::new(paint_rect.right(), inner_rect.bottom()),
    );
    let mut footer = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(footer_rect)
            .layout(Layout::top_down(egui::Align::Min)),
    );
    let footer_painter = footer.painter().clone();
    footer_painter.line_segment(
        [
            Pos2::new(footer_rect.left() + 8.0, footer_rect.top()),
            Pos2::new(footer_rect.right() - 8.0, footer_rect.top()),
        ],
        Stroke::new(1.0, tokens.border_subtle),
    );

    if collapsed {
        let avatar_rect = Rect::from_min_size(
            Pos2::new(footer_rect.center().x - 17.0, footer_rect.top() + 12.0),
            Vec2::new(34.0, 34.0),
        );
        let avatar_response = footer.interact(
            avatar_rect,
            footer.scope_id().with("usm-account"),
            Sense::click(),
        );
        paint_avatar(&footer_painter, avatar_rect, account, &tokens, accent);
        if account.is_some() {
            let name = account.map(|a| a.persona_name.as_str()).unwrap_or("");
            let tip_response = widgets::tooltip(!hide_tooltips, avatar_response, name);
            if tip_response.clicked() {
                menu.open = !menu.open;
            }
        }
        let gear_rect = Rect::from_min_size(
            Pos2::new(footer_rect.center().x - 16.0, footer_rect.top() + 54.0),
            Vec2::new(32.0, 32.0),
        );
        let gear_response = icon_button(
            &mut footer,
            "usm-sidebar-gear",
            gear_rect,
            "⚙",
            !hide_tooltips,
            &t(lang, "nav.settings"),
        );
        if gear_response.clicked() {
            *view.open_settings = Some(SettingsTab::General);
        }
    } else {
        let padding = 8.0;
        let gear_size = 32.0;
        let gear_rect = Rect::from_min_size(
            Pos2::new(
                footer_rect.right() - padding - gear_size,
                footer_rect.top() + 16.0,
            ),
            Vec2::new(gear_size, gear_size),
        );
        let account_rect = Rect::from_min_max(
            Pos2::new(footer_rect.left() + padding, footer_rect.top() + 10.0),
            Pos2::new(gear_rect.left() - 6.0, footer_rect.top() + 54.0),
        );
        let avatar_rect = Rect::from_min_size(
            Pos2::new(account_rect.left(), account_rect.center().y - 17.0),
            Vec2::new(34.0, 34.0),
        );
        let account_response = footer.interact(
            account_rect,
            footer.scope_id().with("usm-account"),
            Sense::click(),
        );
        let account_painter = footer.painter_at(account_rect);
        if account_response.hovered() {
            account_painter.rect_filled(
                account_rect,
                CornerRadius::same(10),
                footer.visuals().widgets.hovered.weak_bg_fill,
            );
        }
        paint_avatar(&account_painter, avatar_rect, account, &tokens, accent);
        if let Some(account) = account {
            let name_font = FontId::proportional(12.0);
            account_painter.text(
                Pos2::new(avatar_rect.right() + 8.0, account_rect.center().y - 8.0),
                Align2::LEFT_CENTER,
                &account.persona_name,
                name_font,
                tokens.fg_primary,
            );
            let persona_label = t(lang, &format!("persona.{}", account.persona_state));
            let mode_label = if account.mode == "steamkit" {
                "Steam CM"
            } else {
                "Local"
            };
            let sub = format!("{persona_label} • {mode_label}");
            account_painter.text(
                Pos2::new(avatar_rect.right() + 8.0, account_rect.center().y + 9.0),
                Align2::LEFT_CENTER,
                sub,
                FontId::proportional(10.5),
                tokens.fg_muted,
            );
        }
        let account_response = account_response.on_hover_cursor(CursorIcon::PointingHand);
        if account.is_some() && account_response.clicked() {
            menu.open = !menu.open;
        }
        let gear_response = icon_button(
            &mut footer,
            "usm-sidebar-gear",
            gear_rect,
            "⚙",
            !hide_tooltips,
            &t(lang, "nav.settings"),
        );
        if gear_response.clicked() {
            *view.open_settings = Some(SettingsTab::General);
        }
    }

    if menu.open && account.is_some() {
        show_account_menu(ctx, view, &mut menu, footer_height);
    }
    ctx.data_mut(|data| data.insert_temp(menu_id, menu));
}

fn paint_avatar(
    painter: &egui::Painter,
    rect: Rect,
    account: Option<&crate::models::AccountProfile>,
    tokens: &crate::ui::theme::ThemeTokens,
    accent: Color32,
) {
    painter.circle_filled(rect.center(), rect.width() * 0.5, tokens.bg_control);
    painter.circle_stroke(
        rect.center(),
        rect.width() * 0.5,
        Stroke::new(1.0, tokens.border_default),
    );
    let initials: String = account
        .map(|profile| {
            profile
                .persona_name
                .chars()
                .filter(|ch| !ch.is_whitespace())
                .take(2)
                .collect::<String>()
                .to_uppercase()
        })
        .filter(|initials| !initials.is_empty())
        .unwrap_or_else(|| "UZ".to_string());
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        initials,
        FontId::proportional(12.0),
        accent,
    );
    if account.is_some() {
        let dot = Pos2::new(rect.right() - 3.0, rect.bottom() - 3.0);
        painter.circle_filled(dot, 4.0, tokens.bg_chrome);
        painter.circle_filled(dot, 2.5, Color32::from_rgb(52, 211, 153));
    }
}

fn show_account_menu(
    ctx: &egui::Context,
    view: &mut ViewCtx<'_>,
    menu: &mut AccountMenuState,
    footer_height: f32,
) {
    let lang = view.lang;
    let Some(account) = view.state.active_account.clone() else {
        return;
    };
    let visuals = ctx.global_style().visuals.clone();
    egui::Area::new(egui::Id::unique("usm-sidebar-account-menu-area"))
        .order(egui::Order::Foreground)
        .anchor(Align2::LEFT_BOTTOM, Vec2::new(8.0, -(footer_height + 16.0)))
        .show(ctx, |ui| {
            let frame = egui::Frame::new()
                .fill(visuals.window_fill)
                .stroke(visuals.window_stroke)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::same(12))
                .shadow(visuals.window_shadow);
            frame.show(ui, |ui| {
                ui.set_width(236.0);
                ui.label(
                    egui::RichText::new(t(lang, "persona.label"))
                        .size(11.0)
                        .strong(),
                );
                ui.add_space(4.0);
                egui::Grid::new("usm-persona-grid")
                    .num_columns(2)
                    .spacing(Vec2::new(6.0, 6.0))
                    .show(ui, |ui| {
                        for (index, persona_state) in PERSONA_STATES.iter().enumerate() {
                            let selected = account.persona_state == *persona_state;
                            let label = t(lang, &format!("persona.{persona_state}"));
                            let variant = if selected {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            };
                            if widgets::button(ui, &label, variant, true).clicked() {
                                view.core.send(Command::UpdatePresence {
                                    persona_state: (*persona_state).to_string(),
                                    custom_status: account.custom_status.clone(),
                                });
                                menu.open = false;
                            }
                            if index % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut menu.custom_status)
                            .hint_text(t(lang, "persona.customStatusPlaceholder"))
                            .desired_width(150.0),
                    );
                    if widgets::button(ui, &t(lang, "common.save"), ButtonVariant::Secondary, true)
                        .clicked()
                    {
                        let trimmed = menu.custom_status.trim();
                        let custom = if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed.to_string())
                        };
                        view.core.send(Command::UpdatePresence {
                            persona_state: account.persona_state.clone(),
                            custom_status: custom,
                        });
                        menu.open = false;
                    }
                });

                let other_accounts: Vec<_> = view
                    .state
                    .saved_accounts
                    .iter()
                    .filter(|saved| saved.key != account.key)
                    .cloned()
                    .collect();
                if !other_accounts.is_empty() {
                    ui.add_space(6.0);
                    ui.separator();
                    ui.label(
                        egui::RichText::new(t(lang, "signIn.savedAccounts.switch"))
                            .size(11.0)
                            .strong(),
                    );
                    for saved in other_accounts {
                        let label = if saved.persona_name.trim().is_empty() {
                            saved.username.clone()
                        } else {
                            saved.persona_name.clone()
                        };
                        if widgets::button(ui, &label, ButtonVariant::Ghost, true).clicked() {
                            view.core.send(Command::SwitchAccount { key: saved.key });
                            menu.open = false;
                        }
                    }
                }

                ui.add_space(6.0);
                if widgets::button(
                    ui,
                    &t(lang, "signIn.savedAccounts.signOut"),
                    ButtonVariant::DangerSoft,
                    true,
                )
                .clicked()
                {
                    view.core.send(Command::Logout { key: None });
                    menu.open = false;
                }
            });
        });
}

fn nav_item(ui: &mut Ui, item: NavItem<'_>) -> egui::Response {
    let width = ui.available_width().max(32.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::click());
    let visuals = ui.visuals().clone();
    let painter = ui.painter_at(rect);
    if item.active {
        painter.rect_filled(
            rect,
            CornerRadius::same(12),
            visuals.widgets.active.weak_bg_fill,
        );
    } else if response.hovered() {
        painter.rect_filled(
            rect,
            CornerRadius::same(12),
            visuals.widgets.hovered.weak_bg_fill,
        );
    }
    let accent = visuals.selection.bg_fill;
    if item.active {
        let bar = Rect::from_min_size(
            Pos2::new(rect.left(), rect.top() + 8.0),
            Vec2::new(3.0, rect.height() - 16.0),
        );
        painter.rect_filled(bar, CornerRadius::same(2), accent);
    }
    let fg = if item.active || response.hovered() {
        visuals.strong_text_color()
    } else {
        visuals.widgets.inactive.fg_stroke.color
    };
    let glyph_color = if item.active {
        accent
    } else if item.running {
        Color32::from_rgb(52, 211, 153)
    } else {
        fg
    };
    let glyph_x = if item.collapsed {
        rect.center().x
    } else {
        rect.left() + 22.0
    };
    painter.text(
        Pos2::new(glyph_x, rect.center().y),
        Align2::CENTER_CENTER,
        item.glyph,
        FontId::proportional(14.0),
        glyph_color,
    );
    if !item.collapsed {
        painter.text(
            Pos2::new(rect.left() + 40.0, rect.center().y),
            Align2::LEFT_CENTER,
            item.label,
            FontId::proportional(12.5),
            fg,
        );
        let mut right_edge = rect.right() - 10.0;
        if item.running {
            painter.circle_filled(
                Pos2::new(right_edge - 2.0, rect.center().y),
                3.0,
                Color32::from_rgb(52, 211, 153),
            );
            right_edge -= 12.0;
        }
        if let Some(badge) = item.badge {
            let galley = painter.layout_no_wrap(
                badge,
                FontId::proportional(10.0),
                visuals.strong_text_color(),
            );
            let badge_w = galley.size().x + 10.0;
            let badge_rect = Rect::from_min_size(
                Pos2::new(right_edge - badge_w, rect.center().y - 9.0),
                Vec2::new(badge_w, 18.0),
            );
            painter.rect_filled(
                badge_rect,
                CornerRadius::same(9),
                visuals.widgets.inactive.weak_bg_fill,
            );
            painter.galley(
                badge_rect.center() - galley.size() * 0.5,
                galley,
                visuals.strong_text_color(),
            );
        }
    }
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    widgets::tooltip(item.tooltip_enabled && item.collapsed, response, item.label)
}

fn status_link(ui: &mut Ui, label: &str, right: Option<&str>) -> egui::Response {
    let width = ui.available_width().max(32.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::click());
    let visuals = ui.visuals().clone();
    let painter = ui.painter_at(rect);
    if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(8), with_alpha(Color32::WHITE, 14));
    }
    painter.text(
        Pos2::new(rect.left() + 4.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(11.5),
        visuals.strong_text_color(),
    );
    if let Some(right) = right {
        let color = Color32::from_rgb(110, 231, 183);
        let galley = painter.layout_no_wrap(right.to_string(), FontId::proportional(10.0), color);
        let badge_w = galley.size().x + 10.0;
        let badge_rect = Rect::from_min_size(
            Pos2::new(rect.right() - badge_w, rect.center().y - 9.0),
            Vec2::new(badge_w, 18.0),
        );
        painter.rect_filled(badge_rect, CornerRadius::same(9), with_alpha(color, 40));
        painter.galley(badge_rect.center() - galley.size() * 0.5, galley, color);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, CoreConfig, CoreHandle};
    use crate::models::AccountProfile;
    use crate::ui::fonts::apply_font;
    use crate::ui::i18n::resolve_language;
    use crate::ui::state::{AppRoute, SamTarget, SettingsTab};
    use crate::ui::texture_cache::TextureCache;
    use crate::ui::theme::{apply_theme, get_theme};
    use crate::ui::widgets::ToastStack;
    use std::sync::Arc;
    use std::time::Duration;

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

    fn sample_logged_in_state() -> AppState {
        let mut state = AppState::default();
        state.engine_ready = true;
        state.active_account = Some(AccountProfile {
            key: "key-1".to_string(),
            steam_id: "76561198000000000".to_string(),
            username: "tester".to_string(),
            persona_name: "Test Persona".to_string(),
            persona_state: "Online".to_string(),
            custom_status: Some("Playing".to_string()),
            ..AccountProfile::default()
        });
        state.saved_accounts = vec![
            state.active_account.clone().expect("active account"),
            AccountProfile {
                key: "key-2".to_string(),
                persona_name: "Alt Account".to_string(),
                ..AccountProfile::default()
            },
        ];
        state.idling.active_app_ids = vec![730, 570];
        state.favorites = vec![730];
        state.free_giveaway_count = 2;
        state.card_farmer.is_running = true;
        state.timed_unlocker.is_running = true;
        state.discord_rpc.enabled = true;
        state.discord_rpc.connected = true;
        state.discord_rpc.active_game_name = Some("Dota 2".to_string());
        state
    }

    fn render_shell(
        ctx: &egui::Context,
        core: &CoreHandle,
        data_dir: &std::path::Path,
        state: &AppState,
        ui_state: &mut UiState,
        mut render: impl FnMut(&mut Ui, &mut ViewCtx<'_>, &mut UiState),
    ) {
        let theme = get_theme("default");
        let lang = resolve_language(&state.preferences.language);
        let mut textures = TextureCache::new(4);
        let mut toasts = ToastStack::new(3);
        let mut open_settings: Option<SettingsTab> = None;
        let mut open_sam: Option<SamTarget> = None;
        let mut route = AppRoute::Games;
        let mut search_open = false;
        let mut quit_requested = false;
        let mut view = ViewCtx {
            core,
            state,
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
            render(ui, &mut view, ui_state);
        });
        output.drop_without_applying_deltas();
    }

    #[test]
    fn close_action_matrix() {
        assert_eq!(decide_close(true, true), CloseAction::HideToTray);
        assert_eq!(decide_close(true, false), CloseAction::MinimizeFallback);
        assert_eq!(decide_close(false, true), CloseAction::Exit);
        assert_eq!(decide_close(false, false), CloseAction::Exit);
    }

    #[test]
    fn startup_window_state_matrix() {
        assert_eq!(
            startup_window_state(false, true),
            StartupWindowState::Visible
        );
        assert_eq!(
            startup_window_state(false, false),
            StartupWindowState::Visible
        );
        assert_eq!(
            startup_window_state(true, true),
            StartupWindowState::HiddenInTray
        );
        assert_eq!(
            startup_window_state(true, false),
            StartupWindowState::VisibleTrayFallbackToast
        );
    }

    #[test]
    fn window_size_constants_match_contract() {
        assert_eq!(MIN_WINDOW_SIZE, [960.0, 640.0]);
        assert_eq!(DEFAULT_WINDOW_SIZE, [1200.0, 780.0]);
    }

    #[test]
    fn titlebar_and_sidebar_render_headless_with_default_and_logged_in_states() {
        let (dir, core) = spawn_core();
        let ctx = egui::Context::default();
        let theme = get_theme("default");
        apply_theme(&ctx, theme, false);
        apply_font(&ctx, "be-vietnam-pro");

        let default_state = AppState::default();
        let mut ui_state = UiState::default();
        render_shell(
            &ctx,
            &core,
            dir.path(),
            &default_state,
            &mut ui_state,
            |ui, view, state| {
                let ctx = ui.ctx().clone();
                titlebar(ui, &ctx, view, state, false);
            },
        );
        render_shell(
            &ctx,
            &core,
            dir.path(),
            &default_state,
            &mut ui_state,
            |ui, view, state| {
                let ctx = ui.ctx().clone();
                sidebar(ui, &ctx, view, state);
            },
        );

        let logged_in = sample_logged_in_state();
        render_shell(
            &ctx,
            &core,
            dir.path(),
            &logged_in,
            &mut ui_state,
            |ui, view, state| {
                let ctx = ui.ctx().clone();
                titlebar(ui, &ctx, view, state, true);
            },
        );
        render_shell(
            &ctx,
            &core,
            dir.path(),
            &logged_in,
            &mut ui_state,
            |ui, view, state| {
                let ctx = ui.ctx().clone();
                sidebar(ui, &ctx, view, state);
            },
        );

        // Collapsed sidebar also renders without panicking.
        ui_state.sidebar_collapsed = true;
        render_shell(
            &ctx,
            &core,
            dir.path(),
            &logged_in,
            &mut ui_state,
            |ui, view, state| {
                let ctx = ui.ctx().clone();
                sidebar(ui, &ctx, view, state);
            },
        );
        shutdown_core(core);
    }

    #[test]
    fn titlebar_and_sidebar_are_not_empty_and_expose_buttons() {
        let (dir, core) = spawn_core();
        let ctx = egui::Context::default();
        apply_theme(&ctx, get_theme("default"), false);
        let logged_in = sample_logged_in_state();
        let mut ui_state = UiState::default();

        let theme = get_theme("default");
        let mut textures = TextureCache::new(4);
        let mut toasts = ToastStack::new(3);
        let mut open_settings: Option<SettingsTab> = None;
        let mut open_sam: Option<SamTarget> = None;
        let mut route = AppRoute::Games;
        let mut search_open = false;
        let mut quit_requested = false;
        let mut view = ViewCtx {
            core: &core,
            state: &logged_in,
            lang: Language::En,
            theme,
            textures: &mut textures,
            toasts: &mut toasts,
            open_settings: &mut open_settings,
            open_sam: &mut open_sam,
            route: &mut route,
            search_open: &mut search_open,
            quit_requested: &mut quit_requested,
            data_dir: dir.path(),
        };
        // Render two frames so layout settles and hover state exists.
        for _ in 0..2 {
            let output = ctx.run_ui(raw_input(), |ui| {
                let ctx = ui.ctx().clone();
                titlebar(ui, &ctx, &mut view, &mut ui_state, false);
            });
            assert!(!output.shapes.is_empty());
            output.drop_without_applying_deltas();
        }
        for _ in 0..2 {
            let output = ctx.run_ui(raw_input(), |ui| {
                let ctx = ui.ctx().clone();
                sidebar(ui, &ctx, &mut view, &mut ui_state);
            });
            assert!(!output.shapes.is_empty());
            output.drop_without_applying_deltas();
        }
        shutdown_core(core);
    }
}
