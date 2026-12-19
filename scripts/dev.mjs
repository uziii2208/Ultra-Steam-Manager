// Starts both the .NET 10 C# Steam Engine (`--headless --port 47821`) and Next.js (`http://localhost:3000`)
// so real Steam login, SAM, and Idling work immediately in the browser during development!
import { spawn } from 'node:child_process'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')

const engine = spawn(
  'dotnet',
  ['run', '--project', 'backend/UziiiSteamManager.csproj', '--', '--headless', '--port', '47821'],
  { cwd: root, stdio: 'inherit', shell: false },
)

const ui = spawn(
  process.execPath,
  [join(root, 'node_modules', 'next', 'dist', 'bin', 'next'), 'dev', '-p', '3000'],
  {
    cwd: root,
    stdio: 'inherit',
    shell: false,
    env: { ...process.env, NEXT_PUBLIC_UZIII_API_BASE: 'http://127.0.0.1:47821' },
  },
)

const shutdown = () => {
  if (!engine.killed) engine.kill()
  if (!ui.killed) ui.kill()
  process.exit(0)
}

process.on('SIGINT', shutdown)
process.on('SIGTERM', shutdown)
