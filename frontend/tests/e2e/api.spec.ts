import { randomUUID } from 'node:crypto'
import { expect, test } from '@playwright/test'
import { ensureAuthenticated } from './helpers'

test('publishes health, rule metadata and OpenAPI while protecting private APIs', async ({ request, page }) => {
  const live = await request.get('/api/v1/health/live')
  expect(live.ok()).toBeTruthy()
  expect(await live.json()).toEqual({ status: 'ok' })
  const contentSecurityPolicy = live.headers()['content-security-policy']
  expect(contentSecurityPolicy).toContain("img-src 'self' data:")
  expect(contentSecurityPolicy).toContain('https://*.qpic.cn')
  expect(contentSecurityPolicy).toContain('https://*.qq.com')

  const rules = await request.get('/api/v1/rules')
  expect(rules.ok()).toBeTruthy()
  expect(await rules.json()).toEqual(expect.arrayContaining([
    expect.objectContaining({ id: 'generic' }),
    expect.objectContaining({ id: 'coc5', supports_bonus_dice: false }),
    expect.objectContaining({ id: 'coc6', supports_bonus_dice: false }),
    expect.objectContaining({ id: 'coc7', supports_bonus_dice: true }),
  ]))

  const openapi = await request.get('/api/v1/openapi.json')
  expect(openapi.ok()).toBeTruthy()
  const openapiDocument = await openapi.json()
  expect(openapiDocument.openapi).toBe('3.1.0')
  expect(openapiDocument.paths).toEqual(expect.objectContaining({
    '/campaigns/{id}/hidden-rolls': expect.any(Object),
    '/campaigns/{campaign_id}/messages/{message_id}/media/{media_id}': expect.any(Object),
    '/campaigns/{campaign_id}/chat-media': expect.any(Object),
    '/maintenance/chat-media': expect.objectContaining({ get: expect.any(Object), delete: expect.any(Object) }),
  }))

  const dashboard = await request.get('/api/v1/dashboard')
  expect(dashboard.status()).toBe(401)
  expect(await dashboard.json()).toEqual(expect.objectContaining({
    error: expect.objectContaining({ code: 'unauthenticated' }),
  }))

  await ensureAuthenticated(page)
  const replyProfiles = await page.request.get('/api/v1/reply-profiles')
  expect(replyProfiles.ok()).toBeTruthy()
  const profilePayload = await replyProfiles.json() as Array<{id:string;name:string;is_default:boolean}>
  expect(profilePayload).toEqual(expect.arrayContaining([
    expect.objectContaining({ name: '默认身份', is_default: true }),
  ]))
  const defaultProfile = profilePayload.find(profile => profile.is_default)
  expect(defaultProfile).toBeDefined()
  const replyTemplates = await page.request.get(`/api/v1/reply-templates?profile_id=${defaultProfile!.id}`)
  expect(replyTemplates.ok()).toBeTruthy()
  expect(await replyTemplates.json()).toEqual(expect.objectContaining({ selected_profile_id: defaultProfile!.id }))
})

test('rejects an authenticated state change without a matching CSRF token', async ({ page }) => {
  await ensureAuthenticated(page)
  const beforeResponse = await page.request.get('/api/v1/groups')
  expect(beforeResponse.ok()).toBeTruthy()
  const before = await beforeResponse.json() as unknown[]
  const externalId = `csrf-probe-${randomUUID()}`

  const result = await page.evaluate(async id => {
    const response = await fetch('/api/v1/groups', {
      method: 'POST',
      credentials: 'include',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ name: 'CSRF probe', external_id: id, rule_pack: 'coc7' }),
    })
    return { status: response.status, payload: await response.json() }
  }, externalId)
  expect(result.status).toBe(403)
  expect(result.payload.error.code).toBe('forbidden')

  const afterResponse = await page.request.get('/api/v1/groups')
  const after = await afterResponse.json() as Array<{ external_id:string }>
  expect(after).toHaveLength(before.length)
  expect(after.some(group => group.external_id === externalId)).toBeFalsy()
})
