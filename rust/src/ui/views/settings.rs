//! Settings overlay stub (replaced by Task 9).

use eframe::egui;

use crate::ui::views::ViewCtx;

#[derive(Default)]
pub struct SettingsState;

pub fn show(_ui: &mut egui::Ui, _ctx: &mut ViewCtx<'_>, _state: &mut SettingsState) {}
