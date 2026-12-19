// Copyright (c) 2026 @uziii2208 — MIT License
// Split-Pane Sign-In Experience: Left Auth Panel (QR / Steam Credentials + Guard / Local Steam)
// + Right Crossfading Steam Hero Art with Lit Vietnamese Display Words (TREO GAME / CÀY THẺ / MỞ KHÓA / QUẢN LÝ)

import React, { useCallback, useEffect, useRef, useState } from 'react'
import { QRCodeSVG } from 'qrcode.react'
import { FaGithub } from 'react-icons/fa'
import {
  TbCheck,
  TbDeviceDesktop,
  TbKey,
  TbLock,
  TbQrcode,
  TbRefresh,
  TbShieldLock,
  TbSparkles,
  TbTrash,
  TbUser,
} from 'react-icons/tb'
import { Titlebar, UziiiLogoMark } from '@/components/shell/Titlebar'
import { Button, Tabs } from '@/components/ui'
import { useI18n } from '@/i18n'
import { apiClient } from '@/lib/apiClient'
import { useAppStore } from '@/stores/appStore'
import type { LocalSteamAccountCandidate } from '@/types/api'

const HERO_COVERS = [
  'https://cdn.cloudflare.steamstatic.com/steam/apps/2358720/library_hero.jpg', // Black Myth: Wukong
  'https://cdn.cloudflare.steamstatic.com/steam/apps/1091500/library_hero.jpg', // Cyberpunk 2077
  'https://cdn.cloudflare.steamstatic.com/steam/apps/1245620/library_hero.jpg', // Elden Ring
  'https://cdn.cloudflare.steamstatic.com/steam/apps/1145350/library_hero.jpg', // Hades II
  'https://cdn.cloudflare.steamstatic.com/steam/apps/292030/library_hero.jpg', // The Witcher 3
  'https://cdn.cloudflare.steamstatic.com/steam/apps/367520/library_hero.jpg', // Hollow Knight
]

type AuthTab = 'qr' | 'local' | 'credentials'

export function SignInView() {
  const { dict } = useI18n()
  const bootstrap = useAppStore((s) => s.bootstrap)
  const engineOnline = useAppStore((s) => s.engineOnline)
  const setActiveAccount = useAppStore((s) => s.setActiveAccount)
  const refreshBootstrap = useAppStore((s) => s.refreshBootstrap)
  const loadGames = useAppStore((s) => s.loadGames)
  const pushToast = useAppStore((s) => s.pushToast)

  const [tab, setTab] = useState<AuthTab>('qr')
  const [heroIdx, setHeroIdx] = useState(0)

  // Local Steam state
  const [localAccounts, setLocalAccounts] = useState<LocalSteamAccountCandidate[]>([])
  const [selectedLocalId, setSelectedLocalId] = useState<string>('')
  const [loadingLocal, setLoadingLocal] = useState(false)
  const [connectingLocal, setConnectingLocal] = useState(false)

  // QR state
  const [qrSessionId, setQrSessionId] = useState<string | null>(null)
  const [qrUrl, setQrUrl] = useState<string | null>(null)
  const [qrState, setQrState] = useState<'loading' | 'waiting' | 'scanned' | 'expired' | 'error'>('loading')
  const [qrError, setQrError] = useState<string | null>(null)
  const qrSessionRef = useRef<string | null>(null)

  // Credentials + Guard state
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [submittingCreds, setSubmittingCreds] = useState(false)
  const [credError, setCredError] = useState<string | null>(null)
  const [guardPrompt, setGuardPrompt] = useState<{
    pendingId: string
    guardKind: 'device_code' | 'email_code' | 'device_confirm'
    hint: string | null
  } | null>(null)
  const [guardCode, setGuardCode] = useState('')

  // Rotate hero cover & lit word every 5.2s
  useEffect(() => {
    const id = window.setInterval(() => {
      setHeroIdx((prev) => (prev + 1) % HERO_COVERS.length)
    }, 5200)
    return () => window.clearInterval(id)
  }, [])

  const finishSignIn = useCallback(async () => {
    await refreshBootstrap(true)
    await loadGames(false)
  }, [refreshBootstrap, loadGames])

  // Load local accounts when switching to `local`
  const fetchLocalAccounts = useCallback(async () => {
    setLoadingLocal(true)
    try {
      const list = await apiClient.getLocalSteamAccounts()
      setLocalAccounts(list)
      const preferred = list.find((a) => a.mostRecent)?.steamId ?? list[0]?.steamId ?? ''
      setSelectedLocalId(preferred)
    } catch (err) {
      pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : dict.window.engineOffline,
      })
    } finally {
      setLoadingLocal(false)
    }
  }, [dict.window.engineOffline, pushToast])

  useEffect(() => {
    if (tab === 'local' && engineOnline) {
      void fetchLocalAccounts()
    }
  }, [tab, engineOnline, fetchLocalAccounts])

  // Start & poll QR session when on `qr` tab
  const beginQr = useCallback(async () => {
    if (qrSessionRef.current) {
      void apiClient.cancelQrSession(qrSessionRef.current).catch(() => {})
      qrSessionRef.current = null
    }
    setQrState('loading')
    setQrError(null)
    setQrUrl(null)
    try {
      const res = await apiClient.startQrSession()
      qrSessionRef.current = res.sessionId
      setQrSessionId(res.sessionId)
      setQrUrl(res.challengeUrl)
      setQrState('waiting')
    } catch (err) {
      setQrState('error')
      setQrError(err instanceof Error ? err.message : dict.window.engineOffline)
    }
  }, [dict.window.engineOffline])

  useEffect(() => {
    if (tab !== 'qr') {
      if (qrSessionRef.current) {
        void apiClient.cancelQrSession(qrSessionRef.current).catch(() => {})
        qrSessionRef.current = null
      }
      return
    }
    if (!engineOnline) return

    void beginQr()
    return () => {
      if (qrSessionRef.current) {
        void apiClient.cancelQrSession(qrSessionRef.current).catch(() => {})
        qrSessionRef.current = null
      }
    }
  }, [tab, engineOnline, beginQr])

  useEffect(() => {
    if (tab !== 'qr' || !qrSessionId || (qrState !== 'waiting' && qrState !== 'scanned')) return

    let active = true
    const interval = window.setInterval(async () => {
      try {
        const status = await apiClient.pollQrSession(qrSessionId)
        if (!active) return
        if (status.state === 'waiting') {
          setQrUrl(status.challengeUrl)
          setQrState('waiting')
        } else if (status.state === 'scanned') {
          setQrUrl(status.challengeUrl)
          setQrState('scanned')
        } else if (status.state === 'approved') {
          qrSessionRef.current = null
          setActiveAccount(status.account)
          await finishSignIn()
        } else if (status.state === 'expired') {
          setQrState('expired')
          setQrError(status.message)
        } else if (status.state === 'error') {
          setQrState('error')
          setQrError(status.message)
        }
      } catch {
        // Ignore transient poll hiccup
      }
    }, 2000)

    return () => {
      active = false
      window.clearInterval(interval)
    }
  }, [tab, qrSessionId, qrState, setActiveAccount, finishSignIn])

  const handleConnectLocal = async () => {
    if (!selectedLocalId) return
    setConnectingLocal(true)
    try {
      const profile = await apiClient.connectLocalSteam(selectedLocalId)
      setActiveAccount(profile)
      await finishSignIn()
    } catch (err) {
      pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : 'Không thể kết nối tài khoản trên máy.',
      })
    } finally {
      setConnectingLocal(false)
    }
  }

  const handleCredentialsSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!username.trim() || !password) return
    setSubmittingCreds(true)
    setCredError(null)
    try {
      const res = await apiClient.loginWithCredentials({
        username: username.trim(),
        password,
        remember: true,
      })
      if (res.status === 'authenticated') {
        setActiveAccount(res.account)
        await finishSignIn()
      } else if (res.status === 'guard_required') {
        setGuardPrompt({
          pendingId: res.pendingId,
          guardKind: res.guardKind,
          hint: res.hint,
        })
        setGuardCode('')
      } else {
        setCredError(res.message)
      }
    } catch (err) {
      setCredError(err instanceof Error ? err.message : 'Đăng nhập thất bại.')
    } finally {
      setSubmittingCreds(false)
    }
  }

  const handleGuardSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!guardPrompt) return
    setSubmittingCreds(true)
    setCredError(null)
    try {
      const res = await apiClient.submitSteamGuard({
        pendingId: guardPrompt.pendingId,
        code: guardCode.trim(),
      })
      if (res.status === 'authenticated') {
        setGuardPrompt(null)
        setActiveAccount(res.account)
        await finishSignIn()
      } else if (res.status === 'guard_required') {
        setGuardPrompt({
          pendingId: res.pendingId,
          guardKind: res.guardKind,
          hint: res.hint,
        })
      } else {
        setCredError(res.message)
      }
    } catch (err) {
      setCredError(err instanceof Error ? err.message : 'Mã Steam Guard không hợp lệ.')
    } finally {
      setSubmittingCreds(false)
    }
  }

  const litWordIdx = heroIdx % dict.signIn.heroList.length
  const savedAccounts = bootstrap?.savedAccounts ?? []

  return (
    <div className='relative z-10 flex h-screen w-screen overflow-hidden bg-[var(--bg-app-shell,var(--bg-canvas))]'>
      <Titlebar overHeroArt />

      {/* Left Fixed 480px Obsidian Auth Column */}
      <section className='signin-auth-rail relative z-20 flex h-full w-full shrink-0 flex-col justify-between overflow-y-auto border-r border-[var(--border-default)] bg-[var(--bg-canvas)] px-9 pt-20 pb-7 shadow-[24px_0_60px_rgba(0,0,0,0.65)] lg:w-[480px]'>
        <div className='flex flex-col gap-5'>
          <div>
            <div className='mb-3 flex flex-wrap items-center gap-2.5'>
              <UziiiLogoMark size={38} />
              <div className='flex flex-wrap items-center gap-1.5'>
                <span className='inline-flex items-center gap-1.5 rounded-full border border-emerald-400/30 bg-emerald-500/10 px-2.5 py-0.5 text-[11px] font-semibold text-emerald-300'>
                  <TbSparkles size={13} />
                  <span>{dict.brand.freeForever}</span>
                </span>
                <span className='inline-flex items-center rounded-full border border-[var(--accent)]/35 bg-[var(--accent)]/14 px-2 py-0.5 font-mono text-[10px] font-bold text-[var(--accent)]'>
                  Open Beta Version
                </span>
              </div>
            </div>
            <h1 className='text-2xl font-bold tracking-tight text-[var(--fg-primary)]'>
              {dict.signIn.title}
            </h1>
            <p className='mt-1 text-xs leading-relaxed text-[var(--fg-muted)]'>
              {dict.signIn.subtitle}
            </p>
          </div>

          {!engineOnline && (
            <div className='rounded-2xl border border-amber-400/35 bg-amber-500/10 p-3.5 text-xs text-amber-200'>
              <div className='font-bold'>{dict.window.engineOffline}</div>
              <div className='mt-0.5 opacity-85'>
                Hãy chạy bằng lệnh <code className='font-mono font-bold'>corepack pnpm dev</code> hoặc{' '}
                <code className='font-mono font-bold'>UziiiSteamManager.exe</code> để kết nối Steam thật.
              </div>
            </div>
          )}

          {/* Quick Resume Saved Sessions */}
          {savedAccounts.length > 0 && (
            <div className='flex flex-col gap-2 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-3'>
              <div className='text-[11px] font-bold tracking-wider text-[var(--fg-muted)] uppercase'>
                {dict.signIn.savedAccounts.title}
              </div>
              {savedAccounts.map((acc) => (
                <div
                  key={acc.key}
                  className='flex items-center justify-between gap-2 rounded-xl bg-[var(--bg-control)]/70 px-3 py-2'
                >
                  <button
                    className='flex min-w-0 flex-1 cursor-pointer items-center gap-2.5 text-left'
                    type='button'
                    onClick={() =>
                      void apiClient.switchAccount(acc.key).then(async (profile) => {
                        setActiveAccount(profile)
                        await finishSignIn()
                      })
                    }
                  >
                    <div className='size-8 shrink-0 overflow-hidden rounded-full bg-[var(--bg-tertiary)]'>
                      {acc.avatarUrl ? (
                        <img alt='' className='h-full w-full object-cover' src={acc.avatarUrl} />
                      ) : null}
                    </div>
                    <div className='min-w-0'>
                      <div className='truncate text-xs font-bold text-[var(--fg-primary)]'>
                        {acc.personaName}
                      </div>
                      <div className='truncate text-[10px] text-[var(--fg-muted)]'>
                        {acc.mode === 'steamkit' ? 'Steam CM' : 'Local'} • {acc.steamId}
                      </div>
                    </div>
                  </button>
                  <button
                    aria-label={dict.signIn.savedAccounts.remove}
                    className='cursor-pointer rounded-lg p-1.5 text-[var(--fg-muted)] hover:bg-red-500/15 hover:text-red-300'
                    type='button'
                    onClick={() =>
                      void apiClient.removeSavedAccount(acc.key).then(() => refreshBootstrap(true))
                    }
                  >
                    <TbTrash size={14} />
                  </button>
                </div>
              ))}
            </div>
          )}

          <Tabs
            fullWidth
            items={[
              { id: 'qr', label: dict.signIn.tabs.qr, icon: <TbQrcode size={15} /> },
              { id: 'credentials', label: dict.signIn.tabs.credentials, icon: <TbKey size={15} /> },
              { id: 'local', label: dict.signIn.tabs.local, icon: <TbDeviceDesktop size={15} /> },
            ]}
            size='sm'
            value={tab}
            onChange={setTab}
          />

          {/* TAB 1: REAL STEAM QR LOGIN */}
          {tab === 'qr' && (
            <div className='flex flex-col items-center gap-4 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-5 text-center'>
              <p className='text-xs text-[var(--fg-muted)]'>{dict.signIn.qr.subtitle}</p>

              <div className='relative flex size-52 items-center justify-center rounded-2xl bg-white p-3.5 shadow-[0_12px_36px_rgba(0,0,0,0.5)]'>
                {qrUrl && (qrState === 'waiting' || qrState === 'scanned') ? (
                  <QRCodeSVG bgColor='#ffffff' fgColor='#090b10' level='M' size={180} value={qrUrl} />
                ) : (
                  <div className='flex flex-col items-center gap-2 px-3 text-xs font-semibold text-slate-700'>
                    {qrState === 'loading' ? (
                      <span>{dict.common.loading}</span>
                    ) : (
                      <span>{qrError || dict.signIn.qr.expired}</span>
                    )}
                  </div>
                )}

                {qrState === 'scanned' && (
                  <div className='absolute inset-0 flex flex-col items-center justify-center gap-2 rounded-2xl bg-emerald-950/90 p-4 text-emerald-200 backdrop-blur-xs'>
                    <TbCheck className='text-emerald-400' size={32} />
                    <span className='text-xs font-bold'>{dict.signIn.qr.scanned}</span>
                  </div>
                )}
              </div>

              <div className='flex items-center gap-2 text-xs text-[var(--fg-muted)]'>
                {qrState === 'waiting' && (
                  <>
                    <span className='size-2 animate-pulse rounded-full bg-emerald-400' />
                    <span>{dict.signIn.qr.waiting}</span>
                  </>
                )}
                {(qrState === 'expired' || qrState === 'error') && (
                  <Button
                    leftIcon={<TbRefresh size={15} />}
                    size='sm'
                    variant='primary'
                    onClick={() => void beginQr()}
                  >
                    {dict.signIn.qr.regenerate}
                  </Button>
                )}
              </div>
            </div>
          )}

          {/* TAB 2: CREDENTIALS + STEAM GUARD */}
          {tab === 'credentials' && !guardPrompt && (
            <form
              className='flex flex-col gap-3.5 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-5'
              onSubmit={handleCredentialsSubmit}
            >
              <label className='flex flex-col gap-1.5'>
                <span className='text-xs font-semibold text-[var(--fg-primary)]'>
                  {dict.signIn.credentials.usernameLabel}
                </span>
                <div className='flex items-center gap-2 rounded-xl border border-[var(--border-default)] bg-[var(--bg-control)] px-3 py-2.5 focus-within:border-[var(--accent)]'>
                  <TbUser className='text-[var(--fg-muted)]' size={16} />
                  <input
                    required
                    autoComplete='username'
                    className='w-full bg-transparent text-sm text-[var(--fg-primary)] outline-none placeholder:text-[var(--fg-muted)]'
                    placeholder={dict.signIn.credentials.usernamePlaceholder}
                    value={username}
                    onChange={(e) => setUsername(e.target.value)}
                  />
                </div>
              </label>

              <label className='flex flex-col gap-1.5'>
                <span className='text-xs font-semibold text-[var(--fg-primary)]'>
                  {dict.signIn.credentials.passwordLabel}
                </span>
                <div className='flex items-center gap-2 rounded-xl border border-[var(--border-default)] bg-[var(--bg-control)] px-3 py-2.5 focus-within:border-[var(--accent)]'>
                  <TbLock className='text-[var(--fg-muted)]' size={16} />
                  <input
                    required
                    autoComplete='current-password'
                    className='w-full bg-transparent text-sm text-[var(--fg-primary)] outline-none placeholder:text-[var(--fg-muted)]'
                    placeholder={dict.signIn.credentials.passwordPlaceholder}
                    type='password'
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                  />
                </div>
              </label>

              {credError && (
                <div className='rounded-xl border border-red-500/35 bg-red-500/12 px-3 py-2 text-xs text-red-300'>
                  {credError}
                </div>
              )}

              <Button fullWidth loading={submittingCreds} size='lg' type='submit' variant='primary'>
                {submittingCreds
                  ? dict.signIn.credentials.submitting
                  : dict.signIn.credentials.submitButton}
              </Button>
            </form>
          )}

          {tab === 'credentials' && guardPrompt && (
            <form
              className='flex flex-col gap-3.5 rounded-2xl border border-[var(--accent)]/40 bg-[var(--bg-surface)] p-5'
              onSubmit={handleGuardSubmit}
            >
              <div className='flex items-center gap-2 text-sm font-bold text-[var(--fg-primary)]'>
                <TbShieldLock className='text-[var(--accent)]' size={20} />
                <span>{dict.signIn.guard.title}</span>
              </div>
              <p className='text-xs leading-relaxed text-[var(--fg-muted)]'>
                {guardPrompt.guardKind === 'email_code'
                  ? dict.signIn.guard.emailCodeDesc
                  : guardPrompt.guardKind === 'device_confirm'
                    ? dict.signIn.guard.deviceConfirmDesc
                    : dict.signIn.guard.deviceCodeDesc}
              </p>
              {guardPrompt.hint && (
                <div className='text-xs font-medium text-[var(--accent)]'>
                  {dict.signIn.guard.hintLabel.replace('{{hint}}', guardPrompt.hint)}
                </div>
              )}

              <input
                autoFocus
                className='rounded-xl border border-[var(--border-default)] bg-[var(--bg-control)] px-4 py-3 text-center font-mono text-lg font-bold tracking-[0.3em] text-[var(--fg-primary)] uppercase outline-none focus:border-[var(--accent)]'
                maxLength={8}
                placeholder={dict.signIn.guard.codePlaceholder}
                value={guardCode}
                onChange={(e) => setGuardCode(e.target.value.toUpperCase())}
              />

              {credError && (
                <div className='rounded-xl border border-red-500/35 bg-red-500/12 px-3 py-2 text-xs text-red-300'>
                  {credError}
                </div>
              )}

              <div className='flex gap-2'>
                <Button
                  fullWidth
                  type='button'
                  variant='secondary'
                  onClick={() => setGuardPrompt(null)}
                >
                  {dict.signIn.guard.cancelButton}
                </Button>
                <Button fullWidth loading={submittingCreds} type='submit' variant='primary'>
                  {dict.signIn.guard.submitButton}
                </Button>
              </div>
            </form>
          )}

          {/* TAB 3: LOCAL STEAM CLIENT ACCOUNTS */}
          {tab === 'local' && (
            <div className='flex flex-col gap-3 rounded-2xl border border-[var(--border-default)] bg-[var(--bg-surface)] p-4'>
              <div className='flex items-center justify-between'>
                <span className='text-xs font-semibold text-[var(--fg-muted)]'>
                  {bootstrap?.isSteamRunning
                    ? dict.signIn.local.steamRunning
                    : dict.signIn.local.steamNotRunning}
                </span>
                <button
                  className='cursor-pointer rounded-lg p-1.5 text-[var(--fg-muted)] hover:bg-[var(--bg-control)] hover:text-[var(--fg-primary)]'
                  title={dict.signIn.local.refreshAccounts}
                  type='button'
                  onClick={() => void fetchLocalAccounts()}
                >
                  <TbRefresh className={loadingLocal ? 'animate-spin' : ''} size={15} />
                </button>
              </div>

              {localAccounts.length === 0 ? (
                <div className='py-6 text-center text-xs text-[var(--fg-muted)]'>
                  {loadingLocal ? dict.common.loading : dict.signIn.local.emptyAccounts}
                </div>
              ) : (
                <div className='flex max-h-56 flex-col gap-2 overflow-y-auto pr-1'>
                  {localAccounts.map((acc) => {
                    const selected = selectedLocalId === acc.steamId
                    return (
                      <button
                        key={acc.steamId}
                        className={`flex cursor-pointer items-center justify-between rounded-xl border p-2.5 text-left transition ${
                          selected
                            ? 'border-[var(--accent)] bg-[var(--accent)]/12'
                            : 'border-[var(--border-default)] bg-[var(--bg-control)]/50 hover:bg-[var(--bg-control)]'
                        }`}
                        type='button'
                        onClick={() => setSelectedLocalId(acc.steamId)}
                      >
                        <div className='flex min-w-0 items-center gap-3'>
                          <div className='size-10 shrink-0 overflow-hidden rounded-full bg-[var(--bg-tertiary)]'>
                            {acc.avatarUrl ? (
                              <img alt='' className='h-full w-full object-cover' src={acc.avatarUrl} />
                            ) : null}
                          </div>
                          <div className='min-w-0'>
                            <div className='truncate text-sm font-bold text-[var(--fg-primary)]'>
                              {acc.personaName}
                            </div>
                            <div className='truncate font-mono text-[11px] text-[var(--fg-muted)]'>
                              {acc.accountName} • {acc.steamId}
                            </div>
                          </div>
                        </div>
                        {acc.mostRecent && (
                          <span className='shrink-0 rounded-full bg-emerald-500/15 px-2 py-0.5 text-[10px] font-bold text-emerald-300'>
                            {dict.signIn.local.mostRecent}
                          </span>
                        )}
                      </button>
                    )
                  })}
                </div>
              )}

              <Button
                fullWidth
                disabled={!selectedLocalId}
                loading={connectingLocal}
                size='lg'
                variant='primary'
                onClick={() => void handleConnectLocal()}
              >
                {dict.signIn.local.connectButton}
              </Button>
            </div>
          )}
        </div>

        {/* Footer Security Note & Attribution */}
        <div className='mt-6 flex flex-col gap-2 border-t border-[var(--border-default)] pt-4'>
          <p className='text-[11px] leading-relaxed text-[var(--fg-muted)]'>
            {dict.signIn.securityNote}
          </p>
          <div className='flex flex-wrap items-center justify-between gap-2 text-[11px] font-semibold text-[var(--fg-muted)]'>
            <span>Ultra Steam Manager • Open Beta Version</span>
            <a
              className='inline-flex items-center gap-1.5 text-[var(--fg-primary)] transition hover:text-[var(--accent)] hover:underline'
              href='https://github.com/uziii2208'
              rel='noopener noreferrer'
              target='_blank'
              onClick={(e) => {
                e.preventDefault()
                e.stopPropagation()
                void apiClient.openExternalUrl('https://github.com/uziii2208')
              }}
            >
              <FaGithub size={13} />
              <span>@uziii2208 • github.com/uziii2208</span>
            </a>
          </div>
        </div>
      </section>

      {/* Right Full-Bleed Crossfading Game-Art Hero with Lit Vietnamese Display Words */}
      <section className='signin-hero-pane relative hidden flex-1 items-center justify-start overflow-hidden lg:flex'>
        {HERO_COVERS.map((src, idx) => (
          <div
            key={src}
            aria-hidden
            className={`signin-hero-art absolute inset-0 bg-cover bg-center transition-opacity duration-1000 ${
              idx === heroIdx ? 'signin-hero-art--active scale-105 opacity-100' : 'opacity-0'
            }`}
            style={{ backgroundImage: `url(${src})` }}
          />
        ))}
        <div className='signin-hero-vignette absolute inset-0 bg-gradient-to-r from-[#090b10] via-[#090b10]/70 to-[#090b10]/35' />
        <div className='signin-hero-vignette absolute inset-0 bg-gradient-to-t from-[#090b10] via-transparent to-[#090b10]/45' />

        <div className='relative z-10 flex flex-col gap-3 px-14'>
          {dict.signIn.heroList.map((word, idx) => (
            <div
              key={word}
              className={`signin-hero-word text-5xl font-extrabold tracking-tight uppercase xl:text-7xl ${
                idx === litWordIdx ? 'signin-hero-word--lit' : ''
              }`}
              style={{ fontFamily: 'var(--font-display)' }}
            >
              {word}
            </div>
          ))}
          <p className='mt-4 max-w-lg text-sm font-medium text-white/75'>
            {dict.signIn.heroCaption}
          </p>
        </div>
      </section>
    </div>
  )
}
