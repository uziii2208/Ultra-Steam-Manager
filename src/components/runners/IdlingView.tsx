'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Unlimited Multi-Game Idling Command Dashboard with Smart 32-Slot Batch Rotation & 1-Click Idle All

import React, {
  memo,
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react'
import {
  TbDeviceGamepad2,
  TbPlayerPlayFilled,
  TbPlayerStopFilled,
  TbPlus,
  TbRefresh,
  TbSearch,
  TbX,
} from 'react-icons/tb'
import { GamePosterCard, LiveIdleDuration } from '@/components/games/GamePosterCard'
import { Button } from '@/components/ui'
import { useI18n } from '@/i18n'
import { searchGames } from '@/lib/search'
import { useAppStore } from '@/stores/appStore'
import type { GameItem } from '@/types/api'

const PAGE_SIZE = 72

function formatCountdown(targetMs: number | null | undefined, nowMs: number): string {
  if (!targetMs || targetMs <= nowMs) return '00:00'
  const totalSec = Math.max(0, Math.ceil((targetMs - nowMs) / 1000))
  const mins = Math.floor(totalSec / 60)
  const secs = totalSec % 60
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`
}

const BatchRotationCountdown = memo(function BatchRotationCountdown({
  targetMs,
  labelTemplate,
}: {
  targetMs: number
  labelTemplate: string
}) {
  const [nowMs, setNowMs] = useState(() => Date.now())

  useEffect(() => {
    setNowMs(Date.now())
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [targetMs])

  return (
    <span className='rounded-full bg-sky-400/15 px-2.5 py-0.5 font-mono text-[11px] font-semibold text-sky-200 tabular-nums'>
      {labelTemplate.replace('{{time}}', formatCountdown(targetMs, nowMs))}
    </span>
  )
})

export function IdlingView() {
  const { dict } = useI18n()
  const bootstrap = useAppStore((s) => s.bootstrap)
  const games = useAppStore((s) => s.games)
  const toggleIdle = useAppStore((s) => s.toggleIdle)
  const startIdling = useAppStore((s) => s.startIdling)
  const idleAllGames = useAppStore((s) => s.idleAllGames)
  const rotateIdlingBatch = useAppStore((s) => s.rotateIdlingBatch)
  const stopAllIdling = useAppStore((s) => s.stopAllIdling)
  const openSam = useAppStore((s) => s.openSam)
  const toggleFavorite = useAppStore((s) => s.toggleFavorite)
  const pinGameToDiscord = useAppStore((s) => s.pinGameToDiscord)
  const setActiveRoute = useAppStore((s) => s.setActiveRoute)

  const [quickQuery, setQuickQuery] = useState('')
  const deferredQuickQuery = useDeferredValue(quickQuery)
  const [visibleCount, setVisibleCount] = useState(PAGE_SIZE)
  const sentinelRef = useRef<HTMLDivElement | null>(null)

  const idling = bootstrap?.idling
  const activeAppIds = idling?.activeAppIds ?? []
  const currentBatchIds = idling?.currentBatchAppIds ?? activeAppIds
  const batchIndex = idling?.batchIndex ?? 1
  const batchCount = idling?.batchCount ?? 1
  const nextRotationAtMs = idling?.nextRotationAtUnixMs
  const startedAtMap = idling?.startedAtUnixMs ?? {}
  const favorites = bootstrap?.favorites ?? []
  const cardStyle = bootstrap?.preferences.cardStyle ?? 'cover'
  const discordPinnedAppId =
    bootstrap?.preferences.discordRpcEnabled &&
    bootstrap?.preferences.discordRpcMode === 'custom'
      ? bootstrap?.preferences.discordRpcCustomAppId ?? null
      : null

  const activeSet = useMemo(() => new Set(activeAppIds), [activeAppIds])
  const currentBatchSet = useMemo(() => new Set(currentBatchIds), [currentBatchIds])
  const favoriteSet = useMemo(() => new Set(favorites), [favorites])

  const handleToggleIdle = useCallback(
    (id: number, name: string) => {
      void toggleIdle(id, name)
    },
    [toggleIdle]
  )

  const handleToggleFavorite = useCallback(
    (id: number) => {
      void toggleFavorite(id)
    },
    [toggleFavorite]
  )

  const handlePinDiscord = useCallback(
    (id: number, name: string) => {
      void pinGameToDiscord(id, name)
    },
    [pinGameToDiscord]
  )

  const gameById = useMemo(() => {
    const map = new Map<number, GameItem>()
    for (const g of games) map.set(g.appId, g)
    return map
  }, [games])

  const activeGames: GameItem[] = useMemo(() => {
    const list = activeAppIds.map(
      (appId) =>
        gameById.get(appId) ?? {
          appId,
          name: `Steam App #${appId}`,
          playtimeMinutes: 0,
          lastPlayedUnix: 0,
          achievementsUnlocked: null,
          achievementsTotal: null,
        }
    )
    // Show currently broadcasting CM batch games at the very top when rotating > 32 games!
    if (batchCount > 1) {
      list.sort(
        (a, b) =>
          Number(currentBatchSet.has(b.appId)) - Number(currentBatchSet.has(a.appId))
      )
    }
    return list
  }, [activeAppIds, gameById, batchCount, currentBatchSet])

  useEffect(() => {
    if (activeGames.length === 0) {
      setVisibleCount(PAGE_SIZE)
    }
  }, [activeGames.length])

  const visibleActiveGames = useMemo(
    () => activeGames.slice(0, visibleCount),
    [activeGames, visibleCount]
  )
  const hasMore = visibleCount < activeGames.length

  useEffect(() => {
    if (!hasMore || typeof IntersectionObserver === 'undefined') return
    const el = sentinelRef.current
    if (!el) return
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries[0]?.isIntersecting) {
          setVisibleCount((prev) => Math.min(activeGames.length, prev + PAGE_SIZE))
        }
      },
      { rootMargin: '320px' }
    )
    observer.observe(el)
    return () => observer.disconnect()
  }, [hasMore, activeGames.length])

  const quickAddResults = useMemo(() => {
    if (!deferredQuickQuery.trim()) return []
    return searchGames(
      games.filter((g) => !activeSet.has(g.appId)),
      deferredQuickQuery
    ).slice(0, 8)
  }, [games, activeSet, deferredQuickQuery])

  const earliestStartMs = useMemo(() => {
    const values = activeAppIds
      .map((id) => startedAtMap[id])
      .filter((v): v is number => typeof v === 'number' && v > 0)
    return values.length > 0 ? Math.min(...values) : undefined
  }, [activeAppIds, startedAtMap])

  return (
    <div className='mx-auto flex w-full max-w-[1600px] flex-col gap-5 px-5 pt-5 pb-12'>
      {/* Top Live Telemetry Banner */}
      <section className='surface-glass flex flex-col gap-4 rounded-3xl border border-[var(--border-default)] p-5 sm:p-6'>
        <div className='flex flex-wrap items-center justify-between gap-4'>
          <div className='flex items-center gap-4'>
            <div
              className={[
                'flex size-12 shrink-0 items-center justify-center rounded-2xl border',
                activeGames.length > 0
                  ? 'border-emerald-400/45 bg-emerald-500/16 text-emerald-300 shadow-[0_0_22px_rgba(16,185,129,0.28)]'
                  : 'border-[var(--border-default)] bg-[var(--bg-control)] text-[var(--fg-muted)]',
              ].join(' ')}
            >
              <TbPlayerPlayFilled size={22} />
            </div>
            <div>
              <div className='flex flex-wrap items-center gap-2'>
                <h1 className='text-xl font-bold tracking-tight text-[var(--fg-primary)]'>
                  {dict.nav.idling}
                </h1>
                <span
                  className={[
                    'rounded-full px-2.5 py-0.5 font-mono text-xs font-bold tabular-nums',
                    activeGames.length > 0
                      ? 'border border-emerald-400/35 bg-emerald-500/20 text-emerald-300'
                      : 'border border-[var(--border-default)] bg-[var(--bg-control)] text-[var(--fg-muted)]',
                  ].join(' ')}
                >
                  {activeGames.length}
                </span>
                {activeGames.length > 0 && earliestStartMs && (
                  <span className='rounded-full border border-[var(--border-default)] bg-[var(--bg-surface)] px-2.5 py-0.5 font-mono text-xs text-[var(--fg-primary)] tabular-nums'>
                    ⏱ <LiveIdleDuration startedAtMs={earliestStartMs} />
                  </span>
                )}
              </div>
              <p className='mt-1 text-xs text-[var(--fg-muted)] sm:text-sm'>
                {activeGames.length > 0
                  ? dict.nav.activeIdlingCount.replace('{{count}}', String(activeGames.length))
                  : dict.games.emptyIdlingDesc}
              </p>
            </div>
          </div>

          <div className='flex flex-wrap items-center gap-2.5'>
            {/* Quick Add Search Input (Unlimited!) */}
            <div className='relative w-60 sm:w-68'>
              <TbSearch
                className='pointer-events-none absolute top-1/2 left-3.5 -translate-y-1/2 text-[var(--fg-muted)]'
                size={15}
              />
              <input
                className='h-9.5 w-full rounded-full border border-[var(--border-default)] bg-[var(--bg-control)] pr-8 pl-9 text-xs text-[var(--fg-primary)] placeholder:text-[var(--fg-muted)] outline-none transition focus:border-[var(--accent)] focus:ring-2 focus:ring-[var(--accent)]/30'
                placeholder={dict.games.searchPlaceholder}
                type='text'
                value={quickQuery}
                onChange={(e) => setQuickQuery(e.target.value)}
              />
              {quickQuery && (
                <button
                  aria-label={dict.common.clear}
                  className='absolute top-1/2 right-2.5 flex size-5 -translate-y-1/2 cursor-pointer items-center justify-center rounded-full text-[var(--fg-muted)] hover:text-[var(--fg-primary)]'
                  type='button'
                  onClick={() => setQuickQuery('')}
                >
                  <TbX size={13} />
                </button>
              )}

              {quickAddResults.length > 0 && (
                <div className='surface-glass absolute top-11 right-0 left-0 z-30 flex max-h-72 flex-col gap-1 overflow-y-auto rounded-2xl border border-[var(--border-default)] p-1.5 shadow-[0_24px_48px_rgba(0,0,0,0.75)]'>
                  {quickAddResults.map((cand) => (
                    <button
                      key={cand.appId}
                      className='flex cursor-pointer items-center justify-between gap-2 rounded-xl px-2.5 py-2 text-left text-xs transition hover:bg-[var(--bg-control)]'
                      type='button'
                      onClick={() => {
                        setQuickQuery('')
                        void startIdling(cand.appId)
                      }}
                    >
                      <span className='truncate font-semibold text-[var(--fg-primary)]'>
                        {cand.name}
                      </span>
                      <span className='inline-flex shrink-0 items-center gap-1 rounded-full bg-emerald-500/20 px-2 py-0.5 font-mono text-[10px] font-bold text-emerald-300'>
                        <TbPlus size={11} />
                        {cand.appId}
                      </span>
                    </button>
                  ))}
                </div>
              )}
            </div>

            {games.length > 0 && activeGames.length < games.length && (
              <Button
                leftIcon={<TbPlayerPlayFilled size={14} />}
                variant='accent'
                onClick={() => void idleAllGames()}
              >
                {dict.games.idleAll.replace('{{count}}', String(games.length))}
              </Button>
            )}

            {activeGames.length > 0 && (
              <Button
                leftIcon={<TbPlayerStopFilled size={14} />}
                variant='danger-soft'
                onClick={() => void stopAllIdling()}
              >
                {dict.nav.stopAllIdling}
              </Button>
            )}
          </div>
        </div>

        {/* Smart Batch Rotation Status Strip (Appears automatically when idling > 32 games!) */}
        {batchCount > 1 && (
          <div className='flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-sky-400/35 bg-sky-500/10 px-4 py-2.5'>
            <div className='flex flex-wrap items-center gap-2 text-xs text-sky-200'>
              <span className='size-2 animate-pulse rounded-full bg-sky-400' />
              <span className='font-bold'>
                {dict.games.batchInfo
                  .replace('{{index}}', String(batchIndex))
                  .replace('{{total}}', String(batchCount))
                  .replace('{{batch}}', String(currentBatchIds.length))
                  .replace('{{all}}', String(activeGames.length))}
              </span>
              {nextRotationAtMs && (
                <BatchRotationCountdown
                  labelTemplate={dict.games.nextBatchIn}
                  targetMs={nextRotationAtMs}
                />
              )}
            </div>

            <Button
              leftIcon={<TbRefresh size={14} />}
              size='sm'
              variant='secondary'
              onClick={() => void rotateIdlingBatch()}
            >
              {dict.games.rotateNow}
            </Button>
          </div>
        )}
      </section>

      {/* Active Idling Cards or Empty State */}
      {activeGames.length === 0 ? (
        <div className='surface-glass flex flex-col items-center justify-center rounded-3xl border border-[var(--border-default)] px-6 py-16 text-center'>
          <div className='flex size-14 items-center justify-center rounded-2xl border border-[var(--border-default)] bg-[var(--bg-control)] text-emerald-400'>
            <TbDeviceGamepad2 size={28} />
          </div>
          <h2 className='mt-4 text-base font-bold text-[var(--fg-primary)]'>
            {dict.games.emptyIdlingTitle}
          </h2>
          <p className='mt-1.5 max-w-md text-xs leading-relaxed text-[var(--fg-muted)] sm:text-sm'>
            {dict.games.emptyIdlingDesc}
          </p>
          <div className='mt-5 flex flex-wrap items-center justify-center gap-2.5'>
            {games.length > 0 && (
              <Button
                leftIcon={<TbPlayerPlayFilled size={15} />}
                variant='accent'
                onClick={() => void idleAllGames()}
              >
                {dict.games.idleAll.replace('{{count}}', String(games.length))}
              </Button>
            )}
            <Button
              leftIcon={<TbDeviceGamepad2 size={16} />}
              variant='secondary'
              onClick={() => setActiveRoute('games')}
            >
              {dict.nav.games}
            </Button>
          </div>
        </div>
      ) : (
        <>
          <div
            className={
              cardStyle === 'cover'
                ? 'grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 2xl:grid-cols-7'
                : 'grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 2xl:grid-cols-5'
            }
          >
            {visibleActiveGames.map((game) => (
              <GamePosterCard
                key={game.appId}
                cardStyle={cardStyle}
                game={game}
                idleStartedAtMs={startedAtMap[game.appId]}
                isFavorite={favoriteSet.has(game.appId)}
                isIdling={activeSet.has(game.appId)}
                isInCurrentBatch={currentBatchSet.has(game.appId)}
                isPinnedOnDiscord={discordPinnedAppId === game.appId}
                onOpenSam={openSam}
                onPinDiscord={handlePinDiscord}
                onToggleFavorite={handleToggleFavorite}
                onToggleIdle={handleToggleIdle}
              />
            ))}
          </div>

          {hasMore && (
            <div ref={sentinelRef} className='mt-4 flex justify-center py-2'>
              <Button
                variant='secondary'
                onClick={() => setVisibleCount((prev) => prev + PAGE_SIZE)}
              >
                {dict.common.showMore.replace(
                  '{{count}}',
                  String(activeGames.length - visibleCount)
                )}
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  )
}

export default IdlingView
