// Builds the static Next.js UI (`out/`), embeds it as `wwwroot.zip`, and publishes a true single-file standalone Windows `.exe` (`UltraSteamManager.exe`)
import { execFileSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, rmSync, statSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const distDir = join(root, 'dist', 'UltraSteamManager')
const outDir = join(root, 'out')
const embeddedZip = join(root, 'backend', 'wwwroot.zip')
const webAppDir = join(root, 'web', 'app')

console.log('[1/4] Building Next.js static UI export...')
execFileSync(process.execPath, [join(root, 'node_modules', 'next', 'dist', 'bin', 'next'), 'build'], {
  cwd: root,
  stdio: 'inherit',
})

console.log('[2/4] Packing static UI bundle into backend/wwwroot.zip...')
if (existsSync(embeddedZip)) rmSync(embeddedZip, { force: true })
execFileSync(
  'powershell',
  [
    '-NoProfile',
    '-Command',
    `Add-Type -AssemblyName System.IO.Compression.FileSystem; [System.IO.Compression.ZipFile]::CreateFromDirectory('${outDir}', '${embeddedZip}', [System.IO.Compression.CompressionLevel]::Optimal, $false)`,
  ],
  { cwd: root, stdio: 'inherit' },
)

console.log('[3/4] Publishing single-file standalone UltraSteamManager.exe (.NET 10 + WebView2 + SteamKit2)...')
if (existsSync(distDir)) rmSync(distDir, { recursive: true, force: true })
mkdirSync(distDir, { recursive: true })
try {
  execFileSync(
    'dotnet',
    [
      'publish',
      'backend/UziiiSteamManager.csproj',
      '-c',
      'Release',
      '-r',
      'win-x64',
      '--self-contained',
      'false',
      '-p:PublishSingleFile=true',
      '-p:IncludeNativeLibrariesForSelfExtract=true',
      '-p:DebugType=none',
      '-p:DebugSymbols=false',
      '-o',
      distDir,
    ],
    { cwd: root, stdio: 'inherit' },
  )
} finally {
  if (existsSync(embeddedZip)) rmSync(embeddedZip, { force: true })
}

const builtExe = join(distDir, 'UltraSteamManager.exe')
const sizeMb = (statSync(builtExe).size / (1024 * 1024)).toFixed(2)

if (existsSync(webAppDir)) {
  console.log('[4/4] Syncing single-file UltraSteamManager.exe -> web/app/UltraSteamManager.exe...')
  copyFileSync(builtExe, join(webAppDir, 'UltraSteamManager.exe'))
}

console.log(`\n✓ Done! Standalone Single-File EXE (${sizeMb} MB): dist\\UltraSteamManager\\UltraSteamManager.exe`)
