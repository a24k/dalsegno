import { expect, test } from '@playwright/test'

test('opens the dashboard and moves between screens', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible()
  await expect(page).toHaveTitle('Dashboard · dalsegno')

  const navigation = page.getByRole('navigation', { name: 'Main' })
  await navigation.getByRole('link', { name: 'Jobs' }).click()
  await expect(page).toHaveURL('/jobs')
  await expect(page.getByRole('heading', { level: 1, name: 'Jobs' })).toBeVisible()
  await expect(navigation.getByRole('link', { name: 'Jobs' })).toHaveAttribute(
    'aria-current',
    'page',
  )
})

test('opens a screen straight from a link, as a notification does', async ({ page }) => {
  await page.goto('/changes/7')
  await expect(page.getByRole('heading', { level: 1, name: 'Not found' })).toBeVisible()
})

test('reaches the navigation from the keyboard', async ({ page }) => {
  await page.goto('/')
  await page.keyboard.press('Tab')
  await expect(page.getByRole('link', { name: 'Skip to content' })).toBeFocused()
  await page.keyboard.press('Tab')
  await expect(page.getByRole('link', { name: 'dalsegno' })).toBeFocused()
})

// A missing file would answer with the page itself, so the type tells whether it is there.
test('serves the icons the page names', async ({ page, request }) => {
  await page.goto('/')
  const links = await page
    .locator('link[rel="icon"], link[rel="apple-touch-icon"], link[rel="manifest"]')
    .evaluateAll((elements) => elements.map((element) => element.getAttribute('href') ?? ''))
  expect(links).toHaveLength(4)
  const manifest = (await (await request.get('/manifest.webmanifest')).json()) as {
    icons: { src: string }[]
  }

  for (const path of [...links, ...manifest.icons.map((icon) => icon.src)]) {
    const response = await request.get(path)
    expect(response.ok(), path).toBe(true)
    expect(response.headers()['content-type'], path).toMatch(/^(image\/|application\/manifest)/)
  }
})

test('connects for live updates', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('status')).toHaveText('Live updates on')
})
