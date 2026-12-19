// Copyright (c) 2026 @uziii2208 — MIT License
import { Head, Html, Main, NextScript } from 'next/document'
import { ALL_FONT_VARIABLES_CLASS } from '@/theme/fonts'

export default function Document() {
  return (
    <Html className={ALL_FONT_VARIABLES_CLASS} lang='vi'>
      <Head>
        <meta charSet='utf-8' />
        <link href='/favicon.ico' rel='icon' sizes='any' />
        <link href='/logo-64.png' rel='icon' sizes='64x64' type='image/png' />
        <title>Ultra Steam Manager — Open Beta Version | by @uziii2208</title>
      </Head>
      <body className='bg-canvas text-fg antialiased selection:bg-[var(--accent)] selection:text-white'>
        <Main />
        <NextScript />
      </body>
    </Html>
  )
}
