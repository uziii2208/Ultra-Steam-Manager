'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// 100%-Free Settings & Personalization Overlay (18 Themes, 10 WebGL1 Shaders, 9 Vietnamese Fonts, Steam API & About @uziii2208)

import React, { useEffect, useRef, useState } from 'react'
import { FaGithub } from 'react-icons/fa'
import {
  TbBrandDiscord,
  TbCheck,
  TbChevronDown,
  TbExternalLink,
  TbHelpCircle,
  TbInfoCircle,
  TbKey,
  TbPalette,
  TbPhoto,
  TbPointer,
  TbSearch,
  TbSettings,
  TbSparkles,
  TbTrash,
  TbX,
} from 'react-icons/tb'
import { UziiiLogoMark } from '@/components/shell/Titlebar'
import { Button, GameArtwork, Modal, ToggleSwitch } from '@/components/ui'
import { useI18n } from '@/i18n'
import { apiClient } from '@/lib/apiClient'
import { searchGames } from '@/lib/search'
import { useAppStore, DEFAULT_PREFERENCES } from '@/stores/appStore'
import { ThemeAmbientCanvas } from '@/theme/ThemeAmbientCanvas'
import { FONT_OPTIONS } from '@/theme/fonts'
import {
  ANIMATED_THEME_PRESETS,
  COLOR_THEME_PRESETS,
  getThemePreset,
  type ThemePreset,
} from '@/theme/presets'

type SettingsTabId = 'general' | 'appearance' | 'discord' | 'steamApi' | 'faq' | 'about'

const AUTHOR_GITHUB_URL = 'https://github.com/uziii2208'

function compressCustomWallpaper(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const objectUrl = URL.createObjectURL(file)
    const img = new Image()

    img.onload = () => {
      URL.revokeObjectURL(objectUrl)
      try {
        const maxW = 1920
        const maxH = 1080
        const srcW = img.naturalWidth || img.width || maxW
        const srcH = img.naturalHeight || img.height || maxH
        const scale = Math.min(1, maxW / srcW, maxH / srcH)
        const targetW = Math.max(1, Math.round(srcW * scale))
        const targetH = Math.max(1, Math.round(srcH * scale))

        const canvas = document.createElement('canvas')
        canvas.width = targetW
        canvas.height = targetH
        const ctx = canvas.getContext('2d')
        if (!ctx) {
          reject(new Error('Canvas 2D context unavailable'))
          return
        }

        ctx.imageSmoothingEnabled = true
        ctx.imageSmoothingQuality = 'high'
        ctx.drawImage(img, 0, 0, targetW, targetH)

        let dataUrl = ''
        try {
          dataUrl = canvas.toDataURL('image/webp', 0.84)
        } catch {
          dataUrl = ''
        }
        if (!dataUrl.startsWith('data:image/webp')) {
          dataUrl = canvas.toDataURL('image/jpeg', 0.84)
        }

        canvas.width = 0
        canvas.height = 0
        resolve(dataUrl)
      } catch (err) {
        reject(err instanceof Error ? err : new Error('Failed to compress custom background'))
      }
    }

    img.onerror = () => {
      URL.revokeObjectURL(objectUrl)
      reject(new Error('Invalid image file'))
    }

    img.src = objectUrl
  })
}

export function SettingsOverlay() {
  const { dict, lang, setLanguage } = useI18n()
  const bootstrap = useAppStore((s) => s.bootstrap)
  const games = useAppStore((s) => s.games)
  const engineOnline = useAppStore((s) => s.engineOnline)
  const settingsOpen = useAppStore((s) => s.settingsOpen)
  const settingsTab = useAppStore((s) => s.settingsTab)
  const setSettingsTab = useAppStore((s) => s.setSettingsTab)
  const closeSettings = useAppStore((s) => s.closeSettings)
  const savePreferences = useAppStore((s) => s.savePreferences)
  const setPersonaState = useAppStore((s) => s.setPersonaState)
  const pushToast = useAppStore((s) => s.pushToast)

  const prefs = bootstrap?.preferences ?? DEFAULT_PREFERENCES
  const account = bootstrap?.activeAccount

  const [apiKeyDraft, setApiKeyDraft] = useState(prefs.steamWebApiKey ?? '')
  const [sessionIdDraft, setSessionIdDraft] = useState(prefs.steamSessionIdCookie ?? '')
  const [loginSecureDraft, setLoginSecureDraft] = useState(
    prefs.steamLoginSecureCookie ?? ''
  )
  const [customStatusDraft, setCustomStatusDraft] = useState(account?.customStatus ?? '')
  const [discordStateDraft, setDiscordStateDraft] = useState(
    prefs.discordRpcCustomState ?? 'Đang chơi trên Steam'
  )
  const [discordClientIdDraft, setDiscordClientIdDraft] = useState(
    prefs.discordRpcClientId ?? ''
  )
  const [discordGameQuery, setDiscordGameQuery] = useState('')
  const [openFaqIdx, setOpenFaqIdx] = useState<number>(0)
  const [hoveredAnimatedThemeId, setHoveredAnimatedThemeId] = useState<string | null>(null)
  const [localIntensity, setLocalIntensity] = useState<number>(prefs.ambientIntensity ?? 0.9)
  const fileInputRef = useRef<HTMLInputElement | null>(null)

  useEffect(() => {
    setLocalIntensity(prefs.ambientIntensity ?? 0.9)
  }, [prefs.ambientIntensity])

  useEffect(() => {
    setApiKeyDraft(prefs.steamWebApiKey ?? '')
    setSessionIdDraft(prefs.steamSessionIdCookie ?? '')
    setLoginSecureDraft(prefs.steamLoginSecureCookie ?? '')
    setDiscordStateDraft(prefs.discordRpcCustomState ?? 'Đang chơi trên Steam')
    setDiscordClientIdDraft(prefs.discordRpcClientId ?? '')
  }, [
    prefs.steamWebApiKey,
    prefs.steamSessionIdCookie,
    prefs.steamLoginSecureCookie,
    prefs.discordRpcCustomState,
    prefs.discordRpcClientId,
    settingsOpen,
  ])

  useEffect(() => {
    setCustomStatusDraft(account?.customStatus ?? '')
  }, [account?.customStatus, settingsOpen])

  const activeTab: SettingsTabId = (
    ['general', 'appearance', 'discord', 'steamApi', 'faq', 'about'].includes(settingsTab)
      ? settingsTab
      : 'general'
  ) as SettingsTabId

  const navTabs: {
    id: SettingsTabId
    label: string
    icon: React.ComponentType<{ size?: number; className?: string }>
  }[] = [
    { id: 'general', label: dict.settings.tabs.general, icon: TbSettings },
    { id: 'appearance', label: dict.settings.tabs.appearance, icon: TbPalette },
    { id: 'discord', label: dict.settings.tabs.discord, icon: TbBrandDiscord },
    { id: 'steamApi', label: dict.settings.tabs.steamApi, icon: TbKey },
    { id: 'faq', label: dict.settings.tabs.faq, icon: TbHelpCircle },
    { id: 'about', label: dict.settings.tabs.about, icon: TbInfoCircle },
  ]

  const handleOpenAuthorGithub = (e: React.MouseEvent<HTMLAnchorElement>) => {
    e.preventDefault()
    e.stopPropagation()
    void apiClient.openExternalUrl(AUTHOR_GITHUB_URL)
  }

  const commitAmbientIntensity = (rawVal: number) => {
    const clamped = Math.round(Math.max(0.3, Math.min(1.35, rawVal)) * 100) / 100
    setLocalIntensity(clamped)
    if (Math.abs((prefs.ambientIntensity ?? 0.9) - clamped) > 0.001) {
      void savePreferences({ ambientIntensity: clamped })
    }
  }

  const handleCustomBackgroundUpload = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0]
    e.target.value = ''
    if (!file) return

    try {
      const compressedDataUrl = await compressCustomWallpaper(file)
      await savePreferences({ customBackgroundDataUrl: compressedDataUrl })
      pushToast({ type: 'success', message: dict.toasts.preferencesSaved })
    } catch {
      const reader = new FileReader()
      reader.onload = () => {
        if (typeof reader.result === 'string') {
          void savePreferences({ customBackgroundDataUrl: reader.result })
          pushToast({ type: 'success', message: dict.toasts.preferencesSaved })
        }
      }
      reader.readAsDataURL(file)
    }
  }

  const handleSaveApiAndCookies = async () => {
    await savePreferences({
      steamWebApiKey: apiKeyDraft.trim() || null,
      steamSessionIdCookie: sessionIdDraft.trim() || null,
      steamLoginSecureCookie: loginSecureDraft.trim() || null,
    })
    if (account && customStatusDraft !== (account.customStatus ?? '')) {
      await setPersonaState(account.personaState, customStatusDraft.trim() || null)
    }
    pushToast({ type: 'success', message: dict.toasts.preferencesSaved })
  }

  const renderThemeSwatchCard = (preset: ThemePreset) => {
    const selected = prefs.theme === preset.id
    const title = lang === 'vi-VN' ? preset.nameVi : preset.nameEn
    const desc = lang === 'vi-VN' ? preset.descriptionVi : preset.descriptionEn

    return (
      <button
        key={preset.id}
        className={[
          'group relative flex cursor-pointer flex-col gap-2.5 rounded-2xl border p-3 text-left transition-all',
          selected
            ? 'border-[var(--accent)] bg-[var(--accent)]/10 ring-1 ring-[var(--accent)]/40'
            : 'border-[var(--border-default)] bg-[var(--bg-surface)] hover:border-[var(--fg-muted)]/40 hover:bg-[var(--bg-surface-hover)]',
        ].join(' ')}
        type='button'
        onClick={() => void savePreferences({ theme: preset.id })}
        onMouseEnter={() =>
          preset.category === 'animated' && setHoveredAnimatedThemeId(preset.id)
        }
        onMouseLeave={() => preset.category === 'animated' && setHoveredAnimatedThemeId(null)}
      >
        {/* 3-Stop Gradient Preview Bar */}
        <div
          className='relative flex h-11 w-full items-center justify-between overflow-hidden rounded-xl border border-white/12 px-2.5'
          style={{
            background: `linear-gradient(135deg, ${preset.swatch[0]} 0%, ${preset.swatch[1]} 52%, ${preset.swatch[2]} 100%)`,
          }}
        >
          {preset.category === 'animated' && (
            <span className='inline-flex items-center gap-1 rounded-full bg-black/55 px-2 py-0.5 font-mono text-[9px] font-bold tracking-wider text-white uppercase backdrop-blur-sm'>
              <TbSparkles size={10} />
              WebGL1
            </span>
          )}
          {selected && (
            <span className='ml-auto flex size-6 items-center justify-center rounded-full bg-white text-slate-950 shadow'>
              <TbCheck size={14} />
            </span>
          )}
        </div>

        <div className='min-w-0'>
          <div className='truncate text-xs font-bold text-[var(--fg-primary)]'>{title}</div>
          <p className='mt-0.5 line-clamp-2 text-[11px] leading-snug text-[var(--fg-muted)]'>
            {desc}
          </p>
        </div>
      </button>
    )
  }

  const previewShaderThemeId =
    hoveredAnimatedThemeId ?? (getThemePreset(prefs.theme).shaderId ? prefs.theme : 'aurora')
  const previewPreset = getThemePreset(previewShaderThemeId)
  const previewTitle = lang === 'vi-VN' ? previewPreset.nameVi : previewPreset.nameEn
  const previewDesc =
    lang === 'vi-VN' ? previewPreset.descriptionVi : previewPreset.descriptionEn

  const rawVersion = bootstrap?.engineVersion || 'Open Beta Version'
  const displayVersion = /^\d/.test(rawVersion) ? `v${rawVersion}` : rawVersion

  return (
    <Modal
      bodyClassName='!p-0 overflow-hidden'
      hideCloseButton
      isOpen={settingsOpen}
      size='cover'
      onClose={closeSettings}
    >
      <div className='flex h-full w-full flex-col overflow-hidden lg:flex-row'>
        {/* Left Navigation Rail */}
        <aside className='flex w-full shrink-0 flex-col justify-between border-b border-[var(--border-subtle)] bg-[var(--bg-chrome)]/90 p-5 lg:w-68 lg:border-r lg:border-b-0'>
          <div className='flex flex-col gap-5'>
            <div className='flex items-center justify-between'>
              <div>
                <h2 className='text-base font-extrabold text-[var(--fg-primary)]'>
                  {dict.settings.title}
                </h2>
                <a
                  className='mt-0.5 inline-flex items-center gap-1.5 text-[11px] font-medium text-[var(--fg-muted)] transition hover:text-[var(--accent)]'
                  href={AUTHOR_GITHUB_URL}
                  rel='noopener noreferrer'
                  target='_blank'
                  onClick={handleOpenAuthorGithub}
                >
                  <FaGithub className='shrink-0' size={12} />
                  <span>@uziii2208 • github.com/uziii2208</span>
                </a>
              </div>
              <button
                aria-label={dict.common.close}
                className='flex size-8 cursor-pointer items-center justify-center rounded-full bg-[var(--bg-control)] text-[var(--fg-muted)] hover:text-[var(--fg-primary)] lg:hidden'
                type='button'
                onClick={closeSettings}
              >
                <TbX size={16} />
              </button>
            </div>

            <nav className='flex flex-row gap-1.5 overflow-x-auto lg:flex-col'>
              {navTabs.map((item) => {
                const Icon = item.icon
                const active = activeTab === item.id
                return (
                  <button
                    key={item.id}
                    className={[
                      'flex h-10 shrink-0 cursor-pointer items-center gap-2.5 rounded-xl px-3.5 text-xs font-bold transition',
                      active
                        ? 'bg-[var(--accent)] text-[var(--accent-fg)] shadow-sm'
                        : 'text-[var(--fg-muted)] hover:bg-[var(--bg-surface)] hover:text-[var(--fg-primary)]',
                    ].join(' ')}
                    type='button'
                    onClick={() => setSettingsTab(item.id)}
                  >
                    <Icon size={17} />
                    <span>{item.label}</span>
                  </button>
                )
              })}
            </nav>
          </div>

          <div className='hidden flex-col gap-2 pt-4 lg:flex'>
            <div className='rounded-2xl border border-emerald-400/25 bg-emerald-500/8 p-3 text-[11px] leading-relaxed text-emerald-300'>
              <div className='font-bold'>{dict.brand.name}</div>
              <div className='mt-0.5 opacity-85'>{dict.brand.freeForever}</div>
            </div>
            <Button size='sm' variant='secondary' onClick={closeSettings}>
              {dict.common.close}
            </Button>
          </div>
        </aside>

        {/* Right Content Pane */}
        <div className='flex min-h-0 min-w-0 flex-1 flex-col overflow-y-auto bg-[var(--bg-overlay)] p-6 sm:p-8'>
          {/* Top Right Desktop Close Button */}
          <div className='mb-4 hidden items-center justify-between lg:flex'>
            <div>
              <h3 className='text-lg font-extrabold text-[var(--fg-primary)]'>
                {dict.settings.tabs[activeTab]}
              </h3>
              <p className='text-xs text-[var(--fg-muted)]'>{dict.settings.subtitle}</p>
            </div>
            <button
              aria-label={dict.common.close}
              className='inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-full border border-[var(--border-default)] bg-[var(--bg-control)] px-3.5 text-xs font-semibold text-[var(--fg-primary)] transition hover:bg-[var(--bg-control-hover)]'
              type='button'
              onClick={closeSettings}
            >
              <TbX size={15} />
              {dict.common.close}
            </button>
          </div>

          {/* TAB 1: GENERAL */}
          {activeTab === 'general' && (
            <div className='flex max-w-3xl flex-col gap-4'>
              {/* Language Choice */}
              <div className='rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-4'>
                <div className='flex flex-wrap items-center justify-between gap-4'>
                  <div>
                    <div className='text-sm font-bold text-[var(--fg-primary)]'>
                      {dict.settings.general.languageLabel}
                    </div>
                    <p className='mt-0.5 text-xs text-[var(--fg-muted)]'>
                      {dict.settings.general.languageDesc}
                    </p>
                  </div>
                  <div className='flex items-center gap-2'>
                    {(
                      [
                        { id: 'vi-VN' as const, label: '🇻🇳 Tiếng Việt' },
                        { id: 'en-US' as const, label: '🇺🇸 English' },
                      ] as const
                    ).map((opt) => (
                      <button
                        key={opt.id}
                        className={[
                          'h-9 cursor-pointer rounded-full px-4 text-xs font-bold transition',
                          lang === opt.id
                            ? 'bg-[var(--accent)] text-[var(--accent-fg)]'
                            : 'border border-[var(--border-default)] bg-[var(--bg-control)] text-[var(--fg-muted)] hover:text-[var(--fg-primary)]',
                        ].join(' ')}
                        type='button'
                        onClick={() => {
                          void setLanguage(opt.id)
                          void savePreferences({ language: opt.id })
                        }}
                      >
                        {opt.label}
                      </button>
                    ))}
                  </div>
                </div>
              </div>

              {/* Card Style Choice */}
              <div className='rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-4'>
                <div className='flex flex-wrap items-center justify-between gap-4'>
                  <div>
                    <div className='text-sm font-bold text-[var(--fg-primary)]'>
                      {dict.settings.general.cardStyleLabel}
                    </div>
                    <p className='mt-0.5 text-xs text-[var(--fg-muted)]'>
                      {dict.settings.general.cardStyleDesc}
                    </p>
                  </div>
                  <div className='flex items-center gap-2'>
                    {(
                      [
                        { id: 'cover' as const, label: dict.settings.general.cardStyleCover },
                        { id: 'banner' as const, label: dict.settings.general.cardStyleBanner },
                      ] as const
                    ).map((opt) => (
                      <button
                        key={opt.id}
                        className={[
                          'h-9 cursor-pointer rounded-full px-4 text-xs font-bold transition',
                          prefs.cardStyle === opt.id
                            ? 'bg-[var(--accent)] text-[var(--accent-fg)]'
                            : 'border border-[var(--border-default)] bg-[var(--bg-control)] text-[var(--fg-muted)] hover:text-[var(--fg-primary)]',
                        ].join(' ')}
                        type='button'
                        onClick={() => void savePreferences({ cardStyle: opt.id })}
                      >
                        {opt.label}
                      </button>
                    ))}
                  </div>
                </div>
              </div>

              {/* Behavior Toggles */}
              <div className='flex flex-col gap-4 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-4'>
                <ToggleSwitch
                  checked={prefs.antiAway}
                  description={dict.settings.general.antiAwayDesc}
                  label={dict.settings.general.antiAwayLabel}
                  onChange={(v) => void savePreferences({ antiAway: v })}
                />
                <div className='h-px bg-[var(--border-subtle)]' />
                <ToggleSwitch
                  checked={prefs.closeToTray}
                  description={dict.settings.general.closeToTrayDesc}
                  label={dict.settings.general.closeToTrayLabel}
                  onChange={(v) => void savePreferences({ closeToTray: v })}
                />
                <div className='h-px bg-[var(--border-subtle)]' />
                <ToggleSwitch
                  checked={prefs.startMinimized}
                  description={dict.settings.general.startMinimizedDesc}
                  label={dict.settings.general.startMinimizedLabel}
                  onChange={(v) => void savePreferences({ startMinimized: v })}
                />
                <div className='h-px bg-[var(--border-subtle)]' />
                <ToggleSwitch
                  checked={prefs.disableTooltips}
                  description={dict.settings.general.disableTooltipsDesc}
                  label={dict.settings.general.disableTooltipsLabel}
                  onChange={(v) => void savePreferences({ disableTooltips: v })}
                />
              </div>
            </div>
          )}

          {/* TAB 2: APPEARANCE & FONTS (100% FREE) */}
          {activeTab === 'appearance' && (
            <div className='flex flex-col gap-6'>
              <div className='flex items-center gap-2.5 rounded-2xl border border-emerald-400/35 bg-emerald-500/12 px-4 py-3 text-xs font-bold text-emerald-300'>
                <TbSparkles className='shrink-0' size={18} />
                <span>{dict.settings.appearance.freeBanner}</span>
              </div>

              {/* 10 Animated WebGL1 Signature Themes + Live Interactive WebGL Stage */}
              <div>
                <h4 className='mb-3 text-sm font-bold text-[var(--fg-primary)]'>
                  {dict.settings.appearance.animatedThemesTitle}
                </h4>

                {/* Sleek Panoramic Live WebGL Preview Stage */}
                <div className='relative mb-4 h-40 w-full overflow-hidden rounded-2xl border border-[var(--border-default)] shadow-lg'>
                  <ThemeAmbientCanvas
                    forceMotion={true}
                    fps={prefs.ambientFps ?? 30}
                    intensity={localIntensity}
                    interactive={prefs.ambientInteractive ?? true}
                    mode='preview'
                    themeId={previewShaderThemeId}
                  />

                  <div className='pointer-events-none absolute inset-x-0 bottom-0 flex flex-wrap items-end justify-between gap-3 bg-gradient-to-t from-black/88 via-black/45 to-transparent px-4 pt-8 pb-3'>
                    <div className='min-w-0'>
                      <div className='flex flex-wrap items-center gap-2'>
                        <span className='inline-flex items-center gap-1 rounded-full bg-white/15 px-2 py-0.5 font-mono text-[10px] font-bold tracking-wider text-white uppercase'>
                          <TbSparkles size={11} />
                          WebGL1 Live
                        </span>
                        <span className='truncate text-sm font-extrabold text-white drop-shadow'>
                          {previewTitle}
                        </span>
                      </div>
                      <p className='mt-0.5 line-clamp-1 text-xs text-slate-200/85'>
                        {previewDesc}
                      </p>
                    </div>

                    <span className='inline-flex shrink-0 items-center gap-1.5 rounded-full border border-white/18 bg-black/70 px-2.5 py-1 text-[11px] font-medium text-slate-200'>
                      <TbPointer className='text-[var(--accent)]' size={13} />
                      <span>
                        {lang === 'vi-VN'
                          ? 'Di chuột để tương tác • Trỏ thẻ để xem thử'
                          : 'Move mouse to interact • Hover cards to preview'}
                      </span>
                    </span>
                  </div>
                </div>

                {/* Compact WebGL Tuning Bar */}
                <div className='mb-4 flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] px-4 py-3'>
                  {/* Intensity Slider */}
                  <div className='flex min-w-[210px] flex-1 items-center gap-3'>
                    <span className='shrink-0 text-xs font-bold text-[var(--fg-primary)]'>
                      {lang === 'vi-VN' ? 'Cường độ hiệu ứng' : 'Shader Intensity'}
                    </span>
                    <input
                      aria-label='Shader Intensity'
                      className='h-1.5 flex-1 cursor-pointer accent-[var(--accent)]'
                      max={1.35}
                      min={0.3}
                      step={0.05}
                      type='range'
                      value={localIntensity}
                      onBlur={() => commitAmbientIntensity(localIntensity)}
                      onChange={(e) => setLocalIntensity(Number(e.target.value))}
                      onKeyUp={() => commitAmbientIntensity(localIntensity)}
                      onPointerUp={() => commitAmbientIntensity(localIntensity)}
                    />
                    <span className='w-11 shrink-0 text-right font-mono text-xs font-bold text-[var(--accent)] tabular-nums'>
                      {Math.round(localIntensity * 100)}%
                    </span>
                  </div>

                  {/* FPS Pills */}
                  <div className='flex items-center gap-1.5'>
                    {([24, 30, 60] as const).map((fps) => {
                      const activeFps = (prefs.ambientFps ?? 30) === fps
                      return (
                        <button
                          key={fps}
                          className={[
                            'h-7.5 cursor-pointer rounded-full px-3 font-mono text-[11px] font-bold transition',
                            activeFps
                              ? 'bg-[var(--accent)] text-[var(--accent-fg)] shadow-sm'
                              : 'border border-[var(--border-default)] bg-[var(--bg-control)] text-[var(--fg-muted)] hover:text-[var(--fg-primary)]',
                          ].join(' ')}
                          type='button'
                          onClick={() => void savePreferences({ ambientFps: fps })}
                        >
                          {fps} FPS
                        </button>
                      )
                    })}
                  </div>

                  {/* Mouse Parallax Toggle */}
                  <div className='shrink-0'>
                    <ToggleSwitch
                      checked={prefs.ambientInteractive ?? true}
                      label={lang === 'vi-VN' ? 'Tương tác chuột' : 'Mouse Parallax'}
                      size='sm'
                      onChange={(next) => void savePreferences({ ambientInteractive: next })}
                    />
                  </div>
                </div>

                <div className='grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4'>
                  {ANIMATED_THEME_PRESETS.map(renderThemeSwatchCard)}
                </div>
              </div>

              {/* 8 Static Color Themes */}
              <div>
                <h4 className='mb-3 text-sm font-bold text-[var(--fg-primary)]'>
                  {dict.settings.appearance.colorThemesTitle}
                </h4>
                <div className='grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4'>
                  {COLOR_THEME_PRESETS.map(renderThemeSwatchCard)}
                </div>
              </div>

              {/* 9 Vietnamese-Ready Self-Hosted Google Fonts */}
              <div>
                <h4 className='text-sm font-bold text-[var(--fg-primary)]'>
                  {dict.settings.appearance.fontTitle}
                </h4>
                <p className='mt-0.5 mb-3 text-xs text-[var(--fg-muted)]'>
                  {dict.settings.appearance.fontDesc}
                </p>
                <div className='grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-3'>
                  {FONT_OPTIONS.map((font) => {
                    const active = prefs.font === font.id
                    return (
                      <button
                        key={font.id}
                        className={[
                          'flex cursor-pointer flex-col gap-1 rounded-2xl border p-3.5 text-left transition',
                          active
                            ? 'border-[var(--accent)] bg-[var(--accent)]/12 ring-1 ring-[var(--accent)]/40'
                            : 'border-[var(--border-default)] bg-[var(--bg-surface)] hover:bg-[var(--bg-surface-hover)]',
                        ].join(' ')}
                        style={{ fontFamily: `var(${font.cssVar}), sans-serif` }}
                        type='button'
                        onClick={() => void savePreferences({ font: font.id })}
                      >
                        <div className='flex items-center justify-between'>
                          <span className='text-xs font-bold text-[var(--fg-primary)]'>
                            {font.label}
                          </span>
                          {active && <TbCheck className='text-[var(--accent)]' size={15} />}
                        </div>
                        <span className='truncate text-xs text-[var(--fg-muted)]'>
                          Tiếng Việt chuẩn dấu • Đạt 100% Thành tựu
                        </span>
                      </button>
                    )
                  })}
                </div>
              </div>

              {/* Custom Background Wallpaper */}
              <div className='rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-4'>
                <div className='flex flex-wrap items-center justify-between gap-4'>
                  <div>
                    <div className='text-sm font-bold text-[var(--fg-primary)]'>
                      {dict.settings.appearance.customBgTitle}
                    </div>
                    <p className='mt-0.5 max-w-xl text-xs text-[var(--fg-muted)]'>
                      {dict.settings.appearance.customBgDesc}
                    </p>
                  </div>
                  <div className='flex items-center gap-2'>
                    <input
                      ref={fileInputRef}
                      accept='image/*'
                      className='hidden'
                      type='file'
                      onChange={(e) => void handleCustomBackgroundUpload(e)}
                    />
                    <Button
                      leftIcon={<TbPhoto size={15} />}
                      size='sm'
                      variant='secondary'
                      onClick={() => fileInputRef.current?.click()}
                    >
                      {dict.settings.appearance.uploadBgButton}
                    </Button>
                    {prefs.customBackgroundDataUrl && (
                      <Button
                        leftIcon={<TbTrash size={15} />}
                        size='sm'
                        variant='danger-soft'
                        onClick={() =>
                          void savePreferences({ customBackgroundDataUrl: null })
                        }
                      >
                        {dict.settings.appearance.clearBgButton}
                      </Button>
                    )}
                  </div>
                </div>
              </div>
            </div>
          )}

          {/* TAB 2.5: DISCORD RICH PRESENCE (SPECIFIC GAME SHOWCASE) */}
          {activeTab === 'discord' && (
            <div className='flex max-w-3xl flex-col gap-5'>
              {/* Live Discord IPC Connection Banner */}
              <div
                className={[
                  'flex flex-wrap items-center justify-between gap-3 rounded-2xl border p-4',
                  bootstrap?.discordRpc?.connected
                    ? 'border-[#818cf8]/50 bg-[#5865F2]/15 text-indigo-200'
                    : 'border-[var(--border-default)] bg-[var(--bg-surface)] text-[var(--fg-muted)]',
                ].join(' ')}
              >
                <div className='flex items-center gap-3'>
                  <div className='flex size-10 shrink-0 items-center justify-center rounded-xl bg-[#5865F2]/25 text-[#818cf8]'>
                    <TbBrandDiscord size={22} />
                  </div>
                  <div>
                    <div className='text-sm font-bold text-[var(--fg-primary)]'>
                      {dict.discord.title}
                    </div>
                    <div className='mt-0.5 text-xs'>
                      {bootstrap?.discordRpc?.statusMessage || dict.common.disabled}
                    </div>
                  </div>
                </div>
                <span
                  className={[
                    'rounded-full px-3 py-1 font-mono text-xs font-bold',
                    bootstrap?.discordRpc?.connected
                      ? 'bg-emerald-400/20 text-emerald-300 border border-emerald-400/35'
                      : 'bg-[var(--bg-control)] text-[var(--fg-muted)] border border-[var(--border-default)]',
                  ].join(' ')}
                >
                  {bootstrap?.discordRpc?.connected ? dict.common.online : dict.common.offline}
                </span>
              </div>

              <div className='rounded-2xl border border-indigo-400/25 bg-[#5865F2]/8 px-4 py-3 text-xs leading-relaxed text-indigo-200/90'>
                {lang === 'vi-VN'
                  ? '💡 Tự động khớp tên in đậm & icon gốc của hơn 25.700 game trên Discord! Lưu ý: Trên ứng dụng Discord Desktop, hãy bật Cài đặt người dùng → Quyền riêng tư hoạt động (Activity Privacy) → Chia sẻ hoạt động được phát hiện (Share your detected activities) để bạn bè nhìn thấy trạng thái đang chơi trên hồ sơ.'
                  : '💡 Automatically matches the official bold title & verified icon of 25,700+ games on Discord! Tip: Ensure User Settings → Activity Privacy → Share your detected activities is enabled in Discord Desktop.'}
              </div>

              {/* Master Toggle & Button Toggle */}
              <div className='flex flex-col gap-4 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-5'>
                <ToggleSwitch
                  checked={prefs.discordRpcEnabled}
                  description={dict.discord.enableDesc}
                  label={dict.discord.enableLabel}
                  onChange={(v) => void savePreferences({ discordRpcEnabled: v })}
                />
                <div className='h-px bg-[var(--border-subtle)]' />
                <ToggleSwitch
                  checked={prefs.discordRpcShowButton}
                  label={dict.discord.showButtonLabel}
                  onChange={(v) => void savePreferences({ discordRpcShowButton: v })}
                />
              </div>

              {/* Game Selection Mode: Auto vs Pin 1 Specific Game */}
              <div className='flex flex-col gap-3.5 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-5'>
                <div className='text-sm font-bold text-[var(--fg-primary)]'>
                  {dict.discord.modeLabel}
                </div>
                <div className='flex flex-wrap items-center gap-2'>
                  {(
                    [
                      { id: 'auto' as const, label: dict.discord.modeAuto },
                      { id: 'custom' as const, label: dict.discord.modeCustom },
                    ] as const
                  ).map((opt) => (
                    <button
                      key={opt.id}
                      className={[
                        'h-9 cursor-pointer rounded-full px-4 text-xs font-bold transition',
                        prefs.discordRpcMode === opt.id
                          ? 'bg-[#5865F2] text-white shadow-[0_0_16px_rgba(88,101,242,0.45)]'
                          : 'border border-[var(--border-default)] bg-[var(--bg-control)] text-[var(--fg-muted)] hover:text-[var(--fg-primary)]',
                      ].join(' ')}
                      type='button'
                      onClick={() => void savePreferences({ discordRpcMode: opt.id })}
                    >
                      {opt.label}
                    </button>
                  ))}
                </div>

                {prefs.discordRpcMode === 'custom' && (
                  <div className='mt-1 flex flex-col gap-3'>
                    <div className='text-xs font-semibold text-[var(--fg-muted)]'>
                      {dict.discord.pickGameLabel}
                    </div>

                    <div className='relative'>
                      <TbSearch
                        className='pointer-events-none absolute top-1/2 left-3.5 -translate-y-1/2 text-[var(--fg-muted)]'
                        size={15}
                      />
                      <input
                        className='h-9.5 w-full rounded-full border border-[var(--border-default)] bg-[var(--bg-control)] pr-8 pl-9.5 text-xs text-[var(--fg-primary)] placeholder:text-[var(--fg-muted)] outline-none focus:border-[#818cf8]'
                        placeholder={dict.discord.pickGamePlaceholder}
                        type='text'
                        value={discordGameQuery}
                        onChange={(e) => setDiscordGameQuery(e.target.value)}
                      />
                      {discordGameQuery && (
                        <button
                          aria-label={dict.common.clear}
                          className='absolute top-1/2 right-2.5 flex size-5 -translate-y-1/2 cursor-pointer items-center justify-center rounded-full text-[var(--fg-muted)] hover:text-[var(--fg-primary)]'
                          type='button'
                          onClick={() => setDiscordGameQuery('')}
                        >
                          <TbX size={13} />
                        </button>
                      )}
                    </div>

                    <div className='grid max-h-56 grid-cols-1 gap-2 overflow-y-auto pr-1 sm:grid-cols-2'>
                      {(discordGameQuery.trim()
                        ? searchGames(games, discordGameQuery)
                        : games
                      )
                        .slice(0, 18)
                        .map((g) => {
                          const selected = prefs.discordRpcCustomAppId === g.appId
                          return (
                            <button
                              key={g.appId}
                              className={[
                                'flex cursor-pointer items-center justify-between gap-2.5 rounded-xl border p-2 text-left transition',
                                selected
                                  ? 'border-[#818cf8] bg-[#5865F2]/20 ring-1 ring-[#818cf8]/40'
                                  : 'border-[var(--border-default)] bg-[var(--bg-control)]/60 hover:bg-[var(--bg-control)]',
                              ].join(' ')}
                              type='button'
                              onClick={() =>
                                void savePreferences({
                                  discordRpcEnabled: true,
                                  discordRpcMode: 'custom',
                                  discordRpcCustomAppId: g.appId,
                                })
                              }
                            >
                              <div className='flex min-w-0 items-center gap-2.5'>
                                <div className='h-8 w-15 shrink-0 overflow-hidden rounded-lg'>
                                  <GameArtwork
                                    appId={g.appId}
                                    coverUrl={g.coverUrl}
                                    headerUrl={g.headerUrl}
                                    kind='header'
                                    name={g.name}
                                  />
                                </div>
                                <div className='min-w-0'>
                                  <div className='truncate text-xs font-bold text-[var(--fg-primary)]'>
                                    {g.name}
                                  </div>
                                  <div className='font-mono text-[10px] text-[var(--fg-muted)]'>
                                    #{g.appId}
                                  </div>
                                </div>
                              </div>
                              {selected && (
                                <TbCheck className='shrink-0 text-[#818cf8]' size={16} />
                              )}
                            </button>
                          )
                        })}
                    </div>
                  </div>
                )}
              </div>

              {/* Custom State Text & Optional Custom Discord App Client ID */}
              <div className='flex flex-col gap-3.5 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-5'>
                <label className='flex flex-col gap-1.5'>
                  <span className='text-xs font-bold text-[var(--fg-primary)]'>
                    {dict.discord.customStateLabel}
                  </span>
                  <input
                    className='h-10 w-full rounded-xl border border-[var(--border-default)] bg-[var(--bg-control)] px-3.5 text-xs text-[var(--fg-primary)] placeholder:text-[var(--fg-muted)] outline-none focus:border-[#818cf8]'
                    placeholder={dict.discord.customStatePlaceholder}
                    type='text'
                    value={discordStateDraft}
                    onChange={(e) => setDiscordStateDraft(e.target.value)}
                  />
                </label>

                <div className='flex flex-col gap-1.5 pt-1'>
                  <div className='flex flex-wrap items-center justify-between gap-2'>
                    <span className='text-xs font-bold text-[var(--fg-primary)]'>
                      {dict.discord.clientIdLabel}
                    </span>
                    <button
                      className='inline-flex cursor-pointer items-center gap-1 text-xs font-semibold text-[#818cf8] hover:underline'
                      type='button'
                      onClick={() =>
                        void apiClient.openExternalUrl(
                          'https://discord.com/developers/applications'
                        )
                      }
                    >
                      {dict.discord.openDevPortal}
                      <TbExternalLink size={13} />
                    </button>
                  </div>
                  <p className='text-xs leading-relaxed text-[var(--fg-muted)]'>
                    {dict.discord.clientIdDesc}
                  </p>
                  <input
                    className='h-10 w-full rounded-xl border border-[var(--border-default)] bg-[var(--bg-control)] px-3.5 font-mono text-xs text-[var(--fg-primary)] placeholder:text-[var(--fg-muted)] outline-none focus:border-[#818cf8]'
                    placeholder={dict.discord.clientIdPlaceholder}
                    type='text'
                    value={discordClientIdDraft}
                    onChange={(e) => setDiscordClientIdDraft(e.target.value)}
                  />
                </div>

                <div className='pt-1'>
                  <Button
                    variant='accent'
                    onClick={() => {
                      void savePreferences({
                        discordRpcCustomState: discordStateDraft.trim() || null,
                        discordRpcClientId: discordClientIdDraft.trim() || null,
                      })
                      pushToast({ type: 'success', message: dict.toasts.preferencesSaved })
                    }}
                  >
                    {dict.discord.saveButton}
                  </Button>
                </div>
              </div>
            </div>
          )}

          {/* TAB 3: STEAM API & COOKIES */}
          {activeTab === 'steamApi' && (
            <div className='flex max-w-2xl flex-col gap-5'>
              {/* Steam Web API Key */}
              <div className='flex flex-col gap-3 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-5'>
                <div className='flex items-center justify-between gap-2'>
                  <div className='text-sm font-bold text-[var(--fg-primary)]'>
                    {dict.settings.steamApi.webApiTitle}
                  </div>
                  <button
                    className='inline-flex cursor-pointer items-center gap-1 text-xs font-semibold text-[var(--accent)] hover:underline'
                    type='button'
                    onClick={() =>
                      void apiClient.openExternalUrl('https://steamcommunity.com/dev/apikey')
                    }
                  >
                    steamcommunity.com/dev/apikey
                    <TbExternalLink size={13} />
                  </button>
                </div>
                <p className='text-xs leading-relaxed text-[var(--fg-muted)]'>
                  {dict.settings.steamApi.webApiDesc}
                </p>
                <input
                  autoComplete='off'
                  className='h-10 w-full rounded-xl border border-[var(--border-default)] bg-[var(--bg-control)] px-3.5 font-mono text-xs text-[var(--fg-primary)] placeholder:text-[var(--fg-muted)] outline-none focus:border-[var(--accent)]'
                  placeholder={dict.settings.steamApi.webApiPlaceholder}
                  type='password'
                  value={apiKeyDraft}
                  onChange={(e) => setApiKeyDraft(e.target.value)}
                />
              </div>

              {/* Steam Community Cookies */}
              <div className='flex flex-col gap-3 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-5'>
                <div className='text-sm font-bold text-[var(--fg-primary)]'>
                  {dict.settings.steamApi.cookiesTitle}
                </div>
                <p className='text-xs leading-relaxed text-[var(--fg-muted)]'>
                  {dict.settings.steamApi.cookiesDesc}
                </p>

                <label className='flex flex-col gap-1.5'>
                  <span className='text-xs font-semibold text-[var(--fg-muted)]'>
                    {dict.settings.steamApi.sessionIdLabel}
                  </span>
                  <input
                    autoComplete='off'
                    className='h-10 w-full rounded-xl border border-[var(--border-default)] bg-[var(--bg-control)] px-3.5 font-mono text-xs text-[var(--fg-primary)] placeholder:text-[var(--fg-muted)] outline-none focus:border-[var(--accent)]'
                    placeholder={dict.settings.steamApi.sessionIdPlaceholder}
                    type='password'
                    value={sessionIdDraft}
                    onChange={(e) => setSessionIdDraft(e.target.value)}
                  />
                </label>

                <label className='flex flex-col gap-1.5'>
                  <span className='text-xs font-semibold text-[var(--fg-muted)]'>
                    {dict.settings.steamApi.loginSecureLabel}
                  </span>
                  <input
                    autoComplete='off'
                    className='h-10 w-full rounded-xl border border-[var(--border-default)] bg-[var(--bg-control)] px-3.5 font-mono text-xs text-[var(--fg-primary)] placeholder:text-[var(--fg-muted)] outline-none focus:border-[var(--accent)]'
                    placeholder={dict.settings.steamApi.loginSecurePlaceholder}
                    type='password'
                    value={loginSecureDraft}
                    onChange={(e) => setLoginSecureDraft(e.target.value)}
                  />
                </label>
              </div>

              {/* Custom Steam Rich Presence Status */}
              {account && (
                <div className='flex flex-col gap-2.5 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-5'>
                  <div className='text-sm font-bold text-[var(--fg-primary)]'>
                    {dict.persona.label}
                  </div>
                  <input
                    className='h-10 w-full rounded-xl border border-[var(--border-default)] bg-[var(--bg-control)] px-3.5 text-xs text-[var(--fg-primary)] placeholder:text-[var(--fg-muted)] outline-none focus:border-[var(--accent)]'
                    placeholder={dict.persona.customStatusPlaceholder}
                    type='text'
                    value={customStatusDraft}
                    onChange={(e) => setCustomStatusDraft(e.target.value)}
                  />
                </div>
              )}

              <div className='flex flex-wrap items-center gap-2.5'>
                <Button variant='accent' onClick={() => void handleSaveApiAndCookies()}>
                  {dict.settings.steamApi.saveButton}
                </Button>
                <Button
                  variant='danger-soft'
                  onClick={() => {
                    setApiKeyDraft('')
                    setSessionIdDraft('')
                    setLoginSecureDraft('')
                    void savePreferences({
                      steamWebApiKey: null,
                      steamSessionIdCookie: null,
                      steamLoginSecureCookie: null,
                    })
                  }}
                >
                  {dict.settings.steamApi.clearButton}
                </Button>
              </div>
            </div>
          )}

          {/* TAB 4: FAQ */}
          {activeTab === 'faq' && (
            <div className='flex max-w-3xl flex-col gap-2.5'>
              {dict.settings.faq.items.map((item, idx) => {
                const open = openFaqIdx === idx
                return (
                  <div
                    key={idx}
                    className='overflow-hidden rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)]'
                  >
                    <button
                      className='flex w-full cursor-pointer items-center justify-between gap-3 p-4 text-left text-sm font-bold text-[var(--fg-primary)] transition hover:bg-[var(--bg-surface-hover)]'
                      type='button'
                      onClick={() => setOpenFaqIdx(open ? -1 : idx)}
                    >
                      <span>{item.q}</span>
                      <TbChevronDown
                        className={`shrink-0 text-[var(--fg-muted)] transition-transform ${
                          open ? 'rotate-180' : ''
                        }`}
                        size={18}
                      />
                    </button>
                    {open && (
                      <div className='border-t border-[var(--border-subtle)] px-4 py-3.5 text-xs leading-relaxed text-[var(--fg-muted)] sm:text-sm'>
                        {item.a}
                      </div>
                    )}
                  </div>
                )
              })}
            </div>
          )}

          {/* TAB 5: ABOUT (@uziii2208) */}
          {activeTab === 'about' && (
            <div className='flex max-w-2xl flex-col gap-5'>
              <div className='conic-glow-card flex flex-col gap-4 rounded-3xl p-6'>
                <div className='flex items-center gap-4'>
                  <UziiiLogoMark size={52} />
                  <div>
                    <div className='flex flex-wrap items-center gap-2'>
                      <h4
                        className='text-xl font-extrabold tracking-tight text-[var(--fg-primary)]'
                        style={{ fontFamily: 'var(--font-display)' }}
                      >
                        {dict.brand.name}
                      </h4>
                      <span className='rounded-full bg-[var(--accent)]/20 px-2.5 py-0.5 font-mono text-xs font-bold text-[var(--accent)]'>
                        {displayVersion}
                      </span>
                    </div>
                    <div className='mt-1 flex flex-wrap items-center gap-2'>
                      <p className='text-sm font-bold text-[var(--fg-primary)]'>
                        {dict.settings.about.author}
                      </p>
                      <a
                        className='inline-flex items-center gap-1.5 text-xs font-bold text-[var(--accent)] transition hover:underline'
                        href={AUTHOR_GITHUB_URL}
                        rel='noopener noreferrer'
                        target='_blank'
                        onClick={handleOpenAuthorGithub}
                      >
                        <FaGithub size={13} />
                        <span>@uziii2208 • github.com/uziii2208</span>
                      </a>
                    </div>
                  </div>
                </div>

                <p className='text-xs leading-relaxed text-[var(--fg-muted)] sm:text-sm'>
                  {dict.settings.about.description}
                </p>

                <div className='flex flex-wrap items-center gap-2.5'>
                  <a
                    className='inline-flex h-9.5 items-center gap-2 rounded-full border border-[var(--accent)]/45 bg-[var(--accent)]/15 px-4 text-xs font-bold text-[var(--fg-primary)] shadow-sm transition hover:border-[var(--accent)] hover:bg-[var(--accent)] hover:text-[var(--accent-fg)]'
                    href={AUTHOR_GITHUB_URL}
                    rel='noopener noreferrer'
                    target='_blank'
                    onClick={handleOpenAuthorGithub}
                  >
                    <FaGithub size={15} />
                    <span>@uziii2208 • github.com/uziii2208</span>
                    <TbExternalLink size={13} />
                  </a>
                </div>

                <div className='flex flex-col gap-2 pt-1'>
                  {dict.settings.about.pillars.map((pillar, i) => (
                    <div
                      key={i}
                      className='flex items-start gap-2.5 rounded-xl border border-[var(--border-default)] bg-[var(--bg-surface)]/80 px-3.5 py-2.5 text-xs text-[var(--fg-primary)]'
                    >
                      <TbCheck className='mt-0.5 shrink-0 text-emerald-400' size={15} />
                      <span>{pillar}</span>
                    </div>
                  ))}
                </div>

                <div className='flex flex-wrap items-center justify-between gap-2 border-t border-[var(--border-subtle)] pt-3 text-xs text-[var(--fg-muted)]'>
                  <span className='font-mono font-semibold'>
                    {dict.settings.about.licenseBadge}
                  </span>
                  <span className='inline-flex items-center gap-1.5 font-mono'>
                    <span
                      className={`size-2 rounded-full ${
                        engineOnline ? 'bg-emerald-400' : 'bg-amber-400'
                      }`}
                    />
                    .NET 10 SteamKit2 Engine
                  </span>
                </div>
              </div>
            </div>
          )}
        </div>
      </div>
    </Modal>
  )
}

export default SettingsOverlay
