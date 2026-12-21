//! SAM overlay stub (replaced by Task 8).

use eframe::egui;

use crate::ui::views::ViewCtx;

#[derive(Default)]
pub struct SamState;

pub fn show(_ui: &mut egui::Ui, _ctx: &mut ViewCtx<'_>, _state: &mut SamState) {}
