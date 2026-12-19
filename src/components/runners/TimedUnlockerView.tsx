'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Natural Timed Achievement Unlocker Runner View with Queue Builder & Live Unlock Feed

import React, { useEffect, useMemo, useState } from 'react'
import {
  TbAward,
  TbPlayerPlayFilled,
  TbPlayerStopFilled,
  TbPlus,
  TbSearch,
  TbTrash,
  TbX,
} from 'react-icons/tb'
import { Button, NumberStepper, ToggleSwitch } from '@/components/ui'
import { useI18n } from '@/i18n'
import { apiClient } from '@/lib/apiClient'
import { searchGames } from '@/lib/search'
import { useAppStore } from '@/stores/appStore'

export function TimedUnlockerView() {
  const { dict, lang } = useI18n()
  const bootstrap = useAppStore((s) => s.bootstrap)
  const games = useAppStore((s) => s.games)
  const setTimedUnlockerState = useAppStore((s) => s.setTimedUnlockerState)
  const pushToast = useAppStore((s) => s.pushToast)

  const state = bootstrap?.timedUnlocker
  const isRunning = Boolean(state?.isRunning)

  const [intervalMinSec, setIntervalMinSec] = useState(state?.intervalMinSec ?? 45)
  const [intervalMaxSec, setIntervalMaxSec] = useState(state?.intervalMaxSec ?? 120)
  const [idleWhileUnlocking, setIdleWhileUnlocking] = useState(
    state?.idleWhileUnlocking ?? true
  )
  const [skipHidden, setSkipHidden] = useState(state?.skipHidden ?? false)
  const [queue, setQueue] = useState<{ appId: number; name: string }[]>(state?.queue ?? [])
  const [query, setQuery] = useState('')
  const [busy, setBusy] = useState(false)
  const [nowMs, setNowMs] = useState(() => Date.now())

  useEffect(() => {
    if (!state) return
    setIntervalMinSec(state.intervalMinSec)
    setIntervalMaxSec(state.intervalMaxSec)
    setIdleWhileUnlocking(state.idleWhileUnlocking)
    setSkipHidden(state.skipHidden)
    setQueue(state.queue)
  }, [
    state?.intervalMinSec,
    state?.intervalMaxSec,
    state?.idleWhileUnlocking,
    state?.skipHidden,
    state?.queue,
  ])

  useEffect(() => {
    if (!isRunning) return
    setNowMs(Date.now())
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [isRunning])

  const queueSet = useMemo(() => new Set(queue.map((q) => q.appId)), [queue])

  const searchCandidates = useMemo(() => {
    const eligible = games.filter(
      (g) => !queueSet.has(g.appId) && (g.achievementsTotal ?? 1) > (g.achievementsUnlocked ?? 0)
    )
    if (!query.trim()) {
      return eligible.slice(0, 14)
    }
    return searchGames(eligible, query).slice(0, 14)
  }, [games, queueSet, query])

  const persistConfig = async (nextQueue: { appId: number; name: string }[]) => {
    setQueue(nextQueue)
    try {
      const updated = await apiClient.updateTimedUnlockerConfig({
        intervalMinSec,
        intervalMaxSec: Math.max(intervalMinSec, intervalMaxSec),
        idleWhileUnlocking,
        skipHidden,
        queue: nextQueue,
      })
      setTimedUnlockerState(updated)
    } catch {
      // Keep optimistic queue if offline
    }
  }

  const handleToggleRunner = async () => {
    setBusy(true)
    try {
      if (isRunning) {
        const stopped = await apiClient.stopTimedUnlocker()
        setTimedUnlockerState(stopped)
      } else {
        const started = await apiClient.startTimedUnlocker({
          intervalMinSec,
          intervalMaxSec: Math.max(intervalMinSec, intervalMaxSec),
          idleWhileUnlocking,
          skipHidden,
          queue,
        })
        setTimedUnlockerState(started)
      }
    } catch (err) {
      pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : dict.window.engineOffline,
      })
    } finally {
      setBusy(false)
    }
  }

  const countdownSec =
    isRunning && state?.nextUnlockAtMs
      ? Math.max(0, Math.ceil((state.nextUnlockAtMs - nowMs) / 1000))
      : null

  return (
    <div className='mx-auto flex w-full max-w-[1440px] flex-col gap-5 px-5 pt-5 pb-12'>
      {/* Header & Start/Stop Control */}
      <section className='surface-glass flex flex-wrap items-center justify-between gap-4 rounded-3xl border border-[var(--border-default)] p-6'>
        <div className='flex items-start gap-4'>
          <div
            className={[
              'flex size-12 shrink-0 items-center justify-center rounded-2xl border',
              isRunning
                ? 'border-emerald-400/50 bg-emerald-500/18 text-emerald-300 shadow-[0_0_22px_rgba(16,185,129,0.3)]'
                : 'border-amber-400/35 bg-amber-400/12 text-amber-300',
            ].join(' ')}
          >
            <TbAward size={24} />
          </div>
          <div>
            <h1 className='text-xl font-bold tracking-tight text-[var(--fg-primary)]'>
              {dict.runners.timedUnlocker.title}
            </h1>
            <p className='mt-1 max-w-2xl text-xs leading-relaxed text-[var(--fg-muted)] sm:text-sm'>
              {dict.runners.timedUnlocker.subtitle}
            </p>
          </div>
        </div>

        <Button
          disabled={!isRunning && queue.length === 0}
          leftIcon={
            isRunning ? <TbPlayerStopFilled size={15} /> : <TbPlayerPlayFilled size={15} />
          }
          loading={busy}
          variant={isRunning ? 'danger-soft' : 'accent'}
          onClick={() => void handleToggleRunner()}
        >
          {isRunning
            ? dict.runners.timedUnlocker.stopButton
            : dict.runners.timedUnlocker.startButton}
        </Button>
      </section>

      {/* Live Status Telemetry Tiles */}
      <section className='grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5'>
        {[
          {
            label: dict.runners.timedUnlocker.status.currentGame,
            value: state?.currentAppName || '—',
          },
          {
            label: dict.runners.timedUnlocker.status.nextAchievement,
            value: state?.nextAchievementName || '—',
          },
          {
            label: dict.runners.timedUnlocker.status.nextUnlockIn,
            value: countdownSec !== null ? `${countdownSec}s` : '—',
            mono: true,
          },
          {
            label: dict.runners.timedUnlocker.status.unlockedSession,
            value: String(state?.unlockedThisSession ?? 0),
            mono: true,
          },
          {
            label: dict.runners.timedUnlocker.status.remainingTotal,
            value: String(state?.remainingCount ?? 0),
            mono: true,
          },
        ].map((tile) => (
          <div
            key={tile.label}
            className='surface-glass rounded-2xl border border-[var(--border-default)] p-4'
          >
            <div className='text-[11px] font-medium text-[var(--fg-muted)]'>{tile.label}</div>
            <div
              className={[
                'mt-1.5 truncate text-base font-extrabold text-[var(--fg-primary)]',
                tile.mono ? 'font-mono tabular-nums' : '',
              ].join(' ')}
            >
              {tile.value}
            </div>
          </div>
        ))}
      </section>

      {/* Configuration + Queue + Recent Unlocks */}
      <div className='grid grid-cols-1 gap-5 lg:grid-cols-12'>
        {/* Left: Interval Config & Queue Builder */}
        <section className='surface-glass flex flex-col gap-4 rounded-3xl border border-[var(--border-default)] p-5 lg:col-span-7'>
          <div className='grid grid-cols-1 gap-4 sm:grid-cols-2'>
            <NumberStepper
              disabled={isRunning}
              label={dict.runners.timedUnlocker.intervalMinLabel}
              max={7200}
              min={5}
              step={5}
              suffix='s'
              value={intervalMinSec}
              onChange={(val) => {
                setIntervalMinSec(val)
                if (val > intervalMaxSec) setIntervalMaxSec(val)
              }}
            />
            <NumberStepper
              disabled={isRunning}
              label={dict.runners.timedUnlocker.intervalMaxLabel}
              max={14400}
              min={intervalMinSec}
              step={5}
              suffix='s'
              value={intervalMaxSec}
              onChange={setIntervalMaxSec}
            />
          </div>

          <div className='flex flex-col gap-3 rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]/80 p-4'>
            <ToggleSwitch
              checked={idleWhileUnlocking}
              disabled={isRunning}
              label={dict.runners.timedUnlocker.idleWhileUnlocking}
              size='sm'
              onChange={setIdleWhileUnlocking}
            />
            <ToggleSwitch
              checked={skipHidden}
              disabled={isRunning}
              label={dict.runners.timedUnlocker.skipHidden}
              size='sm'
              onChange={setSkipHidden}
            />
          </div>

          {/* Queue Section */}
          <div className='flex items-center justify-between pt-1'>
            <h2 className='text-sm font-bold text-[var(--fg-primary)]'>
              {dict.runners.timedUnlocker.queueTitle} ({queue.length})
            </h2>
            {queue.length > 0 && !isRunning && (
              <button
                className='inline-flex cursor-pointer items-center gap-1 text-xs font-semibold text-red-300 hover:text-red-200'
                type='button'
                onClick={() => void persistConfig([])}
              >
                <TbTrash size={13} />
                {dict.runners.timedUnlocker.clearQueue}
              </button>
            )}
          </div>

          {/* Search Games to Queue */}
          <div className='relative'>
            <TbSearch
              className='pointer-events-none absolute top-1/2 left-3.5 -translate-y-1/2 text-[var(--fg-muted)]'
              size={15}
            />
            <input
              className='h-9 w-full rounded-full border border-[var(--border-default)] bg-[var(--bg-control)] pr-8 pl-9 text-xs text-[var(--fg-primary)] placeholder:text-[var(--fg-muted)] outline-none transition focus:border-[var(--accent)]'
              disabled={isRunning}
              placeholder={dict.runners.timedUnlocker.addGamePlaceholder}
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

          {/* Quick Add Chips */}
          {!isRunning && searchCandidates.length > 0 && (
            <div className='flex flex-wrap gap-1.5'>
              {searchCandidates.slice(0, 8).map((cand) => (
                <button
                  key={cand.appId}
                  className='inline-flex cursor-pointer items-center gap-1.5 rounded-full border border-[var(--border-default)] bg-[var(--bg-control)]/75 px-3 py-1 text-xs font-medium text-[var(--fg-primary)] transition hover:border-[var(--accent)]/55 hover:bg-[var(--bg-control-hover)]'
                  type='button'
                  onClick={() =>
                    void persistConfig([...queue, { appId: cand.appId, name: cand.name }])
                  }
                >
                  <TbPlus className='text-[var(--accent)]' size={13} />
                  <span className='max-w-[180px] truncate'>{cand.name}</span>
                </button>
              ))}
            </div>
          )}

          {/* Current Queue List */}
          {queue.length === 0 ? (
            <div className='rounded-2xl border border-dashed border-[var(--border-default)] py-10 text-center text-xs text-[var(--fg-muted)]'>
              {dict.runners.timedUnlocker.emptyQueue}
            </div>
          ) : (
            <div className='flex max-h-64 flex-col gap-2 overflow-y-auto pr-1'>
              {queue.map((item, idx) => (
                <div
                  key={item.appId}
                  className='flex items-center justify-between gap-2.5 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] px-3 py-2'
                >
                  <div className='flex min-w-0 items-center gap-2.5'>
                    <span className='flex size-6 shrink-0 items-center justify-center rounded-full bg-[var(--bg-control)] font-mono text-[11px] font-bold text-[var(--fg-muted)]'>
                      {idx + 1}
                    </span>
                    <span className='truncate text-xs font-bold text-[var(--fg-primary)]'>
                      {item.name}
                    </span>
                    <span className='font-mono text-[10px] text-[var(--fg-muted)]'>
                      #{item.appId}
                    </span>
                  </div>
                  {!isRunning && (
                    <button
                      aria-label={dict.common.clear}
                      className='flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-full text-[var(--fg-muted)] hover:bg-red-500/20 hover:text-red-300'
                      type='button'
                      onClick={() =>
                        void persistConfig(queue.filter((q) => q.appId !== item.appId))
                      }
                    >
                      <TbX size={14} />
                    </button>
                  )}
                </div>
              ))}
            </div>
          )}
        </section>

        {/* Right: Recent Unlocks Feed */}
        <section className='surface-glass flex flex-col gap-3 rounded-3xl border border-[var(--border-default)] p-5 lg:col-span-5'>
          <h2 className='text-sm font-bold text-[var(--fg-primary)]'>
            {dict.runners.timedUnlocker.recentUnlocksTitle}
          </h2>

          {!state?.recentUnlocks || state.recentUnlocks.length === 0 ? (
            <div className='flex flex-1 flex-col items-center justify-center rounded-2xl border border-dashed border-[var(--border-default)] py-14 text-center text-xs text-[var(--fg-muted)]'>
              {dict.runners.timedUnlocker.emptyRecent}
            </div>
          ) : (
            <div className='flex max-h-[480px] flex-col gap-2.5 overflow-y-auto pr-1'>
              {state.recentUnlocks.map((entry, idx) => (
                <div
                  key={`${entry.appId}-${entry.achievementId}-${idx}`}
                  className='flex items-center gap-3 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-3'
                >
                  {entry.iconUrl ? (
                    <img
                      alt={entry.achievementName}
                      className='size-10 shrink-0 rounded-xl object-cover ring-1 ring-amber-300/40'
                      src={entry.iconUrl}
                    />
                  ) : (
                    <div className='flex size-10 shrink-0 items-center justify-center rounded-xl bg-amber-400/15 text-amber-300'>
                      <TbAward size={18} />
                    </div>
                  )}
                  <div className='min-w-0 flex-1'>
                    <div className='truncate text-xs font-bold text-[var(--fg-primary)]'>
                      {entry.achievementName}
                    </div>
                    <div className='truncate text-[11px] text-[var(--fg-muted)]'>
                      {entry.gameName}
                    </div>
                  </div>
                  <span className='shrink-0 font-mono text-[10px] text-[var(--fg-muted)] tabular-nums'>
                    {new Date(entry.unlockedAtMs).toLocaleTimeString(
                      lang === 'vi-VN' ? 'vi-VN' : 'en-US'
                    )}
                  </span>
                </div>
              ))}
            </div>
          )}
        </section>
      </div>
    </div>
  )
}

export default TimedUnlockerView
