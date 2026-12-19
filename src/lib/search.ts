// Copyright (c) 2026 @uziii2208 — MIT License
// Vietnamese Diacritic-Insensitive Normalization + Tiered Ranked Search + Fuse.js Typo Tolerance

import Fuse from 'fuse.js'
import type { AchievementItem, GameItem } from '@/types/api'

const MAX_STRING_CACHE_ENTRIES = 8192

interface PrimaryTokens {
  primaryNorm: string
  primaryWords: string[]
  acronym: string
}

interface CachedObjectSearchEntry extends PrimaryTokens {
  primaryRaw: string
  secondaryRaw: string
  idRaw: string
  idNorm: string
  secondaryNorm: string
}

const normalizedTextCache = new Map<string, string>()
const primaryTokenCache = new Map<string, PrimaryTokens>()
const objectSearchCache = new WeakMap<object, CachedObjectSearchEntry>()

function setBoundedMap<K, V>(map: Map<K, V>, key: K, value: V): void {
  if (map.size >= MAX_STRING_CACHE_ENTRIES) {
    const oldestKey = map.keys().next().value
    if (oldestKey !== undefined) {
      map.delete(oldestKey)
    }
  }
  map.set(key, value)
}

export function normalizeVietnamese(text: string): string {
  if (!text) return ''
  const cached = normalizedTextCache.get(text)
  if (cached !== undefined) return cached

  const normalized = text
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/đ/g, 'd')
    .replace(/Đ/g, 'D')
    .toLowerCase()
    .replace(/\s+/g, ' ')
    .trim()

  setBoundedMap(normalizedTextCache, text, normalized)
  return normalized
}

function getPrimaryTokens(raw: string): PrimaryTokens {
  if (!raw) {
    return { primaryNorm: '', primaryWords: [], acronym: '' }
  }
  const cached = primaryTokenCache.get(raw)
  if (cached !== undefined) return cached

  const primaryNorm = normalizeVietnamese(raw)
  const primaryWords = primaryNorm ? primaryNorm.split(/[\s\-_:./]+/).filter(Boolean) : []
  const acronym = primaryWords.map((w) => w[0] ?? '').join('')
  const entry: PrimaryTokens = { primaryNorm, primaryWords, acronym }

  setBoundedMap(primaryTokenCache, raw, entry)
  return entry
}

export interface RankedSearchOptions<T> {
  getPrimaryText: (item: T) => string
  getSecondaryText?: (item: T) => string | undefined | null
  getIdText?: (item: T) => string | number | undefined | null
  fuseThreshold?: number
}

interface NormalizedEntry<T> {
  item: T
  index: number
  idNorm: string
  primaryNorm: string
  primaryWords: string[]
  acronym: string
  secondaryNorm: string
}

export function rankedSearch<T>(
  items: readonly T[],
  query: string,
  extractorOrOptions: ((item: T) => string) | RankedSearchOptions<T>
): T[] {
  const q = normalizeVietnamese(query)
  if (!q) return [...items]

  const options: RankedSearchOptions<T> =
    typeof extractorOrOptions === 'function'
      ? { getPrimaryText: extractorOrOptions }
      : extractorOrOptions

  const qTokens = q.split(' ').filter(Boolean)

  const entries: NormalizedEntry<T>[] = items.map((item, index) => {
    const primaryRaw = options.getPrimaryText(item) || ''
    const secondaryVal = options.getSecondaryText?.(item)
    const secondaryRaw = secondaryVal ? String(secondaryVal) : ''
    const idVal = options.getIdText?.(item)
    const idRaw = idVal !== undefined && idVal !== null ? String(idVal) : ''

    if (typeof item === 'object' && item !== null) {
      const objKey = item as unknown as object
      const cached = objectSearchCache.get(objKey)
      if (
        cached &&
        cached.primaryRaw === primaryRaw &&
        cached.secondaryRaw === secondaryRaw &&
        cached.idRaw === idRaw
      ) {
        return {
          item,
          index,
          idNorm: cached.idNorm,
          primaryNorm: cached.primaryNorm,
          primaryWords: cached.primaryWords,
          acronym: cached.acronym,
          secondaryNorm: cached.secondaryNorm,
        }
      }

      const { primaryNorm, primaryWords, acronym } = getPrimaryTokens(primaryRaw)
      const secondaryNorm = secondaryRaw ? normalizeVietnamese(secondaryRaw) : ''
      const idNorm = idRaw ? idRaw.trim().toLowerCase() : ''

      objectSearchCache.set(objKey, {
        primaryRaw,
        secondaryRaw,
        idRaw,
        idNorm,
        primaryNorm,
        primaryWords,
        acronym,
        secondaryNorm,
      })

      return {
        item,
        index,
        idNorm,
        primaryNorm,
        primaryWords,
        acronym,
        secondaryNorm,
      }
    }

    const { primaryNorm, primaryWords, acronym } = getPrimaryTokens(primaryRaw)
    const secondaryNorm = secondaryRaw ? normalizeVietnamese(secondaryRaw) : ''
    const idNorm = idRaw ? idRaw.trim().toLowerCase() : ''

    return {
      item,
      index,
      idNorm,
      primaryNorm,
      primaryWords,
      acronym,
      secondaryNorm,
    }
  })

  const tierBuckets: T[][] = [[], [], [], [], []]
  const matchedIndices = new Set<number>()

  for (const entry of entries) {
    const { primaryNorm, primaryWords, acronym, secondaryNorm, idNorm, index, item } = entry

    // Tier 0: Exact AppID / ID match or exact normalized title match
    if ((idNorm && idNorm === q) || primaryNorm === q) {
      tierBuckets[0].push(item)
      matchedIndices.add(index)
      continue
    }

    // Tier 1: Primary text starts with full query or exact acronym match
    if (primaryNorm.startsWith(q) || (q.length >= 2 && acronym === q)) {
      tierBuckets[1].push(item)
      matchedIndices.add(index)
      continue
    }

    // Tier 2: Word-boundary prefix match, acronym prefix, or multi-token word prefix match
    const hasWordPrefix = primaryWords.some((word) => word.startsWith(q))
    const hasAcronymPrefix = q.length >= 2 && acronym.startsWith(q)
    const allTokensPrefixWords =
      qTokens.length > 1 &&
      qTokens.every((tok) => primaryWords.some((word) => word.startsWith(tok)))

    if (hasWordPrefix || hasAcronymPrefix || allTokensPrefixWords) {
      tierBuckets[2].push(item)
      matchedIndices.add(index)
      continue
    }

    // Tier 3: Substring or all tokens present anywhere in primary text (or ID prefix)
    const allTokensInPrimary = qTokens.every((tok) => primaryNorm.includes(tok))
    if (primaryNorm.includes(q) || allTokensInPrimary || (idNorm && idNorm.startsWith(q))) {
      tierBuckets[3].push(item)
      matchedIndices.add(index)
      continue
    }

    // Tier 4: Secondary text (description / AppID substring) match
    if (
      (secondaryNorm &&
        (secondaryNorm.includes(q) || qTokens.every((tok) => secondaryNorm.includes(tok)))) ||
      (idNorm && idNorm.includes(q))
    ) {
      tierBuckets[4].push(item)
      matchedIndices.add(index)
    }
  }

  // Tier 5: Fuse.js typo-tolerant fuzzy fallback on remaining unmatched entries
  const unmatched = entries.filter((e) => !matchedIndices.has(e.index))
  let fuzzyMatches: T[] = []

  if (unmatched.length > 0 && q.length >= 2) {
    const fuse = new Fuse(unmatched, {
      keys: [
        { name: 'primaryNorm', weight: 0.78 },
        { name: 'secondaryNorm', weight: 0.22 },
      ],
      threshold: options.fuseThreshold ?? 0.34,
      ignoreLocation: true,
      minMatchCharLength: 2,
    })

    fuzzyMatches = fuse.search(q).map((result) => result.item.item)
  }

  return [
    ...tierBuckets[0],
    ...tierBuckets[1],
    ...tierBuckets[2],
    ...tierBuckets[3],
    ...tierBuckets[4],
    ...fuzzyMatches,
  ]
}

export function searchGames(games: readonly GameItem[], query: string): GameItem[] {
  return rankedSearch(games, query, {
    getPrimaryText: (game) => game.name,
    getIdText: (game) => game.appId,
  })
}

export function searchAchievements(
  achievements: readonly AchievementItem[],
  query: string
): AchievementItem[] {
  return rankedSearch(achievements, query, {
    getPrimaryText: (ach) => ach.name,
    getSecondaryText: (ach) => `${ach.description} ${ach.id}`,
    getIdText: (ach) => ach.id,
  })
}
