// Starts `dalsegno serve` on a temporary data directory for the end-to-end tests, and removes
// it when Playwright stops it. The directory is empty, unless E2E_PLEX_PORT asks for the flows:
// then `dalsegno-e2e-seed` fills it with a synthetic stream and change, a temporary library
// takes the exports, and a fake Plex on that port lists what the library holds.

import { spawn, spawnSync } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { startFakePlex } from './fake-plex.mjs'

const target = resolve(import.meta.dirname, '../../target/debug')
const binary = process.env.DALSEGNO_BIN ?? join(target, 'dalsegno')
const seeder = process.env.DALSEGNO_SEED_BIN ?? join(target, 'dalsegno-e2e-seed')
const bind = process.env.DALSEGNO_BIND ?? '127.0.0.1:8738'
const plexPort = process.env.E2E_PLEX_PORT
const data = mkdtempSync(join(tmpdir(), 'dalsegno-e2e-'))
const library = plexPort ? mkdtempSync(join(tmpdir(), 'dalsegno-e2e-library-')) : null
const PLEX_SECTION = '1'

// Nothing of the developer's own setup reaches the service: no config file under HOME, and no
// DALSEGNO_* setting such as a webhook that would post the test runs.
const inherited = Object.entries(process.env).filter(([name]) => !name.startsWith('DALSEGNO_'))
const env = {
  ...Object.fromEntries(inherited),
  HOME: data,
  TZ: 'UTC',
  DALSEGNO_DATA: data,
  DALSEGNO_BIND: bind,
}

function cleanUp() {
  rmSync(data, { recursive: true, force: true })
  if (library) {
    rmSync(library, { recursive: true, force: true })
  }
}

let plex = null
if (plexPort && library) {
  const seeded = spawnSync(seeder, [data], { stdio: 'inherit' })
  if (seeded.status !== 0) {
    console.error(`the seed did not run from ${seeder}`)
    cleanUp()
    process.exit(1)
  }
  plex = await startFakePlex(Number(plexPort), library, PLEX_SECTION)
  Object.assign(env, {
    DALSEGNO_LIBRARY: library,
    DALSEGNO_PLEX_URL: `http://127.0.0.1:${plexPort}`,
    DALSEGNO_PLEX_TOKEN: 'e2e',
    DALSEGNO_PLEX_SECTION: PLEX_SECTION,
  })
}

const service = spawn(binary, ['serve'], { env, stdio: 'inherit' })

service.on('error', (error) => {
  console.error(`dalsegno could not start from ${binary}: ${error.message}`)
  cleanUp()
  process.exit(1)
})

service.on('exit', (code) => {
  plex?.close()
  cleanUp()
  process.exit(code ?? 0)
})

for (const signal of ['SIGINT', 'SIGTERM']) {
  // The service stops cleanly on an interrupt.
  process.on(signal, () => service.kill('SIGINT'))
}
