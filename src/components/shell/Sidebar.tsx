// Copyright (c) 2026 @uziii2208 — MIT License
// Collapsible Obsidian Navigation Rail with Live Telemetry Mini-HUD & Multi-Account Switcher

import React, { useState } from 'react'
import { FaGithub } from 'react-icons/fa'
import {
  TbAward,
  TbBrandDiscord,
  TbCards,
  TbChevronLeft,
  TbChevronRight,
  TbDeviceGamepad2,
  TbGift,
  TbHeart,
  TbHourglassHigh,
  TbLogout,
  TbPlayerPlay,
  TbSettings,
  TbSparkles,
} from 'react-icons/tb'
import { Tooltip } from '@/components/ui'
import { useI18n } from '@/i18n'
import { apiClient } from '@/lib/apiClient'
import { useAppStore, type AppRoute } from '@/stores/appStore'
import type { PersonaStateOption } from '@/types/api'

const PERSONA_STATES: PersonaStateOption[] = [
  'Online',
  'Away',
  'Busy',
  'LookingToPlay',
  'LookingToTrade',
  'Invisible',
]

export function Sidebar() {
  const { dict } = useI18n()
  const bootstrap = useAppStore((s) => s.bootstrap)
  const activeRoute = useAppStore((s) => s.activeRoute)
  const setActiveRoute = useAppStore((s) => s.setActiveRoute)
  const collapsed = useAppStore((s) => s.sidebarCollapsed)
  const toggleSidebar = useAppStore((s) => s.toggleSidebar)
  const openSettings = useAppStore((s) => s.openSettings)
  const logoutAccount = useAppStore((s) => s.logoutAccount)
  const setPersonaState = useAppStore((s) => s.setPersonaState)
  const refreshBootstrap = useAppStore((s) => s.refreshBootstrap)
  const loadGames = useAppStore((s) => s.loadGames)
  const [accountMenuOpen, setAccountMenuOpen] = useState(false)

  const account = bootstrap?.activeAccount
  const idlingCount = bootstrap?.idling.activeAppIds.length ?? 0
  const favCount = bootstrap?.favorites.length ?? 0
  const freeCount = bootstrap?.freeGiveawayCount ?? 0
  const discordRpc = bootstrap?.discordRpc
  const isDiscordActive = Boolean(discordRpc?.enabled && discordRpc?.connected)
  const isFarming = Boolean(bootstrap?.cardFarmer.isRunning)
  const isUnlocking = Boolean(bootstrap?.timedUnlocker.isRunning)
  const isIdling = idlingCount > 0

  const navGroups: {
    id: string
    items: {
      route: AppRoute
      label: string
      icon: React.ComponentType<{ size?: number; className?: string }>
      running?: boolean
      count?: number
    }[]
  }[] = [
    {
      id: 'library',
      items: [
        { route: 'games', label: dict.nav.games, icon: TbDeviceGamepad2 },
        {
          route: 'free-games',
          label: dict.nav.freeGames,
          icon: TbGift,
          running: freeCount > 0,
          count: freeCount > 0 ? freeCount : undefined,
        },
        {
          route: 'idling',
          label: dict.nav.idling,
          icon: TbPlayerPlay,
          running: isIdling,
          count: idlingCount > 0 ? idlingCount : undefined,
        },
        {
          route: 'favorites',
          label: dict.nav.favorites,
          icon: TbHeart,
          count: favCount > 0 ? favCount : undefined,
        },
      ],
    },
    {
      id: 'automation',
      items: [
        {
          route: 'card-farming',
          label: dict.nav.cardFarming,
          icon: TbCards,
          running: isFarming,
        },
        {
          route: 'timed-unlocker',
          label: dict.nav.timedUnlocker,
          icon: TbAward,
          running: isUnlocking,
        },
        {
          route: 'auto-idle',
          label: dict.nav.autoIdle,
          icon: TbHourglassHigh,
        },
      ],
    },
  ]

  return (
    <aside
      className={`relative z-30 flex h-screen shrink-0 flex-col border-r border-[var(--border-default)] bg-[var(--bg-chrome)]/95 pt-14 backdrop-blur-md transition-[width] duration-200 ${
        collapsed ? 'w-16' : 'w-64'
      }`}
    >
      {/* Navigation Sections */}
      <nav className='flex flex-1 flex-col gap-5 overflow-y-auto overflow-x-hidden px-2.5 pt-5 pb-3'>
        {navGroups.map((group) => (
          <div key={group.id} className='flex flex-col gap-1'>
            {group.items.map((item) => {
              const Icon = item.icon
              const isActive = activeRoute === item.route
              const btn = (
                <button
                  key={item.route}
                  className={`group relative flex h-10 w-full cursor-pointer items-center rounded-xl px-3 text-sm font-semibold transition-all ${
                    collapsed ? 'justify-center px-0' : 'justify-between'
                  } ${
                    isActive
                      ? 'bg-[var(--bg-control)] text-[var(--fg-primary)] shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]'
                      : 'text-[var(--fg-muted)] hover:bg-[var(--bg-surface-hover)] hover:text-[var(--fg-primary)]'
                  }`}
                  type='button'
                  onClick={() => setActiveRoute(item.route)}
                >
                  {isActive && (
                    <span
                      aria-hidden
                      className='absolute top-2 bottom-2 left-0 w-1 rounded-r-full bg-[var(--accent)]'
                    />
                  )}
                  <span className='flex min-w-0 items-center gap-3'>
                    <Icon
                      className={`shrink-0 transition-colors ${
                        isActive
                          ? 'text-[var(--accent)]'
                          : item.running
                            ? 'text-emerald-400'
                            : 'text-[var(--fg-muted)] group-hover:text-[var(--fg-primary)]'
                      }`}
                      size={19}
                    />
                    {!collapsed && <span className='truncate'>{item.label}</span>}
                  </span>

                  {!collapsed && (
                    <span className='flex shrink-0 items-center gap-1.5'>
                      {item.count !== undefined && (
                        <span className='rounded-full bg-[var(--bg-tertiary)] px-1.5 py-0.5 font-mono text-[10px] font-bold text-[var(--fg-primary)] tabular-nums'>
                          {item.count}
                        </span>
                      )}
                      {item.running && (
                        <span className='relative flex size-2'>
                          <span className='absolute inline-flex h-full w-full animate-ping rounded-full bg-emerald-400 opacity-75' />
                          <span className='relative inline-flex size-2 rounded-full bg-emerald-400' />
                        </span>
                      )}
                    </span>
                  )}
                </button>
              )

              return collapsed ? (
                <Tooltip key={item.route} content={item.label} placement='right'>
                  {btn}
                </Tooltip>
              ) : (
                btn
              )
            })}
          </div>
        ))}
      </nav>

      {/* Live Telemetry Mini-HUD when any runner or Discord RPC is active */}
      {!collapsed && (isIdling || isFarming || isUnlocking || isDiscordActive) && (
        <div className='mx-2.5 mb-2.5 flex flex-col gap-1.5 rounded-xl border border-emerald-400/25 bg-emerald-500/8 p-2.5'>
          <div className='flex items-center gap-2 px-1'>
            <span className='relative flex size-2 shrink-0'>
              <span className='absolute inline-flex h-full w-full animate-ping rounded-full bg-emerald-400 opacity-75' />
              <span className='relative inline-flex size-2 rounded-full bg-emerald-400' />
            </span>
            <span className='truncate text-[10px] font-bold tracking-wider text-emerald-300 uppercase'>
              {dict.common.active}
            </span>
          </div>
          <div className='flex flex-col gap-0.5'>
            {isIdling && (
              <button
                className='flex cursor-pointer items-center justify-between rounded-lg px-2 py-1 text-xs font-medium text-[var(--fg-primary)] transition hover:bg-white/6'
                type='button'
                onClick={() => setActiveRoute('idling')}
              >
                <span className='flex items-center gap-1.5 truncate'>
                  <TbPlayerPlay className='text-emerald-400' size={13} />
                  <span className='truncate'>{dict.nav.idling}</span>
                </span>
                <span className='rounded-full bg-emerald-500/18 px-1.5 py-0.5 font-mono text-[10px] font-bold text-emerald-300 tabular-nums'>
                  {idlingCount}
                </span>
              </button>
            )}
            {isFarming && (
              <button
                className='flex cursor-pointer items-center gap-1.5 rounded-lg px-2 py-1 text-xs font-medium text-[var(--fg-primary)] transition hover:bg-white/6'
                type='button'
                onClick={() => setActiveRoute('card-farming')}
              >
                <TbCards className='text-emerald-400' size={13} />
                <span className='truncate'>{dict.nav.cardFarming}</span>
              </button>
            )}
            {isUnlocking && (
              <button
                className='flex cursor-pointer items-center gap-1.5 rounded-lg px-2 py-1 text-xs font-medium text-[var(--fg-primary)] transition hover:bg-white/6'
                type='button'
                onClick={() => setActiveRoute('timed-unlocker')}
              >
                <TbAward className='text-emerald-400' size={13} />
                <span className='truncate'>{dict.nav.timedUnlocker}</span>
              </button>
            )}
            {isDiscordActive && (
              <button
                className='flex cursor-pointer items-center gap-1.5 rounded-lg px-2 py-1 text-xs font-medium text-[var(--fg-primary)] transition hover:bg-white/6'
                type='button'
                onClick={() => openSettings('discord')}
              >
                <TbBrandDiscord className='shrink-0 text-[#818cf8]' size={14} />
                <span className='truncate'>
                  {discordRpc?.activeGameName || 'Discord RPC'}
                </span>
              </button>
            )}
          </div>
        </div>
      )}

      {/* 100% Free Edition Signature Card by @uziii2208 */}
      {!collapsed && (
        <div
          className='conic-glow-card mx-2.5 mb-2.5 flex cursor-pointer flex-col gap-1.5 rounded-xl px-3 py-2.5 text-left transition hover:brightness-110'
          role='button'
          tabIndex={0}
          onClick={() => openSettings('about')}
          onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault()
              openSettings('about')
            }
          }}
        >
          <div className='flex items-center justify-between gap-1.5'>
            <div className='flex min-w-0 items-center gap-1.5 text-xs font-bold text-[var(--fg-primary)]'>
              <TbSparkles className='shrink-0 text-[var(--accent)]' size={14} />
              <span className='truncate'>Ultra Edition</span>
            </div>
            <span className='shrink-0 rounded-full bg-[var(--accent)]/20 px-2 py-0.5 font-mono text-[10px] font-bold text-[var(--accent)]'>
              MIT
            </span>
          </div>

          <div className='flex items-center gap-1.5'>
            <span className='inline-flex items-center rounded-full border border-[var(--accent)]/30 bg-[var(--accent)]/12 px-2 py-0.5 font-mono text-[10px] font-semibold text-[var(--accent)]'>
              Open Beta Version
            </span>
            <span className='truncate text-[10px] font-medium text-emerald-300/90'>100% Free</span>
          </div>

          <a
            className='inline-flex max-w-full items-center gap-1.5 truncate text-[11px] font-medium text-[var(--fg-muted)] transition hover:text-[var(--fg-primary)] hover:underline'
            href='https://github.com/uziii2208'
            rel='noopener noreferrer'
            target='_blank'
            onClick={(e) => {
              e.preventDefault()
              e.stopPropagation()
              void apiClient.openExternalUrl('https://github.com/uziii2208')
            }}
          >
            <FaGithub className='shrink-0 text-[var(--fg-primary)]' size={12} />
            <span className='truncate'>@uziii2208 • github.com/uziii2208</span>
          </a>
        </div>
      )}

      {/* User Account Footer Bar */}
      <div className='relative shrink-0 border-t border-[var(--border-default)] p-2'>
        {accountMenuOpen && account && (
          <div className='surface-glass absolute right-2 bottom-16 left-2 z-50 flex flex-col gap-2 rounded-2xl border border-[var(--border-default)] p-3'>
            <div className='text-[11px] font-bold tracking-wider text-[var(--fg-muted)] uppercase'>
              {dict.persona.label}
            </div>
            <div className='grid grid-cols-2 gap-1'>
              {PERSONA_STATES.map((st) => (
                <button
                  key={st}
                  className={`cursor-pointer rounded-lg px-2 py-1 text-left text-xs font-medium transition ${
                    account.personaState === st
                      ? 'bg-[var(--accent)] text-[var(--accent-fg)]'
                      : 'bg-[var(--bg-control)]/60 text-[var(--fg-muted)] hover:bg-[var(--bg-control-hover)] hover:text-[var(--fg-primary)]'
                  }`}
                  type='button'
                  onClick={() => void setPersonaState(st, account.customStatus)}
                >
                  {dict.persona[st]}
                </button>
              ))}
            </div>

            {bootstrap && bootstrap.savedAccounts.length > 1 && (
              <div className='mt-1 border-t border-[var(--border-default)] pt-2'>
                <div className='mb-1 text-[11px] font-bold text-[var(--fg-muted)]'>
                  {dict.signIn.savedAccounts.switch}
                </div>
                {bootstrap.savedAccounts
                  .filter((item) => item.key !== account.key)
                  .map((saved) => (
                    <button
                      key={saved.key}
                      className='flex w-full cursor-pointer items-center gap-2 rounded-lg px-2 py-1.5 text-xs hover:bg-[var(--bg-control)]'
                      type='button'
                      onClick={() => {
                        setAccountMenuOpen(false)
                        void apiClient.switchAccount(saved.key).then(async () => {
                          await refreshBootstrap(true)
                          await loadGames(false)
                        })
                      }}
                    >
                      <span className='truncate font-medium'>{saved.personaName}</span>
                    </button>
                  ))}
              </div>
            )}

            <button
              className='mt-1 flex w-full cursor-pointer items-center justify-center gap-1.5 rounded-xl bg-red-500/15 py-2 text-xs font-semibold text-red-300 transition hover:bg-red-500/25'
              type='button'
              onClick={() => {
                setAccountMenuOpen(false)
                void logoutAccount()
              }}
            >
              <TbLogout size={15} />
              {dict.signIn.savedAccounts.signOut}
            </button>
          </div>
        )}

        <div className={`flex items-center gap-1.5 ${collapsed ? 'flex-col' : ''}`}>
          <button
            className='flex min-w-0 flex-1 cursor-pointer items-center gap-2.5 rounded-xl p-1.5 text-left transition hover:bg-[var(--bg-surface-hover)]'
            type='button'
            onClick={() => setAccountMenuOpen((v) => !v)}
          >
            <div className='relative size-8.5 shrink-0 overflow-hidden rounded-full border border-[var(--border-default)] bg-[var(--bg-control)]'>
              {account?.avatarUrl ? (
                <img
                  alt={account.personaName}
                  className='h-full w-full object-cover'
                  src={account.avatarUrl}
                />
              ) : (
                <div className='flex h-full w-full items-center justify-center text-xs font-bold text-[var(--accent)]'>
                  {account?.personaName?.slice(0, 2).toUpperCase() || 'UZ'}
                </div>
              )}
              <span className='absolute right-0 bottom-0 size-2.5 rounded-full bg-emerald-400 ring-2 ring-[var(--bg-chrome)]' />
            </div>
            {!collapsed && account && (
              <div className='min-w-0 flex-1'>
                <div className='truncate text-xs font-bold text-[var(--fg-primary)]'>
                  {account.personaName}
                </div>
                <div className='truncate text-[11px] text-[var(--fg-muted)]'>
                  {dict.persona[account.personaState] || account.personaState} •{' '}
                  {account.mode === 'steamkit' ? 'Steam CM' : 'Local'}
                </div>
              </div>
            )}
          </button>

          <button
            aria-label={dict.nav.settings}
            className='flex size-9 shrink-0 cursor-pointer items-center justify-center rounded-xl text-[var(--fg-muted)] transition hover:bg-[var(--bg-surface-hover)] hover:text-[var(--fg-primary)]'
            type='button'
            onClick={() => openSettings('general')}
          >
            <TbSettings size={18} />
          </button>
        </div>
      </div>

      {/* Edge Collapse Toggle */}
      <button
        aria-label={collapsed ? dict.nav.expandSidebar : dict.nav.collapseSidebar}
        className='absolute top-20 -right-3 z-40 flex size-6 cursor-pointer items-center justify-center rounded-full border border-[var(--border-default)] bg-[var(--bg-surface)] text-[var(--fg-muted)] shadow-md transition hover:border-[var(--accent)] hover:text-[var(--fg-primary)]'
        type='button'
        onClick={toggleSidebar}
      >
        {collapsed ? <TbChevronRight size={13} /> : <TbChevronLeft size={13} />}
      </button>
    </aside>
  )
}
