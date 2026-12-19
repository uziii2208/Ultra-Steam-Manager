'use client'

// Copyright (c) 2026 @uziii2208 — MIT License
// Glowing SVG Circular ProgressRing — Turns Radiant 24K Gold at 100% Completion

import React, { useId } from 'react'

export interface ProgressRingProps {
  value?: number
  current?: number
  total?: number
  size?: number
  strokeWidth?: number
  showLabel?: boolean
  label?: React.ReactNode
  className?: string
}

export function ProgressRing({
  value,
  current,
  total,
  size = 42,
  strokeWidth = 3.5,
  showLabel = true,
  label,
  className = '',
}: ProgressRingProps) {
  const gradId = useId()
  const rawPercent =
    value !== undefined
      ? value
      : total && total > 0 && current !== undefined
        ? (current / total) * 100
        : 0

  const percent = Math.max(0, Math.min(100, Number.isFinite(rawPercent) ? rawPercent : 0))
  const isComplete = percent >= 100 - 1e-4

  const radius = Math.max(2, (size - strokeWidth * 2) / 2)
  const circumference = 2 * Math.PI * radius
  const dashOffset = circumference - (percent / 100) * circumference
  const center = size / 2

  return (
    <div
      role="progressbar"
      aria-valuenow={Math.round(percent)}
      aria-valuemin={0}
      aria-valuemax={100}
      style={{ width: size, height: size }}
      className={`relative inline-flex shrink-0 items-center justify-center ${className}`.trim()}
    >
      <svg
        width={size}
        height={size}
        viewBox={`0 0 ${size} ${size}`}
        className="-rotate-90 overflow-visible"
        style={{
          filter: isComplete
            ? 'drop-shadow(0 0 7px rgba(251, 191, 36, 0.65))'
            : percent > 0
              ? 'drop-shadow(0 0 5px color-mix(in oklab, var(--accent) 45%, transparent))'
              : undefined,
        }}
      >
        {isComplete && (
          <defs>
            <linearGradient id={gradId} x1="0%" y1="0%" x2="100%" y2="100%">
              <stop offset="0%" stopColor="#fde68a" />
              <stop offset="50%" stopColor="#fbbf24" />
              <stop offset="100%" stopColor="#f59e0b" />
            </linearGradient>
          </defs>
        )}

        {/* Background Track */}
        <circle
          cx={center}
          cy={center}
          r={radius}
          fill="none"
          stroke="var(--bg-tertiary)"
          strokeOpacity="0.65"
          strokeWidth={strokeWidth}
        />

        {/* Active Glowing Arc */}
        <circle
          cx={center}
          cy={center}
          r={radius}
          fill="none"
          stroke={isComplete ? `url(#${gradId})` : 'var(--accent)'}
          strokeWidth={strokeWidth}
          strokeDasharray={circumference}
          strokeDashoffset={dashOffset}
          strokeLinecap="round"
          className="transition-[stroke-dashoffset,stroke] duration-500 ease-out"
        />
      </svg>

      {showLabel && (
        <span
          className={[
            'pointer-events-none absolute inset-0 flex items-center justify-center font-mono font-semibold tabular-nums leading-none',
            size <= 34 ? 'text-[9px]' : size <= 46 ? 'text-[10px]' : 'text-xs',
            isComplete ? 'text-amber-300' : 'text-[var(--fg-primary)]',
          ].join(' ')}
        >
          {label !== undefined ? label : `${Math.round(percent)}%`}
        </span>
      )}
    </div>
  )
}

export default ProgressRing
