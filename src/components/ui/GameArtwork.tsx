'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Resilient Multi-Tier Steam Game Artwork Renderer (Hashed StoreBrowse / PICS / Local LibraryCache / Ambient Landscape Adapter)

import React, { memo, useEffect, useMemo, useState } from 'react'
import { API_BASE_URL } from '@/lib/apiClient'

export interface GameArtworkProps {
  appId: number
  name: string
  kind: 'cover' | 'header' | 'hero'
  coverUrl?: string | null
  headerUrl?: string | null
  heroUrl?: string | null
  className?: string
  imgClassName?: string
  lazy?: boolean
}

function normalizeCandidateUrl(raw?: string | null): string | null {
  if (!raw) return null
  const trimmed = raw.trim()
  if (!trimmed) return null
  if (trimmed.startsWith('/')) {
    return `${API_BASE_URL}${trimmed}`
  }
  return trimmed
}

export function buildArtworkCandidates(props: {
  appId: number
  kind: 'cover' | 'header' | 'hero'
  coverUrl?: string | null
  headerUrl?: string | null
  heroUrl?: string | null
}): string[] {
  const { appId, kind, coverUrl, headerUrl, heroUrl } = props
  const c = normalizeCandidateUrl(coverUrl)
  const h = normalizeCandidateUrl(headerUrl)
  const hr = normalizeCandidateUrl(heroUrl)

  const apiCover = `${API_BASE_URL}/api/art/${appId}/cover`
  const apiHeader = `${API_BASE_URL}/api/art/${appId}/header`
  const apiHero = `${API_BASE_URL}/api/art/${appId}/hero`

  const cdnBase = `https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/${appId}`

  const rawList =
    kind === 'cover'
      ? [
          c,
          apiCover,
          h,
          apiHeader,
          `${cdnBase}/library_600x900.jpg`,
          `${cdnBase}/header.jpg`,
          `${cdnBase}/capsule_616x353.jpg`,
        ]
      : kind === 'header'
        ? [
            h,
            apiHeader,
            c,
            `${cdnBase}/header.jpg`,
            `${cdnBase}/capsule_616x353.jpg`,
          ]
        : [
            hr,
            apiHero,
            h,
            apiHeader,
            c,
            `${cdnBase}/library_hero.jpg`,
            `${cdnBase}/header.jpg`,
          ]

  const seen = new Set<string>()
  const deduped: string[] = []
  for (const item of rawList) {
    if (item && !seen.has(item)) {
      seen.add(item)
      deduped.push(item)
    }
  }
  return deduped
}

export const GameArtwork = memo(function GameArtwork({
  appId,
  name,
  kind,
  coverUrl,
  headerUrl,
  heroUrl,
  className = '',
  imgClassName = '',
  lazy = true,
}: GameArtworkProps) {
  const candidates = useMemo(
    () => buildArtworkCandidates({ appId, kind, coverUrl, headerUrl, heroUrl }),
    [appId, kind, coverUrl, headerUrl, heroUrl]
  )

  const [idx, setIdx] = useState(0)
  const [isLandscapeInCover, setIsLandscapeInCover] = useState(false)

  useEffect(() => {
    setIdx(0)
    setIsLandscapeInCover(false)
  }, [candidates])

  const activeSrc = idx < candidates.length ? candidates[idx] : null

  if (!activeSrc) {
    return (
      <div
        className={[
          'flex h-full w-full flex-col items-center justify-center bg-gradient-to-br from-[var(--bg-surface)] via-[var(--bg-control)] to-[var(--bg-canvas)] p-3 text-center',
          className,
        ].join(' ')}
      >
        <span className='rounded-xl border border-[var(--border-default)] bg-[var(--bg-chrome)]/80 px-2.5 py-0.5 font-mono text-[10px] font-semibold text-[var(--accent)]'>
          #{appId}
        </span>
        <span className='mt-1.5 line-clamp-3 text-xs font-bold text-[var(--fg-primary)]'>
          {name}
        </span>
      </div>
    )
  }

  return (
    <div className={`relative h-full w-full overflow-hidden bg-[var(--bg-control)] ${className}`.trim()}>
      {/* If an older game only has a landscape 460x215 header inside a 2:3 portrait poster card,
          render a lightweight CSS ambient gradient backdrop + crisp centered banner with zero duplicate blur-xl image! */}
      {kind === 'cover' && isLandscapeInCover ? (
        <>
          <div
            aria-hidden
            className='pointer-events-none absolute inset-0 bg-[radial-gradient(circle_at_50%_38%,color-mix(in_oklab,var(--accent)_24%,transparent),transparent_72%),linear-gradient(160deg,var(--bg-surface)_0%,var(--bg-control)_52%,var(--bg-canvas)_100%)]'
          />
          <div className='relative z-1 flex h-full w-full items-center justify-center pb-10 pt-7'>
            <img
              alt={name}
              className={`w-full object-contain shadow-[0_10px_28px_rgba(0,0,0,0.65)] ${imgClassName}`.trim()}
              decoding='async'
              loading={lazy ? 'lazy' : 'eager'}
              src={activeSrc}
              onError={() => {
                setIsLandscapeInCover(false)
                setIdx((prev) => prev + 1)
              }}
            />
          </div>
        </>
      ) : (
        <img
          alt={name}
          className={`h-full w-full object-cover ${imgClassName}`.trim()}
          decoding='async'
          loading={lazy ? 'lazy' : 'eager'}
          src={activeSrc}
          onError={() => {
            setIsLandscapeInCover(false)
            setIdx((prev) => prev + 1)
          }}
          onLoad={(e) => {
            if (kind === 'cover') {
              const el = e.currentTarget
              if (el.naturalWidth > 0 && el.naturalHeight > 0) {
                setIsLandscapeInCover(el.naturalWidth > el.naturalHeight * 1.15)
              }
            }
          }}
        />
      )}
    </div>
  )
})

export default GameArtwork
