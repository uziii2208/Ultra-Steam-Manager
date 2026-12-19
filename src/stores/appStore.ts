// Copyright (c) 2026 @uziii2208 — MIT License
// Central Zustand Application Store for Uziii Steam Manager

import { create } from 'zustand'
import type {
  AccountProfile,
  AppPreferences,
  CardFarmerState,
  EngineBootstrapState,
  GameItem,
  IdlingStatus,
  PersonaStateOption,
  TimedUnlockerState,
} from '@/types/api'
import { apiClient, ApiClientError } from '@/lib/apiClient'
import { applyThemePreset } from '@/theme/presets'
import { applyFontChoice, DEFAULT_FONT_ID } from '@/theme/fonts'
import { getDictionary, setAppLanguage } from '@/i18n'

export type AppRoute =
  | 'games'
  | 'free-games'
  | 'idling'
  | 'favorites'
  | 'card-farming'
  | 'timed-unlocker'
  | 'auto-idle'

export type ToastVariant = 'info' | 'success' | 'warning' | 'error'

export interface ToastItem {
  id: string
  type: ToastVariant
  title?: string
  message: string
  durationMs?: number
}

export const DEFAULT_PREFERENCES: AppPreferences = {
  language: 'vi-VN',
  theme: 'default',
  font: DEFAULT_FONT_ID,
  cardStyle: 'cover',
  customBackgroundDataUrl: null,
  disableTooltips: false,
  closeToTray: true,
  startMinimized: false,
  antiAway: true,
  steamWebApiKey: null,
  steamSessionIdCookie: null,
  steamLoginSecureCookie: null,
  discordRpcEnabled: false,
  discordRpcMode: 'auto',
  discordRpcCustomAppId: null,
  discordRpcCustomState: 'Đang chơi trên Steam',
  discordRpcClientId: null,
  discordRpcShowButton: true,
  ambientForceMotion: true,
  ambientIntensity: 0.9,
  ambientFps: 30,
  ambientInteractive: true,
}

const DEFAULT_IDLING_STATUS: IdlingStatus = {
  activeAppIds: [],
  startedAtUnixMs: {},
  autoIdleAppIds: [],
  autoIdleEnabled: false,
}

const DEFAULT_TIMED_UNLOCKER: TimedUnlockerState = {
  isRunning: false,
  startedAtMs: 0,
  intervalMinSec: 45,
  intervalMaxSec: 120,
  idleWhileUnlocking: true,
  skipHidden: false,
  queue: [],
  currentAppId: null,
  currentAppName: null,
  nextAchievementName: null,
  nextUnlockAtMs: null,
  unlockedThisSession: 0,
  remainingCount: 0,
  recentUnlocks: [],
}

const DEFAULT_CARD_FARMER: CardFarmerState = {
  isRunning: false,
  startedAtMs: 0,
  hasCommunityCookies: false,
  activeGames: [],
  queuedGames: [],
  completedGames: [],
  cardsDroppedThisSession: 0,
  nextCheckAtMs: null,
}

const LOCAL_PREFS_STORAGE_KEY = 'uziii.preferences.v1'

function loadCachedPreferences(): AppPreferences {
  if (typeof window === 'undefined') return DEFAULT_PREFERENCES
  try {
    const raw = window.localStorage.getItem(LOCAL_PREFS_STORAGE_KEY)
    if (!raw) return DEFAULT_PREFERENCES
    const parsed = JSON.parse(raw) as Partial<AppPreferences>
    return { ...DEFAULT_PREFERENCES, ...parsed }
  } catch {
    return DEFAULT_PREFERENCES
  }
}

function cachePreferences(prefs: AppPreferences): void {
  if (typeof window === 'undefined') return
  try {
    window.localStorage.setItem(LOCAL_PREFS_STORAGE_KEY, JSON.stringify(prefs))
  } catch {
    // Ignore storage quota warnings (e.g. large custom background data URLs)
  }
}

function applyVisualPreferences(prefs: AppPreferences): void {
  applyThemePreset(prefs.theme, {
    hasCustomBackground: Boolean(prefs.customBackgroundDataUrl),
  })
  applyFontChoice(prefs.font)
  void setAppLanguage(prefs.language)
}

function createOfflineBootstrap(existing?: EngineBootstrapState | null): EngineBootstrapState {
  const prefs = existing?.preferences ?? loadCachedPreferences()
  return {
    engineVersion: existing?.engineVersion ?? 'Open Beta Version',
    isDesktopWebView: false,
    isSteamInstalled: existing?.isSteamInstalled ?? false,
    isSteamRunning: existing?.isSteamRunning ?? false,
    activeAccount: existing?.activeAccount ?? null,
    savedAccounts: existing?.savedAccounts ?? [],
    preferences: prefs,
    idling: existing?.idling ?? DEFAULT_IDLING_STATUS,
    favorites: existing?.favorites ?? [],
    timedUnlocker: existing?.timedUnlocker ?? DEFAULT_TIMED_UNLOCKER,
    cardFarmer: existing?.cardFarmer ?? DEFAULT_CARD_FARMER,
  }
}

export interface AppStoreState {
  bootstrap: EngineBootstrapState | null
  isBootstrapping: boolean
  engineOnline: boolean
  games: GameItem[]
  isLoadingGames: boolean
  activeRoute: AppRoute
  samGame: { appId: number; name: string } | null
  settingsOpen: boolean
  settingsTab: string
  sidebarCollapsed: boolean
  searchModalOpen: boolean
  toasts: ToastItem[]

  // Actions
  refreshBootstrap: (silent?: boolean) => Promise<EngineBootstrapState>
  loadGames: (forceRefresh?: boolean) => Promise<GameItem[]>
  setActiveRoute: (route: AppRoute) => void
  setSamGame: (game: { appId: number; name: string } | null) => void
  openSam: (game: { appId: number; name: string }) => void
  closeSam: () => void
  setSettingsOpen: (open: boolean, tab?: string) => void
  openSettings: (tab?: string) => void
  closeSettings: () => void
  setSettingsTab: (tab: string) => void
  setSidebarCollapsed: (collapsed: boolean) => void
  toggleSidebar: () => void
  setSearchModalOpen: (open: boolean) => void
  setActiveAccount: (account: AccountProfile | null) => void
  logoutAccount: () => Promise<void>
  setPersonaState: (personaState: PersonaStateOption, customStatus?: string | null) => Promise<void>
  toggleIdle: (appId: number, gameName?: string) => Promise<void>
  startIdling: (appIds: number | number[]) => Promise<void>
  idleAllGames: (appIds?: number[]) => Promise<void>
  rotateIdlingBatch: () => Promise<void>
  stopIdling: (appIds: number | number[]) => Promise<void>
  stopAllIdling: () => Promise<void>
  updateAutoIdle: (payload: { enabled?: boolean; appIds?: number[] }) => Promise<void>
  toggleFavorite: (appId: number) => Promise<void>
  pinGameToDiscord: (appId: number, gameName?: string) => Promise<void>
  savePreferences: (patch: Partial<AppPreferences>) => Promise<void>
  setTimedUnlockerState: (state: TimedUnlockerState) => void
  setCardFarmerState: (state: CardFarmerState) => void
  pushToast: (toast: Omit<ToastItem, 'id' | 'type'> & { id?: string; type?: ToastVariant }) => string
  dismissToast: (id: string) => void
  clearToasts: () => void
}

let toastSeq = 0
let isRefreshingBootstrap = false
let inFlightBootstrapPromise: Promise<EngineBootstrapState> | null = null
let lastAppliedPrefsJson = ''
let lastBootstrapRef: EngineBootstrapState | null = null
let lastBootstrapJson = ''

function syncPreferencesSideEffects(prefs: AppPreferences): void {
  const serialized = JSON.stringify(prefs)
  if (serialized === lastAppliedPrefsJson) return
  lastAppliedPrefsJson = serialized
  cachePreferences(prefs)
  applyVisualPreferences(prefs)
}

function shareIfUnchanged<T>(prevVal: T | undefined, nextVal: T): T {
  if (prevVal === undefined) return nextVal
  if (prevVal === nextVal) return prevVal
  return JSON.stringify(prevVal) === JSON.stringify(nextVal) ? prevVal : nextVal
}

export const useAppStore = create<AppStoreState>((set, get) => ({
  bootstrap: null,
  isBootstrapping: true,
  engineOnline: false,
  games: [],
  isLoadingGames: false,
  activeRoute: 'games',
  samGame: null,
  settingsOpen: false,
  settingsTab: 'general',
  sidebarCollapsed: false,
  searchModalOpen: false,
  toasts: [],

  refreshBootstrap: async (silent = false) => {
    if (silent && isRefreshingBootstrap && inFlightBootstrapPromise) {
      return inFlightBootstrapPromise
    }
    if (!silent) {
      set({ isBootstrapping: true })
    }

    isRefreshingBootstrap = true
    const run = async (): Promise<EngineBootstrapState> => {
      try {
        const state = await apiClient.getBootstrap()
        const mergedPrefs: AppPreferences = {
          ...DEFAULT_PREFERENCES,
          ...state.preferences,
        }
        syncPreferencesSideEffects(mergedPrefs)

        const prev = get().bootstrap
        const normalizedState: EngineBootstrapState = {
          ...state,
          activeAccount: shareIfUnchanged(prev?.activeAccount, state.activeAccount),
          savedAccounts: shareIfUnchanged(prev?.savedAccounts, state.savedAccounts),
          preferences: shareIfUnchanged(prev?.preferences, mergedPrefs),
          idling: shareIfUnchanged(prev?.idling, state.idling),
          favorites: shareIfUnchanged(prev?.favorites, state.favorites),
          timedUnlocker: shareIfUnchanged(prev?.timedUnlocker, state.timedUnlocker),
          cardFarmer: shareIfUnchanged(prev?.cardFarmer, state.cardFarmer),
          discordRpc: shareIfUnchanged(prev?.discordRpc, state.discordRpc),
        }

        const nextJson = JSON.stringify(normalizedState)
        const prevJson =
          prev && prev === lastBootstrapRef
            ? lastBootstrapJson
            : prev
              ? JSON.stringify(prev)
              : ''

        if (
          silent &&
          prev &&
          nextJson === prevJson &&
          get().engineOnline &&
          !get().isBootstrapping
        ) {
          lastBootstrapRef = prev
          lastBootstrapJson = prevJson
          return prev
        }

        lastBootstrapRef = normalizedState
        lastBootstrapJson = nextJson
        set({
          bootstrap: normalizedState,
          engineOnline: true,
          isBootstrapping: false,
        })
        return normalizedState
      } catch {
        const prev = get().bootstrap
        const fallback = createOfflineBootstrap(prev)
        syncPreferencesSideEffects(fallback.preferences)

        const nextJson = JSON.stringify(fallback)
        const prevJson =
          prev && prev === lastBootstrapRef
            ? lastBootstrapJson
            : prev
              ? JSON.stringify(prev)
              : ''

        if (
          silent &&
          prev &&
          nextJson === prevJson &&
          !get().engineOnline &&
          !get().isBootstrapping
        ) {
          return prev
        }

        lastBootstrapRef = fallback
        lastBootstrapJson = nextJson
        set({
          bootstrap: fallback,
          engineOnline: false,
          isBootstrapping: false,
        })
        return fallback
      } finally {
        isRefreshingBootstrap = false
        inFlightBootstrapPromise = null
      }
    }

    const promise = run()
    inFlightBootstrapPromise = promise
    return promise
  },

  loadGames: async (forceRefresh = false) => {
    set({ isLoadingGames: true })
    try {
      const games = await apiClient.getGames(forceRefresh)
      set({ games, isLoadingGames: false, engineOnline: true })
      return games
    } catch (err) {
      set({ isLoadingGames: false })
      if (err instanceof ApiClientError && !err.isOffline) {
        get().pushToast({ type: 'error', message: err.message })
      }
      return get().games
    }
  },

  setActiveRoute: (route) => set({ activeRoute: route }),

  setSamGame: (game) => set({ samGame: game }),
  openSam: (game) => set({ samGame: game }),
  closeSam: () => set({ samGame: null }),

  setSettingsOpen: (open, tab) =>
    set((state) => ({
      settingsOpen: open,
      settingsTab: tab ?? state.settingsTab,
    })),
  openSettings: (tab) =>
    set((state) => ({
      settingsOpen: true,
      settingsTab: tab ?? state.settingsTab,
    })),
  closeSettings: () => set({ settingsOpen: false }),
  setSettingsTab: (tab) => set({ settingsTab: tab }),

  setSidebarCollapsed: (collapsed) => set({ sidebarCollapsed: collapsed }),
  toggleSidebar: () => set((state) => ({ sidebarCollapsed: !state.sidebarCollapsed })),

  setSearchModalOpen: (open) => set({ searchModalOpen: open }),

  setActiveAccount: (account) =>
    set((state) => {
      const current = state.bootstrap ?? createOfflineBootstrap()
      const savedAccounts = account
        ? [account, ...current.savedAccounts.filter((item) => item.key !== account.key)]
        : current.savedAccounts
      return {
        bootstrap: {
          ...current,
          activeAccount: account,
          savedAccounts,
        },
      }
    }),

  logoutAccount: async () => {
    try {
      await apiClient.logout()
    } catch {
      // Allow local sign-out even if engine is offline
    }
    set((state) => ({
      games: [],
      samGame: null,
      bootstrap: state.bootstrap ? { ...state.bootstrap, activeAccount: null } : null,
    }))
  },

  setPersonaState: async (personaState, customStatus) => {
    try {
      const updated = await apiClient.updatePersonaState({ personaState, customStatus })
      get().setActiveAccount(updated)
    } catch (err) {
      get().pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : 'Không thể đổi trạng thái Steam.',
      })
    }
  },

  toggleIdle: async (appId, gameName) => {
    const current = get().bootstrap
    const activeIds = current?.idling.activeAppIds ?? []
    const wasIdling = activeIds.includes(appId)
    const resolvedName =
      gameName || get().games.find((g) => g.appId === appId)?.name || `App ${appId}`
    const dict = getDictionary(current?.preferences.language)

    try {
      const idling = await apiClient.toggleIdling(appId, wasIdling)
      set((state) => ({
        bootstrap: state.bootstrap ? { ...state.bootstrap, idling } : null,
      }))
      get().pushToast({
        type: 'success',
        message: (wasIdling ? dict.toasts.idleStopped : dict.toasts.idleStarted).replace(
          '{{name}}',
          resolvedName
        ),
      })
    } catch (err) {
      get().pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : 'Không thể thay đổi trạng thái treo game.',
      })
    }
  },

  startIdling: async (appIds) => {
    try {
      const idling = await apiClient.startIdling(appIds)
      set((state) => ({
        bootstrap: state.bootstrap ? { ...state.bootstrap, idling } : null,
      }))
    } catch (err) {
      get().pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : 'Không thể bắt đầu treo game.',
      })
    }
  },

  idleAllGames: async (explicitAppIds) => {
    const targetIds =
      explicitAppIds && explicitAppIds.length > 0
        ? explicitAppIds
        : get().games.map((g) => g.appId)
    if (targetIds.length === 0) return
    const dict = getDictionary(get().bootstrap?.preferences.language)
    try {
      const idling = await apiClient.setIdlingApps(targetIds)
      set((state) => ({
        bootstrap: state.bootstrap ? { ...state.bootstrap, idling } : null,
      }))
      get().pushToast({
        type: 'success',
        message: dict.toasts.idleStartedAll.replace('{{count}}', String(idling.activeAppIds.length)),
      })
    } catch (err) {
      get().pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : 'Không thể bắt đầu treo toàn bộ game.',
      })
    }
  },

  rotateIdlingBatch: async () => {
    const dict = getDictionary(get().bootstrap?.preferences.language)
    try {
      const idling = await apiClient.rotateIdlingBatch()
      set((state) => ({
        bootstrap: state.bootstrap ? { ...state.bootstrap, idling } : null,
      }))
      get().pushToast({
        type: 'info',
        message: dict.toasts.batchRotated
          .replace('{{index}}', String(idling.batchIndex ?? 1))
          .replace('{{total}}', String(idling.batchCount ?? 1)),
      })
    } catch (err) {
      get().pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : 'Không thể chuyển lô treo game.',
      })
    }
  },

  stopIdling: async (appIds) => {
    try {
      const idling = await apiClient.stopIdling(appIds)
      set((state) => ({
        bootstrap: state.bootstrap ? { ...state.bootstrap, idling } : null,
      }))
    } catch (err) {
      get().pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : 'Không thể dừng treo game.',
      })
    }
  },

  stopAllIdling: async () => {
    const dict = getDictionary(get().bootstrap?.preferences.language)
    try {
      const idling = await apiClient.stopAllIdling()
      set((state) => ({
        bootstrap: state.bootstrap ? { ...state.bootstrap, idling } : null,
      }))
      get().pushToast({ type: 'info', message: dict.toasts.idleStoppedAll })
    } catch (err) {
      get().pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : 'Không thể dừng tất cả game đang treo.',
      })
    }
  },

  updateAutoIdle: async (payload) => {
    try {
      const idling = await apiClient.updateAutoIdle(payload)
      set((state) => ({
        bootstrap: state.bootstrap ? { ...state.bootstrap, idling } : null,
      }))
    } catch (err) {
      get().pushToast({
        type: 'error',
        message: err instanceof Error ? err.message : 'Không thể cập nhật Tự động treo.',
      })
    }
  },

  toggleFavorite: async (appId) => {
    const current = get().bootstrap ?? createOfflineBootstrap()
    const wasFav = current.favorites.includes(appId)
    const optimistic = wasFav
      ? current.favorites.filter((id) => id !== appId)
      : [...current.favorites, appId]

    set({
      bootstrap: { ...current, favorites: optimistic },
    })

    try {
      const res = await apiClient.toggleFavorite(appId)
      const favorites = Array.isArray(res) ? res : res.favorites
      if (Array.isArray(favorites)) {
        set((state) => ({
          bootstrap: state.bootstrap ? { ...state.bootstrap, favorites } : null,
        }))
      }
    } catch (err) {
      if (err instanceof ApiClientError && !err.isOffline) {
        set((state) => ({
          bootstrap: state.bootstrap ? { ...state.bootstrap, favorites: current.favorites } : null,
        }))
        get().pushToast({ type: 'error', message: err.message })
      }
    }
  },

  pinGameToDiscord: async (appId, gameName) => {
    const prefs = get().bootstrap?.preferences ?? DEFAULT_PREFERENCES
    const dict = getDictionary(prefs.language)
    const isAlreadyPinned =
      prefs.discordRpcEnabled &&
      prefs.discordRpcMode === 'custom' &&
      prefs.discordRpcCustomAppId === appId

    if (isAlreadyPinned) {
      await get().savePreferences({
        discordRpcMode: 'auto',
        discordRpcCustomAppId: null,
      })
      get().pushToast({ type: 'info', message: dict.toasts.discordUnpinned })
    } else {
      const resolvedName =
        gameName || get().games.find((g) => g.appId === appId)?.name || `App ${appId}`
      await get().savePreferences({
        discordRpcEnabled: true,
        discordRpcMode: 'custom',
        discordRpcCustomAppId: appId,
      })
      get().pushToast({
        type: 'success',
        message: dict.toasts.discordPinned.replace('{{name}}', resolvedName),
      })
    }
  },

  savePreferences: async (patch) => {
    const currentBootstrap = get().bootstrap ?? createOfflineBootstrap()
    const nextPrefs: AppPreferences = {
      ...currentBootstrap.preferences,
      ...patch,
    }

    syncPreferencesSideEffects(nextPrefs)
    set({
      bootstrap: {
        ...currentBootstrap,
        preferences: nextPrefs,
      },
    })

    try {
      const saved = await apiClient.savePreferences(nextPrefs)
      if (saved) {
        const merged = { ...nextPrefs, ...saved }
        syncPreferencesSideEffects(merged)
        set((state) => ({
          bootstrap: state.bootstrap ? { ...state.bootstrap, preferences: merged } : null,
        }))
      }
    } catch (err) {
      if (err instanceof ApiClientError && !err.isOffline) {
        get().pushToast({ type: 'error', message: err.message })
      }
    }
  },

  setTimedUnlockerState: (timedUnlocker) =>
    set((state) => ({
      bootstrap: state.bootstrap ? { ...state.bootstrap, timedUnlocker } : null,
    })),

  setCardFarmerState: (cardFarmer) =>
    set((state) => ({
      bootstrap: state.bootstrap ? { ...state.bootstrap, cardFarmer } : null,
    })),

  pushToast: (input) => {
    const id = input.id ?? `toast-${Date.now()}-${++toastSeq}`
    const item: ToastItem = {
      id,
      type: input.type ?? 'info',
      title: input.title,
      message: input.message,
      durationMs: input.durationMs ?? 3800,
    }

    set((state) => ({
      toasts: [...state.toasts.slice(-4), item],
    }))

    if (typeof window !== 'undefined' && (item.durationMs ?? 0) > 0) {
      window.setTimeout(() => {
        get().dismissToast(id)
      }, item.durationMs)
    }

    return id
  },

  dismissToast: (id) =>
    set((state) => ({
      toasts: state.toasts.filter((t) => t.id !== id),
    })),

  clearToasts: () => set({ toasts: [] }),
}))

export default useAppStore
