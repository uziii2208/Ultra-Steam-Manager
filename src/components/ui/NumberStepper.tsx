'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Tabular Monospace NumberStepper Primitive for Intervals & Steam Stat Editing

import React, { useEffect, useId, useState } from 'react'

export interface NumberStepperProps {
  value: number
  onChange: (value: number) => void
  min?: number
  max?: number
  step?: number
  label?: React.ReactNode
  suffix?: React.ReactNode
  size?: 'sm' | 'md'
  disabled?: boolean
  className?: string
}

export function NumberStepper({
  value,
  onChange,
  min = Number.NEGATIVE_INFINITY,
  max = Number.POSITIVE_INFINITY,
  step = 1,
  label,
  suffix,
  size = 'md',
  disabled = false,
  className = '',
}: NumberStepperProps) {
  const inputId = useId()
  const [draft, setDraft] = useState<string>(String(value))

  useEffect(() => {
    setDraft(String(value))
  }, [value])

  const clamp = (num: number): number => {
    const decimals = String(step).includes('.') ? String(step).split('.')[1].length : 0
    const rounded = decimals > 0 ? Number(num.toFixed(decimals)) : Math.round(num * 1e6) / 1e6
    return Math.min(max, Math.max(min, rounded))
  }

  const commitDraft = () => {
    const parsed = Number(draft)
    if (Number.isNaN(parsed)) {
      setDraft(String(value))
      return
    }
    const next = clamp(parsed)
    setDraft(String(next))
    if (next !== value) {
      onChange(next)
    }
  }

  const adjust = (delta: number) => {
    if (disabled) return
    const next = clamp(value + delta)
    setDraft(String(next))
    onChange(next)
  }

  const canDecrement = !disabled && value > min
  const canIncrement = !disabled && value < max

  const heightClass = size === 'sm' ? 'h-8 text-xs' : 'h-9.5 text-sm'
  const btnWidthClass = size === 'sm' ? 'w-7' : 'w-8.5'

  return (
    <div className={`inline-flex flex-col gap-1.5 ${className}`.trim()}>
      {label && (
        <label htmlFor={inputId} className="text-xs font-medium text-[var(--fg-muted)]">
          {label}
        </label>
      )}

      <div
        className={[
          'app-no-drag inline-flex items-center overflow-hidden rounded-full border border-[var(--border-default)] bg-[var(--bg-control)]',
          'focus-within:ring-2 focus-within:ring-[var(--accent)]/75',
          disabled ? 'opacity-45' : '',
          heightClass,
        ]
          .filter(Boolean)
          .join(' ')}
      >
        <button
          type="button"
          disabled={!canDecrement}
          aria-label="Decrease value"
          onClick={() => adjust(-step)}
          className={`inline-flex h-full ${btnWidthClass} shrink-0 items-center justify-center text-[var(--fg-muted)] transition-colors hover:bg-[var(--bg-control-hover)] hover:text-[var(--fg-primary)] disabled:pointer-events-none disabled:opacity-35`}
        >
          <svg className="h-3.5 w-3.5" viewBox="0 0 16 16" fill="none" aria-hidden="true">
            <path d="M3.5 8h9" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" />
          </svg>
        </button>

        <div className="flex min-w-0 flex-1 items-center justify-center gap-1 px-2">
          <input
            id={inputId}
            type="text"
            inputMode="decimal"
            disabled={disabled}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={commitDraft}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault()
                commitDraft()
              } else if (e.key === 'ArrowUp') {
                e.preventDefault()
                adjust(step)
              } else if (e.key === 'ArrowDown') {
                e.preventDefault()
                adjust(-step)
              }
            }}
            className="w-16 min-w-0 bg-transparent text-center font-mono tabular-nums text-[var(--fg-primary)] outline-none"
          />
          {suffix && (
            <span className="shrink-0 font-mono text-xs text-[var(--fg-muted)]">{suffix}</span>
          )}
        </div>

        <button
          type="button"
          disabled={!canIncrement}
          aria-label="Increase value"
          onClick={() => adjust(step)}
          className={`inline-flex h-full ${btnWidthClass} shrink-0 items-center justify-center text-[var(--fg-muted)] transition-colors hover:bg-[var(--bg-control-hover)] hover:text-[var(--fg-primary)] disabled:pointer-events-none disabled:opacity-35`}
        >
          <svg className="h-3.5 w-3.5" viewBox="0 0 16 16" fill="none" aria-hidden="true">
            <path
              d="M8 3.5v9M3.5 8h9"
              stroke="currentColor"
              strokeWidth="1.75"
              strokeLinecap="round"
            />
          </svg>
        </button>
      </div>
    </div>
  )
}

export default NumberStepper
