//! Themed egui widgets, modals, toasts and the artwork widget shared by views.
//!
//! All styling derives from the active `egui::Visuals` (which the app updates
//! from the selected theme preset), so widgets follow light/dark themes and
//! accent changes automatically.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Response, Sense, Stroke, StrokeKind,
    TextStyle, Ui, Vec2,
};

use crate::app::ToastKind;
use crate::ui::images::{ImageKey, ImageSource};
use crate::ui::texture_cache::{ImageState, TextureCache};

// ---------------------------------------------------------------------------
// Buttons & tooltips
// ---------------------------------------------------------------------------

/// Semantic button styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    DangerSoft,
}

struct ButtonPalette {
    fill: Color32,
    hover: Color32,
    active: Color32,
    fg: Color32,
    stroke: Stroke,
}

fn button_palette(ui: &Ui, variant: ButtonVariant) -> ButtonPalette {
    let visuals = ui.visuals();
    let accent = visuals.selection.bg_fill;
    match variant {
        ButtonVariant::Primary => ButtonPalette {
            fill: accent,
            hover: accent.gamma_multiply(1.18),
            active: accent.gamma_multiply(0.82),
            fg: Color32::WHITE,
            stroke: Stroke::NONE,
        },
        ButtonVariant::Secondary => ButtonPalette {
            fill: visuals.widgets.inactive.weak_bg_fill,
            hover: visuals.widgets.hovered.weak_bg_fill,
            active: visuals.widgets.active.weak_bg_fill,
            fg: visuals.widgets.inactive.fg_stroke.color,
            stroke: visuals.widgets.inactive.bg_stroke,
        },
        ButtonVariant::Ghost => ButtonPalette {
            fill: Color32::TRANSPARENT,
            hover: visuals.widgets.hovered.weak_bg_fill,
            active: visuals.widgets.active.weak_bg_fill,
            fg: visuals.widgets.inactive.fg_stroke.color,
            stroke: Stroke::NONE,
        },
        ButtonVariant::DangerSoft => {
            let danger = visuals.error_fg_color;
            let with_alpha = |alpha: u8| {
                Color32::from_rgba_unmultiplied(danger.r(), danger.g(), danger.b(), alpha)
            };
            ButtonPalette {
                fill: with_alpha(38),
                hover: with_alpha(70),
                active: with_alpha(100),
                fg: danger,
                stroke: Stroke::new(1.0, danger.gamma_multiply(0.55)),
            }
        }
    }
}

/// Render a themed button with hover/active/disabled states.
pub fn button(ui: &mut Ui, label: &str, variant: ButtonVariant, enabled: bool) -> Response {
    let visuals = ui.visuals().clone();
    let palette = button_palette(ui, variant);
    let font_id = TextStyle::Button.resolve(ui.style());
    let text_galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id.clone(), palette.fg);
    let size = Vec2::new(
        (text_galley.size().x + 24.0).max(32.0),
        (text_galley.size().y + 12.0).max(30.0),
    );
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);

    let (fill, fg, stroke) = if !enabled {
        let disabled_fg = visuals
            .widgets
            .noninteractive
            .fg_stroke
            .color
            .gamma_multiply(0.55);
        let disabled_fill = match variant {
            ButtonVariant::Primary | ButtonVariant::DangerSoft => palette.fill.gamma_multiply(0.35),
            ButtonVariant::Secondary => visuals.widgets.noninteractive.weak_bg_fill,
            ButtonVariant::Ghost => Color32::TRANSPARENT,
        };
        let disabled_stroke = match variant {
            ButtonVariant::Ghost => Stroke::NONE,
            _ => Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color),
        };
        (disabled_fill, disabled_fg, disabled_stroke)
    } else if response.is_pointer_button_down_on() {
        (palette.active, palette.fg, palette.stroke)
    } else if response.hovered() {
        (palette.hover, palette.fg, palette.stroke)
    } else {
        (palette.fill, palette.fg, palette.stroke)
    };

    let corner = CornerRadius::same(visuals.widgets.inactive.corner_radius.nw);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, corner, fill);
    if stroke != Stroke::NONE {
        painter.rect_stroke(rect, corner, stroke, StrokeKind::Inside);
    }
    painter.text(rect.center(), Align2::CENTER_CENTER, label, font_id, fg);

    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Attach a hover tooltip to `response`, unless tooltips are disabled.
pub fn tooltip(enabled: bool, response: Response, text: &str) -> Response {
    if enabled && !text.is_empty() {
        response.on_hover_text(text)
    } else {
        response
    }
}

// ---------------------------------------------------------------------------
// Modals
// ---------------------------------------------------------------------------

/// Show a centered modal dialog with a dimmed backdrop, card, title and close
/// button.
///
/// The modal closes — calling `on_close` — when the close button is clicked,
/// when Escape is pressed while it is the top modal, or when the backdrop
/// outside the card is clicked (inner widget clicks are not treated as
/// outside clicks). The body runs only while the modal is shown.
pub fn modal(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    on_close: impl FnOnce(),
    body: impl FnOnce(&mut Ui),
) {
    let visuals = ctx.global_style().visuals.clone();
    let frame = egui::Frame::new()
        .fill(visuals.window_fill)
        .stroke(visuals.window_stroke)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(16))
        .shadow(visuals.window_shadow);

    let response = egui::Modal::new(egui::Id::unique(("usm-modal", id)))
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_min_width(360.0);
            ui.set_max_width(560.0);
            let mut close_clicked = false;
            ui.horizontal(|ui| {
                ui.heading(title);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "×", ButtonVariant::Ghost, true).clicked() {
                        close_clicked = true;
                    }
                });
            });
            ui.separator();
            body(ui);
            close_clicked
        });

    if response.inner || response.should_close() {
        on_close();
    }
}

/// Show a confirmation modal.
///
/// Returns `Some(true)` when the proceed button is clicked, `Some(false)` when
/// the modal is cancelled (cancel button, close X, backdrop click or Escape),
/// and `None` while the modal remains open. Callers normally keep the modal
/// open by calling this every frame until it returns `Some`.
pub fn confirm_modal(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    body: impl FnOnce(&mut Ui),
    proceed_label: &str,
    cancel_label: &str,
) -> Option<bool> {
    let mut outcome: Option<bool> = None;
    let mut closed = false;
    modal(
        ctx,
        id,
        title,
        || {
            closed = true;
        },
        |ui| {
            body(ui);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if button(ui, cancel_label, ButtonVariant::Secondary, true).clicked() {
                    outcome = Some(false);
                }
                if button(ui, proceed_label, ButtonVariant::Primary, true).clicked() {
                    outcome = Some(true);
                }
            });
        },
    );
    if outcome.is_some() {
        outcome
    } else if closed {
        Some(false)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Form controls
// ---------------------------------------------------------------------------

/// Render a labeled switch. Returns `true` when the user toggled it.
pub fn toggle_switch(ui: &mut Ui, value: bool, label: &str, description: Option<&str>) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let visuals = ui.visuals().clone();
        let desired = Vec2::new(40.0, 22.0);
        let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
        let accent = visuals.selection.bg_fill;
        let off = visuals.widgets.inactive.weak_bg_fill;
        let track = if value { accent } else { off };
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(11), track);
        painter.rect_stroke(
            rect,
            CornerRadius::same(11),
            Stroke::new(1.0, visuals.widgets.inactive.bg_stroke.color),
            StrokeKind::Inside,
        );
        let radius = 8.0;
        let knob_x = if value {
            rect.right() - radius - 3.0
        } else {
            rect.left() + radius + 3.0
        };
        let knob = if value {
            Color32::WHITE
        } else {
            visuals.widgets.inactive.fg_stroke.color
        };
        painter.circle_filled(Pos2::new(knob_x, rect.center().y), radius, knob);
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            changed = true;
        }
        if !label.is_empty() {
            ui.label(label);
        }
    });
    if let Some(description) = description {
        ui.label(
            egui::RichText::new(description)
                .small()
                .color(ui.visuals().weak_text_color()),
        );
    }
    changed
}

/// Render a horizontal tab bar. Returns `true` when the selection changed.
pub fn tabs(ui: &mut Ui, current: &mut usize, labels: &[&str]) -> bool {
    if labels.is_empty() {
        *current = 0;
        return false;
    }
    let clamped = option_index(*current, labels.len());
    let previous = std::mem::replace(current, clamped);
    ui.horizontal(|ui| {
        for (index, label) in labels.iter().enumerate() {
            let selected = index == *current;
            let variant = if selected {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Ghost
            };
            if button(ui, label, variant, true).clicked() {
                *current = index;
            }
        }
    });
    *current != previous
}

/// Render a dropdown selector. Returns `true` when the selection changed.
pub fn select_dropdown(ui: &mut Ui, id: &str, current: &mut usize, options: &[&str]) -> bool {
    if options.is_empty() {
        *current = 0;
        return false;
    }
    let clamped = option_index(*current, options.len());
    let previous = std::mem::replace(current, clamped);
    ui.push_id(id, |ui| {
        let selected_text = options.get(*current).copied().unwrap_or_default();
        egui::ComboBox::from_id_salt(id)
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                for (index, option) in options.iter().enumerate() {
                    let selected = index == *current;
                    if ui.selectable_label(selected, *option).clicked() {
                        *current = index;
                    }
                }
            });
    });
    *current != previous
}

/// Render a numeric stepper with `-` and `+` buttons.
///
/// `step` is treated as a magnitude. Returns `true` when `value` changed.
pub fn number_stepper(
    ui: &mut Ui,
    id: &str,
    value: &mut i32,
    min: i32,
    max: i32,
    step: i32,
) -> bool {
    let step = step.saturating_abs();
    let neg_step = step.saturating_neg();
    let mut changed = false;
    ui.push_id(id, |ui| {
        ui.horizontal(|ui| {
            if button(ui, "-", ButtonVariant::Secondary, *value > min).clicked() {
                let next = stepper_value(*value, neg_step, min, max);
                if next != *value {
                    *value = next;
                    changed = true;
                }
            }
            ui.add_space(4.0);
            ui.label(value.to_string());
            ui.add_space(4.0);
            if button(ui, "+", ButtonVariant::Secondary, *value < max).clicked() {
                let next = stepper_value(*value, step, min, max);
                if next != *value {
                    *value = next;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Render a circular progress indicator with a centered label.
pub fn progress_ring(ui: &mut Ui, fraction: f32, size: f32, label: &str) {
    let size = size.max(1.0);
    let fraction = clamp_fraction(fraction);
    let (rect, _response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let visuals = ui.visuals().clone();
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let stroke_width = (size * 0.1).clamp(2.0, 8.0);
    let radius = ((size - stroke_width) * 0.5).max(1.0);
    let track_color = visuals.widgets.inactive.bg_stroke.color;
    painter.circle_stroke(center, radius, Stroke::new(stroke_width, track_color));

    if fraction > 0.0 {
        let accent = visuals.selection.bg_fill;
        if fraction >= 1.0 {
            painter.circle_stroke(center, radius, Stroke::new(stroke_width, accent));
        } else {
            let segments = 48usize;
            let start = -std::f32::consts::FRAC_PI_2;
            let sweep = std::f32::consts::TAU * fraction;
            let points: Vec<Pos2> = (0..=segments)
                .map(|i| {
                    let angle = start + sweep * (i as f32 / segments as f32);
                    center + Vec2::new(angle.cos(), angle.sin()) * radius
                })
                .collect();
            painter.add(egui::Shape::line(points, Stroke::new(stroke_width, accent)));
        }
    }

    let text = if label.is_empty() {
        format!("{}%", (fraction * 100.0).round() as i32)
    } else {
        label.to_string()
    };
    let font_id = FontId::proportional((size * 0.22).clamp(10.0, 22.0));
    painter.text(
        center,
        Align2::CENTER_CENTER,
        text,
        font_id,
        visuals.strong_text_color(),
    );
}

/// Render a single-line search text field.
pub fn search_input(ui: &mut Ui, id: &str, query: &mut String, placeholder: &str) -> Response {
    ui.add(
        egui::TextEdit::singleline(query)
            .id_salt(id)
            .hint_text(placeholder.to_string())
            .desired_width(ui.available_width().max(160.0)),
    )
}

// ---------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------

/// Apply `delta` to `current` and clamp the result to `[min, max]` without
/// overflowing. If `min > max` the bounds are normalized.
pub fn stepper_value(current: i32, delta: i32, min: i32, max: i32) -> i32 {
    let (low, high) = if min <= max { (min, max) } else { (max, min) };
    current.saturating_add(delta).clamp(low, high)
}

/// Clamp a progress fraction to `[0, 1]`; NaN maps to `0.0`.
pub fn clamp_fraction(f: f32) -> f32 {
    if f.is_nan() {
        0.0
    } else {
        f.clamp(0.0, 1.0)
    }
}

/// Compute the next tab index with wrap-around.
///
/// An empty tab list yields `0`. Out-of-range current values wrap by modulo
/// before applying `delta`.
pub fn next_tab_index(current: usize, len: usize, delta: i32) -> usize {
    if len == 0 {
        return 0;
    }
    let len_i = len as i64;
    let current_i = (current as i64 % len_i).rem_euclid(len_i);
    (current_i + i64::from(delta)).rem_euclid(len_i) as usize
}

/// Clamp an option index into `[0, len - 1]`; an empty list yields `0`.
pub fn option_index(current: usize, len: usize) -> usize {
    if len == 0 {
        0
    } else {
        current.min(len - 1)
    }
}

// ---------------------------------------------------------------------------
// Toasts
// ---------------------------------------------------------------------------

/// A single transient notification.
#[derive(Debug, Clone)]
pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub title: Option<String>,
    pub message: String,
    pub expires_at: Instant,
}

/// Fixed-capacity stack of the newest visible toasts.
#[derive(Debug, Clone)]
pub struct ToastStack {
    next_id: u64,
    items: Vec<Toast>,
    max_visible: usize,
}

impl ToastStack {
    /// Create a stack that keeps at most `max_visible` toasts (newest win).
    pub fn new(max_visible: usize) -> Self {
        Self {
            next_id: 1,
            items: Vec::new(),
            max_visible,
        }
    }

    /// Push a toast expiring `duration` after `now`, dropping the oldest if
    /// the stack exceeds `max_visible`.
    pub fn push(
        &mut self,
        kind: ToastKind,
        title: Option<String>,
        message: impl Into<String>,
        now: Instant,
        duration: Duration,
    ) {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let expires_at = now.checked_add(duration).unwrap_or(now);
        self.items.push(Toast {
            id,
            kind,
            title,
            message: message.into(),
            expires_at,
        });
        if self.items.len() > self.max_visible {
            let excess = self.items.len() - self.max_visible;
            self.items.drain(0..excess);
        }
    }

    /// Remove toasts whose expiry is at or before `now`.
    pub fn prune(&mut self, now: Instant) {
        self.items.retain(|toast| toast.expires_at > now);
    }

    /// Currently visible toasts, oldest first.
    pub fn items(&self) -> &[Toast] {
        &self.items
    }

    /// Configured maximum number of visible toasts.
    pub fn max_visible(&self) -> usize {
        self.max_visible
    }
}

impl Default for ToastStack {
    fn default() -> Self {
        Self::new(5)
    }
}

fn toast_accent(ui: &Ui, kind: ToastKind) -> Color32 {
    let visuals = ui.visuals();
    match kind {
        ToastKind::Info => visuals.hyperlink_color,
        ToastKind::Success => Color32::from_rgb(56, 160, 92),
        ToastKind::Warning => visuals.warn_fg_color,
        ToastKind::Error => visuals.error_fg_color,
    }
}

fn toast_glyph(kind: ToastKind) -> &'static str {
    match kind {
        ToastKind::Info => "i",
        ToastKind::Success => "✓",
        ToastKind::Warning => "!",
        ToastKind::Error => "!",
    }
}

/// Render the toast stack into `ui` (typically placed in a fixed overlay by
/// the shell). Toasts whose dismiss button is clicked are removed and reported
/// through `on_dismiss`.
pub fn render(ui: &mut Ui, toasts: &mut ToastStack, now: Instant, mut on_dismiss: impl FnMut(u64)) {
    toasts.prune(now);
    let snapshot: Vec<(u64, ToastKind, Option<String>, String)> = toasts
        .items()
        .iter()
        .map(|toast| {
            (
                toast.id,
                toast.kind,
                toast.title.clone(),
                toast.message.clone(),
            )
        })
        .collect();
    let mut dismissed: Vec<u64> = Vec::new();
    for (id, kind, title, message) in snapshot {
        let accent = toast_accent(ui, kind);
        let visuals = ui.visuals().clone();
        let frame = egui::Frame::new()
            .fill(visuals.window_fill)
            .stroke(Stroke::new(1.0, accent.gamma_multiply(0.7)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::same(12))
            .shadow(visuals.window_shadow);
        frame.show(ui, |ui| {
            ui.set_min_width(260.0);
            ui.set_max_width(380.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(toast_glyph(kind))
                        .strong()
                        .color(accent),
                );
                ui.vertical(|ui| {
                    if let Some(title) = &title {
                        ui.label(egui::RichText::new(title).strong());
                    }
                    ui.label(message);
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").clicked() {
                        dismissed.push(id);
                        on_dismiss(id);
                    }
                });
            });
        });
        ui.add_space(6.0);
    }
    if !dismissed.is_empty() {
        toasts.items.retain(|toast| !dismissed.contains(&toast.id));
    }
}

// ---------------------------------------------------------------------------
// Game artwork
// ---------------------------------------------------------------------------

/// Render artwork for a game, fetching it through `cache` when needed.
///
/// Loading shows a skeleton placeholder, ready images draw the cached texture
/// at `size`, and failures show a soft gradient with `fallback_text`. Requests
/// are not repeated while loading or failed (call
/// [`TextureCache::invalidate`] to retry).
pub fn game_artwork(
    ui: &mut Ui,
    cache: &mut TextureCache,
    core: &crate::app::CoreHandle,
    key: ImageKey,
    source: ImageSource,
    size: Vec2,
    fallback_text: &str,
) {
    let size = Vec2::new(size.x.max(1.0), size.y.max(1.0));
    let ppp = ui.ctx().pixels_per_point().max(1.0);
    let max_size = (
        ((size.x * ppp).ceil() as u32).clamp(1, 4096),
        ((size.y * ppp).ceil() as u32).clamp(1, 4096),
    );
    let state = cache.get_or_request(ui.ctx(), key, source, max_size, core);
    match state {
        ImageState::Loading => {
            let (rect, _response) = ui.allocate_exact_size(size, Sense::hover());
            let visuals = ui.visuals().clone();
            let painter = ui.painter_at(rect);
            let corner = CornerRadius::same(8);
            let base = visuals.widgets.inactive.weak_bg_fill;
            painter.rect_filled(rect, corner, base);
            let stripe = visuals.faint_bg_color.gamma_multiply(1.2);
            let band_height = (rect.height() * 0.12).clamp(4.0, 16.0);
            let mut y = rect.top() + band_height;
            while y + band_height < rect.bottom() {
                let band = egui::Rect::from_min_size(
                    Pos2::new(rect.left() + 10.0, y),
                    Vec2::new((rect.width() - 20.0).max(0.0), band_height * 0.5),
                );
                painter.rect_filled(band, CornerRadius::same(4), stripe);
                y += band_height * 2.0;
            }
        }
        ImageState::Ready(handle) => {
            ui.add(egui::Image::new((handle.id(), size)).corner_radius(CornerRadius::same(8)));
        }
        ImageState::Failed => {
            let (rect, _response) = ui.allocate_exact_size(size, Sense::hover());
            let visuals = ui.visuals().clone();
            let painter = ui.painter_at(rect);
            let corner = CornerRadius::same(8);
            let from = visuals.widgets.inactive.weak_bg_fill;
            let to = visuals.selection.bg_fill.gamma_multiply(0.35);
            let strips = 12usize;
            for i in 0..strips {
                let t = i as f32 / (strips - 1).max(1) as f32;
                let x0 = rect.left() + rect.width() * (i as f32 / strips as f32);
                let x1 = rect.left() + rect.width() * ((i + 1) as f32 / strips as f32);
                let strip = egui::Rect::from_min_max(
                    Pos2::new(x0, rect.top()),
                    Pos2::new(x1, rect.bottom()),
                );
                painter.rect_filled(strip, CornerRadius::ZERO, mix_color(from, to, t));
            }
            painter.rect_stroke(
                rect,
                corner,
                Stroke::new(1.0, visuals.widgets.inactive.bg_stroke.color),
                StrokeKind::Inside,
            );
            let text_color = visuals.strong_text_color();
            let font_id = FontId::proportional((size.y * 0.12).clamp(11.0, 18.0));
            let available = (size.x - 16.0).max(24.0);
            let galley = painter.layout(fallback_text.to_string(), font_id, text_color, available);
            let text_pos = rect.center() - galley.size() * 0.5;
            painter.galley(text_pos, galley, text_color);
        }
    }
}

fn mix_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = clamp_fraction(t);
    let lerp = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{CoreConfig, CoreHandle};
    use crate::ui::images::{ArtKind, ImageKey, ImageSource};
    use eframe::egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
    use std::sync::Arc;

    fn raw_input() -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
            ..RawInput::default()
        }
    }

    fn run_frame(ctx: &Context, mut f: impl FnMut(&mut Ui)) {
        let output = ctx.run_ui(raw_input(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                f(ui);
            });
        });
        output.drop_without_applying_deltas();
    }

    fn input_with(events: Vec<Event>) -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
            events,
            ..RawInput::default()
        }
    }

    fn run_input(
        ctx: &Context,
        events: Vec<Event>,
        mut f: impl FnMut(&mut Ui),
    ) -> egui::FullOutput {
        ctx.run_ui(input_with(events), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                f(ui);
            });
        })
    }

    fn run_events(ctx: &Context, events: Vec<Event>, f: impl FnMut(&mut Ui)) {
        let output = run_input(ctx, events, f);
        output.drop_without_applying_deltas();
    }

    fn text_rect_in_shape(shape: &egui::Shape, target: &str) -> Option<Rect> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == target => {
                Some(Rect::from_min_size(text.pos, text.galley.size()))
            }
            egui::Shape::Vec(shapes) => shapes
                .iter()
                .find_map(|child| text_rect_in_shape(child, target)),
            _ => None,
        }
    }

    fn text_rect(output: &egui::FullOutput, target: &str) -> Option<Rect> {
        output
            .shapes
            .iter()
            .find_map(|clipped| text_rect_in_shape(&clipped.shape, target))
    }

    fn find_text_rect(
        ctx: &Context,
        target: &str,
        mut render: impl FnMut(&mut Ui),
    ) -> Option<Rect> {
        // First frame sizes the modal area; inspect the second frame.
        run_frame(ctx, &mut render);
        let output = run_input(ctx, Vec::new(), &mut render);
        let found = text_rect(&output, target);
        output.drop_without_applying_deltas();
        found
    }

    fn switch_rect_in_shape(shape: &egui::Shape) -> Option<Pos2> {
        match shape {
            egui::Shape::Rect(rect_shape)
                if (rect_shape.rect.width() - 40.0).abs() < 0.5
                    && (rect_shape.rect.height() - 22.0).abs() < 0.5 =>
            {
                Some(rect_shape.rect.center())
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(switch_rect_in_shape),
            _ => None,
        }
    }

    fn find_toggle_switch_center(mut render: impl FnMut(&mut Ui)) -> Pos2 {
        let ctx = Context::default();
        let output = run_input(&ctx, Vec::new(), &mut render);
        let center = output
            .shapes
            .iter()
            .find_map(|clipped| switch_rect_in_shape(&clipped.shape));
        output.drop_without_applying_deltas();
        center.expect("toggle switch track rect not found")
    }

    fn pointer_button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// Simulate a full pointer click (hover, press, release) across three
    /// frames, rendering `render` each frame.
    fn click_at(ctx: &Context, pos: Pos2, mut render: impl FnMut(&mut Ui)) {
        run_events(ctx, vec![Event::PointerMoved(pos)], &mut render);
        run_events(ctx, vec![pointer_button(pos, true)], &mut render);
        run_events(ctx, vec![pointer_button(pos, false)], &mut render);
    }

    fn escape_event() -> Event {
        Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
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

    #[test]
    fn stepper_value_clamps_and_handles_steps() {
        assert_eq!(stepper_value(5, 3, 0, 10), 8);
        assert_eq!(stepper_value(5, -3, 0, 10), 2);
        assert_eq!(stepper_value(9, 5, 0, 10), 10);
        assert_eq!(stepper_value(1, -5, 0, 10), 0);
        assert_eq!(stepper_value(4, 2, 10, 20), 10);
        assert_eq!(stepper_value(15, 0, 10, 20), 15);
        assert_eq!(stepper_value(15, 0, 20, 10), 15);
        assert_eq!(stepper_value(i32::MAX, 1, 0, i32::MAX), i32::MAX);
        assert_eq!(stepper_value(i32::MIN, -1, i32::MIN, 0), i32::MIN);
        // step of 0 leaves the value unchanged (still clamped).
        assert_eq!(stepper_value(5, 0, 0, 10), 5);
    }

    #[test]
    fn clamp_fraction_handles_nan_negative_and_overflow() {
        assert_eq!(clamp_fraction(f32::NAN), 0.0);
        assert_eq!(clamp_fraction(-0.5), 0.0);
        assert_eq!(clamp_fraction(0.0), 0.0);
        assert_eq!(clamp_fraction(0.42), 0.42);
        assert_eq!(clamp_fraction(1.0), 1.0);
        assert_eq!(clamp_fraction(1.5), 1.0);
        assert_eq!(clamp_fraction(f32::INFINITY), 1.0);
        assert_eq!(clamp_fraction(f32::NEG_INFINITY), 0.0);
    }

    #[test]
    fn next_tab_index_wraps_in_both_directions() {
        assert_eq!(next_tab_index(0, 3, 1), 1);
        assert_eq!(next_tab_index(2, 3, 1), 0);
        assert_eq!(next_tab_index(0, 3, -1), 2);
        assert_eq!(next_tab_index(1, 3, -5), 2);
        assert_eq!(next_tab_index(1, 3, 0), 1);
        assert_eq!(next_tab_index(0, 0, 1), 0);
        assert_eq!(next_tab_index(99, 3, 1), 1);
    }

    #[test]
    fn option_index_clamps_to_valid_range() {
        assert_eq!(option_index(0, 3), 0);
        assert_eq!(option_index(2, 3), 2);
        assert_eq!(option_index(7, 3), 2);
        assert_eq!(option_index(0, 0), 0);
        assert_eq!(option_index(5, 1), 0);
    }

    #[test]
    fn toast_stack_caps_to_newest_and_prunes() {
        let now = Instant::now();
        let mut stack = ToastStack::new(3);
        for i in 0..5 {
            stack.push(
                if i % 2 == 0 {
                    ToastKind::Info
                } else {
                    ToastKind::Error
                },
                Some(format!("title-{i}")),
                format!("message-{i}"),
                now + Duration::from_millis(i),
                Duration::from_millis(10),
            );
        }
        assert_eq!(stack.items().len(), 3);
        let messages: Vec<&str> = stack.items().iter().map(|t| t.message.as_str()).collect();
        assert_eq!(messages, vec!["message-2", "message-3", "message-4"]);
        assert_eq!(stack.max_visible(), 3);

        // IDs are unique and increasing.
        let ids: Vec<u64> = stack.items().iter().map(|t| t.id).collect();
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));

        // Prune before any expiry keeps everything.
        stack.prune(now + Duration::from_millis(4));
        assert_eq!(stack.items().len(), 3);

        // Expiry is exclusive: toasts expire at expires_at <= now.
        stack.prune(now + Duration::from_millis(13));
        let remaining: Vec<&str> = stack.items().iter().map(|t| t.message.as_str()).collect();
        assert_eq!(remaining, vec!["message-4"]);

        stack.prune(now + Duration::from_secs(30));
        assert!(stack.items().is_empty());
    }

    #[test]
    fn toast_stack_default_caps_at_five() {
        let now = Instant::now();
        let mut stack = ToastStack::default();
        for i in 0..8 {
            stack.push(
                ToastKind::Success,
                None,
                format!("m{i}"),
                now,
                Duration::from_secs(5),
            );
        }
        assert_eq!(stack.items().len(), 5);
        assert_eq!(stack.max_visible(), 5);
        assert_eq!(stack.items()[0].message, "m3");
        assert_eq!(stack.items()[4].message, "m7");
    }

    #[test]
    fn buttons_tabs_stepper_progress_search_render_headless() {
        let ctx = Context::default();
        let mut current_tab = 0usize;
        let mut dropdown = 2usize;
        let mut value = 5i32;
        let mut query = String::from("half-life");
        let mut toggled = false;

        run_frame(&ctx, |ui| {
            for variant in [
                ButtonVariant::Primary,
                ButtonVariant::Secondary,
                ButtonVariant::Ghost,
                ButtonVariant::DangerSoft,
            ] {
                let _ = button(ui, "Action", variant, true);
                let _ = button(ui, "Action", variant, false);
            }
            let _ = tooltip(
                true,
                button(ui, "Hover", ButtonVariant::Secondary, true),
                "tip",
            );
            let _ = tooltip(
                false,
                button(ui, "Hover", ButtonVariant::Ghost, true),
                "tip",
            );
            toggled = toggle_switch(ui, true, "Switch", Some("Description"));
            let _ = tabs(ui, &mut current_tab, &["One", "Two", "Three"]);
            let _ = select_dropdown(ui, "dd", &mut dropdown, &["A", "B", "C"]);
            let _ = number_stepper(ui, "stepper", &mut value, 0, 10, 2);
            progress_ring(ui, 0.4, 64.0, "40%");
            progress_ring(ui, f32::NAN, 48.0, "");
            let _ = search_input(ui, "search", &mut query, "Search games...");
        });
        assert!(!toggled);
        assert_eq!(current_tab, 0);
        assert_eq!(dropdown, 2);
        assert_eq!(value, 5);
        assert_eq!(query, "half-life");
    }

    #[test]
    fn tabs_and_dropdown_clamp_out_of_range_index() {
        let ctx = Context::default();
        let mut current_tab = 9usize;
        let mut dropdown = 9usize;
        run_frame(&ctx, |ui| {
            let _ = tabs(ui, &mut current_tab, &["A", "B"]);
            let _ = select_dropdown(ui, "dd", &mut dropdown, &["A", "B"]);
        });
        assert_eq!(current_tab, 1);
        assert_eq!(dropdown, 1);
    }

    #[test]
    fn modal_and_confirm_modal_render_headless_and_stay_open() {
        let ctx = Context::default();
        let mut closed = false;
        let mut outcome: Option<bool> = None;

        run_frame(&ctx, |ui| {
            ui.label("background");
        });
        let output = ctx.run_ui(raw_input(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.label("background");
                modal(
                    &ctx,
                    "test-modal",
                    "Modal title",
                    || closed = true,
                    |ui| {
                        let _ = button(ui, "Inner", ButtonVariant::Primary, true);
                        ui.label("Body");
                    },
                );
                outcome = confirm_modal(
                    &ctx,
                    "confirm-modal",
                    "Confirm?",
                    |ui| {
                        ui.label("Are you sure?");
                    },
                    "Proceed",
                    "Cancel",
                );
            });
        });
        output.drop_without_applying_deltas();

        assert!(!closed);
        assert_eq!(outcome, None);
    }

    #[test]
    fn toast_render_and_dismiss_callback_work_headless() {
        let ctx = Context::default();
        let now = Instant::now();
        let mut stack = ToastStack::default();
        stack.push(
            ToastKind::Success,
            Some("Saved".to_string()),
            "Preferences updated",
            now,
            Duration::from_secs(5),
        );
        stack.push(
            ToastKind::Error,
            None,
            "Something failed",
            now,
            Duration::from_secs(5),
        );
        let mut dismissed = Vec::new();
        run_frame(&ctx, |ui| {
            render(ui, &mut stack, now, |id| dismissed.push(id));
        });
        assert!(dismissed.is_empty());
        assert_eq!(stack.items().len(), 2);

        // Expired toasts are pruned while rendering.
        run_frame(&ctx, |ui| {
            render(ui, &mut stack, now + Duration::from_secs(10), |id| {
                dismissed.push(id);
            });
        });
        assert!(stack.items().is_empty());
        assert!(dismissed.is_empty());
    }

    #[test]
    fn game_artwork_renders_loading_ready_and_failed_states() {
        let (dir, core) = spawn_core();
        let ctx = Context::default();
        let mut cache = TextureCache::new(4);
        let key = ImageKey::Artwork {
            app_id: 570,
            kind: ArtKind::Cover,
        };
        let source = ImageSource::Url("invalid://not-fetched".to_string());

        // First frame: cache miss enqueues a request and shows the skeleton.
        run_frame(&ctx, |ui| {
            game_artwork(
                ui,
                &mut cache,
                &core,
                key.clone(),
                source.clone(),
                Vec2::new(120.0, 160.0),
                "Dota 2",
            );
        });
        assert!(cache.contains(&key));
        assert!(matches!(cache.state(&key), ImageState::Loading));

        // Second frame while still loading: no extra entry, still skeleton.
        run_frame(&ctx, |ui| {
            game_artwork(
                ui,
                &mut cache,
                &core,
                key.clone(),
                source.clone(),
                Vec2::new(120.0, 160.0),
                "Dota 2",
            );
        });
        assert_eq!(cache.len(), 1);

        // Ingest a ready image and render it.
        run_frame(&ctx, |_ui| {
            cache.ingest(
                &ctx,
                key.clone(),
                Ok(crate::ui::images::DecodedImage {
                    width: 2,
                    height: 2,
                    rgba: [10u8, 20, 30, 255].repeat(4),
                }),
            );
        });
        run_frame(&ctx, |ui| {
            game_artwork(
                ui,
                &mut cache,
                &core,
                key.clone(),
                source.clone(),
                Vec2::new(120.0, 160.0),
                "Dota 2",
            );
        });
        assert!(matches!(cache.state(&key), ImageState::Ready(_)));

        // Invalidate then ingest failure: placeholder with fallback text.
        cache.invalidate(&key);
        run_frame(&ctx, |_ui| {
            cache.ingest(&ctx, key.clone(), Err("network down".to_string()));
        });
        run_frame(&ctx, |ui| {
            game_artwork(
                ui,
                &mut cache,
                &core,
                key.clone(),
                source.clone(),
                Vec2::new(120.0, 160.0),
                "Dota 2",
            );
        });
        assert!(matches!(cache.state(&key), ImageState::Failed));
        assert_eq!(cache.len(), 1);

        let mut core = core;
        core.shutdown(Duration::from_secs(2));
        drop(dir);
    }

    #[test]
    fn number_stepper_i32_min_step_does_not_panic_and_clamps() {
        let ctx = Context::default();
        let mut value = 3i32;
        let mut changed = false;
        let output = run_input(&ctx, Vec::new(), |ui| {
            changed = number_stepper(ui, "min-step", &mut value, 0, 10, i32::MIN);
        });
        let plus = text_rect(&output, "+").expect("plus button text");
        output.drop_without_applying_deltas();
        assert!(!changed);
        assert_eq!(value, 3);

        let mut render_on = |ui: &mut Ui| {
            changed = number_stepper(ui, "min-step", &mut value, 0, 10, i32::MIN);
        };
        click_at(&ctx, plus.center(), &mut render_on);
        assert!(changed);
        assert_eq!(value, 10);
    }

    #[test]
    fn modal_esc_close_button_backdrop_and_inner_clicks() {
        let ctx = Context::default();
        let mut closed = 0usize;
        let mut inner_clicks: usize;

        // Escape closes the modal once (a warm-up frame registers the modal
        // layer as top-most, matching real multi-frame usage).
        run_frame(&ctx, |_ui| {
            modal(
                &ctx,
                "modal-esc",
                "Esc modal",
                || closed += 1,
                |ui| {
                    ui.label("Body");
                },
            );
        });
        assert_eq!(closed, 0);
        run_events(&ctx, vec![escape_event()], |_ui| {
            modal(
                &ctx,
                "modal-esc",
                "Esc modal",
                || closed += 1,
                |ui| {
                    ui.label("Body");
                },
            );
        });
        assert_eq!(closed, 1);

        // Clicking an inner button activates it and does not close the modal.
        closed = 0;
        inner_clicks = 0;
        let inner_rect = find_text_rect(&ctx, "Inner", |_ui| {
            modal(
                &ctx,
                "modal-inner",
                "Inner modal",
                || closed += 1,
                |ui| {
                    if button(ui, "Inner", ButtonVariant::Primary, true).clicked() {
                        inner_clicks += 1;
                    }
                    ui.label("Body");
                },
            );
        })
        .expect("inner button text");
        click_at(&ctx, inner_rect.center(), |_ui| {
            modal(
                &ctx,
                "modal-inner",
                "Inner modal",
                || closed += 1,
                |ui| {
                    if button(ui, "Inner", ButtonVariant::Primary, true).clicked() {
                        inner_clicks += 1;
                    }
                    ui.label("Body");
                },
            );
        });
        assert_eq!(inner_clicks, 1);
        assert_eq!(closed, 0);

        // The close X closes the modal.
        let close_rect = find_text_rect(&ctx, "×", |_ui| {
            modal(
                &ctx,
                "modal-x",
                "X modal",
                || closed += 1,
                |ui| {
                    ui.label("Body");
                },
            );
        })
        .expect("close button text");
        click_at(&ctx, close_rect.center(), |_ui| {
            modal(
                &ctx,
                "modal-x",
                "X modal",
                || closed += 1,
                |ui| {
                    ui.label("Body");
                },
            );
        });
        assert_eq!(closed, 1);

        // Clicking the backdrop outside the card closes the modal.
        closed = 0;
        run_frame(&ctx, |_ui| {
            modal(
                &ctx,
                "modal-backdrop",
                "Backdrop modal",
                || closed += 1,
                |ui| {
                    ui.label("Body");
                },
            );
        });
        assert_eq!(closed, 0);
        click_at(&ctx, Pos2::new(5.0, 5.0), |_ui| {
            modal(
                &ctx,
                "modal-backdrop",
                "Backdrop modal",
                || closed += 1,
                |ui| {
                    ui.label("Body");
                },
            );
        });
        assert_eq!(closed, 1);
    }

    #[test]
    fn confirm_modal_proceed_cancel_esc_and_backdrop() {
        let ctx = Context::default();
        let mut outcome: Option<bool> = None;

        // Proceed button -> Some(true).
        let mut render_proceed = |_ui: &mut Ui| {
            let next = confirm_modal(
                &ctx,
                "confirm-proceed",
                "Confirm?",
                |ui| {
                    ui.label("Sure?");
                },
                "Proceed",
                "Cancel",
            );
            if next.is_some() {
                outcome = next;
            }
        };
        let proceed_rect =
            find_text_rect(&ctx, "Proceed", &mut render_proceed).expect("proceed text");
        click_at(&ctx, proceed_rect.center(), &mut render_proceed);
        assert_eq!(outcome, Some(true));

        // Cancel button -> Some(false).
        outcome = None;
        let mut render_cancel = |_ui: &mut Ui| {
            let next = confirm_modal(
                &ctx,
                "confirm-cancel",
                "Confirm?",
                |ui| {
                    ui.label("Sure?");
                },
                "Proceed",
                "Cancel",
            );
            if next.is_some() {
                outcome = next;
            }
        };
        let cancel_rect = find_text_rect(&ctx, "Cancel", &mut render_cancel).expect("cancel text");
        click_at(&ctx, cancel_rect.center(), &mut render_cancel);
        assert_eq!(outcome, Some(false));

        // Escape -> Some(false). Warm up the modal layer first.
        outcome = None;
        run_frame(&ctx, |_ui| {
            let next = confirm_modal(
                &ctx,
                "confirm-esc",
                "Confirm?",
                |ui| {
                    ui.label("Sure?");
                },
                "Proceed",
                "Cancel",
            );
            if next.is_some() {
                outcome = next;
            }
        });
        assert_eq!(outcome, None);
        run_events(&ctx, vec![escape_event()], |_ui| {
            let next = confirm_modal(
                &ctx,
                "confirm-esc",
                "Confirm?",
                |ui| {
                    ui.label("Sure?");
                },
                "Proceed",
                "Cancel",
            );
            if next.is_some() {
                outcome = next;
            }
        });
        assert_eq!(outcome, Some(false));

        // Backdrop click -> Some(false).
        outcome = None;
        run_frame(&ctx, |_ui| {
            let next = confirm_modal(
                &ctx,
                "confirm-backdrop",
                "Confirm?",
                |ui| {
                    ui.label("Sure?");
                },
                "Proceed",
                "Cancel",
            );
            if next.is_some() {
                outcome = next;
            }
        });
        assert_eq!(outcome, None);
        click_at(&ctx, Pos2::new(5.0, 5.0), |_ui| {
            let next = confirm_modal(
                &ctx,
                "confirm-backdrop",
                "Confirm?",
                |ui| {
                    ui.label("Sure?");
                },
                "Proceed",
                "Cancel",
            );
            if next.is_some() {
                outcome = next;
            }
        });
        assert_eq!(outcome, Some(false));
    }

    #[test]
    fn toggle_switch_click_returns_changed_true() {
        let ctx = Context::default();
        let mut changed = false;
        let center = find_toggle_switch_center(|ui| {
            changed = toggle_switch(ui, false, "Switch", None);
        });
        let mut render = |ui: &mut Ui| {
            changed = toggle_switch(ui, false, "Switch", None);
        };
        click_at(&ctx, center, &mut render);
        assert!(changed);
    }
}
