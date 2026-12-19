// Copyright (c) 2026 @uziii2208 — MIT License
// Typed REST API Client for Uziii Steam Manager (.NET 10 C# Steam Engine)

import type {
  AccountProfile,
  AppPreferences,
  CardFarmerState,
  CredentialsLoginResponse,
  DiscordRpcStatus,
  EngineBootstrapState,
  FreeSteamEventsCatalog,
  GameItem,
  GameSamData,
  IdlingStatus,
  LocalSteamAccountCandidate,
  PersonaStateOption,
  QrSessionStartResponse,
  QrSessionStatus,
  TimedUnlockerState,
} from '@/types/api'

export const API_BASE_URL = (process.env.NEXT_PUBLIC_UZIII_API_BASE || '').replace(/\/+$/, '')

export class ApiClientError extends Error {
  public readonly status: number
  public readonly isOffline: boolean
  public readonly endpoint: string

  constructor(message: string, options: { status: number; isOffline: boolean; endpoint: string }) {
    super(message)
    this.name = 'ApiClientError'
    this.status = options.status
    this.isOffline = options.isOffline
    this.endpoint = options.endpoint
  }
}

interface RequestOptions extends Omit<RequestInit, 'body'> {
  body?: unknown
  timeoutMs?: number
}

async function requestJson<T>(path: string, options: RequestOptions = {}): Promise<T> {
  const { body, timeoutMs = 15000, headers, ...rest } = options
  const url = `${API_BASE_URL}${path}`
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), timeoutMs)

  try {
    const response = await fetch(url, {
      ...rest,
      headers: {
        Accept: 'application/json',
        ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}),
        ...(headers || {}),
      },
      body: body !== undefined ? JSON.stringify(body) : undefined,
      signal: controller.signal,
    })

    if (!response.ok) {
      let serverMessage = ''
      try {
        const errPayload = (await response.json()) as { error?: string; message?: string }
        serverMessage = errPayload.message || errPayload.error || ''
      } catch {
        serverMessage = await response.text().catch(() => '')
      }

      throw new ApiClientError(
        serverMessage || `Yêu cầu thất bại (${response.status} ${response.statusText})`,
        {
          status: response.status,
          isOffline: false,
          endpoint: path,
        }
      )
    }

    if (response.status === 204) {
      return undefined as T
    }

    const text = await response.text()
    if (!text) {
      return undefined as T
    }
    return JSON.parse(text) as T
  } catch (err) {
    if (err instanceof ApiClientError) {
      throw err
    }

    const isAbort = err instanceof DOMException && err.name === 'AbortError'
    const friendlyMessage = isAbort
      ? 'Kết nối tới Ultra Steam Engine bị quá thời gian chờ (Timeout).'
      : 'Không thể kết nối tới Ultra Steam Engine cục bộ. Hãy kiểm tra tiến trình backend đã khởi chạy.'

    throw new ApiClientError(friendlyMessage, {
      status: 0,
      isOffline: true,
      endpoint: path,
    })
  } finally {
    clearTimeout(timer)
  }
}

// ─── Bootstrap ──────────────────────────────────────────────────────────────
export function getBootstrap(): Promise<EngineBootstrapState> {
  return requestJson<EngineBootstrapState>('/api/bootstrap', { method: 'GET', timeoutMs: 6000 })
}

// ─── Desktop Window Frame Controls ──────────────────────────────────────────
export function minimizeWindow(): Promise<void> {
  return requestJson<void>('/api/window/minimize', { method: 'POST' })
}

export function maximizeWindow(): Promise<{ isMaximized?: boolean } | void> {
  return requestJson<{ isMaximized?: boolean } | void>('/api/window/maximize', { method: 'POST' })
}

export function closeWindow(): Promise<void> {
  return requestJson<void>('/api/window/close', { method: 'POST' })
}

export async function openExternalUrl(url: string): Promise<void> {
  try {
    await requestJson<void>('/api/window/open-url', { method: 'POST', body: { url } })
  } catch {
    if (typeof window !== 'undefined') {
      window.open(url, '_blank', 'noopener,noreferrer')
    }
  }
}

// ─── Authentication & Sessions (/api/auth/*) ────────────────────────────────
export function getLocalSteamAccounts(): Promise<LocalSteamAccountCandidate[]> {
  return requestJson<LocalSteamAccountCandidate[]>('/api/auth/local-accounts', { method: 'GET' })
}

export function connectLocalSteam(steamId?: string): Promise<AccountProfile> {
  return requestJson<AccountProfile>('/api/auth/local', {
    method: 'POST',
    body: { steamId: steamId ?? null },
  })
}

export function startQrSession(): Promise<QrSessionStartResponse> {
  return requestJson<QrSessionStartResponse>('/api/auth/qr/start', { method: 'POST' })
}

export function pollQrSession(sessionId: string): Promise<QrSessionStatus> {
  return requestJson<QrSessionStatus>(
    `/api/auth/qr/status?sessionId=${encodeURIComponent(sessionId)}`,
    { method: 'GET' }
  )
}

export function cancelQrSession(sessionId: string): Promise<void> {
  return requestJson<void>('/api/auth/qr/cancel', {
    method: 'POST',
    body: { sessionId },
  })
}

export function loginWithCredentials(payload: {
  username: string
  password: string
  remember?: boolean
}): Promise<CredentialsLoginResponse> {
  return requestJson<CredentialsLoginResponse>('/api/auth/login', {
    method: 'POST',
    body: {
      username: payload.username,
      password: payload.password,
      remember: payload.remember ?? true,
    },
    timeoutMs: 25000,
  })
}

export function submitSteamGuard(payload: {
  pendingId: string
  code: string
}): Promise<CredentialsLoginResponse> {
  return requestJson<CredentialsLoginResponse>('/api/auth/guard', {
    method: 'POST',
    body: payload,
    timeoutMs: 25000,
  })
}

export function switchAccount(key: string): Promise<AccountProfile> {
  return requestJson<AccountProfile>('/api/auth/switch', {
    method: 'POST',
    body: { key },
  })
}

export function removeSavedAccount(key: string): Promise<void> {
  return requestJson<void>('/api/auth/remove', {
    method: 'POST',
    body: { key },
  })
}

export function logout(): Promise<void> {
  return requestJson<void>('/api/auth/logout', { method: 'POST' })
}

export function updatePersonaState(payload: {
  personaState: PersonaStateOption
  customStatus?: string | null
}): Promise<AccountProfile> {
  return requestJson<AccountProfile>('/api/auth/persona', {
    method: 'POST',
    body: payload,
  })
}

// ─── Games & Favorites (/api/games, /api/favorites/toggle) ──────────────────
export function getGames(forceRefresh = false): Promise<GameItem[]> {
  const query = forceRefresh ? '?refresh=true' : ''
  return requestJson<GameItem[]>(`/api/games${query}`, { method: 'GET', timeoutMs: 25000 })
}

export function toggleFavorite(appId: number): Promise<{ favorites: number[] } | number[]> {
  return requestJson<{ favorites: number[] } | number[]>('/api/favorites/toggle', {
    method: 'POST',
    body: { appId },
  })
}

// ─── Idling & Auto-Idle (/api/idling/*) ─────────────────────────────────────
export function getIdlingStatus(): Promise<IdlingStatus> {
  return requestJson<IdlingStatus>('/api/idling/status', { method: 'GET' })
}

export function startIdling(appIdOrIds: number | number[]): Promise<IdlingStatus> {
  const appIds = Array.isArray(appIdOrIds) ? appIdOrIds : [appIdOrIds]
  return requestJson<IdlingStatus>('/api/idling/start', {
    method: 'POST',
    body: { appId: appIds[0], appIds },
  })
}

export function stopIdling(appIdOrIds: number | number[]): Promise<IdlingStatus> {
  const appIds = Array.isArray(appIdOrIds) ? appIdOrIds : [appIdOrIds]
  return requestJson<IdlingStatus>('/api/idling/stop', {
    method: 'POST',
    body: { appId: appIds[0], appIds },
  })
}

export async function toggleIdling(appId: number, currentlyIdling?: boolean): Promise<IdlingStatus> {
  try {
    return await requestJson<IdlingStatus>('/api/idling/toggle', {
      method: 'POST',
      body: { appId },
    })
  } catch (err) {
    if (err instanceof ApiClientError && err.status === 404 && currentlyIdling !== undefined) {
      return currentlyIdling ? stopIdling(appId) : startIdling(appId)
    }
    throw err
  }
}

export function stopAllIdling(): Promise<IdlingStatus> {
  return requestJson<IdlingStatus>('/api/idling/stop-all', { method: 'POST' })
}

export function setIdlingApps(appIds: number[]): Promise<IdlingStatus> {
  return requestJson<IdlingStatus>('/api/idling/set', {
    method: 'POST',
    body: { appIds },
    timeoutMs: 25000,
  })
}

export function rotateIdlingBatch(): Promise<IdlingStatus> {
  return requestJson<IdlingStatus>('/api/idling/rotate', { method: 'POST' })
}

export function updateAutoIdle(payload: {
  enabled?: boolean
  appIds?: number[]
}): Promise<IdlingStatus> {
  return requestJson<IdlingStatus>('/api/idling/auto', {
    method: 'POST',
    body: {
      enabled: payload.enabled,
      autoIdleEnabled: payload.enabled,
      appIds: payload.appIds,
      autoIdleAppIds: payload.appIds,
    },
  })
}

// ─── SAM Achievement & Stat Manager (/api/sam/*) ────────────────────────────
export async function getGameSamData(appId: number): Promise<GameSamData> {
  try {
    return await requestJson<GameSamData>(`/api/sam/${appId}`, { method: 'GET', timeoutMs: 25000 })
  } catch (err) {
    if (err instanceof ApiClientError && err.status === 404) {
      return requestJson<GameSamData>(`/api/sam?appId=${appId}`, { method: 'GET', timeoutMs: 25000 })
    }
    throw err
  }
}

export interface SamCommitPayload {
  appId: number
  achievements?: { id: string; achieved: boolean }[]
  stats?: { id: string; value: number }[]
}

export async function commitSamChanges(payload: SamCommitPayload): Promise<GameSamData> {
  try {
    return await requestJson<GameSamData>('/api/sam/commit', {
      method: 'POST',
      body: payload,
      timeoutMs: 25000,
    })
  } catch (err) {
    if (err instanceof ApiClientError && err.status === 404) {
      return requestJson<GameSamData>(`/api/sam/${payload.appId}/commit`, {
        method: 'POST',
        body: payload,
        timeoutMs: 25000,
      })
    }
    throw err
  }
}

export function resetAllSamAchievements(
  appId: number,
  resetStats = false
): Promise<GameSamData> {
  return requestJson<GameSamData>('/api/sam/reset', {
    method: 'POST',
    body: { appId, resetStats },
    timeoutMs: 25000,
  })
}

// ─── Timed Achievement Unlocker (/api/unlocker/*) ───────────────────────────
export type TimedUnlockerConfigInput = Partial<
  Pick<
    TimedUnlockerState,
    'intervalMinSec' | 'intervalMaxSec' | 'idleWhileUnlocking' | 'skipHidden' | 'queue'
  >
>

export function getTimedUnlockerStatus(): Promise<TimedUnlockerState> {
  return requestJson<TimedUnlockerState>('/api/unlocker/status', { method: 'GET' })
}

export function startTimedUnlocker(
  config?: TimedUnlockerConfigInput
): Promise<TimedUnlockerState> {
  return requestJson<TimedUnlockerState>('/api/unlocker/start', {
    method: 'POST',
    body: config ?? {},
  })
}

export function stopTimedUnlocker(): Promise<TimedUnlockerState> {
  return requestJson<TimedUnlockerState>('/api/unlocker/stop', { method: 'POST' })
}

export function updateTimedUnlockerConfig(
  config: TimedUnlockerConfigInput
): Promise<TimedUnlockerState> {
  return requestJson<TimedUnlockerState>('/api/unlocker/config', {
    method: 'POST',
    body: config,
  })
}

// ─── Card Farmer (/api/farmer/*) ────────────────────────────────────────────
export function getCardFarmerStatus(): Promise<CardFarmerState> {
  return requestJson<CardFarmerState>('/api/farmer/status', { method: 'GET' })
}

export function startCardFarmer(): Promise<CardFarmerState> {
  return requestJson<CardFarmerState>('/api/farmer/start', { method: 'POST', timeoutMs: 25000 })
}

export function stopCardFarmer(): Promise<CardFarmerState> {
  return requestJson<CardFarmerState>('/api/farmer/stop', { method: 'POST' })
}

// ─── Free Steam Events & Discord Rich Presence (/api/free-games/*, /api/discord/*) ───
export function getFreeSteamEvents(forceRefresh = false): Promise<FreeSteamEventsCatalog> {
  const query = forceRefresh ? '?refresh=true' : ''
  return requestJson<FreeSteamEventsCatalog>(`/api/free-games${query}`, {
    method: 'GET',
    timeoutMs: 20000,
  })
}

export function claimFreeSteamGame(
  appId: number,
  parentAppId?: number | null
): Promise<{ granted: boolean; message: string }> {
  return requestJson<{ granted: boolean; message: string }>('/api/free-games/claim', {
    method: 'POST',
    body: { appId, parentAppId: parentAppId ?? null },
    timeoutMs: 15000,
  })
}

export function getDiscordRpcStatus(): Promise<DiscordRpcStatus> {
  return requestJson<DiscordRpcStatus>('/api/discord/status', { method: 'GET' })
}

// ─── Preferences (/api/preferences) ─────────────────────────────────────────
export async function savePreferences(
  preferences: Partial<AppPreferences>
): Promise<AppPreferences> {
  try {
    return await requestJson<AppPreferences>('/api/preferences', {
      method: 'POST',
      body: preferences,
    })
  } catch (err) {
    if (err instanceof ApiClientError && err.status === 405) {
      return requestJson<AppPreferences>('/api/preferences', {
        method: 'PUT',
        body: preferences,
      })
    }
    throw err
  }
}

export const apiClient = {
  getBootstrap,
  minimizeWindow,
  maximizeWindow,
  closeWindow,
  openExternalUrl,
  getLocalSteamAccounts,
  connectLocalSteam,
  startQrSession,
  pollQrSession,
  cancelQrSession,
  loginWithCredentials,
  submitSteamGuard,
  switchAccount,
  removeSavedAccount,
  logout,
  updatePersonaState,
  getGames,
  toggleFavorite,
  getIdlingStatus,
  startIdling,
  stopIdling,
  toggleIdling,
  stopAllIdling,
  setIdlingApps,
  rotateIdlingBatch,
  updateAutoIdle,
  getGameSamData,
  commitSamChanges,
  resetAllSamAchievements,
  getTimedUnlockerStatus,
  startTimedUnlocker,
  stopTimedUnlocker,
  updateTimedUnlockerConfig,
  getCardFarmerStatus,
  startCardFarmer,
  stopCardFarmer,
  getFreeSteamEvents,
  claimFreeSteamGame,
  getDiscordRpcStatus,
  savePreferences,
}

export default apiClient
