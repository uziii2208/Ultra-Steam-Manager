'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Accessible Obsidian Glass Modal Primitive (md | lg | cover) with Topmost Escape Stack

import React, { useEffect, useId, useState } from 'react'
import { createPortal } from 'react-dom'

export type ModalSize = 'md' | 'lg' | 'cover'

export interface ModalProps {
  open?: boolean
  isOpen?: boolean
  onClose: () => void
  title?: React.ReactNode
  subtitle?: React.ReactNode
  size?: ModalSize
  headerActions?: React.ReactNode
  footer?: React.ReactNode
  hideCloseButton?: boolean
  closeOnBackdrop?: boolean
  className?: string
  bodyClassName?: string
  children: React.ReactNode
}

const SIZE_CLASSES: Record<ModalSize, string> = {
  md: 'w-[min(92vw,520px)] max-h-[86vh]',
  lg: 'w-[min(94vw,820px)] max-h-[88vh]',
  cover: 'w-[min(96vw,1320px)] h-[min(92vh,880px)]',
}

const activeModalStack: string[] = []

export function Modal({
  open,
  isOpen,
  onClose,
  title,
  subtitle,
  size = 'md',
  headerActions,
  footer,
  hideCloseButton = false,
  closeOnBackdrop = true,
  className = '',
  bodyClassName = '',
  children,
}: ModalProps) {
  const modalId = useId()
  const titleId = `${modalId}-title`
  const visible = open ?? isOpen ?? false
  const [mounted, setMounted] = useState(false)

  useEffect(() => {
    setMounted(true)
  }, [])

  useEffect(() => {
    if (!visible) return

    activeModalStack.push(modalId)
    const previousOverflow = document.body.style.overflow
    document.body.style.overflow = 'hidden'

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        const topId = activeModalStack[activeModalStack.length - 1]
        if (topId === modalId) {
          event.preventDefault()
          event.stopPropagation()
          onClose()
        }
      }
    }

    window.addEventListener('keydown', handleKeyDown)
    return () => {
      window.removeEventListener('keydown', handleKeyDown)
      const idx = activeModalStack.lastIndexOf(modalId)
      if (idx >= 0) activeModalStack.splice(idx, 1)
      if (activeModalStack.length === 0) {
        document.body.style.overflow = previousOverflow
      }
    }
  }, [visible, modalId, onClose])

  if (!mounted || !visible) return null

  const hasHeader = Boolean(title || subtitle || headerActions || !hideCloseButton)

  return createPortal(
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-3 sm:p-5"
      role="presentation"
    >
      {/* Frosted Dark Backdrop */}
      <div
        aria-hidden="true"
        onClick={closeOnBackdrop ? onClose : undefined}
        className="fixed inset-0 bg-black/65 backdrop-blur-md transition-opacity duration-150"
      />

      {/* Dialog Surface */}
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={title ? titleId : undefined}
        className={[
          'animate-modal-enter relative z-10 flex flex-col overflow-hidden rounded-2xl',
          'bg-[var(--bg-overlay)] text-[var(--fg-primary)]',
          'border border-[var(--border-default)] shadow-[0_28px_80px_-16px_rgba(0,0,0,0.78)]',
          SIZE_CLASSES[size],
          className,
        ]
          .filter(Boolean)
          .join(' ')}
      >
        {hasHeader && (
          <div className="flex shrink-0 items-center justify-between gap-4 border-b border-[var(--border-subtle)] bg-[var(--bg-chrome)]/65 px-5 py-4">
            <div className="min-w-0">
              {title && (
                <h2
                  id={titleId}
                  className="truncate text-base font-semibold tracking-tight text-[var(--fg-primary)]"
                >
                  {title}
                </h2>
              )}
              {subtitle && (
                <p className="mt-0.5 truncate text-xs text-[var(--fg-muted)]">{subtitle}</p>
              )}
            </div>

            <div className="flex shrink-0 items-center gap-2">
              {headerActions}
              {!hideCloseButton && (
                <button
                  type="button"
                  onClick={onClose}
                  aria-label="Close modal"
                  className="app-no-drag inline-flex h-8 w-8 items-center justify-center rounded-full text-[var(--fg-muted)] transition-colors hover:bg-[var(--bg-control)] hover:text-[var(--fg-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent)]"
                >
                  <svg className="h-4 w-4" viewBox="0 0 20 20" fill="none" aria-hidden="true">
                    <path
                      d="M5 5l10 10M15 5L5 15"
                      stroke="currentColor"
                      strokeWidth="1.75"
                      strokeLinecap="round"
                    />
                  </svg>
                </button>
              )}
            </div>
          </div>
        )}

        <div className={`min-h-0 flex-1 overflow-y-auto p-5 ${bodyClassName}`.trim()}>
          {children}
        </div>

        {footer && (
          <div className="flex shrink-0 items-center justify-end gap-2.5 border-t border-[var(--border-subtle)] bg-[var(--bg-chrome)]/60 px-5 py-3.5">
            {footer}
          </div>
        )}
      </div>
    </div>,
    document.body
  )
}

export default Modal
