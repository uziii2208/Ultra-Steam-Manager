//! Font registry for the 9 self-hosted Google Fonts with Vietnamese support.
//!
//! Ported from `src/theme/fonts.ts` (`FONT_OPTIONS`, `FONT_ALIASES`,
//! `resolveFontOption`, `applyFontChoice`). Only the active font family is
//! handed to egui at a time; the remaining files stay as static byte slices and
//! are never parsed into memory until selected.

use std::sync::Arc;

use eframe::egui::{self, Context, FontData, FontDefinitions, FontFamily};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontId {
    BeVietnamPro,
    Inter,
    PlusJakarta,
    ChakraPetch,
    SpaceGrotesk,
    Montserrat,
    Bungee,
    JetBrainsMono,
    Unbounded,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontOption {
    pub id: FontId,
    pub id_str: &'static str,
    pub label: &'static str,
    pub scale: f32,
}

static FONT_OPTIONS: &[FontOption] = &[
    FontOption {
        id: FontId::BeVietnamPro,
        id_str: "be-vietnam-pro",
        label: "Be Vietnam Pro",
        scale: 1.0,
    },
    FontOption {
        id: FontId::Inter,
        id_str: "inter",
        label: "Inter",
        scale: 1.0,
    },
    FontOption {
        id: FontId::PlusJakarta,
        id_str: "plus-jakarta",
        label: "Plus Jakarta Sans",
        scale: 1.0,
    },
    FontOption {
        id: FontId::ChakraPetch,
        id_str: "chakra-petch",
        label: "Chakra Petch (Sci-Fi HUD)",
        scale: 1.01,
    },
    FontOption {
        id: FontId::SpaceGrotesk,
        id_str: "space-grotesk",
        label: "Space Grotesk",
        scale: 1.0,
    },
    FontOption {
        id: FontId::Montserrat,
        id_str: "montserrat",
        label: "Montserrat",
        scale: 0.99,
    },
    FontOption {
        id: FontId::Bungee,
        id_str: "bungee",
        label: "Bungee",
        scale: 0.92,
    },
    FontOption {
        id: FontId::JetBrainsMono,
        id_str: "jetbrains-mono",
        label: "JetBrains Mono",
        scale: 0.96,
    },
    FontOption {
        id: FontId::Unbounded,
        id_str: "unbounded",
        label: "Unbounded",
        scale: 0.94,
    },
];

pub fn all_fonts() -> &'static [FontOption] {
    FONT_OPTIONS
}

/// Resolve a font id or alias exactly like `resolveFontOption` in `fonts.ts`.
/// Unknown or empty ids fall back to Be Vietnam Pro.
pub fn resolve_font(id: &str) -> &'static FontOption {
    let canonical = match id {
        "default" | "beVietnamPro" | "be-vietnam-pro" => FontId::BeVietnamPro,
        "inter" => FontId::Inter,
        "plusJakarta" | "plusJakartaSans" | "plus-jakarta" | "plus-jakarta-sans" => {
            FontId::PlusJakarta
        }
        "chakraPetch" | "chakra-petch" => FontId::ChakraPetch,
        "spaceGrotesk" | "space-grotesk" => FontId::SpaceGrotesk,
        "montserrat" => FontId::Montserrat,
        "bungee" => FontId::Bungee,
        "jetbrainsMono" | "jetbrains-mono" => FontId::JetBrainsMono,
        "unbounded" => FontId::Unbounded,
        _ => FontId::BeVietnamPro,
    };
    FONT_OPTIONS
        .iter()
        .find(|option| option.id == canonical)
        .unwrap_or(&FONT_OPTIONS[0])
}

/// Raw static TTF bytes for one font family.
pub fn font_bytes(id: FontId) -> &'static [u8] {
    match id {
        FontId::BeVietnamPro => include_bytes!("../../assets/fonts/BeVietnamPro-Regular.ttf"),
        FontId::Inter => include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
        FontId::PlusJakarta => {
            include_bytes!("../../assets/fonts/PlusJakartaSans-Regular.ttf")
        }
        FontId::ChakraPetch => include_bytes!("../../assets/fonts/ChakraPetch-Regular.ttf"),
        FontId::SpaceGrotesk => include_bytes!("../../assets/fonts/SpaceGrotesk-Regular.ttf"),
        FontId::Montserrat => include_bytes!("../../assets/fonts/Montserrat-Regular.ttf"),
        FontId::Bungee => include_bytes!("../../assets/fonts/Bungee-Regular.ttf"),
        FontId::JetBrainsMono => include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf"),
        FontId::Unbounded => include_bytes!("../../assets/fonts/Unbounded-Regular.ttf"),
    }
}

const ACTIVE_FONT_KEY: &str = "ultra_steam_manager.active_font";
const ACTIVE_FONT_SCALE_KEY: &str = "ultra_steam_manager.active_font_scale";
const APPLIED_FONT_ID: &str = "ultra_steam_manager.applied_font";

/// Apply the selected font family and its scale to the egui context.
///
/// Registers only the active font family as the primary proportional font,
/// keeping the bundled egui default fonts (and icon font) as fallbacks so
/// missing glyphs still render. Monospace stays on the egui default.
pub fn apply_font(ctx: &Context, id: &str) {
    let option = resolve_font(id);
    let applied_id = egui::Id::unique(APPLIED_FONT_ID);
    if ctx.data(|data| data.get_temp::<FontId>(applied_id)) == Some(option.id) {
        return;
    }

    let mut definitions = FontDefinitions::default();
    definitions.font_data.insert(
        "USM-Active".to_owned(),
        Arc::new(FontData::from_static(font_bytes(option.id))),
    );
    definitions
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "USM-Active".to_owned());
    ctx.set_fonts(definitions);

    let base_styles = egui::Style::default().text_styles;
    let scale = option.scale;
    ctx.all_styles_mut(|style| {
        for (text_style, font_id) in style.text_styles.iter_mut() {
            let base_size = base_styles
                .get(text_style)
                .map_or(font_id.size, |default_font| default_font.size);
            font_id.size = base_size * scale;
        }
    });

    ctx.data_mut(|data| {
        data.insert_temp(applied_id, option.id);
        data.insert_temp(egui::Id::unique(ACTIVE_FONT_KEY), option.id);
        data.insert_temp(egui::Id::unique(ACTIVE_FONT_SCALE_KEY), scale);
    });
}

/// Active font family last applied through [`apply_font`] (defaults to Be Vietnam Pro).
pub fn current_font(ctx: &Context) -> FontId {
    ctx.data(|data| data.get_temp::<FontId>(egui::Id::unique(ACTIVE_FONT_KEY)))
        .unwrap_or(FontId::BeVietnamPro)
}

/// Active font scale last applied through [`apply_font`] (defaults to `1.0`).
pub fn current_font_scale(ctx: &Context) -> f32 {
    ctx.data(|data| data.get_temp::<f32>(egui::Id::unique(ACTIVE_FONT_SCALE_KEY)))
        .unwrap_or(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::TextStyle;

    #[test]
    fn nine_font_options_in_ts_order_with_scales() {
        let fonts = all_fonts();
        assert_eq!(fonts.len(), 9);
        let expected = [
            ("be-vietnam-pro", "Be Vietnam Pro", 1.0_f32),
            ("inter", "Inter", 1.0),
            ("plus-jakarta", "Plus Jakarta Sans", 1.0),
            ("chakra-petch", "Chakra Petch (Sci-Fi HUD)", 1.01),
            ("space-grotesk", "Space Grotesk", 1.0),
            ("montserrat", "Montserrat", 0.99),
            ("bungee", "Bungee", 0.92),
            ("jetbrains-mono", "JetBrains Mono", 0.96),
            ("unbounded", "Unbounded", 0.94),
        ];
        for (option, (id, label, scale)) in fonts.iter().zip(expected) {
            assert_eq!(option.id_str, id);
            assert_eq!(option.label, label);
            assert!((option.scale - scale).abs() < f32::EPSILON);
            assert_eq!(resolve_font(id).id, option.id);
        }
    }

    #[test]
    fn resolve_font_aliases_and_fallback() {
        assert_eq!(resolve_font("default").id_str, "be-vietnam-pro");
        assert_eq!(resolve_font("beVietnamPro").id_str, "be-vietnam-pro");
        assert_eq!(resolve_font("be-vietnam-pro").id_str, "be-vietnam-pro");
        assert_eq!(resolve_font("plusJakarta").id_str, "plus-jakarta");
        assert_eq!(resolve_font("plusJakartaSans").id_str, "plus-jakarta");
        assert_eq!(resolve_font("plus-jakarta-sans").id_str, "plus-jakarta");
        assert_eq!(resolve_font("chakraPetch").id_str, "chakra-petch");
        assert_eq!(resolve_font("spaceGrotesk").id_str, "space-grotesk");
        assert_eq!(resolve_font("jetbrainsMono").id_str, "jetbrains-mono");
        assert_eq!(resolve_font("unbounded").id_str, "unbounded");
        assert_eq!(resolve_font("").id_str, "be-vietnam-pro");
        assert_eq!(resolve_font("unknown-font").id_str, "be-vietnam-pro");
    }

    #[test]
    fn all_font_bytes_are_non_empty_ttf_or_otf() {
        for option in all_fonts() {
            let bytes = font_bytes(option.id);
            assert!(
                bytes.len() > 10_000,
                "font {} unexpectedly small ({})",
                option.id_str,
                bytes.len()
            );
            let magic = &bytes[..4];
            assert!(
                magic == [0x00, 0x01, 0x00, 0x00] || magic == b"OTTO",
                "font {} has invalid magic {:02x?}",
                option.id_str,
                magic
            );
        }
    }

    #[test]
    fn apply_font_sets_scale_and_tracks_active_font() {
        let ctx = Context::default();
        let base_body = ctx.style_of(egui::Theme::Dark).text_styles[&TextStyle::Body].size;
        apply_font(&ctx, "bungee");
        assert_eq!(current_font(&ctx), FontId::Bungee);
        assert!((current_font_scale(&ctx) - 0.92).abs() < f32::EPSILON);
        let scaled_body = ctx.style_of(egui::Theme::Dark).text_styles[&TextStyle::Body].size;
        assert!((scaled_body - base_body * 0.92).abs() < 0.01);

        apply_font(&ctx, "chakraPetch");
        assert_eq!(current_font(&ctx), FontId::ChakraPetch);
        let scaled_body = ctx.style_of(egui::Theme::Dark).text_styles[&TextStyle::Body].size;
        assert!((scaled_body - base_body * 1.01).abs() < 0.01);

        apply_font(&ctx, "unknown-font");
        assert_eq!(current_font(&ctx), FontId::BeVietnamPro);
        let reset_body = ctx.style_of(egui::Theme::Dark).text_styles[&TextStyle::Body].size;
        assert!((reset_body - base_body).abs() < f32::EPSILON);
    }
}
