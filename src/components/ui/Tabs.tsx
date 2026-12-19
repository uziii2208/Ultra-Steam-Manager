'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Keyboard-Accessible Segmented Pill & Underline Tabs Primitive

import React, { useRef } from 'react'

export interface TabItem<T extends string = string> {
  id: T
  label: React.ReactNode
  icon?: React.ReactNode
  badge?: React.ReactNode
  disabled?: boolean
}

export interface TabsProps<T extends string = string> {
  items: readonly TabItem<T>[]
  activeId?: T
  value?: T
  onChange: (id: T) => void
  variant?: 'pills' | 'underline'
  size?: 'sm' | 'md'
  fullWidth?: boolean
  className?: string
}

export function Tabs<T extends string = string>({
  items,
  activeId,
  value,
  onChange,
  variant = 'pills',
  size = 'md',
  fullWidth = false,
  className = '',
}: TabsProps<T>) {
  const currentId = (activeId ?? value ?? items[0]?.id) as T
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([])

  const handleKeyDown = (event: React.KeyboardEvent<HTMLButtonElement>, index: number) => {
    const enabledIndices = items
      .map((item, idx) => (item.disabled ? -1 : idx))
      .filter((idx) => idx >= 0)
    if (enabledIndices.length === 0) return

    const pos = enabledIndices.indexOf(index)
    let nextIdx = -1

    if (event.key === 'ArrowRight') {
      nextIdx = enabledIndices[(pos + 1) % enabledIndices.length]
    } else if (event.key === 'ArrowLeft') {
      nextIdx = enabledIndices[(pos - 1 + enabledIndices.length) % enabledIndices.length]
    } else if (event.key === 'Home') {
      nextIdx = enabledIndices[0]
    } else if (event.key === 'End') {
      nextIdx = enabledIndices[enabledIndices.length - 1]
    }

    if (nextIdx >= 0) {
      event.preventDefault()
      const target = items[nextIdx]
      if (target && !target.disabled) {
        onChange(target.id)
        tabRefs.current[nextIdx]?.focus()
      }
    }
  }

  if (variant === 'underline') {
    return (
      <div
        role="tablist"
        className={`flex items-center gap-1 border-b border-[var(--border-subtle)] ${fullWidth ? 'w-full' : ''} ${className}`.trim()}
      >
        {items.map((item, idx) => {
          const isActive = item.id === currentId
          return (
            <button
              key={item.id}
              ref={(el) => {
                tabRefs.current[idx] = el
              }}
              type="button"
              role="tab"
              aria-selected={isActive}
              tabIndex={isActive ? 0 : -1}
              disabled={item.disabled}
              onClick={() => !item.disabled && onChange(item.id)}
              onKeyDown={(e) => handleKeyDown(e, idx)}
              className={[
                'app-no-drag relative inline-flex items-center justify-center gap-2 border-b-2 px-3.5 transition-colors',
                size === 'sm' ? 'py-2 text-xs' : 'py-2.5 text-sm',
                fullWidth ? 'flex-1' : '',
                isActive
                  ? 'border-[var(--accent)] font-semibold text-[var(--fg-primary)]'
                  : 'border-transparent font-medium text-[var(--fg-muted)] hover:text-[var(--fg-primary)]',
                'disabled:pointer-events-none disabled:opacity-40',
                'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent)]/70',
              ]
                .filter(Boolean)
                .join(' ')}
            >
              {item.icon && <span className="inline-flex shrink-0">{item.icon}</span>}
              <span>{item.label}</span>
              {item.badge !== undefined && item.badge !== null && (
                <span className="rounded-full bg-[var(--bg-control)] px-1.5 py-0.5 text-[11px] font-mono tabular-nums text-[var(--fg-muted)]">
                  {item.badge}
                </span>
              )}
            </button>
          )
        })}
      </div>
    )
  }

  return (
    <div
      role="tablist"
      className={[
        'inline-flex items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--bg-chrome)] p-1',
        fullWidth ? 'flex w-full' : '',
        className,
      ]
        .filter(Boolean)
        .join(' ')}
    >
      {items.map((item, idx) => {
        const isActive = item.id === currentId
        return (
          <button
            key={item.id}
            ref={(el) => {
              tabRefs.current[idx] = el
            }}
            type="button"
            role="tab"
            aria-selected={isActive}
            tabIndex={isActive ? 0 : -1}
            disabled={item.disabled}
            onClick={() => !item.disabled && onChange(item.id)}
            onKeyDown={(e) => handleKeyDown(e, idx)}
            className={[
              'app-no-drag inline-flex items-center justify-center gap-1.5 rounded-full transition-all duration-150',
              size === 'sm' ? 'h-7.5 px-3 text-xs' : 'h-8.5 px-4 text-xs sm:text-sm',
              fullWidth ? 'flex-1' : '',
              isActive
                ? 'bg-[var(--bg-control)] font-semibold text-[var(--fg-primary)] shadow-sm ring-1 ring-[var(--border-default)]'
                : 'font-medium text-[var(--fg-muted)] hover:bg-[var(--bg-surface)]/70 hover:text-[var(--fg-primary)]',
              'disabled:pointer-events-none disabled:opacity-40',
              'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent)]/75',
            ]
              .filter(Boolean)
              .join(' ')}
          >
            {item.icon && <span className="inline-flex shrink-0">{item.icon}</span>}
            <span className="truncate">{item.label}</span>
            {item.badge !== undefined && item.badge !== null && (
              <span
                className={[
                  'rounded-full px-1.5 py-0.2 text-[11px] font-mono tabular-nums',
                  isActive
                    ? 'bg-[var(--accent)]/20 text-[var(--accent)]'
                    : 'bg-[var(--bg-surface)] text-[var(--fg-muted)]',
                ].join(' ')}
              >
                {item.badge}
              </span>
            )}
          </button>
        )
      })}
    </div>
  )
}

export default Tabs
