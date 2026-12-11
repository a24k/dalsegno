import { defineConfig, devices } from '@playwright/test'

// Two services: one on an empty data directory for the screens, and one with a synthetic stream,
// a library and a fake Plex for the flows that end in an export.
const EMPTY = '127.0.0.1:8738'
const FLOWS = '127.0.0.1:8740'
const FAKE_PLEX_PORT = '8741'

function service(bind: string, extra: Record<string, string> = {}) {
  return {
    command: 'node e2e/serve.mjs',
    url: `http://${bind}/api/v1/streams`,
    env: { DALSEGNO_BIND: bind, ...extra },
    reuseExistingServer: false,
    // Let the launcher stop the service and remove its data directory.
    gracefulShutdown: { signal: 'SIGINT' as const, timeout: 10_000 },
    timeout: 60_000,
  }
}

export default defineConfig({
  testDir: 'e2e',
  forbidOnly: Boolean(process.env.CI),
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? 'github' : 'list',
  use: {
    trace: 'retain-on-failure',
  },
  projects: [
    {
      name: 'screens',
      testIgnore: /flows\.spec\.ts/,
      use: { ...devices['Desktop Chrome'], baseURL: `http://${EMPTY}` },
    },
    {
      name: 'flows',
      testMatch: /flows\.spec\.ts/,
      use: { ...devices['Desktop Chrome'], baseURL: `http://${FLOWS}` },
    },
  ],
  webServer: [service(EMPTY), service(FLOWS, { E2E_PLEX_PORT: FAKE_PLEX_PORT })],
})
