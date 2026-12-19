'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Live Steam 100%-OFF Free-to-Keep Giveaway Events & Trending Free Releases Hub

import React, { useCallback, useEffect, useState } from 'react'
import {
  TbClock,
  TbExternalLink,
  TbGift,
  TbRefresh,
  TbSparkles,
} from 'react-icons/tb'
import { Button, GameArtwork } from '@/components/ui'
import { useI18n } from '@/i18n'
import { apiClient } from '@/lib/apiClient'
import { useAppStore } from '@/stores/appStore'
import type { FreeSteamDealItem, FreeSteamEventsCatalog } from '@/types/api'

export function FreeGamesView() {
  const { dict, lang } = useI18n()
  const refreshBootstrap = useAppStore((s) => s.refreshBootstrap)
  const loadGames = useAppStore((s) => s.loadGames)
  const pushToast = useAppStore((s) => s.pushToast)

  const [catalog, setCatalog] = useState<FreeSteamEventsCatalog | null>(null)
  const [loading, setLoading] = useState(true)
  const [claimingId, setClaimingId] = useState<number | null>(null)

  const fetchEvents = useCallback(
    async (force = false) => {
      setLoading(true)
      try {
        const data = await apiClient.getFreeSteamEvents(force)
        setCatalog(data)
        void refreshBootstrap(true)
      } catch (err) {
        pushToast({
          type: 'error',
          message: err instanceof Error ? err.message : dict.window.engineOffline,
        })
      } finally {
        setLoading(false)
      }
    },
    [dict.window.engineOffline, pushToast, refreshBootstrap]
  )

  useEffect(() => {
    void fetchEvents(false)
  }, [fetchEvents, lang])

  const handleClaim = async (deal: FreeSteamDealItem) => {
    setClaimingId(deal.appId)
    try {
      const res = await apiClient.claimFreeSteamGame(deal.appId, deal.parentAppId)
      if (res.granted) {
        pushToast({ type: 'success', message: res.message })
        void loadGames(true)
      } else {
        pushToast({ type: 'info', message: res.message })
        await apiClient.openExternalUrl(deal.storeUrl)
      }
    } catch (err) {
      pushToast({
        type: 'warning',
        message: err instanceof Error ? err.message : 'Đang mở trang Steam Store...',
      })
      await apiClient.openExternalUrl(deal.storeUrl)
    } finally {
      setClaimingId(null)
    }
  }

  const renderDealCard = (deal: FreeSteamDealItem, isGiveaway: boolean) => {
    const endsDateStr =
      deal.freeToKeepEndsUnix && deal.freeToKeepEndsUnix > 0
        ? new Date(deal.freeToKeepEndsUnix * 1000).toLocaleString(
            lang === 'vi-VN' ? 'vi-VN' : 'en-US',
            { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' }
          )
        : null

    return (
      <article
        key={deal.appId}
        className={[
          'group relative flex flex-col overflow-hidden rounded-3xl border transition-all duration-200 hover:-translate-y-1',
          isGiveaway
            ? 'border-emerald-400/50 bg-[var(--bg-surface)] shadow-[0_18px_45px_-14px_rgba(16,185,129,0.32)]'
            : 'border-[var(--border-default)] bg-[var(--bg-surface)] hover:border-[var(--accent)]/55',
        ].join(' ')}
      >
        {/* Banner Art */}
        <div className='relative aspect-[460/215] w-full overflow-hidden bg-[var(--bg-control)]'>
          <GameArtwork
            appId={deal.appId}
            coverUrl={deal.coverUrl}
            headerUrl={deal.headerUrl}
            imgClassName='transition-transform duration-300 group-hover:scale-[1.04]'
            kind='header'
            name={deal.name}
          />
          <div
            aria-hidden
            className='pointer-events-none absolute inset-0 bg-gradient-to-t from-black/80 via-transparent to-black/25'
          />

          {/* Top Left Badges */}
          <div className='absolute top-3 left-3 flex flex-wrap items-center gap-1.5'>
            {isGiveaway ? (
              <span className='inline-flex items-center gap-1 rounded-full bg-emerald-400 px-2.5 py-0.5 font-mono text-[11px] font-extrabold text-slate-950 shadow-[0_0_16px_rgba(52,211,153,0.65)]'>
                <TbGift size={13} />
                -100% • {dict.freeGames.freeBadge}
              </span>
            ) : (
              <span className='inline-flex items-center gap-1 rounded-full border border-sky-300/40 bg-sky-500/25 px-2.5 py-0.5 font-mono text-[10px] font-bold text-sky-200 backdrop-blur-md'>
                <TbSparkles size={12} />
                {dict.common.free}
              </span>
            )}
            <span className='rounded-full border border-white/14 bg-black/60 px-2 py-0.5 text-[10px] font-semibold text-slate-200 backdrop-blur-md'>
              {deal.itemTypeLabel}
            </span>
          </div>

          {/* Price Comparison Pill */}
          {isGiveaway && (
            <div className='absolute right-3 bottom-3 flex items-center gap-2 rounded-full border border-emerald-300/35 bg-black/75 px-3 py-1 font-mono text-xs backdrop-blur-md'>
              {deal.originalPriceFormatted && (
                <span className='text-slate-400 line-through'>{deal.originalPriceFormatted}</span>
              )}
              <span className='font-extrabold text-emerald-300'>{deal.finalPriceFormatted}</span>
            </div>
          )}
        </div>

        {/* Body */}
        <div className='flex flex-1 flex-col justify-between gap-3 p-4'>
          <div>
            <div className='flex items-center justify-between gap-2 text-[11px] text-[var(--fg-muted)]'>
              <span className='truncate font-medium'>{deal.publisher || `AppID ${deal.appId}`}</span>
              {endsDateStr && (
                <span className='inline-flex shrink-0 items-center gap-1 font-mono text-amber-300'>
                  <TbClock size={12} />
                  {dict.freeGames.endsAtLabel.replace('{{date}}', endsDateStr)}
                </span>
              )}
            </div>

            <h3 className='mt-1 line-clamp-2 text-sm font-extrabold text-[var(--fg-primary)] sm:text-base'>
              {deal.name}
            </h3>

            {deal.shortDescription && (
              <p className='mt-1.5 line-clamp-2 text-xs leading-relaxed text-[var(--fg-muted)]'>
                {deal.shortDescription}
              </p>
            )}
          </div>

          <div className='flex items-center gap-2 pt-1'>
            <Button
              className='flex-1'
              leftIcon={<TbGift size={15} />}
              loading={claimingId === deal.appId}
              size='sm'
              variant={isGiveaway ? 'accent' : 'primary'}
              onClick={() => void handleClaim(deal)}
            >
              {claimingId === deal.appId
                ? dict.freeGames.claimingButton
                : dict.freeGames.claimButton}
            </Button>

            <Button
              leftIcon={<TbExternalLink size={14} />}
              size='sm'
              variant='secondary'
              onClick={() => void apiClient.openExternalUrl(deal.storeUrl)}
            >
              Store
            </Button>
          </div>
        </div>
      </article>
    )
  }

  const giveaways = catalog?.giveaways ?? []
  const trending = catalog?.trendingFree ?? []

  return (
    <div className='mx-auto flex w-full max-w-[1540px] flex-col gap-6 px-5 pt-5 pb-12'>
      {/* Header Banner */}
      <section className='surface-glass flex flex-wrap items-center justify-between gap-4 rounded-3xl border border-[var(--border-default)] p-6'>
        <div className='flex items-start gap-4'>
          <div className='flex size-12 shrink-0 items-center justify-center rounded-2xl border border-emerald-400/45 bg-emerald-500/16 text-emerald-300 shadow-[0_0_24px_rgba(16,185,129,0.28)]'>
            <TbGift size={25} />
          </div>
          <div>
            <div className='flex flex-wrap items-center gap-2.5'>
              <h1 className='text-xl font-extrabold tracking-tight text-[var(--fg-primary)]'>
                {dict.freeGames.title}
              </h1>
              {giveaways.length > 0 && (
                <span className='rounded-full border border-emerald-400/45 bg-emerald-500/20 px-2.5 py-0.5 font-mono text-xs font-extrabold text-emerald-300 tabular-nums'>
                  {giveaways.length} HOT
                </span>
              )}
            </div>
            <p className='mt-1 max-w-2xl text-xs leading-relaxed text-[var(--fg-muted)] sm:text-sm'>
              {dict.freeGames.subtitle}
            </p>
          </div>
        </div>

        <Button
          leftIcon={<TbRefresh size={15} />}
          loading={loading}
          variant='secondary'
          onClick={() => void fetchEvents(true)}
        >
          {dict.freeGames.refreshButton}
        </Button>
      </section>

      {/* Section 1: 100%-OFF Free-to-Keep Giveaways */}
      <section className='flex flex-col gap-3.5'>
        <div className='flex items-center gap-2'>
          <span className='size-2.5 animate-pulse rounded-full bg-emerald-400' />
          <h2 className='text-base font-extrabold text-[var(--fg-primary)]'>
            {dict.freeGames.giveawaysTitle}
          </h2>
        </div>

        {loading && !catalog ? (
          <div className='grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3'>
            {Array.from({ length: 3 }).map((_, i) => (
              <div
                key={i}
                className='h-72 animate-pulse rounded-3xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]'
              />
            ))}
          </div>
        ) : giveaways.length === 0 ? (
          <div className='surface-glass rounded-3xl border border-[var(--border-default)] px-6 py-10 text-center text-xs text-[var(--fg-muted)] sm:text-sm'>
            {dict.freeGames.giveawaysEmpty}
          </div>
        ) : (
          <div className='grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3'>
            {giveaways.map((deal) => renderDealCard(deal, true))}
          </div>
        )}
      </section>

      {/* Section 2: Trending New Free Releases & Events */}
      {trending.length > 0 && (
        <section className='flex flex-col gap-3.5 pt-2'>
          <h2 className='text-base font-extrabold text-[var(--fg-primary)]'>
            {dict.freeGames.trendingTitle}
          </h2>
          <div className='grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4'>
            {trending.map((deal) => renderDealCard(deal, false))}
          </div>
        </section>
      )}
    </div>
  )
}

export default FreeGamesView
