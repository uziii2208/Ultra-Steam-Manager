// Copyright (c) 2026 @uziii2208 — MIT License
// 5-Tier Steam Achievement Loot Rarity Classification & Aura Styling

import type { RarityTier } from '@/types/api'

export interface RarityStyleInfo {
  tier: RarityTier
  i18nKey: `sam.rarity.${RarityTier}`
  labelVi: string
  labelEn: string
  badgeClass: string
  iconAuraClass: string
  progressBarClass: string
  cardBorderClass: string
  colorHex: string
}

export const RARITY_STYLES: Record<RarityTier, RarityStyleInfo> = {
  common: {
    tier: 'common',
    i18nKey: 'sam.rarity.common',
    labelVi: 'Phổ biến',
    labelEn: 'Common',
    badgeClass: 'bg-slate-400/12 text-slate-300 border border-slate-400/25',
    iconAuraClass: 'ring-1 ring-slate-400/25 shadow-[0_0_10px_rgba(148,163,184,0.14)]',
    progressBarClass: 'bg-gradient-to-r from-slate-500 to-slate-300',
    cardBorderClass: 'hover:border-slate-400/35',
    colorHex: '#94a3b8',
  },
  uncommon: {
    tier: 'uncommon',
    i18nKey: 'sam.rarity.uncommon',
    labelVi: 'Ít gặp',
    labelEn: 'Uncommon',
    badgeClass: 'bg-emerald-500/14 text-emerald-300 border border-emerald-400/30',
    iconAuraClass: 'ring-1 ring-emerald-400/40 shadow-[0_0_14px_rgba(16,185,129,0.28)]',
    progressBarClass: 'bg-gradient-to-r from-emerald-500 to-teal-300',
    cardBorderClass: 'hover:border-emerald-400/40',
    colorHex: '#34d399',
  },
  rare: {
    tier: 'rare',
    i18nKey: 'sam.rarity.rare',
    labelVi: 'Hiếm',
    labelEn: 'Rare',
    badgeClass: 'bg-sky-500/15 text-sky-300 border border-sky-400/35',
    iconAuraClass: 'ring-1 ring-sky-400/45 shadow-[0_0_16px_rgba(56,189,248,0.34)]',
    progressBarClass: 'bg-gradient-to-r from-blue-500 to-sky-300',
    cardBorderClass: 'hover:border-sky-400/45',
    colorHex: '#38bdf8',
  },
  epic: {
    tier: 'epic',
    i18nKey: 'sam.rarity.epic',
    labelVi: 'Sử thi',
    labelEn: 'Epic',
    badgeClass: 'bg-purple-500/16 text-purple-300 border border-purple-400/35',
    iconAuraClass: 'ring-1 ring-purple-400/55 shadow-[0_0_18px_rgba(168,85,247,0.42)]',
    progressBarClass: 'bg-gradient-to-r from-violet-600 via-purple-500 to-fuchsia-400',
    cardBorderClass: 'hover:border-purple-400/50',
    colorHex: '#c084fc',
  },
  legendary: {
    tier: 'legendary',
    i18nKey: 'sam.rarity.legendary',
    labelVi: 'Huyền thoại',
    labelEn: 'Legendary',
    badgeClass:
      'bg-amber-400/16 text-amber-200 border border-amber-400/45 shadow-[0_0_12px_rgba(251,191,36,0.18)]',
    iconAuraClass: 'ring-1 ring-amber-300/70 shadow-[0_0_22px_rgba(251,191,36,0.52)]',
    progressBarClass: 'bg-gradient-to-r from-amber-500 via-yellow-400 to-amber-200',
    cardBorderClass: 'hover:border-amber-400/60',
    colorHex: '#fbbf24',
  },
}

export const RARITY_ORDER: RarityTier[] = ['common', 'uncommon', 'rare', 'epic', 'legendary']

/**
 * Classifies global Steam unlock percentage into 5 loot rarity tiers:
 * - common >= 50%
 * - uncommon >= 15%
 * - rare >= 5%
 * - epic >= 1%
 * - legendary < 1%
 */
export function getRarityTier(globalPercent?: number | null): RarityTier {
  if (globalPercent === undefined || globalPercent === null || Number.isNaN(globalPercent)) {
    return 'common'
  }
  if (globalPercent >= 50) return 'common'
  if (globalPercent >= 15) return 'uncommon'
  if (globalPercent >= 5) return 'rare'
  if (globalPercent >= 1) return 'epic'
  return 'legendary'
}

export function getRarityStyle(percentOrTier?: number | RarityTier | null): RarityStyleInfo {
  if (typeof percentOrTier === 'string' && percentOrTier in RARITY_STYLES) {
    return RARITY_STYLES[percentOrTier]
  }
  return RARITY_STYLES[getRarityTier(typeof percentOrTier === 'number' ? percentOrTier : undefined)]
}

export const getRarityMeta = getRarityStyle

export function formatGlobalPercent(globalPercent?: number | null): string {
  if (globalPercent === undefined || globalPercent === null || Number.isNaN(globalPercent)) {
    return '—'
  }
  if (globalPercent > 0 && globalPercent < 0.1) {
    return '<0.1%'
  }
  return `${globalPercent.toFixed(1)}%`
}
