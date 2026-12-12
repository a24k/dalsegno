// A stand-in for Plex in the end-to-end tests: it accepts a scan of one section, and lists the
// mp4s in the library as that section's files, which is all `dalsegno` asks of Plex. Like a
// library on Plex's NFO agent, it lists an mp4 only with its `.nfo` beside it.

import { existsSync, readdirSync } from 'node:fs'
import { createServer } from 'node:http'
import { join } from 'node:path'

function mp4Files(directory) {
  return readdirSync(directory, { withFileTypes: true, recursive: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith('.mp4'))
    .filter((entry) => !join(entry.parentPath, entry.name).includes('/.dalsegno-tmp/'))
    .map((entry) => join(entry.parentPath, entry.name))
    .filter((file) => existsSync(file.replace(/\.mp4$/, '.nfo')))
}

function answer(response, status, body) {
  response.writeHead(status, { 'Content-Type': 'application/json' })
  response.end(JSON.stringify(body))
}

/** Starts the fake Plex on 127.0.0.1:`port` and resolves with its server. */
export function startFakePlex(port, library, section) {
  const server = createServer((request, response) => {
    const path = new URL(request.url ?? '/', 'http://localhost').pathname
    if (path === `/library/sections/${section}/refresh`) {
      answer(response, 200, {})
    } else if (path === `/library/sections/${section}/all`) {
      const metadata = mp4Files(library).map((file) => ({ Media: [{ Part: [{ file }] }] }))
      answer(response, 200, { MediaContainer: { Metadata: metadata } })
    } else {
      answer(response, 404, {})
    }
  })
  return new Promise((resolve) => server.listen(port, '127.0.0.1', () => resolve(server)))
}
