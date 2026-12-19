// Copyright (c) 2026 @uziii2208 — MIT License
// Custom Frameless Window Chrome & Global Command Bar for Ultra Steam Manager

import React, { useState } from 'react'
import {
  TbArrowsMaximize,
  TbCopy,
  TbMinus,
  TbPalette,
  TbRefresh,
  TbSearch,
  TbSettings,
  TbSparkles,
  TbX,
} from 'react-icons/tb'
import { Tooltip } from '@/components/ui'
import { useI18n } from '@/i18n'
import { API_BASE_URL, apiClient } from '@/lib/apiClient'
import { useAppStore } from '@/stores/appStore'

interface TitlebarProps {
  overHeroArt?: boolean
}

export function UziiiLogoMark({ size = 28 }: { size?: number }) {
  return (
    <img
      alt='Ultra Steam Manager'
      className='shrink-0 select-none object-contain drop-shadow-[0_2px_10px_rgba(56,189,248,0.28)]'
      decoding='async'
      draggable={false}
      height={size}
      sizes={`${size}px`}
      src={size <= 36 ? '/logo-64.png' : '/logo.png'}
      srcSet='/logo-64.png 64w, /logo.png 256w'
      width={size}
    />
  )
}

export function Titlebar({ overHeroArt = false }: TitlebarProps) {
  const { dict, lang, setLanguage } = useI18n()
  const bootstrap = useAppStore((s) => s.bootstrap)
  const engineOnline = useAppStore((s) => s.engineOnline)
  const sidebarCollapsed = useAppStore((s) => s.sidebarCollapsed)
  const isLoadingGames = useAppStore((s) => s.isLoadingGames)
  const loadGames = useAppStore((s) => s.loadGames)
  const setSearchModalOpen = useAppStore((s) => s.setSearchModalOpen)
  const openSettings = useAppStore((s) => s.openSettings)
  const savePreferences = useAppStore((s) => s.savePreferences)
  const [isMaximized, setIsMaximized] = useState(false)

  const isDesktop =
    Boolean(bootstrap?.isDesktopWebView) ||
    (typeof window !== 'undefined' &&
      Boolean((window as unknown as { __UZIII_DESKTOP__?: boolean }).__UZIII_DESKTOP__))
  const isAuthenticated = Boolean(bootstrap?.activeAccount)

  const handleDragMouseDown = (e: React.MouseEvent<HTMLElement>) => {
    if (!isDesktop || e.button !== 0) return
    const target = e.target as HTMLElement
    if (target.closest('button, input, a, [role="button"]')) return
    void fetch(`${API_BASE_URL}/api/window/drag`, { method: 'POST' }).catch(() => {})
  }

  const handleToggleLanguage = () => {
    const next = lang === 'vi-VN' ? 'en-US' : 'vi-VN'
    void setLanguage(next)
    void savePreferences({ language: next })
  }

  return (
    <header
      className={`fixed top-0 left-0 z-40 flex h-14 w-screen select-none items-center ${
        overHeroArt
          ? 'bg-transparent'
          : 'border-b border-[var(--border-default)] bg-[var(--bg-chrome)]/95 backdrop-blur-md'
      }`}
      onDoubleClick={(e) => {
        if (!isDesktop) return
        const target = e.target as HTMLElement
        if (target.closest('button, input, a')) return
        void apiClient.maximizeWindow().then((res) => {
          if (res && typeof res.isMaximized === 'boolean') setIsMaximized(res.isMaximized)
        })
      }}
      onMouseDown={handleDragMouseDown}
    >
      {/* Left Brand Column — aligns cleanly with Sidebar width */}
      <div
        className={`flex h-14 shrink-0 items-center transition-[width] duration-200 ${
          isAuthenticated
            ? sidebarCollapsed
              ? 'w-16 justify-center'
              : 'w-64 justify-start pl-4'
            : 'pl-5'
        }`}
      >
        <Tooltip
          content={`${dict.brand.name} • Open Beta Version (${dict.brand.author})`}
          placement='bottom'
        >
          <button
            className='flex min-w-0 cursor-pointer items-center rounded-xl py-1 pr-1.5 text-left transition hover:opacity-95'
            type='button'
            onClick={() => openSettings('about')}
          >
            <UziiiLogoMark size={28} />
            {(!isAuthenticated || !sidebarCollapsed) && (
              <div className='ml-2.5 flex min-w-0 items-center gap-2'>
                <span
                  className='truncate text-sm font-bold tracking-tight text-[var(--fg-primary)]'
                  style={{ fontFamily: 'var(--font-display)' }}
                >
                  Ultra
                </span>
                <span className='inline-flex items-center gap-1 rounded-full border border-[var(--accent)]/40 bg-[var(--accent)]/14 px-2 py-0.5 text-[10px] font-bold tracking-wider text-[var(--fg-primary)] uppercase'>
                  <TbSparkles className='text-[var(--accent)]' size={11} />
                  SAM
                </span>
              </div>
            )}
          </button>
        </Tooltip>
      </div>

      {/* Center Global Search Trigger (Dashboard Only) */}
      <div className='flex flex-1 items-center justify-center px-4'>
        {isAuthenticated && (
          <Tooltip
            className='w-full max-w-md'
            content={`${dict.nav.quickSearch} (${dict.nav.quickSearchShortcut})`}
            placement='bottom'
          >
            <button
              className='group flex h-9.5 w-full cursor-pointer items-center justify-between rounded-full border border-[var(--border-default)] bg-[var(--bg-control)]/85 px-3.5 text-xs text-[var(--fg-muted)] transition-all hover:border-[var(--accent)]/50 hover:bg-[var(--bg-control-hover)] hover:text-[var(--fg-primary)]'
              type='button'
              onClick={() => setSearchModalOpen(true)}
            >
              <span className='flex items-center gap-2 truncate'>
                <TbSearch
                  className='shrink-0 text-[var(--fg-muted)] group-hover:text-[var(--accent)]'
                  size={15}
                />
                <span className='truncate'>{dict.nav.quickSearch}...</span>
              </span>
              <kbd className='rounded-md border border-[var(--border-default)] bg-[var(--bg-surface)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--fg-muted)]'>
                {dict.nav.quickSearchShortcut}
              </kbd>
            </button>
          </Tooltip>
        )}
      </div>

      {/* Right Utility & Window Controls */}
      <div className='flex h-14 shrink-0 items-center gap-1 pr-1'>
        {/* Engine Connection Dot */}
        <Tooltip
          content={engineOnline ? dict.window.engineOnline : dict.window.engineOffline}
          placement='bottom'
        >
          <div className='mr-1 flex items-center gap-1.5 rounded-full border border-[var(--border-default)] bg-[var(--bg-surface)]/80 px-2.5 py-1 text-[11px] font-medium'>
            <span
              className={`inline-block size-2 rounded-full ${
                engineOnline ? 'bg-emerald-400 shadow-[0_0_8px_#34d399]' : 'bg-amber-400'
              }`}
            />
            <span className='hidden text-[var(--fg-muted)] sm:inline'>
              {lang === 'vi-VN' ? 'VI' : 'EN'}
            </span>
          </div>
        </Tooltip>

        {/* Quick Language Pill */}
        <Tooltip content={dict.settings.general.languageLabel} placement='bottom'>
          <button
            aria-label={dict.settings.general.languageLabel}
            className='flex h-8 cursor-pointer items-center gap-1 rounded-full border border-[var(--border-default)] bg-[var(--bg-control)]/80 px-2.5 text-[11px] font-semibold text-[var(--fg-primary)] transition hover:border-[var(--accent)]/50 hover:bg-[var(--bg-control-hover)]'
            type='button'
            onClick={handleToggleLanguage}
          >
            {lang === 'vi-VN' ? '🇻🇳 Tiếng Việt' : '🇺🇸 English'}
          </button>
        </Tooltip>

        {isAuthenticated && (
          <Tooltip content={dict.games.refreshLibrary} placement='bottom'>
            <button
              aria-label={dict.games.refreshLibrary}
              className='flex size-9 cursor-pointer items-center justify-center rounded-full text-[var(--fg-muted)] transition hover:bg-[var(--bg-control)] hover:text-[var(--fg-primary)]'
              type='button'
              onClick={() => void loadGames(true)}
            >
              <TbRefresh
                className={isLoadingGames ? 'animate-spin text-[var(--accent)]' : ''}
                size={17}
              />
            </button>
          </Tooltip>
        )}

        <Tooltip content={dict.settings.tabs.appearance} placement='bottom'>
          <button
            aria-label={dict.settings.tabs.appearance}
            className='flex size-9 cursor-pointer items-center justify-center rounded-full text-[var(--fg-muted)] transition hover:bg-[var(--bg-control)] hover:text-[var(--fg-primary)]'
            type='button'
            onClick={() => openSettings('appearance')}
          >
            <TbPalette size={17} />
          </button>
        </Tooltip>

        <Tooltip content={dict.nav.settings} placement='bottom'>
          <button
            aria-label={dict.nav.settings}
            className='flex size-9 cursor-pointer items-center justify-center rounded-full text-[var(--fg-muted)] transition hover:bg-[var(--bg-control)] hover:text-[var(--fg-primary)]'
            type='button'
            onClick={() => openSettings('general')}
          >
            <TbSettings size={17} />
          </button>
        </Tooltip>

        {/* Native Desktop Window Controls (shown when hosted inside WebView2 .exe) */}
        {isDesktop && (
          <div className='ml-1 flex h-14 items-center border-l border-[var(--border-default)]/60'>
            <Tooltip content={dict.window.minimize} placement='bottom'>
              <button
                aria-label={dict.window.minimize}
                className='flex h-14 w-11 cursor-pointer items-center justify-center text-[var(--fg-muted)] transition hover:bg-white/10 hover:text-white'
                type='button'
                onClick={() => void apiClient.minimizeWindow()}
              >
                <TbMinus size={16} />
              </button>
            </Tooltip>
            <Tooltip content={dict.window.maximize} placement='bottom'>
              <button
                aria-label={dict.window.maximize}
                className='flex h-14 w-11 cursor-pointer items-center justify-center text-[var(--fg-muted)] transition hover:bg-white/10 hover:text-white'
                type='button'
                onClick={() =>
                  void apiClient.maximizeWindow().then((res) => {
                    if (res && typeof res.isMaximized === 'boolean') setIsMaximized(res.isMaximized)
                  })
                }
              >
                {isMaximized ? <TbCopy size={14} /> : <TbArrowsMaximize size={15} />}
              </button>
            </Tooltip>
            <Tooltip content={dict.window.close} placement='bottom'>
              <button
                aria-label={dict.window.close}
                className='flex h-14 w-11 cursor-pointer items-center justify-center text-[var(--fg-muted)] transition hover:bg-red-500 hover:text-white'
                type='button'
                onClick={() => void apiClient.closeWindow()}
              >
                <TbX size={17} />
              </button>
            </Tooltip>
          </div>
        )}
      </div>
    </header>
  )
}
