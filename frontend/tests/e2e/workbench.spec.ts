import { randomUUID } from 'node:crypto'
import { expect, test } from '@playwright/test'
import { ensureAuthenticated, expectNoHorizontalOverflow, navigateTo } from './helpers'

test.describe.configure({ mode: 'serial' })

test('initializes or logs in and opens the operational dashboard', async ({ page }) => {
  await ensureAuthenticated(page)
  await expect(page.getByText('在线机器人')).toBeVisible()
  await expect(page.getByText('进行中的团')).toBeVisible()
  await expect(page.getByText('待确认建议')).toBeVisible()
  await expectNoHorizontalOverflow(page)
})

test('creates a group, campaign and character, then exports the campaign', async ({ page }, testInfo) => {
  await ensureAuthenticated(page)
  const suffix = `${testInfo.project.name}-${randomUUID().slice(0, 8)}`
  const groupName = `雾港调查局-${suffix}`
  const campaignName = `潮痕档案-${suffix}`
  const characterName = `林岚-${suffix}`
  const profileName = `000-E2E-${suffix}`

  await navigateTo(page, '群与机器人')
  await expect(page.getByRole('heading', { name: '群与机器人' })).toBeVisible()
  const addGroupButton = page.locator('.page-header').getByRole('button', { name: '添加群', exact: true })
  await addGroupButton.click()
  const groupDialog = page.getByRole('dialog', { name: '添加 QQ 群' })
  await expect.poll(() => page.evaluate(() => document.body.style.overflow)).toBe('hidden')
  await expect(groupDialog.getByTitle('关闭')).toBeFocused()
  await page.keyboard.press('Shift+Tab')
  await expect(groupDialog.getByRole('button', { name: '保存' })).toBeFocused()
  await groupDialog.getByLabel('群名称').fill(groupName)
  await groupDialog.getByLabel('群 OpenID / 群号').fill(`e2e-${suffix}`)
  await groupDialog.getByLabel('默认规则').selectOption('coc7')
  await groupDialog.getByLabel('允许 KP 按需发送上下文给 AI').check()
  await groupDialog.getByRole('button', { name: '保存' }).click()
  await expect(groupDialog).toBeHidden()
  await expect.poll(() => page.evaluate(() => document.body.style.overflow)).toBe('')
  await expect(addGroupButton).toBeFocused()
  await expect(page.getByText(groupName, { exact: true })).toBeVisible()
  await expect(page.getByText(`e2e-${suffix}`, { exact: true })).toBeVisible()
  await expectNoHorizontalOverflow(page)

  await navigateTo(page, 'AI 配置')
  await page.getByRole('button', { name: '添加配置' }).click()
  const profileDialog = page.getByRole('dialog', { name: '添加 AI 配置' })
  await profileDialog.getByLabel('配置名称').fill(profileName)
  await profileDialog.getByLabel('Base URL').fill('http://ai-mock:8091/v1')
  await profileDialog.getByLabel('API Key').fill('e2e-mock-key')
  await profileDialog.getByLabel('模型').fill('mock-kp')
  await profileDialog.getByLabel('输出上限').fill('256')
  await profileDialog.getByRole('button', { name: '加密保存' }).click()
  await expect(profileDialog).toBeHidden()
  await expect(page.getByText(profileName, { exact: true })).toBeVisible()

  await navigateTo(page, '跑团')
  await expect(page.getByRole('heading', { name: '跑团', exact: true })).toBeVisible()
  const createCampaign = page.getByRole('button', { name: '新建跑团' })
  await expect(createCampaign).toBeEnabled()
  await createCampaign.click()
  const campaignDialog = page.getByRole('dialog', { name: '新建跑团' })
  await campaignDialog.getByLabel('跑团名称').fill(campaignName)
  await campaignDialog.getByLabel('QQ群').selectOption({ label: groupName })
  await campaignDialog.getByLabel('规则包').selectOption('coc7')
  await expect(campaignDialog.getByLabel('开始记录群消息')).toBeChecked()
  await campaignDialog.getByLabel('启用秘密团模式').check()
  await campaignDialog.getByRole('button', { name: '创建并开始' }).click()

  await expect(page).toHaveURL(/\/campaigns\/[0-9a-f-]+$/)
  await expect(page.getByRole('heading', { name: campaignName })).toBeVisible()
  await expect(page.getByText('COC7 · 秘密团')).toBeVisible()
  await expect(page.getByRole('checkbox', { name: '记录群消息' })).toBeChecked()
  await expect(page.getByLabel('机器人发言内容')).toBeVisible()
  await expect(page.getByLabel('机器人发言内容')).toBeEnabled()
  await expect(page.getByTitle('发送到 QQ 群')).toBeDisabled()

  await page.getByRole('button', { name: '人物卡' }).click()
  await page.getByRole('button', { name: '新增' }).click()
  const characterDialog = page.getByRole('dialog', { name: '新增人物卡' })
  await characterDialog.getByLabel('角色名').fill(characterName)
  await characterDialog.getByLabel('HP').fill('12')
  await characterDialog.getByLabel('SAN').fill('63')
  await characterDialog.getByLabel('DEX').fill('55')
  await characterDialog.getByRole('button', { name: '保存人物卡' }).click()
  await expect(characterDialog).toBeHidden()
  const character = page.locator('.character-card').filter({ hasText: characterName })
  await expect(character).toBeVisible()
  await expect(character).toContainText('12')
  await expect(character).toContainText('63')
  await expect(character).toContainText('55')

  await character.getByTitle('编辑角色卡').click()
  const characterEditDialog = page.getByRole('dialog', { name: '编辑人物卡' })
  await characterEditDialog.getByRole('button', { name: '添加属性' }).click()
  const addedValueRow = characterEditDialog.locator('.character-value-row').last()
  await addedValueRow.locator('input').nth(0).fill('侦查')
  await addedValueRow.locator('input').nth(1).fill('80')
  await expectNoHorizontalOverflow(page)
  await characterEditDialog.getByRole('button', { name: '保存' }).click()
  await expect(characterEditDialog).toBeHidden()
  await character.getByRole('button', { name: `展开${characterName}全部属性` }).click()
  const characterValues = character.getByRole('region', { name: `${characterName}全部属性` })
  await expect(characterValues.getByText('侦查', { exact: true })).toBeVisible()
  await expect(characterValues.getByText('80', { exact: true })).toBeVisible()

  await page.getByRole('button', { name: '团聊' }).click()
  const valueHistory = page.getByLabel('数值轨迹列表')
  await expect(valueHistory).toContainText(characterName)
  await expect(valueHistory).toContainText('生命值 (HP)')
  await expect(valueHistory).toContainText('侦查')
  await expectNoHorizontalOverflow(page)
  await page.getByRole('button', { name: '人物卡' }).click()

  await page.getByRole('button', { name: '新增' }).click()
  const backupCharacterDialog = page.getByRole('dialog', { name: '新增人物卡' })
  await backupCharacterDialog.getByLabel('角色名').fill(`备用调查员-${suffix}`)
  await backupCharacterDialog.getByRole('button', { name: '保存人物卡' }).click()
  await expect(backupCharacterDialog).toBeHidden()
  const characterCards = page.locator('.character-card')
  await expect(characterCards).toHaveCount(2)
  const characterCardWidths = await characterCards.evaluateAll(cards =>
    cards.map(card => card.getBoundingClientRect().width),
  )
  for (const width of characterCardWidths) expect(width).toBeGreaterThanOrEqual(300)

  await page.getByRole('button', { name: 'KP 副驾' }).click()
  const question = page.getByPlaceholder('询问剧情整理、规则检索或数值变化…')
  await question.fill('整理当前进展，但不要修改任何人物卡数值。')
  await page.getByTitle('发送给 AI').click()
  await expect(page.locator('.ai-answer')).toContainText('数值变化仍需 KP 确认')
  await question.fill('分析是否存在需要 KP 确认的数值变化。')
  await page.getByTitle('分析并生成待确认数值建议').click()
  await expect(page.locator('.ai-answer')).toContainText('已完成数值分析')
  await expect(page.getByText('暂无数值建议')).toBeVisible()

  const downloadPromise = page.waitForEvent('download')
  await page.getByRole('link', { name: '导出' }).click()
  const download = await downloadPromise
  expect(download.suggestedFilename()).toMatch(/^campaign-[0-9a-f-]+\.json$/)
  const stream = await download.createReadStream()
  expect(stream).not.toBeNull()
  const chunks:Buffer[] = []
  for await (const chunk of stream!) chunks.push(Buffer.from(chunk))
  const exported = JSON.parse(Buffer.concat(chunks).toString('utf8'))
  expect(exported.schema_version).toBe(1)
  expect(exported.campaign.name).toBe(campaignName)
  expect(exported.characters).toEqual(expect.arrayContaining([
    expect.objectContaining({ name: characterName, values: expect.objectContaining({ hp: 12, san: 63, dex: 55, 侦查: 80 }) }),
  ]))
  await expectNoHorizontalOverflow(page)
})

test('creates a rich deck entry and edits the COC reply template', async ({ page }, testInfo) => {
  await ensureAuthenticated(page)
  const suffix = `${testInfo.project.name}-${randomUUID().slice(0, 8)}`
  const deckName = `雾中遭遇-${suffix}`
  const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=', 'base64')

  await navigateTo(page, '资料库')
  await page.getByRole('button', { name: '牌堆' }).click()
  await page.getByRole('button', { name: '创建牌堆' }).click()
  const deckDialog = page.getByRole('dialog', { name: '创建牌堆' })
  await deckDialog.getByLabel('牌堆名称').fill(deckName)
  await deckDialog.getByLabel('抽取模式').selectOption('with_replacement')
  await deckDialog.getByRole('button', { name: '创建' }).click()
  await expect(deckDialog).toBeHidden()
  await page.getByRole('link', { name: new RegExp(deckName) }).click()
  await expect(page.getByRole('heading', { name: deckName })).toBeVisible()

  await page.getByRole('button', { name: '添加牌项' }).click()
  const entryDialog = page.getByRole('dialog', { name: '添加牌项' })
  await entryDialog.getByLabel('标题').fill('门后的声音')
  await entryDialog.getByLabel('内容').fill('你听见缓慢的脚步声。')
  await entryDialog.getByLabel('图片').setInputFiles({ name: 'card.png', mimeType: 'image/png', buffer: png })
  await expect(entryDialog.getByAltText('牌项图片预览')).toBeVisible()
  await entryDialog.getByRole('button', { name: '保存牌项' }).click()
  await expect(entryDialog).toBeHidden()
  await expect(page.getByText('门后的声音', { exact: true })).toBeVisible()
  await expect(page.getByText('你听见缓慢的脚步声。', { exact: true })).toBeVisible()
  await expect(page.locator('.deck-entry-list article img')).toHaveCount(1)

  await page.getByRole('button', { name: '抽取' }).click()
  await expect(page.locator('.deck-draw-preview')).toContainText('门后的声音')
  await expect(page.locator('.deck-draw-preview img')).toBeVisible()
  await expectNoHorizontalOverflow(page)

  await navigateTo(page, '资料库')
  await page.getByRole('button', { name: '检定文案集', exact: true }).click()
  const hardPool = page.locator('.reply-pool-level').filter({ has: page.getByText('困难成功', { exact: true }) })
  await hardPool.getByRole('button', { name: '展开困难成功文案' }).click()
  const defaultHardEntry = hardPool.locator('.reply-pool-entry-main').first()
  await expect(defaultHardEntry).toBeVisible()
  await hardPool.getByRole('button', { name: '以此为参考新增' }).click()
  const replyDialog = page.getByRole('dialog', { name: '以此为参考新增困难成功文案' })
  const wording = '{name}进行的{skill}鉴定结果:{expression}={roll}/{target} 【{level}】这不是还挺能干的吗？我有改观。'
  await replyDialog.getByLabel('回复文案').fill(wording)
  await replyDialog.getByLabel('图片').setInputFiles({ name: 'hard.png', mimeType: 'image/png', buffer: png })
  await expect(replyDialog.getByText('示例玩家进行的侦查鉴定结果:1d100=39/80 【困难成功】这不是还挺能干的吗？我有改观。')).toBeVisible()
  await replyDialog.getByRole('button', { name: '保存文案' }).click()
  await expect(replyDialog).toBeHidden()
  const hardEntry = hardPool.locator('article:not(.reply-default-entry) .reply-pool-entry-main').filter({ hasText: '这不是还挺能干的吗？我有改观。' }).first()
  await expect(hardEntry).toContainText('这不是还挺能干的吗？我有改观。')
  await expect(hardEntry.locator('img')).toBeVisible()

  await page.getByRole('tab', { name: 'SanCheck' }).click()
  const failurePool = page.locator('.reply-pool-level').filter({ has: page.getByText('失败', { exact: true }) })
  await failurePool.getByRole('button', { name: '添加' }).click()
  const sanDialog = page.getByRole('dialog', { name: '添加失败文案' })
  await sanDialog.getByLabel('回复文案').fill('{name}的SanCheck: {roll}/{target} 【{level}】你看上去气色不太好。')
  await expect(sanDialog.getByText('san=65-5=60')).toBeVisible()
  await sanDialog.getByRole('button', { name: '保存文案' }).click()
  await expect(sanDialog).toBeHidden()
  await failurePool.getByRole('button', { name: '展开失败文案' }).click()
  await expect(failurePool).toContainText('【失败】你看上去气色不太好。')
  await expectNoHorizontalOverflow(page)
})

test('exports and safely reimports a complete library share file', async ({ page }, testInfo) => {
  await ensureAuthenticated(page)
  const suffix = `${testInfo.project.name}-${randomUUID().slice(0, 8)}`
  const knowledgeTitle = `可分享调查资料-${suffix}`

  await navigateTo(page, '资料库')
  await page.getByRole('button', { name: '新增内容' }).click()
  const knowledgeDialog = page.getByRole('dialog', { name: '新增规则词条' })
  await knowledgeDialog.getByLabel('标题').fill(knowledgeTitle)
  await knowledgeDialog.getByLabel('内容').fill('这是用于资料库往返测试的自建内容。')
  await knowledgeDialog.getByLabel('来源标记').fill('E2E 自建资料')
  await knowledgeDialog.getByRole('button', { name: '创建' }).click()
  await expect(knowledgeDialog).toBeHidden()
  await expect(page.getByText(knowledgeTitle, { exact: true })).toBeVisible()

  const downloadPromise = page.waitForEvent('download')
  await page.getByTitle('导出资料库').click()
  const download = await downloadPromise
  expect(download.suggestedFilename()).toMatch(/^DiceKeeper-Library-\d{8}-\d{6}\.json$/)
  const stream = await download.createReadStream()
  expect(stream).not.toBeNull()
  const chunks:Buffer[] = []
  for await (const chunk of stream!) chunks.push(Buffer.from(chunk))
  const exported = JSON.parse(Buffer.concat(chunks).toString('utf8'))

  expect(exported.kind).toBe('dice_keeper_library')
  expect(exported.schema_version).toBe(1)
  expect(Number.isNaN(Date.parse(exported.exported_at))).toBe(false)
  expect(exported.resources.knowledge).toEqual(expect.arrayContaining([
    expect.objectContaining({ title: knowledgeTitle, body_markdown: '这是用于资料库往返测试的自建内容。' }),
  ]))
  expect(exported.resources.decks.some((deck:{entries:unknown[]}) => deck.entries.length > 0)).toBe(true)
  expect(exported.media.some((asset:{data_base64:string}) => asset.data_base64.length > 0)).toBe(true)

  for (const entry of exported.resources.knowledge) {
    expect(entry).not.toHaveProperty('id')
    expect(entry).not.toHaveProperty('campaign_id')
  }
  for (const deck of exported.resources.decks) {
    expect(deck).not.toHaveProperty('id')
    expect(deck).not.toHaveProperty('campaign_id')
    for (const entry of deck.entries) {
      expect(entry).not.toHaveProperty('id')
      expect(entry).not.toHaveProperty('image_asset_id')
    }
  }
  for (const template of exported.resources.reply_templates) {
    expect(template).not.toHaveProperty('id')
    expect(template).not.toHaveProperty('is_default')
    expect(template).not.toHaveProperty('updated_by')
  }
  for (const asset of exported.media) {
    expect(asset).not.toHaveProperty('id')
    expect(asset).not.toHaveProperty('created_by')
  }

  const downloadedPath = await download.path()
  expect(downloadedPath).not.toBeNull()
  await page.getByTitle('导入资料库').click()
  const importDialog = page.getByRole('dialog', { name: '导入资料库' })
  await importDialog.getByLabel('夜骰资料库分享文件').setInputFiles(downloadedPath!)
  await expect(importDialog.getByText('格式版本 1', { exact: false })).toBeVisible()
  await expect(importDialog.getByText(/规则词条 \d+/)).toBeVisible()
  await expect(importDialog.getByText(/图片 \d+/)).toBeVisible()
  await expect(importDialog.getByLabel('重复内容')).toHaveValue('skip_existing')
  await importDialog.getByRole('button', { name: '确认导入' }).click()
  await expect(importDialog.getByText('导入完成', { exact: true })).toBeVisible()
  await expect(importDialog.getByText(/规则词条：导入 0 · 跳过 [1-9]\d*/)).toBeVisible()
  await expectNoHorizontalOverflow(page)
})

test('keeps phone and tablet navigation reachable without overflow', async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== 'mobile', 'mobile-only assertion')
  await ensureAuthenticated(page)
  await page.getByTitle('打开导航').click()
  const links = page.locator('.sidebar nav a')
  await expect(links).toHaveCount(8)
  const boxes = await links.evaluateAll(items => items.map(item => {
    const box = item.getBoundingClientRect()
    return { top: box.top, bottom: box.bottom, width: box.width }
  }))
  for (const box of boxes) expect(box.width).toBeGreaterThan(100)
  for (let index = 1; index < boxes.length; index += 1) {
    expect(boxes[index].top).toBeGreaterThanOrEqual(boxes[index - 1].bottom)
  }
  await page.getByRole('link', { name: '设置', exact: true }).click()
  await expect(page.getByRole('heading', { name: '设置' })).toBeVisible()
  await expectNoHorizontalOverflow(page)

  await page.setViewportSize({ width: 768, height: 1024 })
  await expect(page.getByTitle('打开导航')).toBeVisible()
  await navigateTo(page, '群与机器人')
  await expectNoHorizontalOverflow(page)
  const tabletTable = await page.locator('.groups-table').evaluate(element => ({
    client: element.clientWidth,
    scroll: element.scrollWidth,
  }))
  expect(tabletTable.scroll).toBeLessThanOrEqual(tabletTable.client + 1)

  await page.setViewportSize({ width: 390, height: 844 })
  const touchTargets = page.locator('.topbar .icon-button, .page-actions button, .groups-table .switch-control')
  const touchTargetBoxes = await touchTargets.evaluateAll(elements => elements
    .filter(element => {
      const style = getComputedStyle(element)
      const box = element.getBoundingClientRect()
      return style.display !== 'none' && box.width > 0 && box.height > 0
    })
    .map(element => {
      const box = element.getBoundingClientRect()
      return { width: box.width, height: box.height }
    }))
  expect(touchTargetBoxes.length).toBeGreaterThan(0)
  for (const box of touchTargetBoxes) {
    expect(box.width).toBeGreaterThanOrEqual(44)
    expect(box.height).toBeGreaterThanOrEqual(44)
  }
  await expectNoHorizontalOverflow(page)

  await page.setViewportSize({ width: 844, height: 390 })
  await expect(page.getByTitle('打开导航')).toBeVisible()
  await page.getByTitle('打开导航').click()
  const landscapeSidebar = await page.locator('.sidebar').evaluate(element => ({
    client: element.clientHeight,
    scroll: element.scrollHeight,
    overflow: getComputedStyle(element).overflowY,
  }))
  expect(landscapeSidebar.overflow).toBe('auto')
  expect(landscapeSidebar.scroll).toBeGreaterThan(landscapeSidebar.client)
  await page.getByRole('link', { name: '设置', exact: true }).click()
  await expect(page.getByRole('heading', { name: '设置' })).toBeVisible()
  await expectNoHorizontalOverflow(page)
})
