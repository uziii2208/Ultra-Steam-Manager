// Copyright (c) 2026 @uziii2208 — MIT License
// Instant Vietnamese Accent-Insensitive Global Search Command Palette (Ctrl+K)

import React, { useEffect, useMemo, useRef, useState } from 'react'
import { TbPlayerPlay, TbPlayerStop, TbSearch, TbTrophy } from 'react-icons/tb'
import { Button, GameArtwork, Modal } from '@/components/ui'
import { useI18n } from '@/i18n'
import { searchGames } from '@/lib/search'
import { useAppStore } from '@/stores/appStore'

export function GlobalSearchModal() {
  const { dict } = useI18n()
  const open = useAppStore((s) => s.searchModalOpen)
  const setOpen = useAppStore((s) => s.setSearchModalOpen)
  const games = useAppStore((s) => s.games)
  const bootstrap = useAppStore((s) => s.bootstrap)
  const toggleIdle = useAppStore((s) => s.toggleIdle)
  const openSam = useAppStore((s) => s.openSam)
  const [query, setQuery] = useState('')
  const inputRef = useRef<HTMLInputElement | null>(null)

  useEffect(() => {
    if (open) {
      setQuery('')
      window.setTimeout(() => inputRef.current?.focus(), 40)
    }
  }, [open])

  const results = useMemo(() => searchGames(games, query).slice(0, 24), [games, query])
  const idlingIds = new Set(bootstrap?.idling.activeAppIds ?? [])

  return (
    <Modal isOpen={open} size='lg' title={dict.nav.quickSearch} onClose={() => setOpen(false)}>
      <div className='flex flex-col gap-3'>
        <div className='flex items-center gap-2.5 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-control)] px-3.5 py-2.5 focus-within:border-[var(--accent)]'>
          <TbSearch className='shrink-0 text-[var(--accent)]' size={18} />
          <input
            ref={inputRef}
            className='w-full bg-transparent text-sm text-[var(--fg-primary)] outline-none placeholder:text-[var(--fg-muted)]'
            placeholder={dict.games.searchPlaceholder}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>

        <div className='max-h-[55vh] overflow-y-auto pr-1'>
          {results.length === 0 ? (
            <div className='py-12 text-center text-sm text-[var(--fg-muted)]'>
              {dict.games.emptySearchTitle}
            </div>
          ) : (
            <div className='flex flex-col gap-1.5'>
              {results.map((game) => {
                const isIdling = idlingIds.has(game.appId)
                return (
                  <div
                    key={game.appId}
                    className='flex items-center justify-between gap-3 rounded-xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-2 transition hover:border-[var(--accent)]/45 hover:bg-[var(--bg-surface-hover)]'
                  >
                    <div className='flex min-w-0 items-center gap-3'>
                      <div className='aspect-[460/215] w-24 shrink-0 overflow-hidden rounded-lg'>
                        <GameArtwork
                          appId={game.appId}
                          coverUrl={game.coverUrl}
                          headerUrl={game.headerUrl}
                          kind='header'
                          name={game.name}
                        />
                      </div>
                      <div className='min-w-0'>
                        <div className='truncate text-sm font-semibold text-[var(--fg-primary)]'>
                          {game.name}
                        </div>
                        <div className='font-mono text-xs text-[var(--fg-muted)] tabular-nums'>
                          AppID {game.appId} • {(game.playtimeMinutes / 60).toFixed(1)}h
                        </div>
                      </div>
                    </div>

                    <div className='flex shrink-0 items-center gap-1.5'>
                      <Button
                        leftIcon={isIdling ? <TbPlayerStop size={14} /> : <TbPlayerPlay size={14} />}
                        size='sm'
                        variant={isIdling ? 'danger-soft' : 'secondary'}
                        onClick={() => void toggleIdle(game.appId, game.name)}
                      >
                        {isIdling ? dict.games.idleStop : dict.games.idleStart}
                      </Button>
                      <Button
                        leftIcon={<TbTrophy size={14} />}
                        size='sm'
                        variant='primary'
                        onClick={() => {
                          setOpen(false)
                          openSam({ appId: game.appId, name: game.name })
                        }}
                      >
                        SAM
                      </Button>
                    </div>
                  </div>
                )
              })}
            </div>
          )}
        </div>
      </div>
    </Modal>
  )
}
