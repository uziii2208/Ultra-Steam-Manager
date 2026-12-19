'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Steam Game Poster / Banner Card with Multi-Tier Artwork, Isolated Live Idling Timer, Rotation Badge & Instant SAM Trigger

import React, { memo, useEffect, useState } from 'react'
import {
  TbAward,
  TbBrandDiscord,
  TbCards,
  TbClock,
  TbHeart,
  TbHeartFilled,
  TbPlayerPlayFilled,
  TbPlayerStopFilled,
  TbRefresh,
} from 'react-icons/tb'
import { GameArtwork, Tooltip } from '@/components/ui'
import { useI18n } from '@/i18n'
import type { GameItem } from '@/types/api'

export interface GamePosterCardProps {
  game: GameItem
  cardStyle: 'cover' | 'banner'
  isIdling: boolean
  isInCurrentBatch?: boolean
  idleStartedAtMs?: number
  isFavorite: boolean
  isPinnedOnDiscord?: boolean
  onToggleIdle: (appId: number, name: string) => void
  onOpenSam: (game: { appId: number; name: string }) => void
  onToggleFavorite: (appId: number) => void
  onPinDiscord?: (appId: number, name: string) => void
}

export function formatElapsedDuration(startedAtMs: number | undefined, nowMs: number): string {
  if (!startedAtMs || startedAtMs <= 0) return '00:00'
  const totalSec = Math.max(0, Math.floor((nowMs - startedAtMs) / 1000))
  const hours = Math.floor(totalSec / 3600)
  const mins = Math.floor((totalSec % 3600) / 60)
  const secs = totalSec % 60
  const mm = String(mins).padStart(2, '0')
  const ss = String(secs).padStart(2, '0')
  return hours > 0 ? `${hours}:${mm}:${ss}` : `${mm}:${ss}`
}

export const LiveIdleDuration = memo(function LiveIdleDuration({
  startedAtMs,
}: {
  startedAtMs?: number
}) {
  const [nowMs, setNowMs] = useState(() => Date.now())

  useEffect(() => {
    setNowMs(Date.now())
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [startedAtMs])

  return <>{formatElapsedDuration(startedAtMs, nowMs)}</>
})

function areGamePosterCardPropsEqual(
  prev: GamePosterCardProps,
  next: GamePosterCardProps
): boolean {
  return (
    prev.cardStyle === next.cardStyle &&
    prev.isIdling === next.isIdling &&
    (prev.isInCurrentBatch ?? true) === (next.isInCurrentBatch ?? true) &&
    prev.idleStartedAtMs === next.idleStartedAtMs &&
    prev.isFavorite === next.isFavorite &&
    (prev.isPinnedOnDiscord ?? false) === (next.isPinnedOnDiscord ?? false) &&
    prev.onToggleIdle === next.onToggleIdle &&
    prev.onOpenSam === next.onOpenSam &&
    prev.onToggleFavorite === next.onToggleFavorite &&
    prev.onPinDiscord === next.onPinDiscord &&
    prev.game.appId === next.game.appId &&
    prev.game.name === next.game.name &&
    prev.game.playtimeMinutes === next.game.playtimeMinutes &&
    prev.game.achievementsUnlocked === next.game.achievementsUnlocked &&
    prev.game.achievementsTotal === next.game.achievementsTotal &&
    prev.game.cardDropsRemaining === next.game.cardDropsRemaining &&
    prev.game.coverUrl === next.game.coverUrl &&
    prev.game.headerUrl === next.game.headerUrl &&
    prev.game.heroUrl === next.game.heroUrl
  )
}

export const GamePosterCard = memo(function GamePosterCard({
  game,
  cardStyle,
  isIdling,
  isInCurrentBatch = true,
  idleStartedAtMs,
  isFavorite,
  isPinnedOnDiscord = false,
  onToggleIdle,
  onOpenSam,
  onToggleFavorite,
  onPinDiscord,
}: GamePosterCardProps) {
  const { dict } = useI18n()

  const hasAchievements = (game.achievementsTotal ?? 0) > 0
  const unlocked = game.achievementsUnlocked ?? 0
  const total = game.achievementsTotal ?? 0
  const isPerfect = hasAchievements && unlocked >= total

  const playtimeLabel =
    game.playtimeMinutes >= 60
      ? dict.games.playtimeHours.replace('{{hours}}', (game.playtimeMinutes / 60).toFixed(1))
      : game.playtimeMinutes > 0
        ? dict.games.playtimeMinutes.replace('{{minutes}}', String(game.playtimeMinutes))
        : null

  return (
    <article
      className={[
        'group relative flex flex-col overflow-hidden rounded-2xl border transition-all duration-200 hover:-translate-y-1',
        cardStyle === 'cover' ? 'aspect-[2/3]' : 'aspect-[460/215]',
        isIdling
          ? isInCurrentBatch
            ? 'border-emerald-400/75 bg-[var(--bg-surface)] ring-1 ring-emerald-400/40 shadow-[0_14px_34px_-10px_rgba(16,185,129,0.42)]'
            : 'border-sky-400/65 bg-[var(--bg-surface)] ring-1 ring-sky-400/30 shadow-[0_14px_34px_-10px_rgba(56,189,248,0.3)]'
          : 'border-[var(--border-default)] bg-[var(--bg-surface)] hover:border-[var(--accent)]/60 hover:shadow-[0_18px_40px_-12px_rgba(0,0,0,0.78)]',
      ].join(' ')}
      style={{
        contentVisibility: 'auto',
        containIntrinsicSize: cardStyle === 'banner' ? '280px 158px' : '185px 278px',
      }}
    >
      {/* Full-Bleed Absolute Artwork Layer */}
      <div className='absolute inset-0'>
        <GameArtwork
          appId={game.appId}
          coverUrl={game.coverUrl}
          headerUrl={game.headerUrl}
          heroUrl={game.heroUrl}
          imgClassName='transition-transform duration-300 group-hover:scale-[1.04]'
          kind={cardStyle === 'cover' ? 'cover' : 'header'}
          name={game.name}
        />
      </div>

      {/* Subtle Vignette Overlay */}
      <div
        aria-hidden
        className='pointer-events-none absolute inset-0 bg-gradient-to-t from-black/92 via-black/28 to-black/35 opacity-90 transition-opacity duration-200 group-hover:opacity-100'
      />

      {/* Top Metadata Bar */}
      <div className='absolute inset-x-2.5 top-2.5 z-10 flex items-start justify-between gap-1.5'>
        {/* Left: Live Idle Timer OR Playtime Pill */}
        <div className='flex min-w-0 flex-wrap items-center gap-1'>
          {isIdling ? (
            isInCurrentBatch ? (
              <span className='inline-flex items-center gap-1.5 rounded-full bg-emerald-400 px-2.5 py-0.5 font-mono text-[11px] font-bold text-slate-950 tabular-nums shadow-[0_0_14px_rgba(52,211,153,0.65)]'>
                <span className='size-1.5 animate-pulse rounded-full bg-slate-950' />
                <LiveIdleDuration startedAtMs={idleStartedAtMs} />
              </span>
            ) : (
              <span className='inline-flex items-center gap-1 rounded-full border border-sky-300/50 bg-sky-500/90 px-2 py-0.5 font-mono text-[10px] font-bold text-slate-950 tabular-nums shadow-[0_0_12px_rgba(56,189,248,0.45)]'>
                <TbRefresh size={11} />
                <LiveIdleDuration startedAtMs={idleStartedAtMs} />
              </span>
            )
          ) : (
            playtimeLabel && (
              <span className='inline-flex items-center gap-1 rounded-full border border-white/14 bg-black/80 px-2 py-0.5 font-mono text-[10px] font-medium text-slate-200 tabular-nums'>
                <TbClock className='text-slate-400' size={11} />
                {playtimeLabel}
              </span>
            )
          )}

          {(game.cardDropsRemaining ?? 0) > 0 && (
            <span className='inline-flex items-center gap-1 rounded-full border border-sky-400/40 bg-zinc-950/85 px-2 py-0.5 font-mono text-[10px] font-semibold text-sky-300 tabular-nums'>
              <TbCards size={11} />
              {game.cardDropsRemaining}
            </span>
          )}
        </div>

        {/* Right: Achievement Counter + Favorite Heart */}
        <div className='flex shrink-0 items-center gap-1'>
          {hasAchievements && (
            <button
              className={[
                'inline-flex cursor-pointer items-center gap-1 rounded-full border px-2 py-0.5 font-mono text-[10px] font-bold tabular-nums transition',
                isPerfect
                  ? 'border-amber-300/65 bg-zinc-950/85 text-amber-200 shadow-[0_0_12px_rgba(251,191,36,0.32)]'
                  : 'border-white/14 bg-black/80 text-slate-200 hover:border-[var(--accent)]/60',
              ].join(' ')}
              title={dict.games.openSam}
              type='button'
              onClick={(e) => {
                e.stopPropagation()
                onOpenSam({ appId: game.appId, name: game.name })
              }}
            >
              <TbAward className={isPerfect ? 'text-amber-300' : 'text-[var(--accent)]'} size={12} />
              {unlocked}/{total}
            </button>
          )}

          <Tooltip content={isFavorite ? dict.games.favoriteRemove : dict.games.favoriteAdd}>
            <button
              aria-label={isFavorite ? dict.games.favoriteRemove : dict.games.favoriteAdd}
              className={[
                'flex size-7 cursor-pointer items-center justify-center rounded-full border transition-all',
                isFavorite
                  ? 'border-rose-400/60 bg-zinc-950/85 text-rose-300 opacity-100'
                  : 'border-white/14 bg-black/80 text-slate-300 opacity-0 group-hover:opacity-100 hover:border-rose-400/50 hover:text-rose-300',
              ].join(' ')}
              type='button'
              onClick={(e) => {
                e.stopPropagation()
                onToggleFavorite(game.appId)
              }}
            >
              {isFavorite ? <TbHeartFilled size={13} /> : <TbHeart size={13} />}
            </button>
          </Tooltip>
        </div>
      </div>

      {/* Bottom Title & Quick Action Dock */}
      <div className='relative z-10 mt-auto flex flex-col gap-2 p-3'>
        <div className='min-w-0'>
          <h3
            className='line-clamp-2 text-xs font-bold leading-snug text-white drop-shadow-sm sm:text-[13px]'
            title={game.name}
          >
            {game.name}
          </h3>
          <p className='mt-0.5 font-mono text-[10px] text-slate-400 tabular-nums'>
            AppID {game.appId}
          </p>
        </div>

        <div className='flex items-center gap-1.5 pt-0.5'>
          <button
            className={[
              'flex h-8 flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-full px-2.5 text-[11px] font-bold transition-all active:scale-[0.97]',
              isIdling
                ? isInCurrentBatch
                  ? 'bg-emerald-400 text-slate-950 shadow-[0_0_16px_rgba(52,211,153,0.45)] hover:bg-emerald-300'
                  : 'bg-sky-400 text-slate-950 shadow-[0_0_14px_rgba(56,189,248,0.4)] hover:bg-sky-300'
                : 'border border-white/18 bg-zinc-950/85 text-white hover:border-white/35 hover:bg-white hover:text-slate-950',
            ].join(' ')}
            type='button'
            onClick={() => onToggleIdle(game.appId, game.name)}
          >
            {isIdling ? (
              <>
                <TbPlayerStopFilled size={12} />
                <span className='truncate'>{dict.games.idleStop}</span>
              </>
            ) : (
              <>
                <TbPlayerPlayFilled size={12} />
                <span className='truncate'>{dict.games.idleStart}</span>
              </>
            )}
          </button>

          {onPinDiscord && (
            <Tooltip
              content={
                isPinnedOnDiscord ? dict.games.unpinDiscord : dict.games.pinDiscord
              }
            >
              <button
                aria-label={
                  isPinnedOnDiscord ? dict.games.unpinDiscord : dict.games.pinDiscord
                }
                className={[
                  'flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-full border transition active:scale-95',
                  isPinnedOnDiscord
                    ? 'border-[#818cf8]/80 bg-[#5865F2] text-white shadow-[0_0_14px_rgba(88,101,242,0.65)]'
                    : 'border-white/16 bg-zinc-950/85 text-indigo-300 hover:border-indigo-400/60 hover:bg-[#5865F2]/35',
                ].join(' ')}
                type='button'
                onClick={() => onPinDiscord(game.appId, game.name)}
              >
                <TbBrandDiscord size={16} />
              </button>
            </Tooltip>
          )}

          <Tooltip content={dict.games.openSam}>
            <button
              aria-label={dict.games.openSam}
              className='flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-full border border-white/16 bg-zinc-950/85 text-amber-300 transition hover:border-amber-300/60 hover:bg-amber-400/25 active:scale-95'
              type='button'
              onClick={() => onOpenSam({ appId: game.appId, name: game.name })}
            >
              <TbAward size={16} />
            </button>
          </Tooltip>
        </div>
      </div>
    </article>
  )
}, areGamePosterCardPropsEqual)

export default GamePosterCard
