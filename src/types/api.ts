// Shared Clean-Room API Contract between Next.js UI and UziiiSteamManager (.NET 10 C# Steam Engine)
// Copyright (c) 2026 @uziii2208 — MIT License

export type AuthMode = 'steamkit' | 'local'

export type PersonaStateOption =
  | 'Online'
  | 'Busy'
  | 'Away'
  | 'Snooze'
  | 'LookingToTrade'
  | 'LookingToPlay'
  | 'Invisible'

export interface AccountProfile {
  key: string
  mode: AuthMode
  steamId: string
  username: string
  personaName: string
  avatarUrl: string | null
  personaState: PersonaStateOption
  customStatus: string | null
}

export interface LocalSteamAccountCandidate {
  steamId: string
  accountName: string
  personaName: string
  avatarUrl: string | null
  mostRecent: boolean
  timestamp: number
}

export interface QrSessionStartResponse {
  sessionId: string
  challengeUrl: string
}

export type QrSessionStatus =
  | { state: 'waiting'; challengeUrl: string }
  | { state: 'scanned'; challengeUrl: string }
  | { state: 'approved'; account: AccountProfile }
  | { state: 'expired'; message: string }
  | { state: 'error'; message: string }

export type CredentialsLoginResponse =
  | { status: 'authenticated'; account: AccountProfile }
  | { status: 'guard_required'; pendingId: string; guardKind: 'device_code' | 'email_code' | 'device_confirm'; hint: string | null }
  | { status: 'error'; message: string }

export interface GameItem {
  appId: number
  name: string
  playtimeMinutes: number
  lastPlayedUnix: number
  achievementsUnlocked: number | null
  achievementsTotal: number | null
  cardDropsRemaining?: number
  coverUrl?: string
  headerUrl?: string
  heroUrl?: string
}

export type RarityTier = 'common' | 'uncommon' | 'rare' | 'epic' | 'legendary'

export interface AchievementItem {
  id: string
  bitIndex: number
  statId: number
  name: string
  description: string
  iconUnlocked: string
  iconLocked: string
  achieved: boolean
  unlockTimeUnix: number
  globalPercent?: number
  hidden: boolean
  protectedByServer: boolean
}

export interface StatItem {
  id: string
  statNum: number
  name: string
  kind: 'int' | 'float'
  value: number
  incrementOnly: boolean
  protectedByServer: boolean
}

export interface GameSamData {
  appId: number
  gameName: string
  achievements: AchievementItem[]
  stats: StatItem[]
  source: 'steamkit_cm' | 'local_schema' | 'web_api'
}

export interface IdlingStatus {
  activeAppIds: number[]
  currentBatchAppIds?: number[]
  batchIndex?: number
  batchCount?: number
  nextRotationAtUnixMs?: number | null
  isCmConnected?: boolean
  startedAtUnixMs: Record<number, number>
  autoIdleAppIds: number[]
  autoIdleEnabled: boolean
}

export interface TimedUnlockerState {
  isRunning: boolean
  startedAtMs: number
  intervalMinSec: number
  intervalMaxSec: number
  idleWhileUnlocking: boolean
  skipHidden: boolean
  queue: { appId: number; name: string }[]
  currentAppId: number | null
  currentAppName: string | null
  nextAchievementName: string | null
  nextUnlockAtMs: number | null
  unlockedThisSession: number
  remainingCount: number
  recentUnlocks: {
    appId: number
    gameName: string
    achievementId: string
    achievementName: string
    iconUrl: string
    unlockedAtMs: number
  }[]
}

export interface CardFarmerState {
  isRunning: boolean
  startedAtMs: number
  hasCommunityCookies: boolean
  activeGames: {
    appId: number
    name: string
    dropsRemaining: number
    initialDrops: number
    playtimeHours: number
  }[]
  queuedGames: {
    appId: number
    name: string
    dropsRemaining: number
    playtimeHours: number
  }[]
  completedGames: {
    appId: number
    name: string
  }[]
  cardsDroppedThisSession: number
  nextCheckAtMs: number | null
}

export interface FreeSteamDealItem {
  appId: number
  packageId?: number
  parentAppId?: number
  name: string
  kind: 'giveaway' | 'free_popular' | string
  itemTypeLabel: string
  shortDescription: string
  publisher: string
  originalPriceFormatted?: string
  finalPriceFormatted: string
  discountPct: number
  freeToKeepEndsUnix?: number
  headerUrl?: string
  coverUrl?: string
  storeUrl: string
}

export interface FreeSteamEventsCatalog {
  fetchedAtUnixMs: number
  giveaways: FreeSteamDealItem[]
  trendingFree: FreeSteamDealItem[]
}

export interface DiscordRpcStatus {
  enabled: boolean
  connected: boolean
  activeGameAppId?: number
  activeGameName?: string
  statusMessage: string
}

export interface AppPreferences {
  language: 'vi-VN' | 'en-US'
  theme: string
  font: string
  cardStyle: 'cover' | 'banner'
  customBackgroundDataUrl: string | null
  disableTooltips: boolean
  closeToTray: boolean
  startMinimized: boolean
  antiAway: boolean
  steamWebApiKey: string | null
  steamSessionIdCookie: string | null
  steamLoginSecureCookie: string | null
  discordRpcEnabled: boolean
  discordRpcMode: 'auto' | 'custom'
  discordRpcCustomAppId: number | null
  discordRpcCustomState: string | null
  discordRpcClientId: string | null
  discordRpcShowButton: boolean
  ambientForceMotion?: boolean
  ambientIntensity?: number
  ambientFps?: number
  ambientInteractive?: boolean
}

export interface EngineBootstrapState {
  engineVersion: string
  isDesktopWebView: boolean
  isSteamInstalled: boolean
  isSteamRunning: boolean
  activeAccount: AccountProfile | null
  savedAccounts: AccountProfile[]
  preferences: AppPreferences
  idling: IdlingStatus
  favorites: number[]
  timedUnlocker: TimedUnlockerState
  cardFarmer: CardFarmerState
  discordRpc?: DiscordRpcStatus
  freeGiveawayCount?: number
}
