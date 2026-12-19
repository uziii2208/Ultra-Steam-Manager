'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Bespoke Sleek Pill Button Primitive for Uziii Steam Manager

import React, { forwardRef } from 'react'

export type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'danger-soft' | 'accent'
export type ButtonSize = 'sm' | 'md' | 'lg'

export interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant
  size?: ButtonSize
  iconOnly?: boolean
  loading?: boolean
  leftIcon?: React.ReactNode
  rightIcon?: React.ReactNode
  fullWidth?: boolean
}

const VARIANT_CLASSES: Record<ButtonVariant, string> = {
  primary:
    'bg-[#f8fafc] text-[#090b10] font-semibold hover:bg-white shadow-[0_2px_14px_rgba(255,255,255,0.14)] ' +
    "[:root[data-color-scheme='light']_&]:bg-[#0f172a] [:root[data-color-scheme='light']_&]:text-white [:root[data-color-scheme='light']_&]:hover:bg-[#1e293b]",
  secondary:
    'bg-[var(--bg-control)] text-[var(--fg-primary)] font-medium border border-[var(--border-default)] hover:bg-[var(--bg-control-hover)] hover:border-[var(--fg-muted)]/30',
  ghost:
    'bg-transparent text-[var(--fg-muted)] font-medium hover:text-[var(--fg-primary)] hover:bg-[var(--bg-control)]/75',
  'danger-soft':
    'bg-red-500/15 text-red-300 font-medium border border-red-500/25 hover:bg-red-500/25 hover:text-red-200 ' +
    "[:root[data-color-scheme='light']_&]:text-red-700 [:root[data-color-scheme='light']_&]:bg-red-500/12",
  accent:
    'bg-[var(--accent)] text-[var(--accent-fg)] font-semibold hover:brightness-110 shadow-[0_2px_18px_color-mix(in_oklab,var(--accent)_34%,transparent)]',
}

const SIZE_CLASSES: Record<ButtonSize, string> = {
  sm: 'h-8 px-3.5 text-xs gap-1.5',
  md: 'h-9.5 px-4 text-sm gap-2',
  lg: 'h-11 px-5.5 text-sm gap-2.5',
}

const ICON_ONLY_SIZE_CLASSES: Record<ButtonSize, string> = {
  sm: 'h-8 w-8 p-0 text-xs',
  md: 'h-9.5 w-9.5 p-0 text-sm',
  lg: 'h-11 w-11 p-0 text-base',
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  {
    variant = 'secondary',
    size = 'md',
    iconOnly = false,
    loading = false,
    leftIcon,
    rightIcon,
    fullWidth = false,
    disabled,
    className = '',
    type = 'button',
    children,
    ...rest
  },
  ref
) {
  const isDisabled = Boolean(disabled || loading)

  return (
    <button
      ref={ref}
      type={type}
      disabled={isDisabled}
      aria-busy={loading || undefined}
      className={[
        'app-no-drag inline-flex select-none items-center justify-center rounded-full transition-all duration-150',
        'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent)]/75 focus-visible:ring-offset-1 focus-visible:ring-offset-[var(--bg-canvas)]',
        'active:scale-[0.98] disabled:pointer-events-none disabled:opacity-45',
        VARIANT_CLASSES[variant],
        iconOnly ? ICON_ONLY_SIZE_CLASSES[size] : SIZE_CLASSES[size],
        fullWidth ? 'w-full' : '',
        className,
      ]
        .filter(Boolean)
        .join(' ')}
      {...rest}
    >
      {loading ? (
        <svg
          className="h-4 w-4 shrink-0 animate-spin"
          viewBox="0 0 24 24"
          fill="none"
          aria-hidden="true"
        >
          <circle
            cx="12"
            cy="12"
            r="9"
            stroke="currentColor"
            strokeOpacity="0.28"
            strokeWidth="2.75"
          />
          <path
            d="M21 12a9 9 0 0 0-9-9"
            stroke="currentColor"
            strokeWidth="2.75"
            strokeLinecap="round"
          />
        </svg>
      ) : (
        leftIcon && <span className="inline-flex shrink-0 items-center">{leftIcon}</span>
      )}

      {(!iconOnly || !loading) && children !== undefined && children !== null && (
        <span className={iconOnly ? 'inline-flex items-center justify-center' : 'truncate'}>
          {children}
        </span>
      )}

      {!loading && rightIcon && (
        <span className="inline-flex shrink-0 items-center">{rightIcon}</span>
      )}
    </button>
  )
})

export default Button
