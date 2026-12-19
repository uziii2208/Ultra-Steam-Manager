// Copyright (c) 2026 @uziii2208 — MIT License
// i18next + Typed Dictionary Bridge for Uziii Steam Manager (Default: vi-VN)

import i18n from 'i18next'
import { initReactI18next, useTranslation } from 'react-i18next'
import { viVN, type TranslationDictionary } from './vi-VN'
import { enUS } from './en-US'

export type SupportedLanguage = 'vi-VN' | 'en-US'

export const DEFAULT_LANGUAGE: SupportedLanguage = 'vi-VN'

export const SUPPORTED_LANGUAGES: { id: SupportedLanguage; label: string; nativeLabel: string }[] =
  [
    { id: 'vi-VN', label: 'Vietnamese', nativeLabel: 'Tiếng Việt' },
    { id: 'en-US', label: 'English', nativeLabel: 'English' },
  ]

export const DICTIONARIES: Record<SupportedLanguage, TranslationDictionary> = {
  'vi-VN': viVN,
  'en-US': enUS,
}

if (!i18n.isInitialized) {
  void i18n.use(initReactI18next).init({
    resources: {
      'vi-VN': { translation: viVN },
      'en-US': { translation: enUS },
    },
    lng: DEFAULT_LANGUAGE,
    fallbackLng: 'en-US',
    interpolation: {
      escapeValue: false,
    },
    react: {
      useSuspense: false,
    },
  })
}

export function resolveLanguage(lang?: string | null): SupportedLanguage {
  if (lang === 'en-US' || lang?.toLowerCase().startsWith('en')) {
    return 'en-US'
  }
  return 'vi-VN'
}

export async function setAppLanguage(lang?: string | null): Promise<SupportedLanguage> {
  const resolved = resolveLanguage(lang)
  if (i18n.language !== resolved) {
    await i18n.changeLanguage(resolved)
  }
  if (typeof document !== 'undefined') {
    document.documentElement.lang = resolved === 'vi-VN' ? 'vi' : 'en'
  }
  return resolved
}

export function getDictionary(lang?: string | null): TranslationDictionary {
  return DICTIONARIES[resolveLanguage(lang)]
}

export function useI18n() {
  const { t, i18n: instance } = useTranslation()
  const lang = resolveLanguage(instance.language)
  return {
    t,
    lang,
    dict: DICTIONARIES[lang],
    setLanguage: setAppLanguage,
  }
}

export { i18n, viVN, enUS, useTranslation }
export type { TranslationDictionary }
export default i18n
