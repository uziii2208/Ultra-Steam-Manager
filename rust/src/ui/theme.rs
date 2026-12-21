//! Theme presets, color tokens and egui visual application.
//!
//! Ported verbatim from `src/theme/presets.ts`: 18 presets (8 static color
//! themes + 10 animated WebGL1 signature shader themes), with the same token
//! values, localized names/descriptions, swatches and ordering.

use std::sync::LazyLock;

use eframe::egui::{self, Color32, Context, Stroke, Theme, ThemePreference, Visuals};

/// Identifier of one of the 10 animated ambient shaders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AmbientShaderId {
    SonMai,
    HaLong,
    Aurora,
    Synthwave,
    Nebula,
    Ember,
    Abyss,
    Sakura,
    Circuit,
    Luxe,
}

impl AmbientShaderId {
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "sonMai" => Some(Self::SonMai),
            "haLong" => Some(Self::HaLong),
            "aurora" => Some(Self::Aurora),
            "synthwave" => Some(Self::Synthwave),
            "nebula" => Some(Self::Nebula),
            "ember" => Some(Self::Ember),
            "abyss" => Some(Self::Abyss),
            "sakura" => Some(Self::Sakura),
            "circuit" => Some(Self::Circuit),
            "luxe" => Some(Self::Luxe),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::SonMai => "sonMai",
            Self::HaLong => "haLong",
            Self::Aurora => "aurora",
            Self::Synthwave => "synthwave",
            Self::Nebula => "nebula",
            Self::Ember => "ember",
            Self::Abyss => "abyss",
            Self::Sakura => "sakura",
            Self::Circuit => "circuit",
            Self::Luxe => "luxe",
        }
    }
}

/// Identifier of one of the 18 theme presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeId {
    Default,
    Blue,
    Crimson,
    Violet,
    Rose,
    Amber,
    OledBlack,
    SnowLight,
    SonMai,
    HaLong,
    Aurora,
    Synthwave,
    Nebula,
    Ember,
    Abyss,
    Sakura,
    Circuit,
    Luxe,
}

impl ThemeId {
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "default" => Some(Self::Default),
            "blue" => Some(Self::Blue),
            "crimson" => Some(Self::Crimson),
            "violet" => Some(Self::Violet),
            "rose" => Some(Self::Rose),
            "amber" => Some(Self::Amber),
            "oledBlack" => Some(Self::OledBlack),
            "snowLight" => Some(Self::SnowLight),
            "sonMai" => Some(Self::SonMai),
            "haLong" => Some(Self::HaLong),
            "aurora" => Some(Self::Aurora),
            "synthwave" => Some(Self::Synthwave),
            "nebula" => Some(Self::Nebula),
            "ember" => Some(Self::Ember),
            "abyss" => Some(Self::Abyss),
            "sakura" => Some(Self::Sakura),
            "circuit" => Some(Self::Circuit),
            "luxe" => Some(Self::Luxe),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Blue => "blue",
            Self::Crimson => "crimson",
            Self::Violet => "violet",
            Self::Rose => "rose",
            Self::Amber => "amber",
            Self::OledBlack => "oledBlack",
            Self::SnowLight => "snowLight",
            Self::SonMai => "sonMai",
            Self::HaLong => "haLong",
            Self::Aurora => "aurora",
            Self::Synthwave => "synthwave",
            Self::Nebula => "nebula",
            Self::Ember => "ember",
            Self::Abyss => "abyss",
            Self::Sakura => "sakura",
            Self::Circuit => "circuit",
            Self::Luxe => "luxe",
        }
    }

    pub fn is_animated(self) -> bool {
        self.shader_id().is_some()
    }

    pub fn shader_id(self) -> Option<AmbientShaderId> {
        match self {
            Self::SonMai => Some(AmbientShaderId::SonMai),
            Self::HaLong => Some(AmbientShaderId::HaLong),
            Self::Aurora => Some(AmbientShaderId::Aurora),
            Self::Synthwave => Some(AmbientShaderId::Synthwave),
            Self::Nebula => Some(AmbientShaderId::Nebula),
            Self::Ember => Some(AmbientShaderId::Ember),
            Self::Abyss => Some(AmbientShaderId::Abyss),
            Self::Sakura => Some(AmbientShaderId::Sakura),
            Self::Circuit => Some(AmbientShaderId::Circuit),
            Self::Luxe => Some(AmbientShaderId::Luxe),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeCategory {
    Color,
    Animated,
}

/// Resolved color tokens for a theme (all parsed to sRGB `Color32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeTokens {
    pub bg_canvas: Color32,
    pub bg_chrome: Color32,
    pub bg_overlay: Color32,
    pub bg_surface: Color32,
    pub bg_surface_hover: Color32,
    pub bg_control: Color32,
    pub bg_control_hover: Color32,
    pub bg_tertiary: Color32,
    pub border_subtle: Color32,
    pub border_default: Color32,
    pub fg_primary: Color32,
    pub fg_muted: Color32,
    pub accent: Color32,
    pub accent_fg: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePreset {
    pub id: ThemeId,
    pub name_vi: &'static str,
    pub name_en: &'static str,
    pub description_vi: &'static str,
    pub description_en: &'static str,
    pub category: ThemeCategory,
    pub is_light: bool,
    pub shader_id: Option<AmbientShaderId>,
    pub swatch: [Color32; 3],
    pub tokens: ThemeTokens,
}

struct RawPreset {
    id: ThemeId,
    name_vi: &'static str,
    name_en: &'static str,
    description_vi: &'static str,
    description_en: &'static str,
    category: ThemeCategory,
    is_light: bool,
    shader_id: Option<AmbientShaderId>,
    swatch: [&'static str; 3],
    tokens: [&'static str; 17],
}

static RAW_PRESETS: &[RawPreset] = &[
    RawPreset {
        id: ThemeId::Default,
        name_vi: "Obsidian Sapphire (Mặc định)",
        name_en: "Obsidian Sapphire (Default)",
        description_vi: "Đá hắc diện thạch sâu thẳm kết hợp điểm nhấn lam ngọc hiện đại.",
        description_en: "Deep obsidian slate paired with crisp sapphire luminescence.",
        category: ThemeCategory::Color,
        is_light: false,
        shader_id: None,
        swatch: ["#090b10", "#131722", "#3b82f6"],
        tokens: [
            "#090b10",
            "#0b0e15",
            "#0f121a",
            "#131722",
            "#191f2e",
            "#1c2130",
            "#252c40",
            "#283044",
            "#181c27",
            "#222838",
            "#f4f6fb",
            "#8b95ab",
            "oklch(0.67 0.17 252)",
            "#ffffff",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Blue,
        name_vi: "Lam Băng Bắc Cực",
        name_en: "Arctic Cobalt",
        description_vi: "Tông xanh đại dương lạnh sắc nét dành cho phiên treo game đêm.",
        description_en: "Cool oceanic navy slate with electric sky-cobalt highlights.",
        category: ThemeCategory::Color,
        is_light: false,
        shader_id: None,
        swatch: ["#070c15", "#101929", "#38bdf8"],
        tokens: [
            "#070c15",
            "#09101c",
            "#0d1524",
            "#101929",
            "#162238",
            "#1a2740",
            "#223352",
            "#263a5c",
            "#152033",
            "#1e2f4a",
            "#f0f7ff",
            "#869cb8",
            "oklch(0.71 0.15 236)",
            "#06101d",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Crimson,
        name_vi: "Huyết Ngọc Đỏ Thẫm",
        name_en: "Bloodline Crimson",
        description_vi: "Sắc đỏ thẫm mạnh mẽ trên nền than đen huyền bí.",
        description_en: "Fierce garnet crimson accents forged over dark charcoal.",
        category: ThemeCategory::Color,
        is_light: false,
        shader_id: None,
        swatch: ["#0d080a", "#1b1115", "#ef4444"],
        tokens: [
            "#0d080a",
            "#110a0d",
            "#160d11",
            "#1b1115",
            "#25171d",
            "#2a1a21",
            "#38222c",
            "#402732",
            "#22141a",
            "#311d25",
            "#fcf3f5",
            "#ab8c95",
            "oklch(0.64 0.22 23)",
            "#ffffff",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Violet,
        name_vi: "Tím Tinh Tú",
        name_en: "Astral Violet",
        description_vi: "Sắc tím không gian sâu lắng, dịu mắt khi sử dụng lâu.",
        description_en: "Deep midnight indigo accented by luminous astral violet.",
        category: ThemeCategory::Color,
        is_light: false,
        shader_id: None,
        swatch: ["#0a0813", "#161226", "#8b5cf6"],
        tokens: [
            "#0a0813",
            "#0d0b19",
            "#110e20",
            "#161226",
            "#1e1934",
            "#231d3d",
            "#2e264f",
            "#352c5b",
            "#1c1730",
            "#292246",
            "#f6f3ff",
            "#988fb8",
            "oklch(0.67 0.20 292)",
            "#ffffff",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Rose,
        name_vi: "Hồng Nhung Đêm",
        name_en: "Velvet Rose",
        description_vi: "Sắc hồng ngọc tinh tế trên nền mận chín sang trọng.",
        description_en: "Refined neon rose bloom over dark velvet plum surfaces.",
        category: ThemeCategory::Color,
        is_light: false,
        shader_id: None,
        swatch: ["#0d080c", "#1b1119", "#f43f5e"],
        tokens: [
            "#0d080c",
            "#110a10",
            "#160e15",
            "#1b1119",
            "#251722",
            "#2b1b28",
            "#382334",
            "#41293c",
            "#231520",
            "#331e2e",
            "#fdf2f8",
            "#ad8ca1",
            "oklch(0.68 0.20 352)",
            "#ffffff",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Amber,
        name_vi: "Hổ Phách Hoàng Hôn",
        name_en: "Solar Amber",
        description_vi: "Ánh vàng cam ấm áp trên nền đá bazan tối.",
        description_en: "Warm golden amber radiance set against dark basalt stone.",
        category: ThemeCategory::Color,
        is_light: false,
        shader_id: None,
        swatch: ["#0c0a07", "#1a150f", "#f59e0b"],
        tokens: [
            "#0c0a07",
            "#100d09",
            "#15110c",
            "#1a150f",
            "#241d15",
            "#2a2218",
            "#372c1f",
            "#403425",
            "#221b13",
            "#32281c",
            "#fef9f1",
            "#ad9c85",
            "oklch(0.77 0.17 75)",
            "#120d05",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::OledBlack,
        name_vi: "Đen Tuyệt Đối OLED",
        name_en: "Pure OLED Pitch",
        description_vi: "Nền đen #000000 tiết kiệm điện tối đa cho màn hình OLED.",
        description_en: "True #000000 pixel-off canvas engineered for OLED displays.",
        category: ThemeCategory::Color,
        is_light: false,
        shader_id: None,
        swatch: ["#000000", "#0b0d12", "#60a5fa"],
        tokens: [
            "#000000",
            "#040508",
            "#080a0f",
            "#0c0f16",
            "#131722",
            "#161b27",
            "#1f2636",
            "#242c3f",
            "#131722",
            "#1d2333",
            "#f8fafc",
            "#8892a6",
            "oklch(0.73 0.14 242)",
            "#04070d",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::SnowLight,
        name_vi: "Sáng Tinh Khôi",
        name_en: "Snow Daylight",
        description_vi: "Giao diện sáng thanh lịch, độ tương phản cao cho ban ngày.",
        description_en: "Crisp alabaster daylight theme with high-contrast slate ink.",
        category: ThemeCategory::Color,
        is_light: true,
        shader_id: None,
        swatch: ["#f3f6fb", "#ffffff", "#2563eb"],
        tokens: [
            "#f3f6fb",
            "#eaeff7",
            "#ffffff",
            "#ffffff",
            "#eef2f9",
            "#e4eaf4",
            "#d7e0ef",
            "#cbd6e8",
            "#e2e8f2",
            "#cfd8e7",
            "#0f172a",
            "#56637a",
            "oklch(0.55 0.19 255)",
            "#ffffff",
            "#16a34a",
            "#d97706",
            "#dc2626",
        ],
    },
    RawPreset {
        id: ThemeId::SonMai,
        name_vi: "Sơn Mài Hoàng Kim",
        name_en: "Imperial Vietnamese Lacquer",
        description_vi: "Chất liệu sơn son thếp vàng truyền thống với vảy vàng 24K trôi nhẹ.",
        description_en: "Molten crimson Urushi lacquer with drifting 24K gold-leaf flecks.",
        category: ThemeCategory::Animated,
        is_light: false,
        shader_id: Some(AmbientShaderId::SonMai),
        swatch: ["#120606", "#4a0c0b", "#eab308"],
        tokens: [
            "#0e0506",
            "#130708",
            "#190a0b",
            "#200d0e",
            "#2b1214",
            "#321618",
            "#411c1f",
            "#4b2225",
            "#2a1214",
            "#3d1b1d",
            "#fdf7ef",
            "#bfa397",
            "oklch(0.80 0.16 84)",
            "#1a0c04",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::HaLong,
        name_vi: "Vịnh Hạ Long",
        name_en: "Ha Long Bioluminescence",
        description_vi: "Sương mờ núi đá vôi trên mặt vịnh ngọc lục bảo phát sáng về đêm.",
        description_en: "Misty limestone karst ridges above a bioluminescent jade bay.",
        category: ThemeCategory::Animated,
        is_light: false,
        shader_id: Some(AmbientShaderId::HaLong),
        swatch: ["#050e10", "#0c282b", "#2dd4bf"],
        tokens: [
            "#050d10",
            "#081317",
            "#0b191e",
            "#0f2026",
            "#152c34",
            "#19343d",
            "#21434f",
            "#274f5c",
            "#142930",
            "#1e3c46",
            "#effcf9",
            "#88afa9",
            "oklch(0.76 0.15 180)",
            "#041715",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Aurora,
        name_vi: "Cực Quang",
        name_en: "Polar Aurora",
        description_vi: "Dải cực quang ngọc bích và tím huyền ảo chuyển động trên bầu trời đêm.",
        description_en: "Shimmering emerald and violet aurora curtains across polar night.",
        category: ThemeCategory::Animated,
        is_light: false,
        shader_id: Some(AmbientShaderId::Aurora),
        swatch: ["#060b12", "#10212b", "#34d399"],
        tokens: [
            "#060b12",
            "#08101a",
            "#0c1522",
            "#101c2c",
            "#16263b",
            "#1b2e46",
            "#233b59",
            "#294568",
            "#142336",
            "#1f344e",
            "#f0fdf9",
            "#89a7b3",
            "oklch(0.76 0.16 168)",
            "#041711",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Synthwave,
        name_vi: "Synthwave",
        name_en: "Outrun Synthwave",
        description_vi: "Mặt trời hoàng hôn retro và lưới neon hồng - lam bất tận.",
        description_en: "Retro outrun sunset horizon with glowing magenta-cyan grid waves.",
        category: ThemeCategory::Animated,
        is_light: false,
        shader_id: Some(AmbientShaderId::Synthwave),
        swatch: ["#0b0616", "#1c0f33", "#e879f9"],
        tokens: [
            "#0b0616",
            "#100920",
            "#150c29",
            "#1b1034",
            "#241645",
            "#2b1b52",
            "#372368",
            "#412a7a",
            "#221540",
            "#33205e",
            "#fdf4ff",
            "#a993c4",
            "oklch(0.71 0.23 328)",
            "#ffffff",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Nebula,
        name_vi: "Tinh Vân",
        name_en: "Cosmic Nebula",
        description_vi: "Bụi sao vũ trụ sâu thẳm với ánh sao lấp lánh nhẹ nhàng.",
        description_en: "Deep-space indigo and rose dust clouds with twinkling starlight.",
        category: ThemeCategory::Animated,
        is_light: false,
        shader_id: Some(AmbientShaderId::Nebula),
        swatch: ["#070612", "#171331", "#a78bfa"],
        tokens: [
            "#070612",
            "#0b091b",
            "#0f0d24",
            "#14112e",
            "#1c183f",
            "#221d4b",
            "#2c2660",
            "#352e72",
            "#1a163b",
            "#282256",
            "#f5f3ff",
            "#9a93c2",
            "oklch(0.70 0.18 286)",
            "#ffffff",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Ember,
        name_vi: "Tàn Lửa",
        name_en: "Molten Ember",
        description_vi: "Lò rèn rực lửa với những đốm tàn hồng bay lên trong đêm.",
        description_en: "Smoldering volcanic forge with rising glowing ember sparks.",
        category: ThemeCategory::Animated,
        is_light: false,
        shader_id: Some(AmbientShaderId::Ember),
        swatch: ["#0d0705", "#24120c", "#fb923c"],
        tokens: [
            "#0d0705",
            "#120a07",
            "#180d0a",
            "#1f110d",
            "#2a1812",
            "#321c15",
            "#40241b",
            "#4b2b20",
            "#271610",
            "#392018",
            "#fff7ed",
            "#b59789",
            "oklch(0.72 0.19 46)",
            "#170903",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Abyss,
        name_vi: "Vực Thẳm",
        name_en: "Pelagic Abyss",
        description_vi: "Tia sáng khúc xạ dưới đáy đại dương sâu thẳm yên bình.",
        description_en: "Tranquil deep-ocean caustic light rays and pelagic cyan glow.",
        category: ThemeCategory::Animated,
        is_light: false,
        shader_id: Some(AmbientShaderId::Abyss),
        swatch: ["#040a12", "#0b1e30", "#22d3ee"],
        tokens: [
            "#040a12",
            "#060f1b",
            "#091524",
            "#0c1c2f",
            "#122740",
            "#162f4d",
            "#1d3c61",
            "#234773",
            "#10233a",
            "#193454",
            "#ecfeff",
            "#84a5bc",
            "oklch(0.75 0.14 214)",
            "#03141d",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Sakura,
        name_vi: "Hoa Anh Đào",
        name_en: "Midnight Sakura",
        description_vi: "Cánh hoa anh đào rơi nhẹ giữa khu vườn đêm tĩnh lặng.",
        description_en: "Soft sakura blossom bokeh drifting across a midnight garden.",
        category: ThemeCategory::Animated,
        is_light: false,
        shader_id: Some(AmbientShaderId::Sakura),
        swatch: ["#0d080e", "#221324", "#f472b6"],
        tokens: [
            "#0d080e",
            "#120b14",
            "#170e1a",
            "#1e1222",
            "#28192e",
            "#301e37",
            "#3d2646",
            "#482d52",
            "#26172b",
            "#37223f",
            "#fdf2f8",
            "#b392ab",
            "oklch(0.74 0.16 350)",
            "#1c0613",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Circuit,
        name_vi: "Mạch Cyber",
        name_en: "Cybernetic Circuit",
        description_vi: "Xung nhịp dữ liệu xanh lục chạy dọc bo mạch silicon tối.",
        description_en: "Emerald telemetry pulses racing through dark silicon PCB traces.",
        category: ThemeCategory::Animated,
        is_light: false,
        shader_id: Some(AmbientShaderId::Circuit),
        swatch: ["#050c09", "#0d2219", "#10b981"],
        tokens: [
            "#050c09",
            "#07120d",
            "#0a1812",
            "#0e2018",
            "#142c21",
            "#183528",
            "#204534",
            "#26523e",
            "#12281e",
            "#1b3b2c",
            "#ecfdf5",
            "#86ad9a",
            "oklch(0.75 0.18 154)",
            "#03170c",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
    RawPreset {
        id: ThemeId::Luxe,
        name_vi: "Hoàng Kim Đen",
        name_en: "Obsidian Bullion",
        description_vi: "Ánh lụa vàng champagne óng ả trên nền đá đen quý phái.",
        description_en: "Brushed dark obsidian silk kissed by liquid champagne gold.",
        category: ThemeCategory::Animated,
        is_light: false,
        shader_id: Some(AmbientShaderId::Luxe),
        swatch: ["#090806", "#1c1811", "#eab308"],
        tokens: [
            "#090806",
            "#0e0c09",
            "#13110c",
            "#191610",
            "#231f16",
            "#29241a",
            "#363022",
            "#403929",
            "#201c14",
            "#302a1e",
            "#fefce8",
            "#ada48c",
            "oklch(0.80 0.14 86)",
            "#171205",
            "#22c55e",
            "#f59e0b",
            "#ef4444",
        ],
    },
];

static PRESETS: LazyLock<Vec<ThemePreset>> = LazyLock::new(|| {
    RAW_PRESETS
        .iter()
        .map(|raw| {
            let color = |value: &str| {
                parse_color(value).unwrap_or_else(|| {
                    panic!("invalid theme color {value:?} in preset {:?}", raw.id)
                })
            };
            let token = |index: usize| color(raw.tokens[index]);
            ThemePreset {
                id: raw.id,
                name_vi: raw.name_vi,
                name_en: raw.name_en,
                description_vi: raw.description_vi,
                description_en: raw.description_en,
                category: raw.category,
                is_light: raw.is_light,
                shader_id: raw.shader_id,
                swatch: [
                    color(raw.swatch[0]),
                    color(raw.swatch[1]),
                    color(raw.swatch[2]),
                ],
                tokens: ThemeTokens {
                    bg_canvas: token(0),
                    bg_chrome: token(1),
                    bg_overlay: token(2),
                    bg_surface: token(3),
                    bg_surface_hover: token(4),
                    bg_control: token(5),
                    bg_control_hover: token(6),
                    bg_tertiary: token(7),
                    border_subtle: token(8),
                    border_default: token(9),
                    fg_primary: token(10),
                    fg_muted: token(11),
                    accent: token(12),
                    accent_fg: token(13),
                    success: token(14),
                    warning: token(15),
                    danger: token(16),
                },
            }
        })
        .collect()
});

/// All 18 presets in `src/theme/presets.ts` order: 8 color then 10 animated.
pub fn all_presets() -> &'static [ThemePreset] {
    PRESETS.as_slice()
}

pub fn color_presets() -> impl Iterator<Item = &'static ThemePreset> {
    all_presets()
        .iter()
        .filter(|preset| preset.category == ThemeCategory::Color)
}

pub fn animated_presets() -> impl Iterator<Item = &'static ThemePreset> {
    all_presets()
        .iter()
        .filter(|preset| preset.category == ThemeCategory::Animated)
}

/// Resolve a theme id, falling back to `default` for unknown/empty ids.
pub fn get_theme(id: &str) -> &'static ThemePreset {
    let presets = all_presets();
    if let Some(theme_id) = ThemeId::parse(id) {
        if let Some(preset) = presets.iter().find(|preset| preset.id == theme_id) {
            return preset;
        }
    }
    &presets[0]
}

fn parse_hex(hex: &str) -> Option<Color32> {
    let bytes = hex.as_bytes();
    let nibble = |byte: u8| -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    };
    match bytes.len() {
        3 => {
            let r = nibble(bytes[0])?;
            let g = nibble(bytes[1])?;
            let b = nibble(bytes[2])?;
            Some(Color32::from_rgb(r * 17, g * 17, b * 17))
        }
        6 => {
            let channel = |offset: usize| -> Option<u8> {
                Some(nibble(bytes[offset])? * 16 + nibble(bytes[offset + 1])?)
            };
            Some(Color32::from_rgb(channel(0)?, channel(2)?, channel(4)?))
        }
        _ => None,
    }
}

/// Convert an OKLCH color to sRGB, clamping the result into gamut.
fn oklch_to_color32(l: f32, c: f32, h_deg: f32) -> Color32 {
    let l = l.clamp(0.0, 1.0);
    let c = c.max(0.0);
    let h = h_deg.to_radians();
    let a = c * h.cos();
    let b = c * h.sin();

    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;

    let l3 = l_ * l_ * l_;
    let m3 = m_ * m_ * m_;
    let s3 = s_ * s_ * s_;

    let red = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
    let green = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_4 * s3;
    let blue = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;

    fn encode(value: f32) -> u8 {
        let value = value.clamp(0.0, 1.0);
        let srgb = if value <= 0.003_130_8 {
            12.92 * value
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        };
        (srgb.clamp(0.0, 1.0) * 255.0).round() as u8
    }

    Color32::from_rgb(encode(red), encode(green), encode(blue))
}

/// Parse a CSS color string: `#rgb`, `#rrggbb` or `oklch(L C h)`.
///
/// OKLCH values are converted to sRGB and clamped into gamut. Invalid syntax
/// or non-finite numbers return `None`.
pub fn parse_color(input: &str) -> Option<Color32> {
    let trimmed = input.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        return parse_hex(hex);
    }
    let lower = trimmed.to_ascii_lowercase();
    let inner = lower.strip_prefix("oklch(")?.strip_suffix(')')?;
    let mut parts = inner.split_whitespace();
    let l = parts.next()?.parse::<f32>().ok()?;
    let c = parts.next()?.parse::<f32>().ok()?;
    let h = parts.next()?.parse::<f32>().ok()?;
    if parts.next().is_some() || !l.is_finite() || !c.is_finite() || !h.is_finite() {
        return None;
    }
    Some(oklch_to_color32(l, c, h))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppliedTheme {
    id: ThemeId,
    has_custom_background: bool,
}

fn with_alpha(color: Color32, pct: f32) -> Color32 {
    let alpha = (pct.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// Apply a preset's visuals to the egui context.
///
/// Mirrors `applyThemePreset` in `presets.ts`: animated themes (or a custom
/// background) make the shell transparent and translucent panels, while static
/// themes use opaque token surfaces. The applied `(theme, custom background)`
/// pair is cached in egui memory so repeated per-frame calls are no-ops.
pub fn apply_theme(ctx: &Context, preset: &ThemePreset, has_custom_background: bool) {
    let cache_id = egui::Id::unique("ultra_steam_manager.applied_theme");
    let applied = AppliedTheme {
        id: preset.id,
        has_custom_background,
    };
    if ctx.data(|data| data.get_temp::<AppliedTheme>(cache_id)) == Some(applied) {
        return;
    }

    let tokens = &preset.tokens;
    let ambient = preset.shader_id.is_some() || has_custom_background;

    let mut visuals = if preset.is_light {
        Visuals::light()
    } else {
        Visuals::dark()
    };
    visuals.dark_mode = !preset.is_light;
    visuals.override_text_color = Some(tokens.fg_primary);

    let control = |color: Color32, pct: f32| {
        if ambient {
            with_alpha(color, pct)
        } else {
            color
        }
    };

    visuals.panel_fill = if ambient {
        Color32::TRANSPARENT
    } else {
        tokens.bg_canvas
    };
    visuals.window_fill = control(tokens.bg_overlay, 0.80);
    visuals.window_stroke = Stroke::new(1.0, tokens.border_default);
    visuals.faint_bg_color = control(tokens.bg_surface, 0.70);
    visuals.extreme_bg_color = control(tokens.bg_control, 0.74);
    visuals.hyperlink_color = tokens.accent;
    visuals.warn_fg_color = tokens.warning;
    visuals.error_fg_color = tokens.danger;
    visuals.selection.bg_fill = tokens.accent;
    visuals.selection.stroke = Stroke::new(1.0, tokens.accent_fg);
    visuals.window_corner_radius = egui::CornerRadius::same(12);
    visuals.menu_corner_radius = egui::CornerRadius::same(10);

    visuals.widgets.noninteractive.bg_fill = control(tokens.bg_surface, 0.70);
    visuals.widgets.noninteractive.weak_bg_fill = visuals.widgets.noninteractive.bg_fill;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, tokens.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, tokens.fg_primary);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(10);

    visuals.widgets.inactive.bg_fill = control(tokens.bg_control, 0.74);
    visuals.widgets.inactive.weak_bg_fill = visuals.widgets.inactive.bg_fill;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, tokens.border_default);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, tokens.fg_primary);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = control(tokens.bg_control_hover, 0.82);
    visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, tokens.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, tokens.fg_primary);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(8);

    visuals.widgets.active.bg_fill = tokens.bg_tertiary;
    visuals.widgets.active.weak_bg_fill = tokens.bg_tertiary;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, tokens.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, tokens.fg_primary);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(8);

    visuals.widgets.open.bg_fill = tokens.bg_tertiary;
    visuals.widgets.open.weak_bg_fill = tokens.bg_tertiary;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, tokens.border_default);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, tokens.fg_primary);
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(8);

    let theme = if preset.is_light {
        Theme::Light
    } else {
        Theme::Dark
    };
    ctx.set_theme(if preset.is_light {
        ThemePreference::Light
    } else {
        ThemePreference::Dark
    });
    ctx.style_mut_of(theme, |style| {
        style.visuals = visuals;
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
    });

    ctx.data_mut(|data| data.insert_temp(cache_id, applied));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_count_order_and_categories_match_ts() {
        let presets = all_presets();
        assert_eq!(presets.len(), 18);
        let color: Vec<ThemeId> = color_presets().map(|preset| preset.id).collect();
        assert_eq!(
            color,
            vec![
                ThemeId::Default,
                ThemeId::Blue,
                ThemeId::Crimson,
                ThemeId::Violet,
                ThemeId::Rose,
                ThemeId::Amber,
                ThemeId::OledBlack,
                ThemeId::SnowLight,
            ]
        );
        let animated: Vec<ThemeId> = animated_presets().map(|preset| preset.id).collect();
        assert_eq!(
            animated,
            vec![
                ThemeId::SonMai,
                ThemeId::HaLong,
                ThemeId::Aurora,
                ThemeId::Synthwave,
                ThemeId::Nebula,
                ThemeId::Ember,
                ThemeId::Abyss,
                ThemeId::Sakura,
                ThemeId::Circuit,
                ThemeId::Luxe,
            ]
        );
        let mut ids: Vec<&str> = presets.iter().map(|preset| preset.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 18);
        for preset in presets {
            assert_eq!(
                preset.category == ThemeCategory::Animated,
                preset.shader_id.is_some()
            );
            assert_eq!(preset.id.is_animated(), preset.shader_id.is_some());
            assert!(preset.swatch.iter().all(|color| color.a() == 255));
        }
    }

    #[test]
    fn shader_ids_cover_all_ten_and_roundtrip() {
        let mut shaders: Vec<AmbientShaderId> = all_presets()
            .iter()
            .filter_map(|preset| preset.shader_id)
            .collect();
        shaders.sort_by_key(|shader| shader.as_str());
        let mut all: Vec<AmbientShaderId> = vec![
            AmbientShaderId::SonMai,
            AmbientShaderId::HaLong,
            AmbientShaderId::Aurora,
            AmbientShaderId::Synthwave,
            AmbientShaderId::Nebula,
            AmbientShaderId::Ember,
            AmbientShaderId::Abyss,
            AmbientShaderId::Sakura,
            AmbientShaderId::Circuit,
            AmbientShaderId::Luxe,
        ];
        all.sort_by_key(|shader| shader.as_str());
        assert_eq!(shaders, all);
        for shader in all {
            assert_eq!(AmbientShaderId::parse(shader.as_str()), Some(shader));
            assert_eq!(
                ThemeId::parse(shader.as_str()).and_then(ThemeId::shader_id),
                Some(shader)
            );
        }
        assert_eq!(AmbientShaderId::parse("nope"), None);
    }

    #[test]
    fn theme_id_parse_roundtrip_and_fallback() {
        for preset in all_presets() {
            assert_eq!(ThemeId::parse(preset.id.as_str()), Some(preset.id));
            assert_eq!(get_theme(preset.id.as_str()).id, preset.id);
        }
        assert_eq!(ThemeId::parse("nope"), None);
        assert_eq!(get_theme("nope").id, ThemeId::Default);
        assert_eq!(get_theme("").id, ThemeId::Default);
        assert_eq!(
            ThemeId::parse(ThemeId::Default.as_str()),
            Some(ThemeId::Default)
        );
        assert_eq!(
            ThemeId::parse(ThemeId::SnowLight.as_str()),
            Some(ThemeId::SnowLight)
        );
    }

    #[test]
    fn every_raw_token_and_swatch_parses() {
        for raw in RAW_PRESETS {
            for value in raw.tokens {
                assert!(
                    parse_color(value).is_some(),
                    "token {value:?} in {:?} failed to parse",
                    raw.id
                );
            }
            for value in raw.swatch {
                assert!(
                    parse_color(value).is_some(),
                    "swatch {value:?} in {:?} failed to parse",
                    raw.id
                );
            }
        }
        for preset in all_presets() {
            assert_ne!(preset.tokens.bg_canvas, preset.tokens.fg_primary);
        }
    }

    #[test]
    fn parse_color_hex_and_oklch() {
        assert_eq!(
            parse_color("#3b82f6"),
            Some(Color32::from_rgb(59, 130, 246))
        );
        assert_eq!(
            parse_color(" #3B82F6 "),
            Some(Color32::from_rgb(59, 130, 246))
        );
        assert_eq!(parse_color("#fff"), Some(Color32::from_rgb(255, 255, 255)));
        assert_eq!(parse_color("#0a0"), Some(Color32::from_rgb(0, 170, 0)));
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("#gggggg"), None);
        assert_eq!(parse_color("#"), None);
        assert_eq!(parse_color("rgb(1,2,3)"), None);
        assert_eq!(parse_color(""), None);

        let blue = parse_color("oklch(0.67 0.17 252)").expect("oklch parses");
        assert!(
            blue.b() > blue.r(),
            "blue channel should dominate: {blue:?}"
        );
        assert!(
            blue.b() > blue.g(),
            "blue channel should dominate: {blue:?}"
        );

        let clamped = parse_color("oklch(1.5 0.5 30)").expect("clamped oklch parses");
        assert_eq!(clamped.a(), 255);
        let low = parse_color("oklch(-0.2 -0.1 400)").expect("negative clamped parses");
        assert_eq!(low.a(), 255);

        assert_eq!(parse_color("oklch(0.67 0.17)"), None);
        assert_eq!(parse_color("oklch(0.67 0.17 252 4)"), None);
        assert_eq!(parse_color("oklch(a b c)"), None);
        assert_eq!(parse_color("oklch(NaN 0.1 10)"), None);
        assert_eq!(parse_color("oklch(0.5 inf 10)"), None);
        assert_eq!(parse_color("oklch(0.5 0.1 10"), None);
    }

    #[test]
    fn localized_names_and_descriptions_present() {
        let default = get_theme("default");
        assert_eq!(default.name_vi, "Obsidian Sapphire (Mặc định)");
        assert_eq!(default.name_en, "Obsidian Sapphire (Default)");
        assert_eq!(
            default.description_en,
            "Deep obsidian slate paired with crisp sapphire luminescence."
        );
        let snow = get_theme("snowLight");
        assert!(snow.is_light);
        assert_eq!(snow.tokens.success, Color32::from_rgb(0x16, 0xa3, 0x4a));
        assert_eq!(snow.tokens.warning, Color32::from_rgb(0xd9, 0x77, 0x06));
        assert_eq!(snow.tokens.danger, Color32::from_rgb(0xdc, 0x26, 0x26));
        assert_eq!(get_theme("sonMai").name_vi, "Sơn Mài Hoàng Kim");
        for preset in all_presets() {
            assert!(!preset.name_vi.is_empty());
            assert!(!preset.name_en.is_empty());
            assert!(!preset.description_vi.is_empty());
            assert!(!preset.description_en.is_empty());
        }
    }

    #[test]
    fn apply_theme_sets_visuals_and_caches() {
        let ctx = Context::default();
        let default = get_theme("default");
        apply_theme(&ctx, default, false);
        let dark = ctx.style_of(Theme::Dark).visuals.clone();
        assert!(dark.dark_mode);
        assert_eq!(dark.panel_fill, default.tokens.bg_canvas);
        assert_eq!(dark.override_text_color, Some(default.tokens.fg_primary));
        assert_eq!(dark.selection.bg_fill, default.tokens.accent);

        let animated = get_theme("aurora");
        apply_theme(&ctx, animated, false);
        let dark = ctx.style_of(Theme::Dark).visuals.clone();
        assert_eq!(dark.panel_fill, Color32::TRANSPARENT);
        assert_eq!(
            dark.window_fill,
            with_alpha(animated.tokens.bg_overlay, 0.80)
        );
        assert_eq!(
            dark.widgets.inactive.bg_fill,
            with_alpha(animated.tokens.bg_control, 0.74)
        );

        let light = get_theme("snowLight");
        apply_theme(&ctx, light, false);
        assert!(!ctx.style_of(Theme::Light).visuals.dark_mode);
        assert_eq!(
            ctx.style_of(Theme::Light).visuals.panel_fill,
            light.tokens.bg_canvas
        );
    }
}
