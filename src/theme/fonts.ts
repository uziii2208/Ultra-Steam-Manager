// Copyright (c) 2026 @uziii2208 — MIT License
// Self-hosted Google Fonts with full Vietnamese diacritic support for Uziii Steam Manager

import {
  Be_Vietnam_Pro,
  Bungee,
  Chakra_Petch,
  Inter,
  JetBrains_Mono,
  Montserrat,
  Plus_Jakarta_Sans,
  Space_Grotesk,
  Unbounded,
} from 'next/font/google'

export const beVietnamPro = Be_Vietnam_Pro({
  subsets: ['latin', 'latin-ext', 'vietnamese'],
  weight: ['400', '500', '600', '700'],
  variable: '--font-be-vietnam-pro',
  display: 'swap',
  preload: true,
})

export const inter = Inter({
  subsets: ['latin', 'latin-ext', 'vietnamese'],
  weight: ['400', '500', '600', '700'],
  variable: '--font-inter',
  display: 'swap',
  preload: false,
})

export const plusJakartaSans = Plus_Jakarta_Sans({
  subsets: ['latin', 'latin-ext', 'vietnamese'],
  weight: ['400', '500', '600', '700'],
  variable: '--font-plus-jakarta',
  display: 'swap',
  preload: false,
})

export const chakraPetch = Chakra_Petch({
  subsets: ['latin', 'latin-ext', 'vietnamese'],
  weight: ['400', '500', '600', '700'],
  variable: '--font-chakra-petch',
  display: 'swap',
  preload: false,
})

export const spaceGrotesk = Space_Grotesk({
  subsets: ['latin', 'latin-ext', 'vietnamese'],
  weight: ['400', '500', '600', '700'],
  variable: '--font-space-grotesk',
  display: 'swap',
  preload: false,
})

export const montserrat = Montserrat({
  subsets: ['latin', 'latin-ext', 'vietnamese'],
  weight: ['400', '500', '600', '700'],
  variable: '--font-montserrat',
  display: 'swap',
  preload: false,
})

export const bungee = Bungee({
  subsets: ['latin', 'latin-ext', 'vietnamese'],
  weight: '400',
  variable: '--font-bungee',
  display: 'swap',
  preload: false,
})

export const jetbrainsMono = JetBrains_Mono({
  subsets: ['latin', 'latin-ext', 'vietnamese'],
  weight: ['400', '500', '600', '700'],
  variable: '--font-jetbrains-mono',
  display: 'swap',
  preload: false,
})

export const unbounded = Unbounded({
  subsets: ['latin', 'latin-ext', 'vietnamese'],
  weight: ['600', '700', '800'],
  variable: '--font-unbounded',
  display: 'swap',
  preload: false,
})

export const ALL_FONT_VARIABLES_CLASS = [
  beVietnamPro.variable,
  inter.variable,
  plusJakartaSans.variable,
  chakraPetch.variable,
  spaceGrotesk.variable,
  montserrat.variable,
  bungee.variable,
  jetbrainsMono.variable,
  unbounded.variable,
].join(' ')

export type FontChoiceId =
  | 'be-vietnam-pro'
  | 'inter'
  | 'plus-jakarta'
  | 'chakra-petch'
  | 'space-grotesk'
  | 'montserrat'
  | 'bungee'
  | 'jetbrains-mono'
  | 'unbounded'

export interface FontOption {
  id: FontChoiceId
  label: string
  cssVar: string
  scale?: number
}

export const DEFAULT_FONT_ID: FontChoiceId = 'be-vietnam-pro'

export const FONT_OPTIONS: FontOption[] = [
  {
    id: 'be-vietnam-pro',
    label: 'Be Vietnam Pro',
    cssVar: '--font-be-vietnam-pro',
    scale: 1,
  },
  {
    id: 'inter',
    label: 'Inter',
    cssVar: '--font-inter',
    scale: 1,
  },
  {
    id: 'plus-jakarta',
    label: 'Plus Jakarta Sans',
    cssVar: '--font-plus-jakarta',
    scale: 1,
  },
  {
    id: 'chakra-petch',
    label: 'Chakra Petch (Sci-Fi HUD)',
    cssVar: '--font-chakra-petch',
    scale: 1.01,
  },
  {
    id: 'space-grotesk',
    label: 'Space Grotesk',
    cssVar: '--font-space-grotesk',
    scale: 1,
  },
  {
    id: 'montserrat',
    label: 'Montserrat',
    cssVar: '--font-montserrat',
    scale: 0.99,
  },
  {
    id: 'bungee',
    label: 'Bungee',
    cssVar: '--font-bungee',
    scale: 0.92,
  },
  {
    id: 'jetbrains-mono',
    label: 'JetBrains Mono',
    cssVar: '--font-jetbrains-mono',
    scale: 0.96,
  },
  {
    id: 'unbounded',
    label: 'Unbounded',
    cssVar: '--font-unbounded',
    scale: 0.94,
  },
]

const FONT_ALIASES: Record<string, FontChoiceId> = {
  default: 'be-vietnam-pro',
  beVietnamPro: 'be-vietnam-pro',
  'be-vietnam-pro': 'be-vietnam-pro',
  inter: 'inter',
  plusJakarta: 'plus-jakarta',
  plusJakartaSans: 'plus-jakarta',
  'plus-jakarta': 'plus-jakarta',
  'plus-jakarta-sans': 'plus-jakarta',
  chakraPetch: 'chakra-petch',
  'chakra-petch': 'chakra-petch',
  spaceGrotesk: 'space-grotesk',
  'space-grotesk': 'space-grotesk',
  montserrat: 'montserrat',
  bungee: 'bungee',
  jetbrainsMono: 'jetbrains-mono',
  'jetbrains-mono': 'jetbrains-mono',
  unbounded: 'unbounded',
}

export function resolveFontOption(fontId?: string | null): FontOption {
  const normalized = fontId ? (FONT_ALIASES[fontId] ?? (fontId as FontChoiceId)) : DEFAULT_FONT_ID
  return FONT_OPTIONS.find((item) => item.id === normalized) ?? FONT_OPTIONS[0]
}

export function applyFontChoice(fontId: string): FontOption {
  const chosen = resolveFontOption(fontId)
  if (typeof document !== 'undefined') {
    const root = document.documentElement
    if (root.dataset.font === chosen.id && root.style.getPropertyValue('--font-active')) {
      return chosen
    }
    root.dataset.font = chosen.id
    root.style.setProperty('--font-active', `var(${chosen.cssVar})`)
    root.style.setProperty(
      '--font-sans',
      `var(${chosen.cssVar}), ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif`
    )
    root.style.setProperty('--font-scale', String(chosen.scale ?? 1))
  }
  return chosen
}
