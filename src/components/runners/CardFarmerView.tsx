'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Automated Steam Trading Card Farmer Dashboard with Cookie Status & Drop Telemetry

import React, { useEffect, useState } from 'react'
import {
  TbAlertTriangle,
  TbCards,
  TbPlayerPlayFilled,
  TbPlayerStopFilled,
  TbSettings,
} from 'react-icons/tb'
import { Button, GameArtwork } from '@/components/ui'
import { useI18n } from '@/i18n'
import { apiClient } from '@/lib/apiClient'
import { useAppStore } from '@/stores/appStore'

export function CardFarmerView() {
  const { dict } = useI18n()
  const bootstrap = useAppStore((s) => s.bootstrap)
  const setCardFarmerState = useAppStore((s) => s.setCardFarmerState)
  const openSettings = useAppStore((s) => s.openSettings)
  const pushToast = useAppStore((s) => s.pushToast)

  const farmer = bootstrap?.cardFarmer
  const isRunning = Boolean(farmer?.isRunning)
  const hasCookies =
    Boolean(farmer?.hasCommunityCookies) ||
    Boolean(
      bootstrap?.preferences.steamSessionIdCookie &&
        bootstrap?.preferences.steamLoginSecureCookie
    )

  const [busy, setBusy] = useState(false)
  const [nowMs, setNowMs] = useState(() => Date.now())

  useEffect(() => {
    if (!isRunning) return
    setNowMs(Date.now())
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [isRunning])

  const handleToggle = async () => {
    setBusy(true)
    try {
      const updated = isRunning
        ? await apiClient.stopCardFarmer()
        : await apiClient.startCardFarmer()
      setCardFarmerState(updated)
    } catch (err) {
      pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : dict.window.engineOffline,
      })
    } finally {
      setBusy(false)
    }
  }

  const nextCheckSec =
    isRunning && farmer?.nextCheckAtMs
      ? Math.max(0, Math.ceil((farmer.nextCheckAtMs - nowMs) / 1000))
      : null

  return (
    <div className='mx-auto flex w-full max-w-[1440px] flex-col gap-5 px-5 pt-5 pb-12'>
      {/* Header Banner */}
      <section className='surface-glass flex flex-wrap items-center justify-between gap-4 rounded-3xl border border-[var(--border-default)] p-6'>
        <div className='flex items-start gap-4'>
          <div
            className={[
              'flex size-12 shrink-0 items-center justify-center rounded-2xl border',
              isRunning
                ? 'border-emerald-400/50 bg-emerald-500/18 text-emerald-300 shadow-[0_0_22px_rgba(16,185,129,0.3)]'
                : 'border-sky-400/35 bg-sky-500/14 text-sky-300',
            ].join(' ')}
          >
            <TbCards size={24} />
          </div>
          <div>
            <h1 className='text-xl font-bold tracking-tight text-[var(--fg-primary)]'>
              {dict.runners.cardFarmer.title}
            </h1>
            <p className='mt-1 max-w-2xl text-xs leading-relaxed text-[var(--fg-muted)] sm:text-sm'>
              {dict.runners.cardFarmer.subtitle}
            </p>
          </div>
        </div>

        <Button
          disabled={!isRunning && !hasCookies}
          leftIcon={
            isRunning ? <TbPlayerStopFilled size={15} /> : <TbPlayerPlayFilled size={15} />
          }
          loading={busy}
          variant={isRunning ? 'danger-soft' : 'accent'}
          onClick={() => void handleToggle()}
        >
          {isRunning
            ? dict.runners.cardFarmer.stopButton
            : dict.runners.cardFarmer.startButton}
        </Button>
      </section>

      {/* Cookie Setup Prompt if Missing */}
      {!hasCookies && (
        <section className='flex flex-wrap items-center justify-between gap-4 rounded-3xl border border-amber-400/35 bg-amber-500/10 p-5'>
          <div className='flex items-start gap-3.5'>
            <TbAlertTriangle className='mt-0.5 shrink-0 text-amber-300' size={22} />
            <div>
              <h2 className='text-sm font-bold text-amber-200'>
                {dict.runners.cardFarmer.cookieWarningTitle}
              </h2>
              <p className='mt-1 max-w-2xl text-xs leading-relaxed text-amber-100/80'>
                {dict.runners.cardFarmer.cookieWarningDesc}
              </p>
            </div>
          </div>
          <Button
            leftIcon={<TbSettings size={15} />}
            size='sm'
            variant='primary'
            onClick={() => openSettings('steamApi')}
          >
            {dict.runners.cardFarmer.configureCookies}
          </Button>
        </section>
      )}

      {/* Telemetry Metric Tiles */}
      <section className='grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5'>
        {[
          {
            label: dict.runners.cardFarmer.metrics.activeGames,
            value: String(farmer?.activeGames.length ?? 0),
          },
          {
            label: dict.runners.cardFarmer.metrics.queuedGames,
            value: String(farmer?.queuedGames.length ?? 0),
          },
          {
            label: dict.runners.cardFarmer.metrics.completedGames,
            value: String(farmer?.completedGames.length ?? 0),
          },
          {
            label: dict.runners.cardFarmer.metrics.droppedSession,
            value: String(farmer?.cardsDroppedThisSession ?? 0),
          },
          {
            label: dict.runners.cardFarmer.metrics.nextCheck,
            value: nextCheckSec !== null ? `${nextCheckSec}s` : '—',
          },
        ].map((metric) => (
          <div
            key={metric.label}
            className='surface-glass rounded-2xl border border-[var(--border-default)] p-4'
          >
            <div className='text-[11px] font-medium text-[var(--fg-muted)]'>{metric.label}</div>
            <div className='mt-1.5 font-mono text-lg font-extrabold text-[var(--fg-primary)] tabular-nums'>
              {metric.value}
            </div>
          </div>
        ))}
      </section>

      {/* Active & Queued Card Drops Grid */}
      {(farmer?.activeGames.length ?? 0) === 0 && (farmer?.queuedGames.length ?? 0) === 0 ? (
        <div className='surface-glass flex flex-col items-center justify-center rounded-3xl border border-[var(--border-default)] px-6 py-16 text-center text-xs text-[var(--fg-muted)] sm:text-sm'>
          {dict.runners.cardFarmer.emptyQueue}
        </div>
      ) : (
        <div className='grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3'>
          {farmer?.activeGames.map((item) => (
            <div
              key={item.appId}
              className='surface-glass flex items-center gap-3.5 rounded-2xl border border-emerald-400/45 p-3.5 shadow-[0_8px_24px_-8px_rgba(16,185,129,0.28)]'
            >
              <div className='h-14 w-28 shrink-0 overflow-hidden rounded-xl'>
                <GameArtwork appId={item.appId} kind='header' name={item.name} />
              </div>
              <div className='min-w-0 flex-1'>
                <div className='truncate text-sm font-bold text-[var(--fg-primary)]'>
                  {item.name}
                </div>
                <div className='mt-1 flex items-center gap-2 font-mono text-xs text-emerald-300 tabular-nums'>
                  <span className='size-1.5 animate-pulse rounded-full bg-emerald-400' />
                  {dict.runners.cardFarmer.dropsLeft
                    .replace('{{remaining}}', String(item.dropsRemaining))
                    .replace('{{initial}}', String(item.initialDrops))}
                </div>
              </div>
            </div>
          ))}

          {farmer?.queuedGames.map((item) => (
            <div
              key={item.appId}
              className='surface-glass flex items-center gap-3.5 rounded-2xl border border-[var(--border-default)] p-3.5 opacity-85'
            >
              <div className='h-14 w-28 shrink-0 overflow-hidden rounded-xl'>
                <GameArtwork appId={item.appId} kind='header' name={item.name} />
              </div>
              <div className='min-w-0 flex-1'>
                <div className='truncate text-sm font-semibold text-[var(--fg-primary)]'>
                  {item.name}
                </div>
                <div className='mt-1 font-mono text-xs text-[var(--fg-muted)] tabular-nums'>
                  {dict.games.cardsRemaining.replace(
                    '{{count}}',
                    String(item.dropsRemaining)
                  )}{' '}
                  • {item.playtimeHours.toFixed(1)}h
                </div>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

export default CardFarmerView
