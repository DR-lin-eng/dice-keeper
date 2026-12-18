import { expect, type Page } from '@playwright/test'

const ownerUsername = process.env.E2E_OWNER_USERNAME ?? 'keeper'
const ownerPassword = process.env.E2E_OWNER_PASSWORD ?? 'correct-horse-battery-staple'

async function landingState(page:Page) {
  if (await page.getByRole('heading', { name: '创建站点所有者' }).isVisible()) return 'setup'
  if (await page.getByRole('heading', { name: '登录' }).isVisible()) return 'login'
  if (await page.getByRole('heading', { name: '总览' }).isVisible()) return 'dashboard'
  return 'loading'
}

export async function ensureAuthenticated(page:Page) {
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect.poll(() => landingState(page), { timeout: 15_000 }).not.toBe('loading')

  const state = await landingState(page)
  if (state === 'setup') {
    await page.getByLabel('登录名').fill(ownerUsername)
    await page.getByLabel('显示名称').fill('守秘人')
    await page.getByLabel('密码', { exact: true }).fill(ownerPassword)
    await page.getByLabel('确认密码').fill(ownerPassword)
    await page.getByRole('button', { name: '创建并进入工作台' }).click()
  } else if (state === 'login') {
    await page.getByLabel('登录名').fill(ownerUsername)
    await page.getByLabel('密码').fill(ownerPassword)
    await page.getByRole('button', { name: '进入工作台' }).click()
  }

  await expect(page.getByRole('heading', { name: '总览' })).toBeVisible()
}

export async function navigateTo(page:Page, label:string) {
  const menu = page.getByTitle('打开导航')
  if (await menu.isVisible()) await menu.click()
  const link = page.getByRole('link', { name: label, exact: true })
  await expect(link).toBeVisible()
  await link.click()
}

export async function expectNoHorizontalOverflow(page:Page) {
  await expect.poll(() => page.evaluate(() => ({
    client: document.documentElement.clientWidth,
    scroll: document.documentElement.scrollWidth,
  }))).toEqual(expect.objectContaining({
    client: expect.any(Number),
    scroll: expect.any(Number),
  }))
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  )
  expect(overflow).toBeLessThanOrEqual(1)
}
