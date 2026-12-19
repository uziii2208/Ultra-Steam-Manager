'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Floating Obsidian Glass Toast Notification Stack

import React from 'react'
import { useAppStore, type ToastItem, type ToastVariant } from '@/stores/appStore'

export interface ToastContainerProps {
  toasts?: ToastItem[]
  onDismiss?: (id: string) => void
  position?: 'bottom-right' | 'top-right'
}

const VARIANT_STYLES: Record<
  ToastVariant,
  { borderClass: string; iconBgClass: string; iconColorClass: string; iconPath: string }
> = {
  success: {
    borderClass: 'border-emerald-500/35',
    iconBgClass: 'bg-emerald-500/15',
    iconColorClass: 'text-emerald-400',
    iconPath: 'M4.5 10.5l3.5 3.5 7.5-7.5',
  },
  error: {
    borderClass: 'border-red-500/40',
    iconBgClass: 'bg-red-500/15',
    iconColorClass: 'text-red-400',
    iconPath: 'M6 6l8 8M14 6l-8 8',
  },
  warning: {
    borderClass: 'border-amber-500/40',
    iconBgClass: 'bg-amber-500/15',
    iconColorClass: 'text-amber-400',
    iconPath: 'M10 6v4.5M10 13.75h.01',
  },
  info: {
    borderClass: 'border-[var(--border-default)]',
    iconBgClass: 'bg-[var(--accent)]/15',
    iconColorClass: 'text-[var(--accent)]',
    iconPath: 'M10 9v5M10 6.25h.01',
  },
}

export function ToastContainer({
  toasts: propToasts,
  onDismiss: propDismiss,
  position = 'bottom-right',
}: ToastContainerProps) {
  const storeToasts = useAppStore((s) => s.toasts)
  const storeDismiss = useAppStore((s) => s.dismissToast)

  const items = propToasts ?? storeToasts
  const dismiss = propDismiss ?? storeDismiss

  if (items.length === 0) return null

  const positionClass =
    position === 'top-right' ? 'top-12 right-4 flex-col' : 'bottom-4 right-4 flex-col'

  return (
    <div
      aria-live="polite"
      aria-atomic="false"
      className={`pointer-events-none fixed z-[100] flex w-[min(92vw,360px)] gap-2.5 ${positionClass}`}
    >
      {items.map((toast) => {
        const meta = VARIANT_STYLES[toast.type] ?? VARIANT_STYLES.info

        return (
          <div
            key={toast.id}
            role="status"
            className={[
              'animate-toast-enter pointer-events-auto flex items-start gap-3 rounded-2xl p-3.5',
              'bg-[var(--bg-surface)]/95 text-[var(--fg-primary)] backdrop-blur-xl',
              'border shadow-[0_18px_42px_rgba(0,0,0,0.62)]',
              meta.borderClass,
            ].join(' ')}
          >
            <span
              className={`mt-0.5 inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-full ${meta.iconBgClass} ${meta.iconColorClass}`}
            >
              <svg className="h-4 w-4" viewBox="0 0 20 20" fill="none" aria-hidden="true">
                <path
                  d={meta.iconPath}
                  stroke="currentColor"
                  strokeWidth="1.9"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            </span>

            <div className="min-w-0 flex-1">
              {toast.title && (
                <div className="text-xs font-semibold tracking-tight text-[var(--fg-primary)]">
                  {toast.title}
                </div>
              )}
              <div className="text-xs leading-relaxed text-[var(--fg-muted)]">{toast.message}</div>
            </div>

            <button
              type="button"
              onClick={() => dismiss(toast.id)}
              aria-label="Dismiss notification"
              className="app-no-drag inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-[var(--fg-muted)] transition-colors hover:bg-[var(--bg-control)] hover:text-[var(--fg-primary)]"
            >
              <svg className="h-3.5 w-3.5" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <path
                  d="M4.5 4.5l7 7M11.5 4.5l-7 7"
                  stroke="currentColor"
                  strokeWidth="1.6"
                  strokeLinecap="round"
                />
              </svg>
            </button>
          </div>
        )
      })}
    </div>
  )
}

export default ToastContainer
