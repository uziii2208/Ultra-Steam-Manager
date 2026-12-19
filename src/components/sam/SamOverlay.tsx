'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Flagship SAM (Steam Achievement & Statistics Manager) Overlay with 5-Tier Loot Rarity Auras

import React, {
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react'
import {
  TbAward,
  TbChartBar,
  TbCheck,
  TbExternalLink,
  TbLock,
  TbLockOpen,
  TbRefresh,
  TbRotateClockwise,
  TbSearch,
  TbShieldLock,
  TbSparkles,
  TbX,
} from 'react-icons/tb'
import {
  Button,
  GameArtwork,
  Modal,
  NumberStepper,
  ProgressRing,
  SelectDropdown,
  Tooltip,
} from '@/components/ui'
import { useI18n } from '@/i18n'
import { apiClient } from '@/lib/apiClient'
import { formatGlobalPercent, getRarityStyle } from '@/lib/rarity'
import { searchAchievements } from '@/lib/search'
import { useAppStore } from '@/stores/appStore'
import type { AchievementItem, GameSamData } from '@/types/api'

type SamTab = 'achievements' | 'stats'
type AchFilter = 'all' | 'unlocked' | 'locked' | 'hidden'
type AchSort = 'default' | 'rarityAsc' | 'rarityDesc' | 'unlockedFirst' | 'lockedFirst' | 'name'

const PAGE_SIZE = 80
const VI_COLLATOR = new Intl.Collator('vi', { numeric: true, sensitivity: 'base' })
const DATE_FORMATTER_VI = new Intl.DateTimeFormat('vi-VN')
const DATE_FORMATTER_EN = new Intl.DateTimeFormat('en-US')

export function SamOverlay() {
  const { dict, lang } = useI18n()
  const samGame = useAppStore((s) => s.samGame)
  const games = useAppStore((s) => s.games)
  const closeSam = useAppStore((s) => s.closeSam)
  const loadGames = useAppStore((s) => s.loadGames)
  const pushToast = useAppStore((s) => s.pushToast)

  const [samData, setSamData] = useState<GameSamData | null>(null)
  const [loading, setLoading] = useState(false)
  const [committing, setCommitting] = useState(false)
  const [errorMsg, setErrorMsg] = useState<string | null>(null)

  const [activeTab, setActiveTab] = useState<SamTab>('achievements')
  const [query, setQuery] = useState('')
  const deferredQuery = useDeferredValue(query)
  const [filter, setFilter] = useState<AchFilter>('all')
  const [sortBy, setSortBy] = useState<AchSort>('default')
  const [visibleAchCount, setVisibleAchCount] = useState(PAGE_SIZE)
  const [visibleStatsCount, setVisibleStatsCount] = useState(PAGE_SIZE)

  const achScrollRef = useRef<HTMLDivElement | null>(null)
  const achSentinelRef = useRef<HTMLDivElement | null>(null)
  const statsScrollRef = useRef<HTMLDivElement | null>(null)
  const statsSentinelRef = useRef<HTMLDivElement | null>(null)

  // Staged modifications (only items differing from server state)
  const [stagedAchievements, setStagedAchievements] = useState<Record<string, boolean>>({})
  const [stagedStats, setStagedStats] = useState<Record<string, number>>({})
  const [confirmAction, setConfirmAction] = useState<'unlockAll' | 'lockAll' | null>(null)

  const fetchSamData = useCallback(
    async (appId: number) => {
      setLoading(true)
      setErrorMsg(null)
      try {
        const data = await apiClient.getGameSamData(appId)
        setSamData(data)
        setStagedAchievements({})
        setStagedStats({})
      } catch (err) {
        const message = err instanceof Error ? err.message : dict.sam.toasts.loadError
        setErrorMsg(message)
        pushToast({ type: 'error', message })
      } finally {
        setLoading(false)
      }
    },
    [dict.sam.toasts.loadError, pushToast]
  )

  useEffect(() => {
    if (!samGame) {
      setSamData(null)
      setStagedAchievements({})
      setStagedStats({})
      setQuery('')
      setFilter('all')
      setActiveTab('achievements')
      return
    }
    void fetchSamData(samGame.appId)
  }, [samGame, fetchSamData])

  const achievements = samData?.achievements ?? []
  const stats = samData?.stats ?? []

  const getEffectiveAchieved = useCallback(
    (item: AchievementItem): boolean =>
      Object.prototype.hasOwnProperty.call(stagedAchievements, item.id)
        ? stagedAchievements[item.id]
        : item.achieved,
    [stagedAchievements]
  )

  const toggleStageAchievement = (item: AchievementItem) => {
    if (item.protectedByServer) return
    const currentEffective = getEffectiveAchieved(item)
    const nextVal = !currentEffective
    setStagedAchievements((prev) => {
      const copy = { ...prev }
      if (nextVal === item.achieved) {
        delete copy[item.id]
      } else {
        copy[item.id] = nextVal
      }
      return copy
    })
  }

  const handleStageStat = (statId: string, originalValue: number, nextValue: number) => {
    setStagedStats((prev) => {
      const copy = { ...prev }
      if (Math.abs(nextValue - originalValue) < 1e-6) {
        delete copy[statId]
      } else {
        copy[statId] = nextValue
      }
      return copy
    })
  }

  const applyBulkStage = (targetUnlocked: boolean) => {
    const nextMap: Record<string, boolean> = {}
    for (const item of achievements) {
      if (item.protectedByServer) continue
      if (item.achieved !== targetUnlocked) {
        nextMap[item.id] = targetUnlocked
      }
    }
    setStagedAchievements(nextMap)
    setConfirmAction(null)
  }

  const pendingAchievementChanges = useMemo(
    () =>
      Object.entries(stagedAchievements).map(([id, achieved]) => ({
        id,
        achieved,
      })),
    [stagedAchievements]
  )

  const pendingStatChanges = useMemo(
    () =>
      Object.entries(stagedStats).map(([id, value]) => ({
        id,
        value,
      })),
    [stagedStats]
  )

  const pendingCount = pendingAchievementChanges.length + pendingStatChanges.length

  const handleCommit = async () => {
    if (!samGame || pendingCount === 0) return
    setCommitting(true)
    try {
      const updated = await apiClient.commitSamChanges({
        appId: samGame.appId,
        achievements:
          pendingAchievementChanges.length > 0 ? pendingAchievementChanges : undefined,
        stats: pendingStatChanges.length > 0 ? pendingStatChanges : undefined,
      })
      setSamData(updated)
      setStagedAchievements({})
      setStagedStats({})
      pushToast({ type: 'success', message: dict.sam.toasts.committed })
      void loadGames(false)
    } catch (err) {
      pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : dict.sam.toasts.commitError,
      })
    } finally {
      setCommitting(false)
    }
  }

  const counts = useMemo(() => {
    let unlocked = 0
    let hidden = 0
    for (const item of achievements) {
      if (getEffectiveAchieved(item)) unlocked++
      if (item.hidden) hidden++
    }
    return {
      total: achievements.length,
      unlocked,
      locked: achievements.length - unlocked,
      hidden,
    }
  }, [achievements, getEffectiveAchieved])

  const filteredAchievements = useMemo(() => {
    let list = achievements

    if (filter === 'unlocked') {
      list = list.filter((a) => getEffectiveAchieved(a))
    } else if (filter === 'locked') {
      list = list.filter((a) => !getEffectiveAchieved(a))
    } else if (filter === 'hidden') {
      list = list.filter((a) => a.hidden)
    }

    if (deferredQuery.trim()) {
      return searchAchievements(list, deferredQuery)
    }

    if (sortBy === 'default') return list

    const sorted = [...list]
    sorted.sort((a, b) => {
      if (sortBy === 'rarityAsc') {
        return (a.globalPercent ?? 100) - (b.globalPercent ?? 100)
      }
      if (sortBy === 'rarityDesc') {
        return (b.globalPercent ?? 0) - (a.globalPercent ?? 0)
      }
      if (sortBy === 'unlockedFirst') {
        return Number(getEffectiveAchieved(b)) - Number(getEffectiveAchieved(a))
      }
      if (sortBy === 'lockedFirst') {
        return Number(getEffectiveAchieved(a)) - Number(getEffectiveAchieved(b))
      }
      if (sortBy === 'name') {
        return VI_COLLATOR.compare(a.name, b.name)
      }
      return 0
    })
    return sorted
  }, [achievements, filter, deferredQuery, sortBy, getEffectiveAchieved])

  useEffect(() => {
    setVisibleAchCount(PAGE_SIZE)
  }, [samGame?.appId, activeTab, deferredQuery, filter, sortBy])

  useEffect(() => {
    setVisibleStatsCount(PAGE_SIZE)
  }, [samGame?.appId, activeTab])

  const visibleAchievements = useMemo(
    () => filteredAchievements.slice(0, visibleAchCount),
    [filteredAchievements, visibleAchCount]
  )
  const hasMoreAchievements = visibleAchCount < filteredAchievements.length

  const visibleStats = useMemo(
    () => stats.slice(0, visibleStatsCount),
    [stats, visibleStatsCount]
  )
  const hasMoreStats = visibleStatsCount < stats.length

  useEffect(() => {
    if (
      activeTab !== 'achievements' ||
      !hasMoreAchievements ||
      typeof IntersectionObserver === 'undefined'
    ) {
      return
    }
    const sentinel = achSentinelRef.current
    if (!sentinel) return
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries[0]?.isIntersecting) {
          setVisibleAchCount((prev) =>
            Math.min(filteredAchievements.length, prev + PAGE_SIZE)
          )
        }
      },
      { root: achScrollRef.current, rootMargin: '280px' }
    )
    observer.observe(sentinel)
    return () => observer.disconnect()
  }, [activeTab, hasMoreAchievements, filteredAchievements.length])

  useEffect(() => {
    if (activeTab !== 'stats' || !hasMoreStats || typeof IntersectionObserver === 'undefined') {
      return
    }
    const sentinel = statsSentinelRef.current
    if (!sentinel) return
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries[0]?.isIntersecting) {
          setVisibleStatsCount((prev) => Math.min(stats.length, prev + PAGE_SIZE))
        }
      },
      { root: statsScrollRef.current, rootMargin: '280px' }
    )
    observer.observe(sentinel)
    return () => observer.disconnect()
  }, [activeTab, hasMoreStats, stats.length])

  const dateFormatter = lang === 'vi-VN' ? DATE_FORMATTER_VI : DATE_FORMATTER_EN

  const sortOptions = useMemo(
    () => [
      { value: 'default' as const, label: dict.sam.sortOptions.default },
      { value: 'rarityAsc' as const, label: dict.sam.sortOptions.rarityAsc },
      { value: 'rarityDesc' as const, label: dict.sam.sortOptions.rarityDesc },
      { value: 'unlockedFirst' as const, label: dict.sam.sortOptions.unlockedFirst },
      { value: 'lockedFirst' as const, label: dict.sam.sortOptions.lockedFirst },
      { value: 'name' as const, label: dict.sam.sortOptions.name },
    ],
    [dict.sam.sortOptions]
  )

  const matchedGame = useMemo(
    () => (samGame ? games.find((g) => g.appId === samGame.appId) : undefined),
    [games, samGame]
  )

  const headerUrl = samGame
    ? matchedGame?.headerUrl ||
      matchedGame?.coverUrl ||
      `https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/${samGame.appId}/header.jpg`
    : ''

  const completionPct =
    counts.total > 0 ? Math.round((counts.unlocked / counts.total) * 100) : 0

  return (
    <>
      <Modal
        bodyClassName='!p-0 overflow-hidden'
        hideCloseButton
        isOpen={Boolean(samGame)}
        size='cover'
        onClose={closeSam}
      >
        {samGame && (
          <div className='flex h-full w-full flex-col overflow-hidden lg:flex-row'>
            {/* Left Sidebar Rail */}
            <aside className='relative flex w-full shrink-0 flex-col gap-4 border-b border-[var(--border-subtle)] bg-[var(--bg-chrome)]/92 p-5 lg:w-80 lg:border-r lg:border-b-0'>
              {/* Ambient Game Art Wash */}
              <div
                aria-hidden
                className='pointer-events-none absolute inset-x-0 top-0 h-44 bg-cover bg-center opacity-20 blur-2xl'
                style={{ backgroundImage: `url(${headerUrl})` }}
              />

              {/* Top Controls */}
              <div className='relative z-10 flex items-center justify-between'>
                <button
                  className='inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-full border border-[var(--border-default)] bg-[var(--bg-control)] px-3 text-xs font-semibold text-[var(--fg-primary)] transition hover:bg-[var(--bg-control-hover)]'
                  type='button'
                  onClick={closeSam}
                >
                  <TbX size={14} />
                  {dict.common.close}
                </button>

                <div className='flex items-center gap-1'>
                  <Tooltip content={dict.common.refresh} placement='bottom'>
                    <button
                      aria-label={dict.common.refresh}
                      className='flex size-8 cursor-pointer items-center justify-center rounded-full border border-[var(--border-default)] bg-[var(--bg-control)] text-[var(--fg-muted)] transition hover:text-[var(--fg-primary)]'
                      type='button'
                      onClick={() => void fetchSamData(samGame.appId)}
                    >
                      <TbRefresh className={loading ? 'animate-spin text-[var(--accent)]' : ''} size={15} />
                    </button>
                  </Tooltip>

                  <Tooltip content='SteamDB Stats' placement='bottom'>
                    <button
                      aria-label='SteamDB'
                      className='flex size-8 cursor-pointer items-center justify-center rounded-full border border-[var(--border-default)] bg-[var(--bg-control)] text-[var(--fg-muted)] transition hover:text-[var(--fg-primary)]'
                      type='button'
                      onClick={() =>
                        void apiClient.openExternalUrl(
                          `https://steamdb.info/app/${samGame.appId}/stats/`
                        )
                      }
                    >
                      <TbExternalLink size={15} />
                    </button>
                  </Tooltip>
                </div>
              </div>

              {/* Game Header Card */}
              <div className='relative z-10 overflow-hidden rounded-2xl border border-white/12 bg-[var(--bg-surface)] shadow-lg'>
                <div className='aspect-[460/215] w-full'>
                  <GameArtwork
                    appId={samGame.appId}
                    coverUrl={matchedGame?.coverUrl}
                    headerUrl={matchedGame?.headerUrl}
                    kind='header'
                    lazy={false}
                    name={samGame.name}
                  />
                </div>
                <div className='p-3.5'>
                  <div className='flex items-center justify-between gap-2'>
                    <span className='font-mono text-[11px] text-[var(--fg-muted)]'>
                      AppID {samGame.appId}
                    </span>
                    {samData?.source && (
                      <span className='rounded-full border border-[var(--accent)]/35 bg-[var(--accent)]/12 px-2 py-0.5 text-[10px] font-semibold text-[var(--accent)]'>
                        {dict.sam.source[samData.source]}
                      </span>
                    )}
                  </div>
                  <h2 className='mt-1 line-clamp-2 text-base font-extrabold text-[var(--fg-primary)]'>
                    {samData?.gameName || samGame.name}
                  </h2>
                </div>
              </div>

              {/* Completion Progress Ring Card */}
              <div className='relative z-10 flex items-center gap-3.5 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)]/90 p-3.5'>
                <ProgressRing
                  current={counts.unlocked}
                  size={60}
                  strokeWidth={4.5}
                  total={Math.max(1, counts.total)}
                />
                <div className='min-w-0 flex-1'>
                  <div className='text-xs font-bold text-[var(--fg-primary)]'>
                    {dict.sam.title}
                  </div>
                  <p className='mt-0.5 text-xs text-[var(--fg-muted)]'>
                    {dict.sam.progressSummary
                      .replace('{{unlocked}}', String(counts.unlocked))
                      .replace('{{total}}', String(counts.total))
                      .replace('{{percent}}', String(completionPct))}
                  </p>
                </div>
              </div>

              {/* Tab Switcher */}
              <div className='relative z-10 flex flex-col gap-1.5'>
                <button
                  className={[
                    'flex h-10 w-full cursor-pointer items-center justify-between rounded-xl px-3.5 text-xs font-bold transition',
                    activeTab === 'achievements'
                      ? 'bg-[var(--accent)] text-[var(--accent-fg)] shadow-sm'
                      : 'bg-[var(--bg-surface)] text-[var(--fg-muted)] hover:bg-[var(--bg-control)] hover:text-[var(--fg-primary)]',
                  ].join(' ')}
                  type='button'
                  onClick={() => setActiveTab('achievements')}
                >
                  <span className='flex items-center gap-2'>
                    <TbAward size={17} />
                    {dict.sam.tabs.achievements}
                  </span>
                  <span className='rounded-full bg-black/20 px-2 py-0.5 font-mono text-[11px] tabular-nums'>
                    {counts.total}
                  </span>
                </button>

                <button
                  className={[
                    'flex h-10 w-full cursor-pointer items-center justify-between rounded-xl px-3.5 text-xs font-bold transition',
                    activeTab === 'stats'
                      ? 'bg-[var(--accent)] text-[var(--accent-fg)] shadow-sm'
                      : 'bg-[var(--bg-surface)] text-[var(--fg-muted)] hover:bg-[var(--bg-control)] hover:text-[var(--fg-primary)]',
                  ].join(' ')}
                  type='button'
                  onClick={() => setActiveTab('stats')}
                >
                  <span className='flex items-center gap-2'>
                    <TbChartBar size={17} />
                    {dict.sam.tabs.stats}
                  </span>
                  <span className='rounded-full bg-black/20 px-2 py-0.5 font-mono text-[11px] tabular-nums'>
                    {stats.length}
                  </span>
                </button>
              </div>

              {/* Bulk Unlock / Lock Actions */}
              {activeTab === 'achievements' && counts.total > 0 && (
                <div className='relative z-10 mt-auto grid grid-cols-2 gap-2 pt-2'>
                  <Button
                    leftIcon={<TbLockOpen size={15} />}
                    size='sm'
                    variant='secondary'
                    onClick={() => setConfirmAction('unlockAll')}
                  >
                    {dict.sam.actions.unlockAll}
                  </Button>
                  <Button
                    leftIcon={<TbLock size={15} />}
                    size='sm'
                    variant='danger-soft'
                    onClick={() => setConfirmAction('lockAll')}
                  >
                    {dict.sam.actions.lockAll}
                  </Button>
                </div>
              )}
            </aside>

            {/* Right Main Content Pane */}
            <div className='relative flex min-h-0 min-w-0 flex-1 flex-col bg-[var(--bg-overlay)]'>
              {loading ? (
                <div className='flex flex-1 flex-col gap-3 p-5'>
                  {Array.from({ length: 7 }).map((_, i) => (
                    <div
                      key={i}
                      className='h-18 animate-pulse rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]'
                    />
                  ))}
                </div>
              ) : errorMsg ? (
                <div className='flex flex-1 flex-col items-center justify-center p-8 text-center'>
                  <p className='max-w-md text-sm font-medium text-red-300'>{errorMsg}</p>
                  <Button
                    className='mt-4'
                    leftIcon={<TbRefresh size={15} />}
                    variant='primary'
                    onClick={() => void fetchSamData(samGame.appId)}
                  >
                    {dict.common.retry}
                  </Button>
                </div>
              ) : activeTab === 'achievements' ? (
                <>
                  {/* Sticky Search & Filter Header */}
                  <div className='flex shrink-0 flex-wrap items-center justify-between gap-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-chrome)]/60 px-5 py-3.5 backdrop-blur-md'>
                    <div className='relative min-w-[220px] flex-1 max-w-md'>
                      <TbSearch
                        className='pointer-events-none absolute top-1/2 left-3.5 -translate-y-1/2 text-[var(--fg-muted)]'
                        size={15}
                      />
                      <input
                        className='h-9 w-full rounded-full border border-[var(--border-default)] bg-[var(--bg-control)] pr-8 pl-9 text-xs text-[var(--fg-primary)] placeholder:text-[var(--fg-muted)] outline-none transition focus:border-[var(--accent)]'
                        placeholder={dict.sam.searchPlaceholder}
                        type='text'
                        value={query}
                        onChange={(e) => setQuery(e.target.value)}
                      />
                      {query && (
                        <button
                          aria-label={dict.common.clear}
                          className='absolute top-1/2 right-2.5 flex size-5 -translate-y-1/2 cursor-pointer items-center justify-center rounded-full text-[var(--fg-muted)] hover:text-[var(--fg-primary)]'
                          type='button'
                          onClick={() => setQuery('')}
                        >
                          <TbX size={13} />
                        </button>
                      )}
                    </div>

                    <div className='flex flex-wrap items-center gap-1.5'>
                      {(
                        [
                          {
                            id: 'all' as const,
                            label: dict.sam.filters.all.replace('{{count}}', String(counts.total)),
                          },
                          {
                            id: 'unlocked' as const,
                            label: dict.sam.filters.unlocked.replace(
                              '{{count}}',
                              String(counts.unlocked)
                            ),
                          },
                          {
                            id: 'locked' as const,
                            label: dict.sam.filters.locked.replace(
                              '{{count}}',
                              String(counts.locked)
                            ),
                          },
                          {
                            id: 'hidden' as const,
                            label: `${dict.sam.filters.hidden} (${counts.hidden})`,
                          },
                        ] as const
                      ).map((pill) => (
                        <button
                          key={pill.id}
                          className={[
                            'h-8 cursor-pointer rounded-full px-3 text-xs font-semibold transition',
                            filter === pill.id
                              ? 'bg-[var(--accent)] text-[var(--accent-fg)]'
                              : 'border border-[var(--border-default)] bg-[var(--bg-control)] text-[var(--fg-muted)] hover:text-[var(--fg-primary)]',
                          ].join(' ')}
                          type='button'
                          onClick={() => setFilter(pill.id)}
                        >
                          {pill.label}
                        </button>
                      ))}

                      <SelectDropdown
                        className='w-44'
                        options={sortOptions}
                        size='sm'
                        value={sortBy}
                        onChange={setSortBy}
                      />
                    </div>
                  </div>

                  {/* Achievements Scroll List */}
                  <div ref={achScrollRef} className='flex-1 overflow-y-auto px-5 pt-4 pb-24'>
                    {filteredAchievements.length === 0 ? (
                      <div className='flex flex-col items-center justify-center py-16 text-center text-sm text-[var(--fg-muted)]'>
                        {dict.games.emptySearchTitle}
                      </div>
                    ) : (
                      <div className='flex flex-col gap-2.5'>
                        {visibleAchievements.map((item) => {
                          const effective = getEffectiveAchieved(item)
                          const isStaged = Object.prototype.hasOwnProperty.call(
                            stagedAchievements,
                            item.id
                          )
                          const rarity = getRarityStyle(item.globalPercent)
                          const iconSrc = effective
                            ? item.iconUnlocked || item.iconLocked
                            : item.iconLocked || item.iconUnlocked
                          const unlockDateStr =
                            item.achieved && item.unlockTimeUnix > 0
                              ? dateFormatter.format(item.unlockTimeUnix * 1000)
                              : null

                          return (
                            <div
                              key={item.id}
                              className={[
                                'group relative flex items-center gap-3.5 overflow-hidden rounded-2xl border p-3.5 transition-all',
                                isStaged
                                  ? 'border-[var(--accent)] bg-[var(--accent)]/8 ring-1 ring-[var(--accent)]/30'
                                  : 'border-[var(--border-default)] bg-[var(--bg-surface)]/85',
                                rarity.cardBorderClass,
                                item.protectedByServer ? 'opacity-75' : 'cursor-pointer',
                              ].join(' ')}
                              onClick={() => toggleStageAchievement(item)}
                            >
                              {/* Selection Check Circle */}
                              <div
                                className={[
                                  'flex size-6 shrink-0 items-center justify-center rounded-full border transition',
                                  effective
                                    ? 'border-emerald-400 bg-emerald-400 text-slate-950 shadow-[0_0_10px_rgba(52,211,153,0.45)]'
                                    : 'border-[var(--border-default)] bg-[var(--bg-control)] text-transparent group-hover:border-[var(--fg-muted)]',
                                ].join(' ')}
                              >
                                <TbCheck size={14} />
                              </div>

                              {/* 46x46 Icon with 5-Tier Loot Rarity Aura */}
                              <div
                                className={[
                                  'relative size-11.5 shrink-0 overflow-hidden rounded-xl bg-[var(--bg-control)]',
                                  rarity.iconAuraClass,
                                  !effective ? 'grayscale-[45%] opacity-85' : '',
                                ].join(' ')}
                              >
                                {iconSrc ? (
                                  <img
                                    alt={item.name}
                                    className='h-full w-full object-cover'
                                    decoding='async'
                                    loading='lazy'
                                    src={iconSrc}
                                  />
                                ) : (
                                  <div className='flex h-full w-full items-center justify-center text-[var(--accent)]'>
                                    <TbAward size={20} />
                                  </div>
                                )}
                              </div>

                              {/* Name, Badges & Description */}
                              <div className='min-w-0 flex-1'>
                                <div className='flex flex-wrap items-center gap-1.5'>
                                  <span className='truncate text-sm font-bold text-[var(--fg-primary)]'>
                                    {item.name}
                                  </span>
                                  <span className='rounded-md bg-[var(--bg-control)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--fg-muted)]'>
                                    {item.id}
                                  </span>
                                  {item.hidden && (
                                    <span className='rounded-full border border-amber-400/30 bg-amber-400/12 px-2 py-0.5 text-[10px] font-semibold text-amber-200'>
                                      {dict.sam.hiddenBadge}
                                    </span>
                                  )}
                                  {item.protectedByServer && (
                                    <Tooltip content={dict.sam.protectedTooltip}>
                                      <span className='inline-flex items-center gap-1 rounded-full border border-red-400/35 bg-red-500/15 px-2 py-0.5 text-[10px] font-semibold text-red-300'>
                                        <TbShieldLock size={11} />
                                        {dict.sam.protectedBadge}
                                      </span>
                                    </Tooltip>
                                  )}
                                </div>

                                {item.description && (
                                  <p
                                    className={[
                                      'mt-0.5 line-clamp-2 text-xs text-[var(--fg-muted)] transition',
                                      item.hidden && !effective
                                        ? 'blur-[3px] group-hover:blur-none'
                                        : '',
                                    ].join(' ')}
                                  >
                                    {item.description}
                                  </p>
                                )}
                              </div>

                              {/* Right Rarity Pill & Unlock Timestamp */}
                              <div className='flex shrink-0 flex-col items-end gap-1'>
                                <span
                                  className={[
                                    'inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 font-mono text-[11px] font-bold tabular-nums',
                                    rarity.badgeClass,
                                  ].join(' ')}
                                >
                                  {rarity.tier === 'legendary' && <TbSparkles size={12} />}
                                  <span>{dict.sam.rarity[rarity.tier]}</span>
                                  <span>•</span>
                                  <span>{formatGlobalPercent(item.globalPercent)}</span>
                                </span>

                                <span className='font-mono text-[10px] text-[var(--fg-muted)] tabular-nums'>
                                  {isStaged
                                    ? effective
                                      ? `+ ${dict.sam.actions.unlockSelected}`
                                      : `- ${dict.sam.actions.lockSelected}`
                                    : unlockDateStr
                                      ? dict.sam.unlockedAt.replace('{{date}}', unlockDateStr)
                                      : dict.sam.lockedState}
                                </span>
                              </div>

                              {/* 2px Rarity Bottom Progress Bar */}
                              <div
                                aria-hidden
                                className='pointer-events-none absolute inset-x-0 bottom-0 h-0.5 bg-white/5'
                              >
                                <div
                                  className={`h-full ${rarity.progressBarClass}`}
                                  style={{
                                    width: `${Math.max(2, Math.min(100, item.globalPercent ?? 0))}%`,
                                  }}
                                />
                              </div>
                            </div>
                          )
                        })}

                        {hasMoreAchievements && (
                          <div ref={achSentinelRef} className='flex justify-center pt-2'>
                            <Button
                              size='sm'
                              variant='secondary'
                              onClick={() => setVisibleAchCount((prev) => prev + PAGE_SIZE)}
                            >
                              {dict.common.showMore.replace(
                                '{{count}}',
                                String(filteredAchievements.length - visibleAchCount)
                              )}
                            </Button>
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                </>
              ) : (
                /* Statistics Tab */
                <div ref={statsScrollRef} className='flex-1 overflow-y-auto px-5 pt-4 pb-24'>
                  {stats.length === 0 ? (
                    <div className='flex flex-col items-center justify-center py-20 text-center text-sm text-[var(--fg-muted)]'>
                      {dict.sam.stats.empty}
                    </div>
                  ) : (
                    <div className='flex flex-col gap-2.5'>
                      {visibleStats.map((stat) => {
                        const currentVal = Object.prototype.hasOwnProperty.call(
                          stagedStats,
                          stat.id
                        )
                          ? stagedStats[stat.id]
                          : stat.value
                        const isStaged = Object.prototype.hasOwnProperty.call(
                          stagedStats,
                          stat.id
                        )

                        return (
                          <div
                            key={stat.id}
                            className={[
                              'flex flex-wrap items-center justify-between gap-3 rounded-2xl border p-3.5',
                              isStaged
                                ? 'border-[var(--accent)] bg-[var(--accent)]/8'
                                : 'border-[var(--border-default)] bg-[var(--bg-surface)]/85',
                            ].join(' ')}
                          >
                            <div className='min-w-0 flex-1'>
                              <div className='flex flex-wrap items-center gap-2'>
                                <span className='text-sm font-bold text-[var(--fg-primary)]'>
                                  {stat.name || stat.id}
                                </span>
                                <span className='rounded-md bg-[var(--bg-control)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--fg-muted)]'>
                                  {stat.id}
                                </span>
                                <span className='rounded-full border border-[var(--border-default)] px-2 py-0.5 font-mono text-[10px] uppercase text-[var(--fg-muted)]'>
                                  {stat.kind}
                                </span>
                                {stat.incrementOnly && (
                                  <span className='rounded-full border border-amber-400/35 bg-amber-400/12 px-2 py-0.5 text-[10px] font-semibold text-amber-200'>
                                    {dict.sam.stats.incrementOnly}
                                  </span>
                                )}
                                {stat.protectedByServer && (
                                  <span className='inline-flex items-center gap-1 rounded-full border border-red-400/35 bg-red-500/15 px-2 py-0.5 text-[10px] font-semibold text-red-300'>
                                    <TbShieldLock size={11} />
                                    {dict.sam.stats.protected}
                                  </span>
                                )}
                              </div>
                            </div>

                            <NumberStepper
                              disabled={stat.protectedByServer}
                              min={stat.incrementOnly ? stat.value : undefined}
                              size='sm'
                              step={stat.kind === 'float' ? 0.1 : 1}
                              value={currentVal}
                              onChange={(val) => handleStageStat(stat.id, stat.value, val)}
                            />
                          </div>
                        )
                      })}

                      {hasMoreStats && (
                        <div ref={statsSentinelRef} className='flex justify-center pt-2'>
                          <Button
                            size='sm'
                            variant='secondary'
                            onClick={() => setVisibleStatsCount((prev) => prev + PAGE_SIZE)}
                          >
                            {dict.common.showMore.replace(
                              '{{count}}',
                              String(stats.length - visibleStatsCount)
                            )}
                          </Button>
                        </div>
                      )}
                    </div>
                  )}
                </div>
              )}

              {/* Floating Frosted Command Dock for Staged Changes */}
              {pendingCount > 0 && (
                <div className='toolbar-frosted absolute right-5 bottom-4 left-5 z-30 flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-[var(--accent)]/50 px-4 py-3 shadow-[0_20px_50px_rgba(0,0,0,0.75)]'>
                  <div className='flex items-center gap-2.5'>
                    <span className='size-2.5 animate-pulse rounded-full bg-[var(--accent)]' />
                    <span className='text-xs font-bold text-[var(--fg-primary)] sm:text-sm'>
                      {dict.sam.pendingSummary.replace('{{count}}', String(pendingCount))}
                    </span>
                  </div>

                  <div className='flex items-center gap-2'>
                    <Button
                      disabled={committing}
                      leftIcon={<TbRotateClockwise size={15} />}
                      size='sm'
                      variant='ghost'
                      onClick={() => {
                        setStagedAchievements({})
                        setStagedStats({})
                      }}
                    >
                      {dict.sam.actions.resetPending}
                    </Button>
                    <Button
                      leftIcon={<TbCheck size={16} />}
                      loading={committing}
                      size='sm'
                      variant='accent'
                      onClick={() => void handleCommit()}
                    >
                      {dict.sam.actions.commitChanges.replace('{{count}}', String(pendingCount))}
                    </Button>
                  </div>
                </div>
              )}
            </div>
          </div>
        )}
      </Modal>

      {/* Sub-Modal Confirmation for Bulk Unlock All / Lock All */}
      <Modal
        footer={
          <>
            <Button size='sm' variant='ghost' onClick={() => setConfirmAction(null)}>
              {dict.sam.confirm.cancel}
            </Button>
            <Button
              size='sm'
              variant={confirmAction === 'lockAll' ? 'danger-soft' : 'accent'}
              onClick={() => applyBulkStage(confirmAction === 'unlockAll')}
            >
              {dict.sam.confirm.proceed}
            </Button>
          </>
        }
        isOpen={Boolean(confirmAction)}
        size='md'
        title={
          confirmAction === 'unlockAll'
            ? dict.sam.confirm.unlockAllTitle
            : dict.sam.confirm.lockAllTitle
        }
        onClose={() => setConfirmAction(null)}
      >
        <p className='text-sm leading-relaxed text-[var(--fg-muted)]'>
          {(confirmAction === 'unlockAll'
            ? dict.sam.confirm.unlockAllBody
            : dict.sam.confirm.lockAllBody
          ).replace('{{game}}', samData?.gameName || samGame?.name || '')}
        </p>
      </Modal>
    </>
  )
}

export default SamOverlay
