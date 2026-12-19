'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Accessible Obsidian Glass SelectDropdown Primitive with Portal Menu Positioning

import React, { useCallback, useEffect, useId, useRef, useState } from 'react'
import { createPortal } from 'react-dom'

export interface SelectOption<T extends string = string> {
  value: T
  label: React.ReactNode
  description?: React.ReactNode
  icon?: React.ReactNode
  disabled?: boolean
}

export interface SelectDropdownProps<T extends string = string> {
  options: readonly SelectOption<T>[]
  value: T
  onChange: (value: T) => void
  label?: React.ReactNode
  placeholder?: string
  size?: 'sm' | 'md'
  disabled?: boolean
  className?: string
}

export function SelectDropdown<T extends string = string>({
  options,
  value,
  onChange,
  label,
  placeholder = 'Chọn...',
  size = 'md',
  disabled = false,
  className = '',
}: SelectDropdownProps<T>) {
  const listboxId = useId()
  const triggerRef = useRef<HTMLButtonElement | null>(null)
  const menuRef = useRef<HTMLDivElement | null>(null)

  const [mounted, setMounted] = useState(false)
  const [open, setOpen] = useState(false)
  const [highlightedIdx, setHighlightedIdx] = useState<number>(-1)
  const [menuStyle, setMenuStyle] = useState<React.CSSProperties>({})

  const selectedOption = options.find((opt) => opt.value === value)

  useEffect(() => {
    setMounted(true)
  }, [])

  const updateMenuCoords = useCallback(() => {
    const trigger = triggerRef.current
    if (!trigger || typeof window === 'undefined') return
    const rect = trigger.getBoundingClientRect()
    const spaceBelow = window.innerHeight - rect.bottom
    const flipUp = spaceBelow < 220 && rect.top > 240

    setMenuStyle({
      position: 'fixed',
      left: Math.max(8, Math.min(rect.left, window.innerWidth - Math.max(rect.width, 180) - 8)),
      minWidth: Math.max(rect.width, 180),
      maxWidth: Math.min(360, window.innerWidth - 16),
      ...(flipUp
        ? { bottom: window.innerHeight - rect.top + 6 }
        : { top: rect.bottom + 6 }),
    })
  }, [])

  useEffect(() => {
    if (!open) return
    updateMenuCoords()

    const currentIdx = options.findIndex((o) => o.value === value && !o.disabled)
    setHighlightedIdx(currentIdx >= 0 ? currentIdx : options.findIndex((o) => !o.disabled))

    const onPointerDown = (event: MouseEvent) => {
      const target = event.target as Node
      if (
        triggerRef.current &&
        !triggerRef.current.contains(target) &&
        menuRef.current &&
        !menuRef.current.contains(target)
      ) {
        setOpen(false)
      }
    }

    const onWindowChange = () => updateMenuCoords()

    window.addEventListener('mousedown', onPointerDown)
    window.addEventListener('resize', onWindowChange, { passive: true })
    window.addEventListener('scroll', onWindowChange, { passive: true, capture: true })

    return () => {
      window.removeEventListener('mousedown', onPointerDown)
      window.removeEventListener('resize', onWindowChange)
      window.removeEventListener('scroll', onWindowChange, { capture: true })
    }
  }, [open, options, value, updateMenuCoords])

  const handleKeyDown = (event: React.KeyboardEvent<HTMLButtonElement>) => {
    if (disabled) return
    if (!open) {
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp' || event.key === 'Enter' || event.key === ' ') {
        event.preventDefault()
        setOpen(true)
      }
      return
    }

    if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      setOpen(false)
      return
    }

    const enabledIndices = options
      .map((opt, idx) => (opt.disabled ? -1 : idx))
      .filter((idx) => idx >= 0)
    if (enabledIndices.length === 0) return

    const pos = enabledIndices.indexOf(highlightedIdx)

    if (event.key === 'ArrowDown') {
      event.preventDefault()
      setHighlightedIdx(enabledIndices[(pos + 1) % enabledIndices.length])
    } else if (event.key === 'ArrowUp') {
      event.preventDefault()
      setHighlightedIdx(enabledIndices[(pos - 1 + enabledIndices.length) % enabledIndices.length])
    } else if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault()
      const chosen = options[highlightedIdx]
      if (chosen && !chosen.disabled) {
        onChange(chosen.value)
        setOpen(false)
      }
    }
  }

  return (
    <div className={`inline-flex flex-col gap-1.5 ${className}`.trim()}>
      {label && (
        <span className="text-xs font-medium text-[var(--fg-muted)]">{label}</span>
      )}

      <button
        ref={triggerRef}
        type="button"
        disabled={disabled}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listboxId : undefined}
        onClick={() => !disabled && setOpen((prev) => !prev)}
        onKeyDown={handleKeyDown}
        className={[
          'app-no-drag inline-flex w-full items-center justify-between gap-2.5 rounded-full border transition-colors',
          'border-[var(--border-default)] bg-[var(--bg-control)] text-[var(--fg-primary)] hover:bg-[var(--bg-control-hover)]',
          'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent)]/75',
          'disabled:pointer-events-none disabled:opacity-45',
          size === 'sm' ? 'h-8 px-3.5 text-xs' : 'h-9.5 px-4 text-sm',
        ].join(' ')}
      >
        <span className="flex min-w-0 items-center gap-2 truncate">
          {selectedOption?.icon && (
            <span className="inline-flex shrink-0">{selectedOption.icon}</span>
          )}
          <span className="truncate">
            {selectedOption ? selectedOption.label : placeholder}
          </span>
        </span>

        <svg
          className={`h-4 w-4 shrink-0 text-[var(--fg-muted)] transition-transform duration-150 ${open ? 'rotate-180' : ''}`}
          viewBox="0 0 20 20"
          fill="none"
          aria-hidden="true"
        >
          <path
            d="M5.5 7.75L10 12.25L14.5 7.75"
            stroke="currentColor"
            strokeWidth="1.6"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      </button>

      {mounted &&
        open &&
        createPortal(
          <div
            ref={menuRef}
            id={listboxId}
            role="listbox"
            style={menuStyle}
            className="animate-modal-enter z-[80] max-h-72 overflow-y-auto rounded-xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-1.5 shadow-[0_20px_50px_rgba(0,0,0,0.68)]"
          >
            {options.map((option, idx) => {
              const isSelected = option.value === value
              const isHighlighted = idx === highlightedIdx

              return (
                <button
                  key={option.value}
                  type="button"
                  role="option"
                  aria-selected={isSelected}
                  disabled={option.disabled}
                  onMouseEnter={() => !option.disabled && setHighlightedIdx(idx)}
                  onClick={() => {
                    if (!option.disabled) {
                      onChange(option.value)
                      setOpen(false)
                      triggerRef.current?.focus()
                    }
                  }}
                  className={[
                    'flex w-full items-center justify-between gap-3 rounded-lg px-3 py-2 text-left text-sm transition-colors',
                    isSelected
                      ? 'bg-[var(--accent)]/15 font-semibold text-[var(--fg-primary)]'
                      : isHighlighted
                        ? 'bg-[var(--bg-control)] text-[var(--fg-primary)]'
                        : 'text-[var(--fg-primary)]/90 hover:bg-[var(--bg-control)]',
                    'disabled:pointer-events-none disabled:opacity-40',
                  ].join(' ')}
                >
                  <span className="flex min-w-0 items-center gap-2.5">
                    {option.icon && (
                      <span className="inline-flex shrink-0">{option.icon}</span>
                    )}
                    <span className="min-w-0">
                      <span className="block truncate">{option.label}</span>
                      {option.description && (
                        <span className="block truncate text-xs font-normal text-[var(--fg-muted)]">
                          {option.description}
                        </span>
                      )}
                    </span>
                  </span>

                  {isSelected && (
                    <svg
                      className="h-4 w-4 shrink-0 text-[var(--accent)]"
                      viewBox="0 0 20 20"
                      fill="none"
                      aria-hidden="true"
                    >
                      <path
                        d="M4.5 10.5l3.5 3.5 7.5-7.5"
                        stroke="currentColor"
                        strokeWidth="1.9"
                        strokeLinecap="round"
                        strokeLinejoin="round"
                      />
                    </svg>
                  )}
                </button>
              )
            })}
          </div>,
          document.body
        )}
    </div>
  )
}

export default SelectDropdown
