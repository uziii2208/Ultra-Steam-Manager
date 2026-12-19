'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Portal-Positioned Hover/Focus Tooltip with Smart Viewport Auto-Flip & Edge Clamping

import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useAppStore } from '@/stores/appStore'

export type TooltipPlacement = 'top' | 'bottom' | 'left' | 'right'

export interface TooltipProps {
  content: React.ReactNode
  placement?: TooltipPlacement
  delayMs?: number
  disabled?: boolean
  className?: string
  children: React.ReactNode
}

export function Tooltip({
  content,
  placement = 'top',
  delayMs = 180,
  disabled = false,
  className = '',
  children,
}: TooltipProps) {
  const globalDisableTooltips = useAppStore(
    (s) => s.bootstrap?.preferences.disableTooltips ?? false
  )
  const triggerRef = useRef<HTMLSpanElement | null>(null)
  const tooltipRef = useRef<HTMLDivElement | null>(null)
  const timerRef = useRef<number | null>(null)

  const [mounted, setMounted] = useState(false)
  const [visible, setVisible] = useState(false)
  const [effectivePlacement, setEffectivePlacement] = useState<TooltipPlacement>(placement)
  const [coords, setCoords] = useState<{ top: number; left: number }>({ top: 0, left: 0 })

  useEffect(() => {
    setMounted(true)
    return () => {
      if (timerRef.current) window.clearTimeout(timerRef.current)
    }
  }, [])

  const computePosition = useCallback(() => {
    const el = triggerRef.current
    if (!el || typeof window === 'undefined') return
    const triggerRect = el.getBoundingClientRect()
    const tipEl = tooltipRef.current
    const tipWidth = tipEl?.offsetWidth ?? 160
    const tipHeight = tipEl?.offsetHeight ?? 32

    const vw = window.innerWidth
    const vh = window.innerHeight
    const gap = 8
    const edgePad = 8

    let resolved: TooltipPlacement = placement
    if (placement === 'top' && triggerRect.top - tipHeight - 10 < 6) {
      resolved = 'bottom'
    } else if (placement === 'bottom' && triggerRect.bottom + tipHeight + 10 > vh - 6) {
      resolved = 'top'
    } else if (placement === 'left' && triggerRect.left - tipWidth - 10 < 6) {
      resolved = 'right'
    } else if (placement === 'right' && triggerRect.right + tipWidth + 10 > vw - 6) {
      resolved = 'left'
    }

    let top = 0
    let left = 0

    if (resolved === 'top' || resolved === 'bottom') {
      const halfW = tipWidth / 2
      const minLeft = Math.max(edgePad, halfW + edgePad)
      const maxLeft = Math.min(vw - edgePad, vw - halfW - edgePad)
      const rawLeft = triggerRect.left + triggerRect.width / 2
      left = minLeft <= maxLeft ? Math.max(minLeft, Math.min(maxLeft, rawLeft)) : vw / 2

      if (resolved === 'top') {
        const rawTop = triggerRect.top - gap
        const minTop = Math.min(vh - edgePad, tipHeight + edgePad)
        top = Math.max(minTop, Math.min(vh - edgePad, rawTop))
      } else {
        const rawTop = triggerRect.bottom + gap
        const maxTop = Math.max(edgePad, vh - tipHeight - edgePad)
        top = Math.max(edgePad, Math.min(maxTop, rawTop))
      }
    } else {
      const halfH = tipHeight / 2
      const minTop = Math.max(edgePad, halfH + edgePad)
      const maxTop = Math.min(vh - edgePad, vh - halfH - edgePad)
      const rawTop = triggerRect.top + triggerRect.height / 2
      top = minTop <= maxTop ? Math.max(minTop, Math.min(maxTop, rawTop)) : vh / 2

      if (resolved === 'left') {
        const rawLeft = triggerRect.left - gap
        const minLeft = Math.min(vw - edgePad, tipWidth + edgePad)
        left = Math.max(minLeft, Math.min(vw - edgePad, rawLeft))
      } else {
        const rawLeft = triggerRect.right + gap
        const maxLeft = Math.max(edgePad, vw - tipWidth - edgePad)
        left = Math.max(edgePad, Math.min(maxLeft, rawLeft))
      }
    }

    setEffectivePlacement(resolved)
    setCoords((prev) =>
      Math.abs(prev.top - top) < 0.5 && Math.abs(prev.left - left) < 0.5 ? prev : { top, left }
    )
  }, [placement])

  useLayoutEffect(() => {
    if (!visible) return
    computePosition()
  }, [visible, content, computePosition])

  useEffect(() => {
    if (!visible) return
    const onReposition = () => computePosition()
    window.addEventListener('resize', onReposition, { passive: true })
    window.addEventListener('scroll', onReposition, true)
    return () => {
      window.removeEventListener('resize', onReposition)
      window.removeEventListener('scroll', onReposition, true)
    }
  }, [visible, computePosition])

  const show = () => {
    if (disabled || globalDisableTooltips || !content) return
    if (timerRef.current) window.clearTimeout(timerRef.current)
    timerRef.current = window.setTimeout(() => {
      computePosition()
      setVisible(true)
    }, delayMs)
  }

  const hide = () => {
    if (timerRef.current) {
      window.clearTimeout(timerRef.current)
      timerRef.current = null
    }
    setVisible(false)
  }

  if (disabled || globalDisableTooltips || !content) {
    return <>{children}</>
  }

  const transformClass =
    effectivePlacement === 'top'
      ? '-translate-x-1/2 -translate-y-full'
      : effectivePlacement === 'bottom'
        ? '-translate-x-1/2'
        : effectivePlacement === 'left'
          ? '-translate-x-full -translate-y-1/2'
          : '-translate-y-1/2'

  return (
    <>
      <span
        ref={triggerRef}
        className={`inline-flex ${className}`.trim()}
        onBlur={hide}
        onFocus={show}
        onMouseEnter={show}
        onMouseLeave={hide}
      >
        {children}
      </span>

      {mounted &&
        visible &&
        createPortal(
          <div
            ref={tooltipRef}
            className={[
              'pointer-events-none fixed z-[140] max-w-xs rounded-lg px-2.5 py-1.5',
              'bg-[var(--bg-surface)] text-xs font-medium text-[var(--fg-primary)]',
              'border border-[var(--border-default)] shadow-[0_10px_28px_rgba(0,0,0,0.55)]',
              transformClass,
            ].join(' ')}
            role='tooltip'
            style={{ top: coords.top, left: coords.left }}
          >
            {content}
          </div>,
          document.body
        )}
    </>
  )
}

export default Tooltip
