// Builds (if needed) and launches the native frameless Windows WebView2 Desktop window!
import { execFileSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const outDir = join(root, 'out')

if (!existsSync(outDir)) {
  console.log('[Uziii] Building static UI first...')
  execFileSync(process.execPath, [join(root, 'node_modules', 'next', 'dist', 'bin', 'next'), 'build'], {
    cwd: root,
    stdio: 'inherit',
  })
}

execFileSync('dotnet', ['run', '--project', 'backend/UziiiSteamManager.csproj', '--', '--ui-dir', outDir], {
  cwd: root,
  stdio: 'inherit',
})
