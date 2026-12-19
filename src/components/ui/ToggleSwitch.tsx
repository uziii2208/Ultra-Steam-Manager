'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Accessible Pill ToggleSwitch Primitive for Uziii Steam Manager

import React, { useId } from 'react'

export interface ToggleSwitchProps {
  checked: boolean
  onChange: (checked: boolean) => void
  label?: React.ReactNode
  description?: React.ReactNode
  size?: 'sm' | 'md'
  disabled?: boolean
  id?: string
  className?: string
}

export function ToggleSwitch({
  checked,
  onChange,
  label,
  description,
  size = 'md',
  disabled = false,
  id,
  className = '',
}: ToggleSwitchProps) {
  const autoId = useId()
  const switchId = id ?? autoId

  const trackSize = size === 'sm' ? 'h-5 w-9' : 'h-6 w-11'
  const thumbSize = size === 'sm' ? 'h-3.5 w-3.5' : 'h-4.5 w-4.5'
  const thumbTranslate =
    size === 'sm'
      ? checked
        ? 'translate-x-4.5'
        : 'translate-x-0.5'
      : checked
        ? 'translate-x-5.5'
        : 'translate-x-0.5'

  const buttonEl = (
    <button
      id={switchId}
      type="button"
      role="switch"
      aria-checked={checked}
      disabled={disabled}
      onClick={() => !disabled && onChange(!checked)}
      className={[
        'app-no-drag relative inline-flex shrink-0 cursor-pointer items-center rounded-full border transition-colors duration-200',
        'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent)]/80 focus-visible:ring-offset-1 focus-visible:ring-offset-[var(--bg-canvas)]',
        'disabled:cursor-not-allowed disabled:opacity-45',
        trackSize,
        checked
          ? 'border-transparent bg-[var(--accent)] shadow-[0_0_14px_color-mix(in_oklab,var(--accent)_40%,transparent)]'
          : 'border-[var(--border-default)] bg-[var(--bg-control)] hover:bg-[var(--bg-control-hover)]',
      ].join(' ')}
    >
      <span
        aria-hidden="true"
        className={[
          'pointer-events-none inline-block rounded-full transition-transform duration-200',
          thumbSize,
          thumbTranslate,
          checked ? 'bg-[var(--accent-fg)] shadow-sm' : 'bg-[var(--fg-muted)]',
        ].join(' ')}
      />
    </button>
  )

  if (!label && !description) {
    return buttonEl
  }

  return (
    <div
      className={`flex items-center justify-between gap-4 ${disabled ? 'opacity-55' : ''} ${className}`.trim()}
    >
      <label htmlFor={switchId} className="min-w-0 flex-1 cursor-pointer select-none">
        {label && (
          <div className="text-sm font-medium text-[var(--fg-primary)]">{label}</div>
        )}
        {description && (
          <div className="mt-0.5 text-xs leading-relaxed text-[var(--fg-muted)]">{description}</div>
        )}
      </label>
      {buttonEl}
    </div>
  )
}

export default ToggleSwitch
