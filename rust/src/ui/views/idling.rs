//! Currently idling view stub (replaced by Task 7).

use eframe::egui;

use crate::ui::views::ViewCtx;

#[derive(Default)]
pub struct IdlingState;

pub fn show(_ui: &mut egui::Ui, _ctx: &mut ViewCtx<'_>, _state: &mut IdlingState) {}
