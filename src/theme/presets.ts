// Copyright (c) 2026 @uziii2208 — MIT License
// 18 100%-Free Themes (8 Color Themes + 10 Animated WebGL1 Signature Themes) for Uziii Steam Manager

import type { AmbientShaderId } from './ambientShaders'

export type ColorThemeId =
  | 'default'
  | 'blue'
  | 'crimson'
  | 'violet'
  | 'rose'
  | 'amber'
  | 'oledBlack'
  | 'snowLight'

export type AnimatedThemeId =
  | 'sonMai'
  | 'haLong'
  | 'aurora'
  | 'synthwave'
  | 'nebula'
  | 'ember'
  | 'abyss'
  | 'sakura'
  | 'circuit'
  | 'luxe'

export type ThemeId = ColorThemeId | AnimatedThemeId

export interface ThemeTokens {
  bgCanvas: string
  bgChrome: string
  bgOverlay: string
  bgSurface: string
  bgSurfaceHover: string
  bgControl: string
  bgControlHover: string
  bgTertiary: string
  borderSubtle: string
  borderDefault: string
  fgPrimary: string
  fgMuted: string
  accent: string
  accentFg: string
  success: string
  warning: string
  danger: string
}

export interface ThemePreset {
  id: ThemeId
  nameVi: string
  nameEn: string
  descriptionVi: string
  descriptionEn: string
  category: 'color' | 'animated'
  isLight?: boolean
  shaderId?: AmbientShaderId
  swatch: [string, string, string]
  tokens: ThemeTokens
}

const BASE_STATUS_TOKENS = {
  success: '#22c55e',
  warning: '#f59e0b',
  danger: '#ef4444',
} as const

export const THEME_PRESETS: ThemePreset[] = [
  // ─── 8 Static Color Themes ────────────────────────────────────────────────
  {
    id: 'default',
    nameVi: 'Obsidian Sapphire (Mặc định)',
    nameEn: 'Obsidian Sapphire (Default)',
    descriptionVi: 'Đá hắc diện thạch sâu thẳm kết hợp điểm nhấn lam ngọc hiện đại.',
    descriptionEn: 'Deep obsidian slate paired with crisp sapphire luminescence.',
    category: 'color',
    swatch: ['#090b10', '#131722', '#3b82f6'],
    tokens: {
      bgCanvas: '#090b10',
      bgChrome: '#0b0e15',
      bgOverlay: '#0f121a',
      bgSurface: '#131722',
      bgSurfaceHover: '#191f2e',
      bgControl: '#1c2130',
      bgControlHover: '#252c40',
      bgTertiary: '#283044',
      borderSubtle: '#181c27',
      borderDefault: '#222838',
      fgPrimary: '#f4f6fb',
      fgMuted: '#8b95ab',
      accent: 'oklch(0.67 0.17 252)',
      accentFg: '#ffffff',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'blue',
    nameVi: 'Lam Băng Bắc Cực',
    nameEn: 'Arctic Cobalt',
    descriptionVi: 'Tông xanh đại dương lạnh sắc nét dành cho phiên treo game đêm.',
    descriptionEn: 'Cool oceanic navy slate with electric sky-cobalt highlights.',
    category: 'color',
    swatch: ['#070c15', '#101929', '#38bdf8'],
    tokens: {
      bgCanvas: '#070c15',
      bgChrome: '#09101c',
      bgOverlay: '#0d1524',
      bgSurface: '#101929',
      bgSurfaceHover: '#162238',
      bgControl: '#1a2740',
      bgControlHover: '#223352',
      bgTertiary: '#263a5c',
      borderSubtle: '#152033',
      borderDefault: '#1e2f4a',
      fgPrimary: '#f0f7ff',
      fgMuted: '#869cb8',
      accent: 'oklch(0.71 0.15 236)',
      accentFg: '#06101d',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'crimson',
    nameVi: 'Huyết Ngọc Đỏ Thẫm',
    nameEn: 'Bloodline Crimson',
    descriptionVi: 'Sắc đỏ thẫm mạnh mẽ trên nền than đen huyền bí.',
    descriptionEn: 'Fierce garnet crimson accents forged over dark charcoal.',
    category: 'color',
    swatch: ['#0d080a', '#1b1115', '#ef4444'],
    tokens: {
      bgCanvas: '#0d080a',
      bgChrome: '#110a0d',
      bgOverlay: '#160d11',
      bgSurface: '#1b1115',
      bgSurfaceHover: '#25171d',
      bgControl: '#2a1a21',
      bgControlHover: '#38222c',
      bgTertiary: '#402732',
      borderSubtle: '#22141a',
      borderDefault: '#311d25',
      fgPrimary: '#fcf3f5',
      fgMuted: '#ab8c95',
      accent: 'oklch(0.64 0.22 23)',
      accentFg: '#ffffff',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'violet',
    nameVi: 'Tím Tinh Tú',
    nameEn: 'Astral Violet',
    descriptionVi: 'Sắc tím không gian sâu lắng, dịu mắt khi sử dụng lâu.',
    descriptionEn: 'Deep midnight indigo accented by luminous astral violet.',
    category: 'color',
    swatch: ['#0a0813', '#161226', '#8b5cf6'],
    tokens: {
      bgCanvas: '#0a0813',
      bgChrome: '#0d0b19',
      bgOverlay: '#110e20',
      bgSurface: '#161226',
      bgSurfaceHover: '#1e1934',
      bgControl: '#231d3d',
      bgControlHover: '#2e264f',
      bgTertiary: '#352c5b',
      borderSubtle: '#1c1730',
      borderDefault: '#292246',
      fgPrimary: '#f6f3ff',
      fgMuted: '#988fb8',
      accent: 'oklch(0.67 0.20 292)',
      accentFg: '#ffffff',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'rose',
    nameVi: 'Hồng Nhung Đêm',
    nameEn: 'Velvet Rose',
    descriptionVi: 'Sắc hồng ngọc tinh tế trên nền mận chín sang trọng.',
    descriptionEn: 'Refined neon rose bloom over dark velvet plum surfaces.',
    category: 'color',
    swatch: ['#0d080c', '#1b1119', '#f43f5e'],
    tokens: {
      bgCanvas: '#0d080c',
      bgChrome: '#110a10',
      bgOverlay: '#160e15',
      bgSurface: '#1b1119',
      bgSurfaceHover: '#251722',
      bgControl: '#2b1b28',
      bgControlHover: '#382334',
      bgTertiary: '#41293c',
      borderSubtle: '#231520',
      borderDefault: '#331e2e',
      fgPrimary: '#fdf2f8',
      fgMuted: '#ad8ca1',
      accent: 'oklch(0.68 0.20 352)',
      accentFg: '#ffffff',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'amber',
    nameVi: 'Hổ Phách Hoàng Hôn',
    nameEn: 'Solar Amber',
    descriptionVi: 'Ánh vàng cam ấm áp trên nền đá bazan tối.',
    descriptionEn: 'Warm golden amber radiance set against dark basalt stone.',
    category: 'color',
    swatch: ['#0c0a07', '#1a150f', '#f59e0b'],
    tokens: {
      bgCanvas: '#0c0a07',
      bgChrome: '#100d09',
      bgOverlay: '#15110c',
      bgSurface: '#1a150f',
      bgSurfaceHover: '#241d15',
      bgControl: '#2a2218',
      bgControlHover: '#372c1f',
      bgTertiary: '#403425',
      borderSubtle: '#221b13',
      borderDefault: '#32281c',
      fgPrimary: '#fef9f1',
      fgMuted: '#ad9c85',
      accent: 'oklch(0.77 0.17 75)',
      accentFg: '#120d05',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'oledBlack',
    nameVi: 'Đen Tuyệt Đối OLED',
    nameEn: 'Pure OLED Pitch',
    descriptionVi: 'Nền đen #000000 tiết kiệm điện tối đa cho màn hình OLED.',
    descriptionEn: 'True #000000 pixel-off canvas engineered for OLED displays.',
    category: 'color',
    swatch: ['#000000', '#0b0d12', '#60a5fa'],
    tokens: {
      bgCanvas: '#000000',
      bgChrome: '#040508',
      bgOverlay: '#080a0f',
      bgSurface: '#0c0f16',
      bgSurfaceHover: '#131722',
      bgControl: '#161b27',
      bgControlHover: '#1f2636',
      bgTertiary: '#242c3f',
      borderSubtle: '#131722',
      borderDefault: '#1d2333',
      fgPrimary: '#f8fafc',
      fgMuted: '#8892a6',
      accent: 'oklch(0.73 0.14 242)',
      accentFg: '#04070d',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'snowLight',
    nameVi: 'Sáng Tinh Khôi',
    nameEn: 'Snow Daylight',
    descriptionVi: 'Giao diện sáng thanh lịch, độ tương phản cao cho ban ngày.',
    descriptionEn: 'Crisp alabaster daylight theme with high-contrast slate ink.',
    category: 'color',
    isLight: true,
    swatch: ['#f3f6fb', '#ffffff', '#2563eb'],
    tokens: {
      bgCanvas: '#f3f6fb',
      bgChrome: '#eaeff7',
      bgOverlay: '#ffffff',
      bgSurface: '#ffffff',
      bgSurfaceHover: '#eef2f9',
      bgControl: '#e4eaf4',
      bgControlHover: '#d7e0ef',
      bgTertiary: '#cbd6e8',
      borderSubtle: '#e2e8f2',
      borderDefault: '#cfd8e7',
      fgPrimary: '#0f172a',
      fgMuted: '#56637a',
      accent: 'oklch(0.55 0.19 255)',
      accentFg: '#ffffff',
      success: '#16a34a',
      warning: '#d97706',
      danger: '#dc2626',
    },
  },

  // ─── 10 Animated WebGL1 Signature Themes ──────────────────────────────────
  {
    id: 'sonMai',
    nameVi: 'Sơn Mài Hoàng Kim',
    nameEn: 'Imperial Vietnamese Lacquer',
    descriptionVi: 'Chất liệu sơn son thếp vàng truyền thống với vảy vàng 24K trôi nhẹ.',
    descriptionEn: 'Molten crimson Urushi lacquer with drifting 24K gold-leaf flecks.',
    category: 'animated',
    shaderId: 'sonMai',
    swatch: ['#120606', '#4a0c0b', '#eab308'],
    tokens: {
      bgCanvas: '#0e0506',
      bgChrome: '#130708',
      bgOverlay: '#190a0b',
      bgSurface: '#200d0e',
      bgSurfaceHover: '#2b1214',
      bgControl: '#321618',
      bgControlHover: '#411c1f',
      bgTertiary: '#4b2225',
      borderSubtle: '#2a1214',
      borderDefault: '#3d1b1d',
      fgPrimary: '#fdf7ef',
      fgMuted: '#bfa397',
      accent: 'oklch(0.80 0.16 84)',
      accentFg: '#1a0c04',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'haLong',
    nameVi: 'Vịnh Hạ Long',
    nameEn: 'Ha Long Bioluminescence',
    descriptionVi: 'Sương mờ núi đá vôi trên mặt vịnh ngọc lục bảo phát sáng về đêm.',
    descriptionEn: 'Misty limestone karst ridges above a bioluminescent jade bay.',
    category: 'animated',
    shaderId: 'haLong',
    swatch: ['#050e10', '#0c282b', '#2dd4bf'],
    tokens: {
      bgCanvas: '#050d10',
      bgChrome: '#081317',
      bgOverlay: '#0b191e',
      bgSurface: '#0f2026',
      bgSurfaceHover: '#152c34',
      bgControl: '#19343d',
      bgControlHover: '#21434f',
      bgTertiary: '#274f5c',
      borderSubtle: '#142930',
      borderDefault: '#1e3c46',
      fgPrimary: '#effcf9',
      fgMuted: '#88afa9',
      accent: 'oklch(0.76 0.15 180)',
      accentFg: '#041715',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'aurora',
    nameVi: 'Cực Quang',
    nameEn: 'Polar Aurora',
    descriptionVi: 'Dải cực quang ngọc bích và tím huyền ảo chuyển động trên bầu trời đêm.',
    descriptionEn: 'Shimmering emerald and violet aurora curtains across polar night.',
    category: 'animated',
    shaderId: 'aurora',
    swatch: ['#060b12', '#10212b', '#34d399'],
    tokens: {
      bgCanvas: '#060b12',
      bgChrome: '#08101a',
      bgOverlay: '#0c1522',
      bgSurface: '#101c2c',
      bgSurfaceHover: '#16263b',
      bgControl: '#1b2e46',
      bgControlHover: '#233b59',
      bgTertiary: '#294568',
      borderSubtle: '#142336',
      borderDefault: '#1f344e',
      fgPrimary: '#f0fdf9',
      fgMuted: '#89a7b3',
      accent: 'oklch(0.76 0.16 168)',
      accentFg: '#041711',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'synthwave',
    nameVi: 'Synthwave',
    nameEn: 'Outrun Synthwave',
    descriptionVi: 'Mặt trời hoàng hôn retro và lưới neon hồng - lam bất tận.',
    descriptionEn: 'Retro outrun sunset horizon with glowing magenta-cyan grid waves.',
    category: 'animated',
    shaderId: 'synthwave',
    swatch: ['#0b0616', '#1c0f33', '#e879f9'],
    tokens: {
      bgCanvas: '#0b0616',
      bgChrome: '#100920',
      bgOverlay: '#150c29',
      bgSurface: '#1b1034',
      bgSurfaceHover: '#241645',
      bgControl: '#2b1b52',
      bgControlHover: '#372368',
      bgTertiary: '#412a7a',
      borderSubtle: '#221540',
      borderDefault: '#33205e',
      fgPrimary: '#fdf4ff',
      fgMuted: '#a993c4',
      accent: 'oklch(0.71 0.23 328)',
      accentFg: '#ffffff',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'nebula',
    nameVi: 'Tinh Vân',
    nameEn: 'Cosmic Nebula',
    descriptionVi: 'Bụi sao vũ trụ sâu thẳm với ánh sao lấp lánh nhẹ nhàng.',
    descriptionEn: 'Deep-space indigo and rose dust clouds with twinkling starlight.',
    category: 'animated',
    shaderId: 'nebula',
    swatch: ['#070612', '#171331', '#a78bfa'],
    tokens: {
      bgCanvas: '#070612',
      bgChrome: '#0b091b',
      bgOverlay: '#0f0d24',
      bgSurface: '#14112e',
      bgSurfaceHover: '#1c183f',
      bgControl: '#221d4b',
      bgControlHover: '#2c2660',
      bgTertiary: '#352e72',
      borderSubtle: '#1a163b',
      borderDefault: '#282256',
      fgPrimary: '#f5f3ff',
      fgMuted: '#9a93c2',
      accent: 'oklch(0.70 0.18 286)',
      accentFg: '#ffffff',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'ember',
    nameVi: 'Tàn Lửa',
    nameEn: 'Molten Ember',
    descriptionVi: 'Lò rèn rực lửa với những đốm tàn hồng bay lên trong đêm.',
    descriptionEn: 'Smoldering volcanic forge with rising glowing ember sparks.',
    category: 'animated',
    shaderId: 'ember',
    swatch: ['#0d0705', '#24120c', '#fb923c'],
    tokens: {
      bgCanvas: '#0d0705',
      bgChrome: '#120a07',
      bgOverlay: '#180d0a',
      bgSurface: '#1f110d',
      bgSurfaceHover: '#2a1812',
      bgControl: '#321c15',
      bgControlHover: '#40241b',
      bgTertiary: '#4b2b20',
      borderSubtle: '#271610',
      borderDefault: '#392018',
      fgPrimary: '#fff7ed',
      fgMuted: '#b59789',
      accent: 'oklch(0.72 0.19 46)',
      accentFg: '#170903',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'abyss',
    nameVi: 'Vực Thẳm',
    nameEn: 'Pelagic Abyss',
    descriptionVi: 'Tia sáng khúc xạ dưới đáy đại dương sâu thẳm yên bình.',
    descriptionEn: 'Tranquil deep-ocean caustic light rays and pelagic cyan glow.',
    category: 'animated',
    shaderId: 'abyss',
    swatch: ['#040a12', '#0b1e30', '#22d3ee'],
    tokens: {
      bgCanvas: '#040a12',
      bgChrome: '#060f1b',
      bgOverlay: '#091524',
      bgSurface: '#0c1c2f',
      bgSurfaceHover: '#122740',
      bgControl: '#162f4d',
      bgControlHover: '#1d3c61',
      bgTertiary: '#234773',
      borderSubtle: '#10233a',
      borderDefault: '#193454',
      fgPrimary: '#ecfeff',
      fgMuted: '#84a5bc',
      accent: 'oklch(0.75 0.14 214)',
      accentFg: '#03141d',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'sakura',
    nameVi: 'Hoa Anh Đào',
    nameEn: 'Midnight Sakura',
    descriptionVi: 'Cánh hoa anh đào rơi nhẹ giữa khu vườn đêm tĩnh lặng.',
    descriptionEn: 'Soft sakura blossom bokeh drifting across a midnight garden.',
    category: 'animated',
    shaderId: 'sakura',
    swatch: ['#0d080e', '#221324', '#f472b6'],
    tokens: {
      bgCanvas: '#0d080e',
      bgChrome: '#120b14',
      bgOverlay: '#170e1a',
      bgSurface: '#1e1222',
      bgSurfaceHover: '#28192e',
      bgControl: '#301e37',
      bgControlHover: '#3d2646',
      bgTertiary: '#482d52',
      borderSubtle: '#26172b',
      borderDefault: '#37223f',
      fgPrimary: '#fdf2f8',
      fgMuted: '#b392ab',
      accent: 'oklch(0.74 0.16 350)',
      accentFg: '#1c0613',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'circuit',
    nameVi: 'Mạch Cyber',
    nameEn: 'Cybernetic Circuit',
    descriptionVi: 'Xung nhịp dữ liệu xanh lục chạy dọc bo mạch silicon tối.',
    descriptionEn: 'Emerald telemetry pulses racing through dark silicon PCB traces.',
    category: 'animated',
    shaderId: 'circuit',
    swatch: ['#050c09', '#0d2219', '#10b981'],
    tokens: {
      bgCanvas: '#050c09',
      bgChrome: '#07120d',
      bgOverlay: '#0a1812',
      bgSurface: '#0e2018',
      bgSurfaceHover: '#142c21',
      bgControl: '#183528',
      bgControlHover: '#204534',
      bgTertiary: '#26523e',
      borderSubtle: '#12281e',
      borderDefault: '#1b3b2c',
      fgPrimary: '#ecfdf5',
      fgMuted: '#86ad9a',
      accent: 'oklch(0.75 0.18 154)',
      accentFg: '#03170c',
      ...BASE_STATUS_TOKENS,
    },
  },
  {
    id: 'luxe',
    nameVi: 'Hoàng Kim Đen',
    nameEn: 'Obsidian Bullion',
    descriptionVi: 'Ánh lụa vàng champagne óng ả trên nền đá đen quý phái.',
    descriptionEn: 'Brushed dark obsidian silk kissed by liquid champagne gold.',
    category: 'animated',
    shaderId: 'luxe',
    swatch: ['#090806', '#1c1811', '#eab308'],
    tokens: {
      bgCanvas: '#090806',
      bgChrome: '#0e0c09',
      bgOverlay: '#13110c',
      bgSurface: '#191610',
      bgSurfaceHover: '#231f16',
      bgControl: '#29241a',
      bgControlHover: '#363022',
      bgTertiary: '#403929',
      borderSubtle: '#201c14',
      borderDefault: '#302a1e',
      fgPrimary: '#fefce8',
      fgMuted: '#ada48c',
      accent: 'oklch(0.80 0.14 86)',
      accentFg: '#171205',
      ...BASE_STATUS_TOKENS,
    },
  },
]

export const COLOR_THEME_PRESETS = THEME_PRESETS.filter((preset) => preset.category === 'color')
export const ANIMATED_THEME_PRESETS = THEME_PRESETS.filter(
  (preset) => preset.category === 'animated'
)

export const THEME_MAP: Record<ThemeId, ThemePreset> = THEME_PRESETS.reduce(
  (acc, preset) => {
    acc[preset.id] = preset
    return acc
  },
  {} as Record<ThemeId, ThemePreset>
)

export function getThemePreset(themeId?: string | null): ThemePreset {
  if (themeId && Object.prototype.hasOwnProperty.call(THEME_MAP, themeId)) {
    return THEME_MAP[themeId as ThemeId]
  }
  return THEME_MAP.default
}

export function applyThemePreset(
  themeId?: string | null,
  options?: { hasCustomBackground?: boolean }
): ThemePreset {
  const preset = getThemePreset(themeId)
  if (typeof document !== 'undefined') {
    const root = document.documentElement
    const isAmbient = Boolean(preset.shaderId) || Boolean(options?.hasCustomBackground)
    const expectedAmbient = isAmbient ? 'true' : 'false'

    if (root.dataset.theme === preset.id && root.dataset.ambient === expectedAmbient) {
      return preset
    }

    const { tokens } = preset
    root.dataset.theme = preset.id
    root.dataset.colorScheme = preset.isLight ? 'light' : 'dark'
    root.dataset.ambient = expectedAmbient

    root.style.setProperty('--bg-canvas', tokens.bgCanvas)
    root.style.setProperty('--bg-app-shell', isAmbient ? 'transparent' : tokens.bgCanvas)
    root.style.setProperty(
      '--bg-chrome',
      isAmbient ? `color-mix(in oklab, ${tokens.bgChrome} 76%, transparent)` : tokens.bgChrome
    )
    root.style.setProperty(
      '--bg-overlay',
      isAmbient ? `color-mix(in oklab, ${tokens.bgOverlay} 80%, transparent)` : tokens.bgOverlay
    )
    root.style.setProperty(
      '--bg-surface',
      isAmbient ? `color-mix(in oklab, ${tokens.bgSurface} 70%, transparent)` : tokens.bgSurface
    )
    root.style.setProperty(
      '--bg-surface-hover',
      isAmbient
        ? `color-mix(in oklab, ${tokens.bgSurfaceHover} 78%, transparent)`
        : tokens.bgSurfaceHover
    )
    root.style.setProperty(
      '--bg-control',
      isAmbient ? `color-mix(in oklab, ${tokens.bgControl} 74%, transparent)` : tokens.bgControl
    )
    root.style.setProperty(
      '--bg-control-hover',
      isAmbient
        ? `color-mix(in oklab, ${tokens.bgControlHover} 82%, transparent)`
        : tokens.bgControlHover
    )
    root.style.setProperty('--bg-tertiary', tokens.bgTertiary)
    root.style.setProperty('--border-subtle', tokens.borderSubtle)
    root.style.setProperty('--border-default', tokens.borderDefault)
    root.style.setProperty('--fg-primary', tokens.fgPrimary)
    root.style.setProperty('--fg-muted', tokens.fgMuted)
    root.style.setProperty('--accent', tokens.accent)
    root.style.setProperty('--accent-fg', tokens.accentFg)
    root.style.setProperty('--success', tokens.success)
    root.style.setProperty('--warning', tokens.warning)
    root.style.setProperty('--danger', tokens.danger)
  }
  return preset
}
