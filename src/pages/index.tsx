// Copyright (c) 2026 @uziii2208 — MIT License
// Main Application Entry Page for Ultra Steam Manager — Switches Cleanly Between SignInView & Authenticated Obsidian Dashboard

import Head from 'next/head'
import React, { useEffect } from 'react'
import { SignInView } from '@/components/auth/SignInView'
import { FreeGamesView } from '@/components/free-games/FreeGamesView'
import { GamesLibraryView } from '@/components/games/GamesLibraryView'
import { AutoIdleView } from '@/components/runners/AutoIdleView'
import { CardFarmerView } from '@/components/runners/CardFarmerView'
import { IdlingView } from '@/components/runners/IdlingView'
import { TimedUnlockerView } from '@/components/runners/TimedUnlockerView'
import { SamOverlay } from '@/components/sam/SamOverlay'
import { SettingsOverlay } from '@/components/settings/SettingsOverlay'
import { GlobalSearchModal } from '@/components/shell/GlobalSearchModal'
import { Sidebar } from '@/components/shell/Sidebar'
import { Titlebar, UziiiLogoMark } from '@/components/shell/Titlebar'
import { useI18n } from '@/i18n'
import { useAppStore } from '@/stores/appStore'

export default function HomePage() {
  const { dict } = useI18n()
  const bootstrap = useAppStore((s) => s.bootstrap)
  const isBootstrapping = useAppStore((s) => s.isBootstrapping)
  const activeRoute = useAppStore((s) => s.activeRoute)
  const loadGames = useAppStore((s) => s.loadGames)
  const searchModalOpen = useAppStore((s) => s.searchModalOpen)
  const samOpen = useAppStore((s) => Boolean(s.samGame))
  const settingsOpen = useAppStore((s) => s.settingsOpen)

  const activeAccountKey = bootstrap?.activeAccount?.key ?? null

  useEffect(() => {
    if (activeAccountKey) {
      void loadGames(false)
    }
  }, [activeAccountKey, loadGames])

  return (
    <>
      <Head>
        <title>Ultra Steam Manager — Open Beta Version | by @uziii2208</title>
        <meta content='width=device-width, initial-scale=1' name='viewport' />
      </Head>

      {isBootstrapping && !bootstrap ? (
        <div className='flex h-screen w-screen flex-col items-center justify-center gap-4 bg-[var(--bg-canvas)] text-[var(--fg-primary)]'>
          <div className='animate-pulse'>
            <UziiiLogoMark size={52} />
          </div>
          <div className='text-xs font-semibold tracking-wide text-[var(--fg-muted)]'>
            {dict.window.engineReconnecting}
          </div>
        </div>
      ) : !bootstrap?.activeAccount ? (
        <>
          <SignInView />
          {settingsOpen && <SettingsOverlay />}
        </>
      ) : (
        <div className='relative flex h-screen w-screen overflow-hidden'>
          <Titlebar />
          <Sidebar />

          <main className='relative z-10 min-w-0 flex-1 overflow-y-auto pt-14'>
            {activeRoute === 'games' && <GamesLibraryView mode='all' />}
            {activeRoute === 'free-games' && <FreeGamesView />}
            {activeRoute === 'favorites' && <GamesLibraryView mode='favorites' />}
            {activeRoute === 'idling' && <IdlingView />}
            {activeRoute === 'card-farming' && <CardFarmerView />}
            {activeRoute === 'timed-unlocker' && <TimedUnlockerView />}
            {activeRoute === 'auto-idle' && <AutoIdleView />}
          </main>

          {searchModalOpen && <GlobalSearchModal />}
          {samOpen && <SamOverlay />}
          {settingsOpen && <SettingsOverlay />}
        </div>
      )}
    </>
  )
}
