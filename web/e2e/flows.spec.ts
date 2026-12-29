import { expect, test, type Page } from '@playwright/test'

// The flows of the requirements' section 3, through the UI only, on the synthetic stream that
// `dalsegno-e2e-seed` makes: change 1 added a 30 s part to a version that looped every 120 s.
// Exports land in a temporary library, and a fake Plex lists them. Nothing reaches YouTube.

const CHANGE = '/changes/1'
/** Candidates, previews and exports run ffmpeg in the service. */
const SERVICE_WORK = 120_000

test.describe.configure({ mode: 'serial' })

async function clipMade(page: Page) {
  await expect(page.getByRole('main').getByRole('status')).toContainText('The clip is made.')
}

async function exportAndConfirm(page: Page) {
  await page.getByRole('button', { name: 'Export', exact: true }).click()
  await expect(page.getByText('Plex has the clip')).toBeVisible({ timeout: SERVICE_WORK })
  await expect(page.getByText(/Example TV\//)).toBeVisible()
}

test('a stream shows what is recorded and what it takes on disk', async ({ page }) => {
  await page.goto('/streams/1')
  const state = page.getByRole('region', { name: 'State' })

  await expect(state.getByText('60.0 s')).toBeVisible()
  const video = state.getByRole('row', { name: /Video \(itag 248, VP9 1080p\)/ })
  await expect(video).toContainText('Stream time 0:04:00 to 0:20:00')
  await expect(video).toContainText('UTC')
  await expect(state.getByRole('row', { name: /Audio \(itag 251/ })).toBeVisible()
})

test('a stream shows its use of disk over time', async ({ page }) => {
  await page.goto('/streams/1')
  const chart = page.getByRole('slider', { name: 'Sweep' })

  await chart.press('Home')
  await expect(chart).toHaveAttribute('aria-valuetext', /versions alone 2\.0 GiB.*Free 118\.0 GiB/)
  await chart.press('ArrowRight')
  await expect(chart).toHaveAttribute('aria-valuetext', /Not held 1\.2 GiB/)
  await page.getByText('Show the sweeps as a table').click()
  await expect(page.getByRole('row', { name: /5\.0 GiB/ })).toHaveCount(8)
})

test('a program keeps the audio language it is given', async ({ page }) => {
  await page.goto('/streams/1')
  const save = page.getByRole('button', { name: 'Save program' })
  // The form for a new program, folded away below, has the same fields.
  const form = page.locator('form').filter({ has: save })
  const language = form.getByLabel('Audio language')
  await language.fill('ja')
  await save.click()
  await expect(form.locator('input:invalid')).toHaveCount(1)

  await language.fill('jpn')
  await save.click()
  await expect(page.getByText('The program is saved.')).toBeVisible()
  await page.reload()
  await expect(language).toHaveValue('jpn')
})

test('an addition goes from its change to the library and Plex', async ({ page }) => {
  test.setTimeout(3 * SERVICE_WORK)
  // The change's notification links here.
  await page.goto(CHANGE)
  await page
    .getByRole('group', { name: 'New version' })
    .getByRole('button', { name: /^new,/ })
    .click()
  await page.getByRole('button', { name: 'Make clip', exact: true }).click()
  await clipMade(page)
  const row = page.getByRole('row', { name: /addition/ })
  await row.getByRole('link', { name: 'Edit boundaries' }).click()

  const end = page.getByRole('region', { name: 'End' })
  await end.getByRole('button', { name: /^Use / }).first().click({ timeout: SERVICE_WORK })
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByRole('main').getByRole('status')).toContainText('Saved.')
  await page.getByRole('link', { name: 'Export', exact: true }).click()

  await expect(page.getByLabel('Name')).toHaveValue(/^Example TV \d{8}-\d{4} Added \(\d{4}\)$/)
  await page.getByLabel('Artist').fill('Someone')
  await page.getByRole('button', { name: 'Show frame' }).click()
  await expect(page.getByRole('img', { name: /Poster frame at/ })).toBeVisible()
  await exportAndConfirm(page)
})

test('a version that looped for a cycle is exported whole', async ({ page }) => {
  test.setTimeout(2 * SERVICE_WORK)
  await page.goto(CHANGE)
  await page.getByRole('button', { name: 'Make clip: Old version, whole cycle' }).click()
  await clipMade(page)
  const row = page.getByRole('row', { name: /cycle/ })
  await row.getByRole('link', { name: 'Export', exact: true }).click()

  // The first version is named by its date alone, and its cycle lies in its time on air.
  await expect(page.getByLabel('Name')).toHaveValue(/^Example TV \d{8} \(\d{4}\)$/)
  await expect(page.getByText('Export anyway')).toHaveCount(0)
  await exportAndConfirm(page)
})

test('a new part still on air is cut from the latest cycle', async ({ page }) => {
  await page.goto(CHANGE)
  const parts = page.getByRole('region', { name: 'New parts' })
  await expect(parts.getByText(/^Still on air: latest cycle/)).toBeVisible()
  await expect(page.getByText('The new parts still loop in the version on air')).toBeVisible()

  await parts.getByRole('button', { name: 'Make clip from the latest cycle' }).click()

  await clipMade(page)
  await expect(page.getByRole('row', { name: /addition/ })).not.toHaveCount(0)
})
