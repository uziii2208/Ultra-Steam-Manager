// Copyright (c) 2026 @uziii2208 — MIT License
import type { AppProps } from 'next/app'
import { useEffect } from 'react'
import { ToastContainer } from '@/components/ui'
import { useAppStore } from '@/stores/appStore'
import { ThemeAmbientCanvas } from '@/theme/ThemeAmbientCanvas'
import '@/styles/globals.css'
import '@/i18n'

const BOOTSTRAP_POLL_INTERVAL_MS = 6000

export default function UziiiApp({ Component, pageProps }: AppProps) {
  const prefs = useAppStore((s) => s.bootstrap?.preferences)
  const refreshBootstrap = useAppStore((s) => s.refreshBootstrap)
  const setSearchModalOpen = useAppStore((s) => s.setSearchModalOpen)
  const toggleSidebar = useAppStore((s) => s.toggleSidebar)

  useEffect(() => {
    void refreshBootstrap(false)

    let timer: number | null = null

    const startPolling = () => {
      if (timer !== null) return
      timer = window.setInterval(() => {
        if (!document.hidden) {
          void refreshBootstrap(true)
        }
      }, BOOTSTRAP_POLL_INTERVAL_MS)
    }

    const stopPolling = () => {
      if (timer !== null) {
        window.clearInterval(timer)
        timer = null
      }
    }

    const handleVisibilityChange = () => {
      if (document.hidden) {
        stopPolling()
      } else {
        void refreshBootstrap(true)
        startPolling()
      }
    }

    if (!document.hidden) {
      startPolling()
    }
    document.addEventListener('visibilitychange', handleVisibilityChange)

    return () => {
      stopPolling()
      document.removeEventListener('visibilitychange', handleVisibilityChange)
    }
  }, [refreshBootstrap])

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        setSearchModalOpen(true)
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'b') {
        e.preventDefault()
        toggleSidebar()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [setSearchModalOpen, toggleSidebar])

  return (
    <div
      className='relative h-screen w-screen overflow-hidden text-fg'
      style={{ backgroundColor: 'var(--bg-app-shell, var(--bg-canvas))' }}
    >
      {prefs?.customBackgroundDataUrl ? (
        <div
          aria-hidden
          className='pointer-events-none fixed inset-0 z-0 bg-cover bg-center opacity-24'
          style={{ backgroundImage: `url(${prefs.customBackgroundDataUrl})` }}
        />
      ) : (
        <ThemeAmbientCanvas
          customBackgroundDataUrl={prefs?.customBackgroundDataUrl}
          forceMotion={prefs?.ambientForceMotion ?? true}
          fps={prefs?.ambientFps ?? 30}
          intensity={prefs?.ambientIntensity ?? 0.9}
          interactive={prefs?.ambientInteractive ?? true}
          themeId={prefs?.theme}
        />
      )}
      <Component {...pageProps} />
      <ToastContainer position='bottom-right' />
    </div>
  )
}
