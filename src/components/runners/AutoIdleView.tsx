'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Unlimited Auto-Idle Startup List Manager (Smart 32-Slot Rotation Automatically Enabled Above 32 Games)

import React, { useDeferredValue, useEffect, useMemo, useRef, useState } from 'react'
import {
  TbChecks,
  TbHourglassHigh,
  TbPlayerPlayFilled,
  TbPlus,
  TbSearch,
  TbTrash,
  TbX,
} from 'react-icons/tb'
import { Button, GameArtwork, ToggleSwitch } from '@/components/ui'
import { useI18n } from '@/i18n'
import { searchGames } from '@/lib/search'
import { useAppStore } from '@/stores/appStore'
import type { GameItem } from '@/types/api'

const PAGE_SIZE = 72

export function AutoIdleView() {
  const { dict } = useI18n()
  const bootstrap = useAppStore((s) => s.bootstrap)
  const games = useAppStore((s) => s.games)
  const updateAutoIdle = useAppStore((s) => s.updateAutoIdle)
  const idleAllGames = useAppStore((s) => s.idleAllGames)

  const [query, setQuery] = useState('')
  const deferredQuery = useDeferredValue(query)
  const [selectedVisibleCount, setSelectedVisibleCount] = useState(PAGE_SIZE)
  const [candidateVisibleCount, setCandidateVisibleCount] = useState(PAGE_SIZE)

  const selectedScrollRef = useRef<HTMLDivElement | null>(null)
  const selectedSentinelRef = useRef<HTMLDivElement | null>(null)
  const candidateScrollRef = useRef<HTMLDivElement | null>(null)
  const candidateSentinelRef = useRef<HTMLDivElement | null>(null)

  const autoEnabled = Boolean(bootstrap?.idling.autoIdleEnabled)
  const autoIds = bootstrap?.idling.autoIdleAppIds ?? []
  const autoSet = useMemo(() => new Set(autoIds), [autoIds])

  const gameById = useMemo(() => {
    const map = new Map<number, GameItem>()
    for (const g of games) map.set(g.appId, g)
    return map
  }, [games])

  const selectedGames: GameItem[] = useMemo(
    () =>
      autoIds.map(
        (id) =>
          gameById.get(id) ?? {
            appId: id,
            name: `Steam App #${id}`,
            playtimeMinutes: 0,
            lastPlayedUnix: 0,
            achievementsUnlocked: null,
            achievementsTotal: null,
          }
      ),
    [autoIds, gameById]
  )

  const candidateGames = useMemo(() => {
    const unselected = games.filter((g) => !autoSet.has(g.appId))
    if (!deferredQuery.trim()) {
      return [...unselected].sort((a, b) => b.playtimeMinutes - a.playtimeMinutes)
    }
    return searchGames(unselected, deferredQuery)
  }, [games, autoSet, deferredQuery])

  useEffect(() => {
    setCandidateVisibleCount(PAGE_SIZE)
  }, [deferredQuery])

  useEffect(() => {
    if (selectedGames.length === 0) {
      setSelectedVisibleCount(PAGE_SIZE)
    }
  }, [selectedGames.length])

  const visibleSelectedGames = useMemo(
    () => selectedGames.slice(0, selectedVisibleCount),
    [selectedGames, selectedVisibleCount]
  )
  const hasMoreSelected = selectedVisibleCount < selectedGames.length

  const visibleCandidateGames = useMemo(
    () => candidateGames.slice(0, candidateVisibleCount),
    [candidateGames, candidateVisibleCount]
  )
  const hasMoreCandidates = candidateVisibleCount < candidateGames.length

  useEffect(() => {
    if (!hasMoreSelected || typeof IntersectionObserver === 'undefined') return
    const sentinel = selectedSentinelRef.current
    if (!sentinel) return
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries[0]?.isIntersecting) {
          setSelectedVisibleCount((prev) => Math.min(selectedGames.length, prev + PAGE_SIZE))
        }
      },
      { root: selectedScrollRef.current, rootMargin: '200px' }
    )
    observer.observe(sentinel)
    return () => observer.disconnect()
  }, [hasMoreSelected, selectedGames.length])

  useEffect(() => {
    if (!hasMoreCandidates || typeof IntersectionObserver === 'undefined') return
    const sentinel = candidateSentinelRef.current
    if (!sentinel) return
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries[0]?.isIntersecting) {
          setCandidateVisibleCount((prev) => Math.min(candidateGames.length, prev + PAGE_SIZE))
        }
      },
      { root: candidateScrollRef.current, rootMargin: '200px' }
    )
    observer.observe(sentinel)
    return () => observer.disconnect()
  }, [hasMoreCandidates, candidateGames.length])

  const handleAdd = (appId: number) => {
    if (autoSet.has(appId)) return
    void updateAutoIdle({ enabled: autoEnabled, appIds: [...autoIds, appId] })
  }

  const handleRemove = (appId: number) => {
    void updateAutoIdle({
      enabled: autoEnabled,
      appIds: autoIds.filter((id) => id !== appId),
    })
  }

  return (
    <div className='mx-auto flex w-full max-w-[1440px] flex-col gap-5 px-5 pt-5 pb-12'>
      {/* Header & Master Toggle */}
      <section className='surface-glass flex flex-col gap-4 rounded-3xl border border-[var(--border-default)] p-6'>
        <div className='flex flex-wrap items-start justify-between gap-4'>
          <div className='flex items-start gap-4'>
            <div className='flex size-12 shrink-0 items-center justify-center rounded-2xl border border-[var(--accent)]/35 bg-[var(--accent)]/14 text-[var(--accent)]'>
              <TbHourglassHigh size={24} />
            </div>
            <div>
              <div className='flex flex-wrap items-center gap-2.5'>
                <h1 className='text-xl font-bold tracking-tight text-[var(--fg-primary)]'>
                  {dict.runners.autoIdle.title}
                </h1>
                <span className='rounded-full border border-[var(--border-default)] bg-[var(--bg-control)] px-2.5 py-0.5 font-mono text-xs font-bold text-[var(--fg-primary)] tabular-nums'>
                  {dict.runners.autoIdle.selectedCount.replace(
                    '{{count}}',
                    String(autoIds.length)
                  )}
                </span>
              </div>
              <p className='mt-1 max-w-2xl text-xs leading-relaxed text-[var(--fg-muted)] sm:text-sm'>
                {dict.runners.autoIdle.subtitle}
              </p>
            </div>
          </div>

          <div className='flex flex-wrap items-center gap-2'>
            {games.length > 0 && autoIds.length < games.length && (
              <Button
                leftIcon={<TbChecks size={15} />}
                size='sm'
                variant='secondary'
                onClick={() =>
                  void updateAutoIdle({
                    enabled: true,
                    appIds: games.map((g) => g.appId),
                  })
                }
              >
                {dict.runners.autoIdle.selectAll.replace('{{count}}', String(games.length))}
              </Button>
            )}
            {autoIds.length > 0 && (
              <>
                <Button
                  leftIcon={<TbPlayerPlayFilled size={14} />}
                  size='sm'
                  variant='accent'
                  onClick={() => void idleAllGames(autoIds)}
                >
                  {dict.runners.autoIdle.idleAllNow}
                </Button>
                <Button
                  leftIcon={<TbTrash size={14} />}
                  size='sm'
                  variant='danger-soft'
                  onClick={() => void updateAutoIdle({ enabled: autoEnabled, appIds: [] })}
                >
                  {dict.runners.autoIdle.clearAll}
                </Button>
              </>
            )}
          </div>
        </div>

        <div className='rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]/80 px-4 py-3'>
          <ToggleSwitch
            checked={autoEnabled}
            label={dict.runners.autoIdle.enableLabel}
            onChange={(checked) => void updateAutoIdle({ enabled: checked, appIds: autoIds })}
          />
        </div>
      </section>

      {/* Split Grid: Selected List vs Quick Picker */}
      <div className='grid grid-cols-1 gap-5 lg:grid-cols-12'>
        {/* Selected Games Column */}
        <section className='surface-glass flex flex-col gap-3 rounded-3xl border border-[var(--border-default)] p-5 lg:col-span-6'>
          <h2 className='text-sm font-bold text-[var(--fg-primary)]'>
            {dict.runners.autoIdle.selectedCount.replace('{{count}}', String(autoIds.length))}
          </h2>

          {selectedGames.length === 0 ? (
            <div className='flex flex-1 flex-col items-center justify-center rounded-2xl border border-dashed border-[var(--border-default)] py-14 text-center text-xs text-[var(--fg-muted)]'>
              {dict.runners.autoIdle.emptySelected}
            </div>
          ) : (
            <div
              ref={selectedScrollRef}
              className='grid max-h-[520px] grid-cols-1 gap-2 overflow-y-auto pr-1 sm:grid-cols-2'
            >
              {visibleSelectedGames.map((game) => (
                <div
                  key={game.appId}
                  className='flex items-center justify-between gap-2.5 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-2.5'
                >
                  <div className='flex min-w-0 items-center gap-2.5'>
                    <div className='h-9 w-16 shrink-0 overflow-hidden rounded-lg'>
                      <GameArtwork
                        appId={game.appId}
                        coverUrl={game.coverUrl}
                        headerUrl={game.headerUrl}
                        kind='header'
                        name={game.name}
                      />
                    </div>
                    <div className='min-w-0'>
                      <div className='truncate text-xs font-bold text-[var(--fg-primary)]'>
                        {game.name}
                      </div>
                      <div className='font-mono text-[10px] text-[var(--fg-muted)]'>
                        #{game.appId}
                      </div>
                    </div>
                  </div>

                  <button
                    aria-label={dict.games.autoIdleRemove}
                    className='flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-full text-[var(--fg-muted)] transition hover:bg-red-500/20 hover:text-red-300'
                    type='button'
                    onClick={() => handleRemove(game.appId)}
                  >
                    <TbX size={15} />
                  </button>
                </div>
              ))}

              {hasMoreSelected && (
                <div
                  ref={selectedSentinelRef}
                  className='flex justify-center py-2 sm:col-span-2'
                >
                  <Button
                    size='sm'
                    variant='secondary'
                    onClick={() => setSelectedVisibleCount((prev) => prev + PAGE_SIZE)}
                  >
                    {dict.common.showMore.replace(
                      '{{count}}',
                      String(selectedGames.length - selectedVisibleCount)
                    )}
                  </Button>
                </div>
              )}
            </div>
          )}
        </section>

        {/* Library Picker Column */}
        <section className='surface-glass flex flex-col gap-3 rounded-3xl border border-[var(--border-default)] p-5 lg:col-span-6'>
          <div className='relative'>
            <TbSearch
              className='pointer-events-none absolute top-1/2 left-3.5 -translate-y-1/2 text-[var(--fg-muted)]'
              size={15}
            />
            <input
              className='h-9.5 w-full rounded-full border border-[var(--border-default)] bg-[var(--bg-control)] pr-8 pl-9.5 text-xs text-[var(--fg-primary)] placeholder:text-[var(--fg-muted)] outline-none transition focus:border-[var(--accent)]'
              placeholder={dict.games.searchPlaceholder}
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

          <div
            ref={candidateScrollRef}
            className='grid max-h-[480px] grid-cols-1 gap-2 overflow-y-auto pr-1 sm:grid-cols-2'
          >
            {visibleCandidateGames.map((game) => (
              <button
                key={game.appId}
                className='flex cursor-pointer items-center justify-between gap-2.5 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)]/80 p-2.5 text-left transition hover:border-[var(--accent)]/50 hover:bg-[var(--bg-surface-hover)]'
                type='button'
                onClick={() => handleAdd(game.appId)}
              >
                <div className='flex min-w-0 items-center gap-2.5'>
                  <div className='h-9 w-16 shrink-0 overflow-hidden rounded-lg'>
                    <GameArtwork
                      appId={game.appId}
                      coverUrl={game.coverUrl}
                      headerUrl={game.headerUrl}
                      kind='header'
                      name={game.name}
                    />
                  </div>
                  <div className='min-w-0'>
                    <div className='truncate text-xs font-semibold text-[var(--fg-primary)]'>
                      {game.name}
                    </div>
                    <div className='font-mono text-[10px] text-[var(--fg-muted)]'>
                      #{game.appId}
                    </div>
                  </div>
                </div>
                <span className='flex size-7 shrink-0 items-center justify-center rounded-full bg-[var(--accent)]/15 text-[var(--accent)]'>
                  <TbPlus size={15} />
                </span>
              </button>
            ))}

            {hasMoreCandidates && (
              <div
                ref={candidateSentinelRef}
                className='flex justify-center py-2 sm:col-span-2'
              >
                <Button
                  size='sm'
                  variant='secondary'
                  onClick={() => setCandidateVisibleCount((prev) => prev + PAGE_SIZE)}
                >
                  {dict.common.showMore.replace(
                    '{{count}}',
                    String(candidateGames.length - candidateVisibleCount)
                  )}
                </Button>
              </div>
            )}
          </div>
        </section>
      </div>
    </div>
  )
}

export default AutoIdleView
