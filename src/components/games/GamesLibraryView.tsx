'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Steam Games Library & Favorites View with Multi-Tier Hero Art, 1-Click Idle All & Accent-Insensitive Search

import React, { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from 'react'
import {
  TbAward,
  TbClock,
  TbDeviceGamepad2,
  TbGift,
  TbHeart,
  TbLayoutGrid,
  TbLayoutRows,
  TbPlayerPlayFilled,
  TbPlayerStopFilled,
  TbRefresh,
  TbSearch,
  TbSettings,
  TbX,
} from 'react-icons/tb'
import { Button, GameArtwork, SelectDropdown, Tooltip } from '@/components/ui'
import { useI18n } from '@/i18n'
import { searchGames } from '@/lib/search'
import { useAppStore } from '@/stores/appStore'
import type { GameItem } from '@/types/api'
import { GamePosterCard, LiveIdleDuration } from './GamePosterCard'

type FilterMode = 'all' | 'hasAchievements' | 'idling' | 'hasCards'
type SortMode = 'playtime' | 'recent' | 'name' | 'achievements' | 'cards'

export interface GamesLibraryViewProps {
  mode?: 'all' | 'favorites'
}

const PAGE_BATCH_SIZE = 84
const VI_COLLATOR = new Intl.Collator('vi', { numeric: true, sensitivity: 'base' })

export function GamesLibraryView({ mode = 'all' }: GamesLibraryViewProps) {
  const { dict } = useI18n()
  const bootstrap = useAppStore((s) => s.bootstrap)
  const games = useAppStore((s) => s.games)
  const isLoadingGames = useAppStore((s) => s.isLoadingGames)
  const loadGames = useAppStore((s) => s.loadGames)
  const toggleIdle = useAppStore((s) => s.toggleIdle)
  const idleAllGames = useAppStore((s) => s.idleAllGames)
  const stopAllIdling = useAppStore((s) => s.stopAllIdling)
  const openSam = useAppStore((s) => s.openSam)
  const toggleFavorite = useAppStore((s) => s.toggleFavorite)
  const pinGameToDiscord = useAppStore((s) => s.pinGameToDiscord)
  const setActiveRoute = useAppStore((s) => s.setActiveRoute)
  const savePreferences = useAppStore((s) => s.savePreferences)
  const openSettings = useAppStore((s) => s.openSettings)

  const [query, setQuery] = useState('')
  const deferredQuery = useDeferredValue(query)
  const [filter, setFilter] = useState<FilterMode>('all')
  const [sortBy, setSortBy] = useState<SortMode>('playtime')
  const [heroIdx, setHeroIdx] = useState(0)
  const [visibleLimit, setVisibleLimit] = useState(PAGE_BATCH_SIZE)
  const sentinelRef = useRef<HTMLDivElement | null>(null)

  const activeAppIds = bootstrap?.idling.activeAppIds ?? []
  const currentBatchIds = bootstrap?.idling.currentBatchAppIds ?? activeAppIds
  const startedAtMap = bootstrap?.idling.startedAtUnixMs ?? {}
  const favorites = bootstrap?.favorites ?? []
  const cardStyle = bootstrap?.preferences.cardStyle ?? 'cover'
  const freeGiveawayCount = bootstrap?.freeGiveawayCount ?? 0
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

  useEffect(() => {
    setVisibleLimit(PAGE_BATCH_SIZE)
  }, [deferredQuery, filter, sortBy, mode])

  const baseGames = useMemo(() => {
    if (mode === 'favorites') {
      return games.filter((g) => favoriteSet.has(g.appId))
    }
    return games
  }, [games, mode, favoriteSet])

  const featuredCandidates = useMemo(() => {
    if (mode !== 'all' || baseGames.length === 0) return []
    const ranked = [...baseGames].sort((a, b) => {
      const aIdle = activeSet.has(a.appId) ? 1 : 0
      const bIdle = activeSet.has(b.appId) ? 1 : 0
      if (aIdle !== bIdle) return bIdle - aIdle
      if (b.lastPlayedUnix !== a.lastPlayedUnix) return b.lastPlayedUnix - a.lastPlayedUnix
      return b.playtimeMinutes - a.playtimeMinutes
    })
    return ranked.slice(0, 5)
  }, [baseGames, mode, activeSet])

  useEffect(() => {
    if (featuredCandidates.length <= 1) return
    const id = window.setInterval(() => {
      setHeroIdx((prev) => (prev + 1) % featuredCandidates.length)
    }, 7500)
    return () => window.clearInterval(id)
  }, [featuredCandidates.length])

  const featuredGame: GameItem | undefined =
    featuredCandidates[heroIdx % Math.max(1, featuredCandidates.length)]

  const filteredAndSorted = useMemo(() => {
    let list = baseGames

    if (filter === 'hasAchievements') {
      list = list.filter((g) => (g.achievementsTotal ?? 0) > 0)
    } else if (filter === 'idling') {
      list = list.filter((g) => activeSet.has(g.appId))
    } else if (filter === 'hasCards') {
      list = list.filter((g) => (g.cardDropsRemaining ?? 0) > 0)
    }

    if (deferredQuery.trim()) {
      return searchGames(list, deferredQuery)
    }

    const sorted = [...list]
    sorted.sort((a, b) => {
      if (sortBy === 'playtime') {
        return b.playtimeMinutes - a.playtimeMinutes || VI_COLLATOR.compare(a.name, b.name)
      }
      if (sortBy === 'recent') {
        return b.lastPlayedUnix - a.lastPlayedUnix || b.playtimeMinutes - a.playtimeMinutes
      }
      if (sortBy === 'name') {
        return VI_COLLATOR.compare(a.name, b.name)
      }
      if (sortBy === 'achievements') {
        const ratioA = a.achievementsTotal
          ? (a.achievementsUnlocked ?? 0) / a.achievementsTotal
          : -1
        const ratioB = b.achievementsTotal
          ? (b.achievementsUnlocked ?? 0) / b.achievementsTotal
          : -1
        return ratioB - ratioA || (b.achievementsTotal ?? 0) - (a.achievementsTotal ?? 0)
      }
      if (sortBy === 'cards') {
        return (b.cardDropsRemaining ?? 0) - (a.cardDropsRemaining ?? 0)
      }
      return 0
    })

    return sorted
  }, [baseGames, filter, deferredQuery, sortBy, activeSet])

  const hasMoreGames = visibleLimit < filteredAndSorted.length

  useEffect(() => {
    if (!hasMoreGames || typeof IntersectionObserver === 'undefined') return
    const el = sentinelRef.current
    if (!el) return
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries[0]?.isIntersecting) {
          setVisibleLimit((prev) => Math.min(filteredAndSorted.length, prev + PAGE_BATCH_SIZE))
        }
      },
      { rootMargin: '320px' }
    )
    observer.observe(el)
    return () => observer.disconnect()
  }, [hasMoreGames, filteredAndSorted.length])

  const visibleGames = useMemo(
    () => filteredAndSorted.slice(0, visibleLimit),
    [filteredAndSorted, visibleLimit]
  )

  const allFilteredAreIdling =
    filteredAndSorted.length > 0 &&
    filteredAndSorted.every((g) => activeSet.has(g.appId))

  const sortOptions = useMemo(
    () => [
      { value: 'playtime' as const, label: dict.games.sortOptions.playtime },
      { value: 'recent' as const, label: dict.games.sortOptions.recent },
      { value: 'name' as const, label: dict.games.sortOptions.name },
      { value: 'achievements' as const, label: dict.games.sortOptions.achievements },
      { value: 'cards' as const, label: dict.games.sortOptions.cards },
    ],
    [dict.games.sortOptions]
  )

  const filterPills: { id: FilterMode; label: string }[] = [
    { id: 'all', label: dict.games.filters.all },
    { id: 'hasAchievements', label: dict.games.filters.hasAchievements },
    { id: 'idling', label: dict.games.filters.idling },
    { id: 'hasCards', label: dict.games.filters.hasCards },
  ]

  return (
    <div className='mx-auto flex w-full max-w-[1600px] flex-col gap-5 px-5 pt-5 pb-12'>
      {/* Live 100%-OFF Steam Giveaway Event Alert Banner */}
      {mode === 'all' && freeGiveawayCount > 0 && (
        <div className='flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-emerald-400/45 bg-emerald-500/12 px-4 py-2.5 shadow-[0_10px_28px_-10px_rgba(16,185,129,0.35)]'>
          <div className='flex items-center gap-2.5 text-xs font-bold text-emerald-200 sm:text-sm'>
            <span className='flex size-7 shrink-0 items-center justify-center rounded-full bg-emerald-400 text-slate-950'>
              <TbGift size={16} />
            </span>
            <span>
              {dict.games.freeBannerText.replace('{{count}}', String(freeGiveawayCount))}
            </span>
          </div>
          <Button
            leftIcon={<TbGift size={14} />}
            size='sm'
            variant='accent'
            onClick={() => setActiveRoute('free-games')}
          >
            {dict.games.freeBannerAction}
          </Button>
        </div>
      )}

      {/* Featured Game Hero Banner */}
      {mode === 'all' && !deferredQuery.trim() && featuredGame && (
        <section className='relative overflow-hidden rounded-3xl border border-[var(--border-default)] bg-[var(--bg-surface)] shadow-[0_24px_60px_-20px_rgba(0,0,0,0.85)]'>
          <div className='relative h-56 w-full sm:h-64'>
            <div className='absolute inset-0'>
              <GameArtwork
                appId={featuredGame.appId}
                coverUrl={featuredGame.coverUrl}
                headerUrl={featuredGame.headerUrl}
                heroUrl={featuredGame.heroUrl}
                imgClassName='transition-all duration-700'
                kind='hero'
                lazy={false}
                name={featuredGame.name}
              />
            </div>
            <div
              aria-hidden
              className='absolute inset-0 bg-gradient-to-r from-[#090b10]/95 via-[#090b10]/65 to-transparent'
            />
            <div
              aria-hidden
              className='absolute inset-0 bg-gradient-to-t from-[#090b10]/95 via-transparent to-black/20'
            />

            <div className='absolute inset-0 flex flex-col justify-end p-6 sm:p-7'>
              <div className='flex flex-wrap items-center gap-2'>
                {activeSet.has(featuredGame.appId) ? (
                  <span className='inline-flex items-center gap-1.5 rounded-full bg-emerald-400 px-3 py-1 font-mono text-xs font-bold text-slate-950 tabular-nums shadow-[0_0_16px_rgba(52,211,153,0.55)]'>
                    <span className='size-1.5 animate-pulse rounded-full bg-slate-950' />
                    {dict.games.idlingBadge} •{' '}
                    <LiveIdleDuration startedAtMs={startedAtMap[featuredGame.appId]} />
                  </span>
                ) : (
                  <span className='inline-flex items-center gap-1.5 rounded-full border border-white/15 bg-black/55 px-3 py-1 font-mono text-xs text-slate-200 backdrop-blur-md'>
                    <TbClock className='text-[var(--accent)]' size={13} />
                    {featuredGame.playtimeMinutes >= 60
                      ? dict.games.playtimeHours.replace(
                          '{{hours}}',
                          (featuredGame.playtimeMinutes / 60).toFixed(1)
                        )
                      : featuredGame.playtimeMinutes > 0
                        ? dict.games.playtimeMinutes.replace(
                            '{{minutes}}',
                            String(featuredGame.playtimeMinutes)
                          )
                        : dict.games.neverPlayed}
                  </span>
                )}

                <span className='rounded-full border border-white/12 bg-black/45 px-2.5 py-1 font-mono text-xs text-slate-300 backdrop-blur-md'>
                  AppID {featuredGame.appId}
                </span>

                {(featuredGame.achievementsTotal ?? 0) > 0 && (
                  <span className='inline-flex items-center gap-1 rounded-full border border-amber-400/35 bg-amber-400/15 px-2.5 py-1 font-mono text-xs font-semibold text-amber-200 backdrop-blur-md'>
                    <TbAward size={13} />
                    {featuredGame.achievementsUnlocked ?? 0} / {featuredGame.achievementsTotal}
                  </span>
                )}
              </div>

              <h1
                className='mt-2.5 max-w-2xl truncate text-2xl font-extrabold tracking-tight text-white drop-shadow sm:text-3xl'
                style={{ fontFamily: 'var(--font-display)' }}
              >
                {featuredGame.name}
              </h1>

              <div className='mt-4 flex flex-wrap items-center justify-between gap-3'>
                <div className='flex flex-wrap items-center gap-2.5'>
                  <Button
                    leftIcon={
                      activeSet.has(featuredGame.appId) ? (
                        <TbPlayerStopFilled size={15} />
                      ) : (
                        <TbPlayerPlayFilled size={15} />
                      )
                    }
                    variant={activeSet.has(featuredGame.appId) ? 'accent' : 'primary'}
                    onClick={() => void toggleIdle(featuredGame.appId, featuredGame.name)}
                  >
                    {activeSet.has(featuredGame.appId)
                      ? dict.games.idleStop
                      : dict.games.idleStart}
                  </Button>

                  <Button
                    leftIcon={<TbAward className='text-amber-300' size={16} />}
                    variant='secondary'
                    onClick={() =>
                      openSam({ appId: featuredGame.appId, name: featuredGame.name })
                    }
                  >
                    {dict.games.openSam} (SAM)
                  </Button>
                </div>

                {featuredCandidates.length > 1 && (
                  <div className='flex items-center gap-1.5'>
                    {featuredCandidates.map((cand, idx) => {
                      const active = idx === heroIdx % featuredCandidates.length
                      return (
                        <button
                          key={cand.appId}
                          aria-label={cand.name}
                          className={`h-1.5 cursor-pointer rounded-full transition-all ${
                            active ? 'w-6 bg-white' : 'w-1.5 bg-white/35 hover:bg-white/60'
                          }`}
                          type='button'
                          onClick={() => setHeroIdx(idx)}
                        />
                      )
                    })}
                  </div>
                )}
              </div>
            </div>
          </div>
        </section>
      )}

      {/* Favorites Header Banner */}
      {mode === 'favorites' && (
        <div className='flex items-center justify-between gap-4'>
          <div className='flex items-center gap-3'>
            <div className='flex size-11 items-center justify-center rounded-2xl border border-rose-400/30 bg-rose-500/12 text-rose-300'>
              <TbHeart size={22} />
            </div>
            <div>
              <h1 className='text-xl font-bold tracking-tight text-[var(--fg-primary)]'>
                {dict.nav.favorites}
              </h1>
              <p className='text-xs text-[var(--fg-muted)]'>
                {dict.games.totalCount.replace('{{count}}', String(baseGames.length))}
              </p>
            </div>
          </div>
        </div>
      )}

      {/* Sticky Frosted Control Toolbar */}
      <div className='toolbar-frosted sticky top-3 z-20 flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-[var(--border-default)] px-3.5 py-2.5 shadow-[0_12px_32px_rgba(0,0,0,0.45)]'>
        {/* Search Input */}
        <div className='relative min-w-[210px] flex-1 max-w-md'>
          <TbSearch
            className='pointer-events-none absolute top-1/2 left-3.5 -translate-y-1/2 text-[var(--fg-muted)]'
            size={16}
          />
          <input
            className='h-9.5 w-full rounded-full border border-[var(--border-default)] bg-[var(--bg-control)] pr-9 pl-9.5 text-xs text-[var(--fg-primary)] placeholder:text-[var(--fg-muted)] outline-none transition focus:border-[var(--accent)] focus:ring-2 focus:ring-[var(--accent)]/30 sm:text-sm'
            placeholder={dict.games.searchPlaceholder}
            type='text'
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          {query && (
            <button
              aria-label={dict.common.clear}
              className='absolute top-1/2 right-2.5 flex size-6 -translate-y-1/2 cursor-pointer items-center justify-center rounded-full text-[var(--fg-muted)] hover:bg-[var(--bg-surface)] hover:text-[var(--fg-primary)]'
              type='button'
              onClick={() => setQuery('')}
            >
              <TbX size={14} />
            </button>
          )}
        </div>

        {/* Filter Pills */}
        <div className='flex flex-wrap items-center gap-1.5'>
          {filterPills.map((pill) => {
            const active = filter === pill.id
            return (
              <button
                key={pill.id}
                className={[
                  'h-8 cursor-pointer rounded-full px-3 text-xs font-semibold transition-all',
                  active
                    ? 'bg-[var(--accent)] text-[var(--accent-fg)] shadow-[0_2px_12px_color-mix(in_oklab,var(--accent)_35%,transparent)]'
                    : 'border border-[var(--border-default)] bg-[var(--bg-control)]/70 text-[var(--fg-muted)] hover:bg-[var(--bg-control-hover)] hover:text-[var(--fg-primary)]',
                ].join(' ')}
                type='button'
                onClick={() => setFilter(pill.id)}
              >
                {pill.label}
              </button>
            )
          })}
        </div>

        {/* Right: 1-Click Idle All / Stop All + Sort Dropdown + Card Style Switch + Count */}
        <div className='flex flex-wrap items-center gap-2'>
          {filteredAndSorted.length > 0 && (
            allFilteredAreIdling ? (
              <Button
                leftIcon={<TbPlayerStopFilled size={13} />}
                size='sm'
                variant='danger-soft'
                onClick={() => void stopAllIdling()}
              >
                {dict.nav.stopAllIdling}
              </Button>
            ) : (
              <Button
                leftIcon={<TbPlayerPlayFilled size={13} />}
                size='sm'
                variant='accent'
                onClick={() =>
                  void idleAllGames(filteredAndSorted.map((g) => g.appId))
                }
              >
                {dict.games.idleAll.replace('{{count}}', String(filteredAndSorted.length))}
              </Button>
            )
          )}

          <SelectDropdown
            className='w-44'
            options={sortOptions}
            size='sm'
            value={sortBy}
            onChange={setSortBy}
          />

          <div className='hidden items-center rounded-full border border-[var(--border-default)] bg-[var(--bg-control)] p-0.5 sm:flex'>
            <Tooltip content={dict.settings.general.cardStyleCover}>
              <button
                aria-label={dict.settings.general.cardStyleCover}
                className={`flex size-7 cursor-pointer items-center justify-center rounded-full transition ${
                  cardStyle === 'cover'
                    ? 'bg-[var(--accent)] text-[var(--accent-fg)]'
                    : 'text-[var(--fg-muted)] hover:text-[var(--fg-primary)]'
                }`}
                type='button'
                onClick={() => void savePreferences({ cardStyle: 'cover' })}
              >
                <TbLayoutGrid size={14} />
              </button>
            </Tooltip>
            <Tooltip content={dict.settings.general.cardStyleBanner}>
              <button
                aria-label={dict.settings.general.cardStyleBanner}
                className={`flex size-7 cursor-pointer items-center justify-center rounded-full transition ${
                  cardStyle === 'banner'
                    ? 'bg-[var(--accent)] text-[var(--accent-fg)]'
                    : 'text-[var(--fg-muted)] hover:text-[var(--fg-primary)]'
                }`}
                type='button'
                onClick={() => void savePreferences({ cardStyle: 'banner' })}
              >
                <TbLayoutRows size={14} />
              </button>
            </Tooltip>
          </div>

          <span className='rounded-full border border-[var(--border-default)] bg-[var(--bg-surface)] px-3 py-1 font-mono text-xs font-semibold text-[var(--fg-muted)] tabular-nums'>
            {dict.games.totalCount.replace('{{count}}', String(filteredAndSorted.length))}
          </span>
        </div>
      </div>

      {/* Loading Skeleton */}
      {isLoadingGames && games.length === 0 ? (
        <div
          className={
            cardStyle === 'cover'
              ? 'grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 2xl:grid-cols-7'
              : 'grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 2xl:grid-cols-5'
          }
        >
          {Array.from({ length: 14 }).map((_, idx) => (
            <div
              key={idx}
              className={[
                'animate-pulse rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]',
                cardStyle === 'cover' ? 'aspect-[2/3]' : 'aspect-[460/215]',
              ].join(' ')}
            />
          ))}
        </div>
      ) : filteredAndSorted.length === 0 ? (
        <div className='surface-glass flex flex-col items-center justify-center rounded-3xl border border-[var(--border-default)] px-6 py-16 text-center'>
          <div className='flex size-14 items-center justify-center rounded-2xl border border-[var(--border-default)] bg-[var(--bg-control)] text-[var(--accent)]'>
            {mode === 'favorites' ? <TbHeart size={28} /> : <TbDeviceGamepad2 size={28} />}
          </div>
          <h2 className='mt-4 text-base font-bold text-[var(--fg-primary)]'>
            {query || filter !== 'all'
              ? dict.games.emptySearchTitle
              : mode === 'favorites'
                ? dict.games.emptyFavoritesTitle
                : dict.games.emptyLibraryTitle}
          </h2>
          <p className='mt-1.5 max-w-md text-xs leading-relaxed text-[var(--fg-muted)] sm:text-sm'>
            {query || filter !== 'all'
              ? dict.games.emptySearchDesc
              : mode === 'favorites'
                ? dict.games.emptyFavoritesDesc
                : dict.games.emptyLibraryDesc}
          </p>
          <div className='mt-5 flex flex-wrap items-center justify-center gap-2.5'>
            {(query || filter !== 'all') && (
              <Button
                size='sm'
                variant='secondary'
                onClick={() => {
                  setQuery('')
                  setFilter('all')
                }}
              >
                {dict.common.reset}
              </Button>
            )}
            {mode === 'all' && games.length === 0 && (
              <>
                <Button
                  leftIcon={<TbRefresh size={15} />}
                  loading={isLoadingGames}
                  size='sm'
                  variant='primary'
                  onClick={() => void loadGames(true)}
                >
                  {dict.games.refreshLibrary}
                </Button>
                <Button
                  leftIcon={<TbSettings size={15} />}
                  size='sm'
                  variant='secondary'
                  onClick={() => openSettings('steamApi')}
                >
                  {dict.settings.tabs.steamApi}
                </Button>
              </>
            )}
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
            {visibleGames.map((game) => (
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

          {hasMoreGames && (
            <div ref={sentinelRef} className='mt-4 flex justify-center py-2'>
              <Button
                variant='secondary'
                onClick={() => setVisibleLimit((prev) => prev + PAGE_BATCH_SIZE)}
              >
                {dict.common.showMore.replace(
                  '{{count}}',
                  String(filteredAndSorted.length - visibleLimit)
                )}
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  )
}

export default GamesLibraryView
