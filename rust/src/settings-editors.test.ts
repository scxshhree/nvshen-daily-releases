import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App } from 'vue'
import CareSettings from './components/CareSettings.vue'
import TaskBulkParameterPresets from './components/TaskBulkParameterPresets.vue'
import TaskParameters from './components/TaskParameters.vue'
import GiftCodePreview from './components/GiftCodePreview.vue'
import WorkspaceSettings from './components/WorkspaceSettings.vue'
import { applySettings, cloneSettings, settingsBusy, settingsLoaded, settingsState, settingsError } from './settings'
import { accountStore } from './accounts'
import type { LoginSnapshot } from './types'

vi.mock('./care-runtime', async importOriginal => {
  const actual = await importOriginal<typeof import('./care-runtime')>()
  const { ref } = await import('vue')
  return { ...actual, careRuntime: { view: ref(null), loaded: ref(false), busy: ref(false), loading: ref(false), loadError: ref(''), actionError: ref(''), canStart: ref(false), attach: () => () => {}, refresh: vi.fn(), start: vi.fn(), stop: vi.fn() } }
})

const native = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: native.invoke }))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({ props: ['disabled', 'attrType', 'loading'], setup: (p, { slots, attrs }) => () => h('button', { ...attrs, type: p.attrType || 'button', disabled: p.disabled || p.loading }, slots.default?.()) }),
  NInput: defineComponent({ props: ['value', 'disabled', 'type'], emits: ['update:value'], setup: (p, { emit, attrs }) => () => h(p.type === 'textarea' ? 'textarea' : 'input', { ...attrs, value: p.value, disabled: p.disabled, onInput: (e: Event) => emit('update:value', (e.target as HTMLInputElement | HTMLTextAreaElement).value) }) }),
  NInputNumber: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (p, { emit, attrs }) => () => h('input', { ...attrs, type: 'number', value: p.value, disabled: p.disabled, onInput: (e: Event) => emit('update:value', Number((e.target as HTMLInputElement).value)) }) }),
  NSwitch: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (p, { emit, attrs }) => () => h('input', { ...attrs, type: 'checkbox', checked: p.value, disabled: p.disabled, onChange: (e: Event) => emit('update:value', (e.target as HTMLInputElement).checked) }) }),
  NSelect: defineComponent({ props: ['value', 'options', 'disabled'], emits: ['update:value'], setup: (p, { emit, attrs }) => () => h('select', { ...attrs, value: p.value, disabled: p.disabled, onChange: (e: Event) => emit('update:value', (e.target as HTMLSelectElement).value) }, (p.options || []).map((o: { value: string; label: string }) => h('option', { value: o.value }, o.label))) }),
  NTag: defineComponent({ setup: (_, { slots }) => () => h('span', slots.default?.()) }),
  NTabs: defineComponent({ setup: (_, { slots }) => () => h('div', slots.default?.()) }),
  NDrawer: defineComponent({ setup: () => () => null }),
  NModal: defineComponent({ props:['show','positiveText'],emits:['positive-click','update:show'],setup:(p,{emit,slots})=>()=>p.show?h('div',{role:'dialog'},[slots.default?.(),slots.footer?.(),h('button',{onClick:()=>emit('positive-click')},p.positiveText),h('button',{onClick:()=>emit('update:show',false)},'取消')]):null }),
  NTabPane: defineComponent({ setup: (_, { slots }) => () => h('div', slots.default?.()) }),
}))

const baseline = cloneSettings(settingsState.value)
let app: App | undefined
let root: HTMLDivElement
const taskKey = ref('lucky')
async function settle() { await Promise.resolve(); await nextTick(); await Promise.resolve(); await nextTick() }
function button(text: string) { return [...root.querySelectorAll('button')].find(b => b.textContent?.trim() === text)! }
async function click(text: string) { expect(button(text)).toBeDefined(); button(text).click(); await settle() }
async function fill(selector: string, value: string) { const input = root.querySelector<HTMLInputElement>(selector)!; expect(input).not.toBeNull(); input.value = value; input.dispatchEvent(new Event('input', { bubbles: true })); await nextTick() }
async function scope(value: string) { const select = root.querySelector<HTMLSelectElement>('[aria-label="托管方案范围"]')!; select.value = value; select.dispatchEvent(new Event('change', { bubbles: true })); await settle() }
function mount(care = false, migrationBlocked = ref(false)) {
  root = document.createElement('div'); document.body.append(root)
  app = createApp(care ? CareSettings : defineComponent({ setup: () => () => h(TaskParameters, { taskKey: taskKey.value, migrationBlocked: migrationBlocked.value }) }))
  app.mount(root)
}
beforeEach(() => {
  settingsState.value = cloneSettings(baseline); settingsState.value.revision = 'revision-1'; settingsLoaded.value = true; settingsBusy.value = false; settingsError.value = ''; taskKey.value = 'lucky'
  accountStore.value = { revision: 'accounts-1', accounts: [{ id: 'account-a', account: 'fixture', channel: 'gjx', note: '', enabled: true, hasPassword: true, primaryRole: { rid: 7, serverId: 'fixture_1', name: 'Fixture' } }] }
  native.invoke.mockReset()
  native.invoke.mockImplementation(command => Promise.resolve(command === 'care_profile'
    ? { revision: 'revision-1', profileKey: null, value: cloneSettings(baseline.care) }
    : { ...cloneSettings(settingsState.value), revision: 'revision-2' }))
})
afterEach(() => { app?.unmount(); app = undefined; root?.remove() })

describe('standalone labyrinth merchant', () => {
  const scope = { generation: 5, rid: 7, serverId: 'fixture_1', revision: 'revision-1' }
  const row = { id: 4, itemId: 5002, name: '秘藏宝石', amount: 3, currency: '红钻', price: 12, sold: false, buyable: true }
  const reply = { offerId: 'original-offer', rows: [row, { ...row, id: 5, name: '售罄的商品', sold: true, buyable: false }] }
  const calls = (name: string) => native.invoke.mock.calls.filter(([command]) => command === name)
  const open = async () => {
    const session = ref<LoginSnapshot>({
      ...scope, phase: 'idle', roles: [], discoveryComplete: true, failedServers: [],
      selected: { rid: scope.rid, serverId: scope.serverId, name: '原保存角色', level: 70 },
      account: 'merchant-fixture', channel: 'gjx', assets: null, connected: true,
    })
    const blocked = ref(false), owner = ref('tasks'), busy = vi.fn()
    root = document.createElement('div'); document.body.append(root)
    app = createApp(defineComponent({ setup: () => () => h(TaskParameters, {
      taskKey: 'labyrinth', session: session.value, editorOwner: owner.value, migrationBlocked: blocked.value, onShopPending: busy,
    }) }))
    app.mount(root); await settle()
    return { session, blocked, owner, busy }
  }
  const select = async () => {
    const selector = 'button[aria-label="选择 秘藏宝石（货架 4）"]'
    await vi.waitFor(() => expect(root.querySelector<HTMLButtonElement>(selector)?.disabled).toBe(false), { interval: 5 })
    root.querySelector<HTMLButtonElement>(selector)!.click(); await settle()
    await click('购买选中商品')
  }

  it('reads without exploring and confirms only the exact visible shelf row once', async () => {
    const before = cloneSettings(settingsState.value)
    const fallback = native.invoke.getMockImplementation()!
    let finish!: (value: unknown) => void
    native.invoke.mockImplementation((cmd, args) => {
      if (cmd === 'labyrinth_merchant_snapshot') return Promise.resolve(reply)
      if (cmd === 'labyrinth_merchant_buy') return new Promise(resolve => { finish = resolve })
      return fallback(cmd, args)
    })
    const { busy } = await open()
    expect(button('购买选中商品').disabled).toBe(true)
    await click('查看神秘商店')
    expect(calls('labyrinth_merchant_snapshot')).toEqual([['labyrinth_merchant_snapshot', { ...scope, requestId: expect.any(String) }]])
    expect(root.querySelector<HTMLButtonElement>('button[aria-label="选择 售罄的商品（货架 5）"]')?.disabled).toBe(true)
    await select()
    const confirmation = root.querySelector('[role="dialog"]')
    const firstConfirm = button('确认购买')
    expect(confirmation?.textContent).toContain('原保存角色 · fixture_1 · RID 7')
    expect(confirmation?.textContent).toContain('秘藏宝石 × 3')
    expect(confirmation?.textContent).toContain('红钻 12')
    expect(calls('labyrinth_merchant_buy')).toHaveLength(0)
    await click('取消购买')
    await select()
    firstConfirm.click(); await settle()
    expect(calls('labyrinth_merchant_buy')).toHaveLength(0)
    const confirm = button('确认购买')
    confirm.click(); confirm.click(); await settle()
    expect(calls('labyrinth_merchant_buy')).toEqual([[
      'labyrinth_merchant_buy', { ...scope, offerId: reply.offerId, rowId: row.id, requestId: expect.any(String) },
    ]])
    expect(button('保存参数').disabled).toBe(true)
    finish({ outcome: { task: 'labyrinth_merchant', kind: 'pending', done: 0, detail: '原请求结果待核实，未重发', writeResultUnknown: true }, historyId: 'saved-receipt' })
    await settle()
    expect(root.querySelector('.labyrinth-merchant .task-outcome')?.textContent).toContain('原请求结果待核实，未重发')
    expect(root.querySelector('.merchant-receipt code')?.textContent).toBe('saved-receipt')
    expect(button('购买选中商品').disabled).toBe(true)
    expect(busy).toHaveBeenLastCalledWith(false)
    expect(settingsState.value).toEqual(before)
    expect(native.invoke.mock.calls.every(([cmd]) => ['labyrinth_merchant_snapshot', 'labyrinth_merchant_buy'].includes(cmd))).toBe(true)
  })

  it('does not reuse an offer after a changed owner, role, settings revision or cancellation', async () => {
    const fallback = native.invoke.getMockImplementation()!
    let finish!: (value: unknown) => void
    let hold = false
    native.invoke.mockImplementation((cmd, args) => {
      if (cmd === 'labyrinth_merchant_snapshot') return hold ? new Promise(resolve => { finish = resolve }) : Promise.resolve(reply)
      if (cmd === 'stop_foreground_request') return Promise.resolve(true)
      return fallback(cmd, args)
    })
    const { session, owner, blocked } = await open()
    await click('查看神秘商店'); await select()
    const oldConfirm = button('确认购买')
    owner.value = 'dailyDungeon'; await settle()
    oldConfirm.click(); await settle()
    expect(calls('labyrinth_merchant_buy')).toHaveLength(0)
    expect(button('购买选中商品').disabled).toBe(true)
    hold = true
    await click('查看神秘商店')
    const requestId = calls('labyrinth_merchant_snapshot')[1]![1].requestId
    session.value = { ...session.value, generation: 6 }; await settle()
    expect(calls('stop_foreground_request')).toEqual([['stop_foreground_request', { requestId }]])
    finish(reply); await settle()
    expect(root.textContent).not.toContain('秘藏宝石')
    await click('查看神秘商店')
    await click('停止商店操作')
    finish(reply); await settle()
    expect(root.textContent).not.toContain('秘藏宝石')
    expect(calls('stop_foreground_request')).toHaveLength(2)
    hold = false
    await click('查看神秘商店'); await select()
    settingsState.value = { ...cloneSettings(settingsState.value), revision: 'revision-2' }; await settle()
    expect(button('确认购买')).toBeUndefined()
    blocked.value = true; await settle()
    expect(button('查看神秘商店').disabled).toBe(true)
    expect(calls('labyrinth_merchant_buy')).toHaveLength(0)
  })
})

describe('settings migration entry', () => {
  async function openSettings(android: boolean) {
    const openTransfer = vi.fn()
    const record = vi.fn()
    const migrationBlocked = ref(false)
    root = document.createElement('div'); document.body.append(root)
    app = createApp(defineComponent({ setup: () => () => h(WorkspaceSettings, {
      android, migrationBlocked: migrationBlocked.value, onOpenTransfer: openTransfer, onRecord: record,
    }) }))
    app.mount(root); await settle()
    native.invoke.mockClear()
    return { openTransfer, record, migrationBlocked }
  }
  async function openFirstUse(android = false) {
    const settings = { ...cloneSettings(settingsState.value), revision: null }
    const accounts = { revision: null, accounts: [] }
    const attached = {
      settings: { ...settings, revision: 'attached-settings', selected: ['sign'], issues: ['待检查参数'] },
      accounts: { revision: 'attached-accounts', accounts: [...accountStore.value.accounts] },
    }
    accountStore.value = accounts
    native.invoke.mockResolvedValueOnce(settings)
    return { ...await openSettings(android), settings, accounts, attached }
  }
  it.each([false, true])('opens the default workspace without a setup step (android=%s)', async android => {
    const accounts = { revision: null, accounts: [] }
    accountStore.value = accounts
    const saved = { ...cloneSettings(settingsState.value), revision: 'local-settings', taskSource: 'local' as const }
    native.invoke.mockResolvedValueOnce(saved)
    const { record } = await openSettings(android)
    expect(settingsState.value).toEqual(saved)
    expect(accountStore.value).toEqual(accounts)
    expect(button('创建本机工作区')).toBeUndefined()
    expect(button('确认创建')).toBeUndefined()
    expect(button('保存').disabled).toBe(false)
    expect(record).not.toHaveBeenCalled()
  })
  it('does not prompt for a workspace during an existing transfer hold', async () => {
    const { settings, migrationBlocked } = await openFirstUse(true)
    migrationBlocked.value = true; await settle()
    expect(button('创建本机工作区')).toBeUndefined()
    expect(button('保存').disabled).toBe(true)
    expect(settingsState.value).toEqual(settings)
    expect(native.invoke).not.toHaveBeenCalled()
  })
  it('opens cross-device migration on Android without calling the desktop picker', async () => {
    const { openTransfer, settings } = await openFirstUse(true)
    applySettings({ ...settings, revision: 'android-local', taskSource: 'local' }); await settle()
    expect(button('接入旧版数据')).toBeUndefined()
    expect(button('导入旧版设置')).toBeUndefined()
    expect(button('只导入旧版预设')).toBeUndefined()
    await click('从其他设备迁入')
    expect(openTransfer).toHaveBeenCalledTimes(1)
    expect(native.invoke).not.toHaveBeenCalled()
  })
  it('opens migration from the default Windows workspace without switching its task source', async () => {
    const saved = { ...cloneSettings(settingsState.value), taskSource: 'local' as const }
    native.invoke.mockResolvedValueOnce(saved)
    const { openTransfer, record } = await openSettings(false)
    expect(button('接入旧版数据')).toBeUndefined()
    expect(button('导入旧版设置')).toBeUndefined()
    expect(button('只导入旧版预设').disabled).toBe(false)
    await click('导入迁移包')
    expect(openTransfer).toHaveBeenCalledOnce()
    expect(native.invoke).not.toHaveBeenCalled()
    expect(settingsState.value).toEqual(saved)
    expect(record).not.toHaveBeenCalled()
  })
  it('backfills caretaker from the attached source only after confirmation for the current stores', async () => {
    const settings = { ...cloneSettings(settingsState.value), taskSource: 'legacy' as const }
    const accounts = accountStore.value
    native.invoke.mockImplementation(command => Promise.resolve(command === 'legacy_caretaker_available' ? true : settings))
    native.invoke.mockResolvedValueOnce(settings)
    const { record } = await openSettings(false)
    await click('补导入旧托管记录')
    await click('取消')
    expect(native.invoke).not.toHaveBeenCalled()
    await click('补导入旧托管记录')
    accountStore.value = { ...accounts, revision: 'accounts-new' }
    await settle()
    expect(button('确认补导入')).toBeUndefined()
    expect(native.invoke.mock.calls).toEqual([['legacy_caretaker_available']])
    native.invoke.mockClear()
    await click('补导入旧托管记录')
    native.invoke.mockResolvedValueOnce(true)
    await click('确认补导入')
    expect(native.invoke.mock.calls).toEqual([['import_legacy_caretaker', {
      settingsRevision: settings.revision, accountRevision: 'accounts-new',
    }]])
    expect(settingsState.value).toEqual(settings)
    expect(accountStore.value.revision).toBe('accounts-new')
    expect(record).toHaveBeenCalledExactlyOnceWith('补导入旧托管记录', 'success', expect.stringContaining('当前未启动托管'))
    expect(button('补导入旧托管记录')).toBeUndefined()
  })
  it('publishes both attached stores only after the native first-use command completes', async () => {
    const { settings, accounts, attached, record } = await openFirstUse()
    let finish!: (value: typeof attached) => void
    native.invoke.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
    expect(button('只导入旧版预设')).toBeUndefined()
    await click('接入旧版数据')
    expect(settingsBusy.value).toBe(true)
    await click('接入旧版数据')
    await click('导入旧版设置')
    await click('保存')
    expect(native.invoke.mock.calls).toEqual([['attach_legacy_workspace', { settingsRevision: null }]])
    expect(settingsState.value).toEqual(settings)
    expect(accountStore.value).toEqual(accounts)
    finish(attached); await settle()
    expect(settingsState.value).toEqual(attached.settings)
    expect(accountStore.value).toEqual(attached.accounts)
    expect(settingsBusy.value).toBe(false)
    expect(button('接入旧版数据')).toBeUndefined()
    expect(button('导入旧版设置').disabled).toBe(false)
    expect(root.querySelector('[role="status"]')?.textContent).toContain('1 个账号及旧版设置，1 项参数待检查')
    expect(record).toHaveBeenCalledExactlyOnceWith('接入旧版数据', 'warning', expect.any(String))
  })
  it('leaves both stores and the first-use action intact when the picker is cancelled', async () => {
    const { settings, accounts, record, migrationBlocked } = await openFirstUse()
    migrationBlocked.value = true; await settle()
    await click('接入旧版数据')
    expect(native.invoke).not.toHaveBeenCalled()
    migrationBlocked.value = false; await settle()
    native.invoke.mockResolvedValueOnce(null)
    await click('接入旧版数据')
    expect(settingsState.value).toEqual(settings)
    expect(accountStore.value).toEqual(accounts)
    expect(settingsBusy.value).toBe(false)
    expect(button('接入旧版数据').disabled).toBe(false)
    expect(root.querySelector('[role="status"]')?.textContent).toContain('已取消接入')
    expect(record).not.toHaveBeenCalled()
  })
  it('keeps first-use attachment available after preferences-only settings were saved', async () => {
    const { settings, accounts, attached } = await openFirstUse()
    const preferences = { ...settings, revision: 'preferences-only', firstLegacyAttach: true,
      workspace: { dense: false, autoReconnect: false } }
    applySettings(preferences); await settle()
    const result = { ...attached, settings: { ...attached.settings, firstLegacyAttach: false,
      taskSource: 'legacy' as const, workspace: preferences.workspace } }
    native.invoke.mockResolvedValueOnce(result)
    await click('接入旧版数据')
    expect(native.invoke).toHaveBeenCalledWith('attach_legacy_workspace', { settingsRevision: preferences.revision })
    expect(accountStore.value).not.toEqual(accounts)
    expect(settingsState.value).toEqual(result.settings)
    expect(root.querySelector<HTMLInputElement>('[aria-label="紧凑列表"]')?.checked).toBe(false)
    expect(button('接入旧版数据')).toBeUndefined()
  })
  it('does not offer first-use attachment to a revised document without native eligibility', async () => {
    const { settings } = await openFirstUse()
    applySettings({ ...settings, revision: 'existing-task-settings', firstLegacyAttach: false }); await settle()
    expect(button('接入旧版数据')).toBeUndefined()
    expect(button('导入旧版设置').disabled).toBe(false)
    expect(native.invoke).not.toHaveBeenCalled()
  })
  it.each(['settings', 'accounts'] as const)('does not apply either attached snapshot over a newer %s revision', async changed => {
    const { settings, accounts, attached, record } = await openFirstUse()
    let finish!: (value: typeof attached) => void
    native.invoke.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
    await click('接入旧版数据')
    const currentSettings = changed === 'settings' ? { ...settings, revision: 'newer-settings' } : settings
    const currentAccounts = changed === 'accounts' ? { ...accounts, revision: 'newer-accounts' } : accounts
    applySettings(currentSettings); accountStore.value = currentAccounts
    await settle()
    expect(button('接入旧版数据')).toBeUndefined()
    finish(attached); await settle()
    expect(settingsState.value).toEqual(currentSettings)
    expect(accountStore.value).toEqual(currentAccounts)
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('账号或设置已更新')
    expect(record).not.toHaveBeenCalled()
  })
  it.each([
    ['导入旧版设置', 'import_legacy_settings'], ['只导入旧版预设', 'import_legacy_presets'],
  ])('holds the shared settings lock until %s returns and cancels without changing settings', async (label, command) => {
    settingsState.value.taskSource = 'legacy'
    const { openTransfer, record } = await openSettings(false)
    const revision = settingsState.value.revision
    let finish!: (value: null) => void
    native.invoke.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
    expect(button('从其他设备迁入')).toBeUndefined()
    await click(label)
    expect(settingsBusy.value).toBe(true)
    await click('导入旧版设置')
    await click('只导入旧版预设')
    expect(native.invoke.mock.calls).toEqual([[command, { revision }]])
    finish(null); await settle()
    expect(settingsState.value.revision).toBe(revision)
    expect(settingsBusy.value).toBe(false)
    expect(record).not.toHaveBeenCalled()
    expect(openTransfer).not.toHaveBeenCalled()
    if (command === 'import_legacy_presets') {
      expect(root.querySelector('[role="status"]')?.textContent).toContain('已取消导入预设')
    }
  })
  it('waits for another settings writer, then publishes the confirmed legacy import', async () => {
    const { record } = await openSettings(false)
    settingsBusy.value = true
    await settle()
    await click('导入旧版设置')
    expect(native.invoke).not.toHaveBeenCalled()
    settingsBusy.value = false
    const imported = cloneSettings(settingsState.value)
    imported.revision = 'imported'
    imported.workspace.dense = true
    imported.selected = ['sign']
    native.invoke.mockResolvedValueOnce(imported)
    await settle()
    await click('导入旧版设置')
    expect(settingsState.value.revision).toBe('imported')
    expect(settingsState.value.selected).toEqual(['sign'])
    expect(root.querySelector<HTMLInputElement>('[aria-label="紧凑列表"]')?.checked).toBe(true)
    expect(settingsBusy.value).toBe(false)
    expect(record.mock.lastCall?.slice(0, 2)).toEqual(['导入旧设置', 'success'])
  })
  it('imports presets into an established workspace without discarding a pending workspace edit', async () => {
    settingsState.value.taskSource = 'local'
    const { record } = await openSettings(false)
    const before = cloneSettings(settingsState.value)
    const accounts = accountStore.value
    const dense = root.querySelector<HTMLInputElement>('[aria-label="紧凑列表"]')!
    dense.click(); await settle()
    const imported = { ...before, revision: 'presets-imported', presets: {
      ...before.presets,
      legacy: { name: '晚间日常', tasks: ['sign'], params: {} },
      'parameters:legacy': { name: '晚间参数', tasks: [], params: { lucky: { do_draw: false } } },
    } }
    native.invoke.mockResolvedValueOnce(imported)
    await click('只导入旧版预设')
    expect(native.invoke.mock.calls).toEqual([['import_legacy_presets', { revision: before.revision }]])
    expect(settingsState.value).toEqual(imported)
    expect(accountStore.value).toBe(accounts)
    expect(dense.checked).toBe(!before.workspace.dense)
    expect(root.querySelector('[aria-label="选择日常预设"]')?.textContent).toContain('晚间日常')
    expect(root.querySelector('[aria-label="选择日常预设"]')?.textContent).not.toContain('晚间参数')
    expect(root.querySelector('[role="status"]')?.textContent).toContain('已导入旧版预设')
    expect(record).toHaveBeenCalledExactlyOnceWith('只导入旧版预设', 'success', expect.any(String))
    native.invoke.mockResolvedValueOnce(imported)
    await click('只导入旧版预设')
    expect(dense.checked).toBe(!before.workspace.dense)
    expect(root.querySelector('[role="status"]')?.textContent).toContain('没有新增预设，现有预设已保留')
    expect(record).toHaveBeenCalledTimes(1)
  })
  it('blocks workspace and preset writes on migration hold and keeps the workspace draft', async () => {
    settingsState.value.taskSource = 'local'
    settingsState.value.presets = { daily: { name: '日常', tasks: ['sign'], params: {} } }
    const { migrationBlocked, openTransfer, record } = await openSettings(false)
    const start = cloneSettings(settingsState.value)
    const dense = root.querySelector<HTMLInputElement>('[aria-label="紧凑列表"]')!
    dense.click(); await settle()
    const choose = root.querySelector<HTMLSelectElement>('[aria-label="选择日常预设"]')!
    choose.value='daily';choose.dispatchEvent(new Event('change',{bubbles:true}));await settle()
    root.querySelector<HTMLButtonElement>('button[aria-label="删除所选预设"]')!.click();await settle()
    const oldConfirm=button('删除')
    const name = root.querySelector<HTMLInputElement>('input[placeholder="新预设名称"]')!
    name.value='临时方案';name.dispatchEvent(new Event('input',{bubbles:true}));await settle()
    migrationBlocked.value=true;await settle()
    expect(root.querySelector('[role="dialog"]')).toBeNull()
    for(const action of ['保存','套用','另存预设','全部恢复默认','只导入旧版预设']) {
      expect(button(action).disabled).toBe(true)
      await click(action)
    }
    expect(root.querySelector<HTMLButtonElement>('button[aria-label="重新读取设置"]')?.disabled).toBe(false)
    await click('导入迁移包')
    expect(openTransfer).toHaveBeenCalledOnce()
    expect(native.invoke).not.toHaveBeenCalled()
    expect(dense.checked).toBe(!start.workspace.dense)
    migrationBlocked.value=false;await settle();oldConfirm.click();await settle()
    expect(native.invoke).not.toHaveBeenCalled()
    native.invoke.mockImplementationOnce(async(_command, args) => ({
      ...start, revision: 'workspace-saved', workspace: args.workspace,
    }))
    await click('保存')
    expect(native.invoke.mock.calls).toEqual([['save_workspace_settings',{
      revision:start.revision, workspace:{...start.workspace,dense:!start.workspace.dense},selected:start.selected,
    }]])
    expect(record).toHaveBeenCalledTimes(1)
  })
  it('keeps local workspace edits made after a pending save started',async()=>{
    const {record}=await openSettings(false)
    const start=cloneSettings(settingsState.value)
    const dense=root.querySelector<HTMLInputElement>('[aria-label="紧凑列表"]')!
    const reconnect=root.querySelector<HTMLInputElement>('[aria-label="断线自动重连"]')!
    dense.click();await settle()
    const submitted={...start.workspace,dense:!start.workspace.dense}
    let finish!:(value:unknown)=>void
    native.invoke.mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve}))
    await click('保存')
    reconnect.click();await settle()
    finish({...start,revision:'workspace-saved',workspace:submitted});await settle()
    expect(settingsState.value.workspace).toEqual(submitted)
    expect(reconnect.checked).toBe(!start.workspace.autoReconnect)
    expect(native.invoke.mock.calls).toEqual([['save_workspace_settings',{
      revision:start.revision,workspace:submitted,selected:start.selected,
    }]])
    expect(record).toHaveBeenCalledTimes(1)
  })
})

describe('bulk parameter presets at the task filter', () => {
  function mountBulk() {
    settingsState.value.selected = ['blackshop', 'sign']
    settingsState.value.presets = {
      daily: { name: '日常方案', tasks: ['sign'], params: {} },
      'parameters:材料': { name: '材料', tasks: ['exchange', 'blackshop'], params: { exchange: { max_items: 0 }, blackshop: { items: '50:1' } } },
    }
    const tasks = ref([{ key: 'exchange', name: '兌換商店' }, { key: 'sign', name: '每日簽到' }])
    const blocked = ref(false), record = vi.fn()
    root = document.createElement('div'); document.body.append(root)
    app = createApp(defineComponent({ setup: () => () => h(TaskBulkParameterPresets, { tasks: tasks.value, blocked: blocked.value, onRecord: record }) }))
    app.mount(root)
    return { tasks, blocked, record }
  }
  async function chooseBulk() {
    const select = root.querySelector<HTMLSelectElement>('[aria-label="选择批量参数预设"]')!
    expect([...select.options].map(o => o.textContent)).toEqual(['材料'])
    select.value = 'parameters:材料'; select.dispatchEvent(new Event('change', { bubbles: true })); await settle()
  }
  it('shows the number of matches and applies the current filter in one click without changing selected tasks', async () => {
    const { record } = mountBulk()
    native.invoke.mockImplementationOnce(async () => {
      const saved = cloneSettings(settingsState.value)
      saved.revision = 'bulk-applied'; saved.params.exchange.max_items = 0
      return { settings: saved, changedTasks: 1 }
    })
    await chooseBulk()
    expect(root.textContent).toContain('匹配当前筛选的 1 项任务')
    expect(native.invoke).not.toHaveBeenCalled()
    await click('套用到筛选')
    expect(root.querySelector('[role="dialog"]')).toBeNull()
    expect(native.invoke.mock.calls).toEqual([['apply_bulk_parameter_preset', { revision: 'revision-1', key: 'parameters:材料', keys: ['exchange', 'sign'] }]])
    expect(settingsState.value.revision).toBe('bulk-applied'); expect(settingsState.value.selected).toEqual(['blackshop', 'sign'])
    expect(record.mock.lastCall).toEqual(['套用筛选参数', 'success', '已套用「材料」：1 项任务参数已更新'])
  })
  it('does not match a Tower preset containing only the local purchase switch', async () => {
    const { tasks } = mountBulk()
    settingsState.value.taskSource = 'local'
    settingsState.value.presets['parameters:材料'].params.tower = { allow_local_paid: true }
    tasks.value = [{ key: 'tower', name: '通天塔' }]
    await settle()
    await chooseBulk()
    expect(button('套用到筛选').disabled).toBe(true)
    expect(native.invoke).not.toHaveBeenCalled()
  })
  it('merges a named capture using saved parameters, with no payload from the draft', async () => {
    mountBulk()
    native.invoke.mockResolvedValueOnce({ settings: { ...cloneSettings(settingsState.value), revision: 'bulk-saved' }, changedTasks: 1 })
    await fill('[aria-label="批量参数预设名称"]', ' 材料 ')
    await click('保存筛选为预设')
    const dialog = root.querySelector('[role="dialog"]')!
    expect(dialog.textContent).toContain('同名预设中筛选范围外的任务保持不变')
    expect(dialog.textContent).toContain('兌換商店')
    expect(native.invoke).not.toHaveBeenCalled()
    await click('确认保存')
    expect(native.invoke.mock.calls).toEqual([['save_bulk_parameter_preset', { revision: 'revision-1', name: '材料', keys: ['exchange', 'sign'] }]])
    expect(settingsState.value.selected).toEqual(['blackshop', 'sign'])
  })
  it('saves a new preset without opening a confirmation', async () => {
    mountBulk()
    native.invoke.mockResolvedValueOnce({ settings: { ...cloneSettings(settingsState.value), revision: 'bulk-saved' }, changedTasks: 1 })
    await fill('[aria-label="批量参数预设名称"]', '新预设')
    await click('保存筛选为预设')
    expect(root.querySelector('[role="dialog"]')).toBeNull()
    expect(native.invoke.mock.calls).toEqual([['save_bulk_parameter_preset', { revision: 'revision-1', name: '新预设', keys: ['exchange', 'sign'] }]])
  })
  it.each(['scope', 'revision', 'operation', 'cancel'])('discards a preset overwrite after %s changes', async factor => {
    const { tasks, blocked } = mountBulk()
    await fill('[aria-label="批量参数预设名称"]', '材料')
    await click('保存筛选为预设')
    if (factor === 'scope') tasks.value = [{ key: 'blackshop', name: '黑市' }]
    if (factor === 'revision') applySettings({ ...cloneSettings(settingsState.value), revision: 'advanced' })
    if (factor === 'operation') blocked.value = true
    if (factor === 'cancel') await click('取消')
    await settle()
    expect(root.querySelector('[role="dialog"]')).toBeNull()
    expect(native.invoke).not.toHaveBeenCalled()
  })
  it('does not overwrite a newer settings snapshot or report the stale reply as success', async () => {
    const { record } = mountBulk()
    let finish!: (value: unknown) => void
    native.invoke.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
    await chooseBulk(); await click('套用到筛选')
    expect(settingsBusy.value).toBe(true)
    const stale = { ...cloneSettings(settingsState.value), revision: 'bulk-applied' }
    applySettings({ ...cloneSettings(settingsState.value), revision: 'advanced' })
    finish({ settings: stale, changedTasks: 1 }); await settle()
    expect(settingsState.value.revision).toBe('advanced'); expect(settingsBusy.value).toBe(false)
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('已保留当前版本')
    expect(record).not.toHaveBeenCalled()
  })
  it('distinguishes an unchanged result from a write', async () => {
    mountBulk()
    native.invoke.mockResolvedValueOnce({ settings: cloneSettings(settingsState.value), changedTasks: 0 })
    await chooseBulk(); await click('套用到筛选')
    expect(settingsState.value.revision).toBe('revision-1')
    expect(root.querySelector('[role="status"]')?.textContent).toBe('参数一致，无需修改')
  })
})

describe('explicit settings editors', () => {
  it('requires a saved local Boss opt-in and leaves the purchasing limit unchanged', async () => {
    taskKey.value = 'guildboss'
    settingsState.value.taskSource = 'local'
    mount()
    await settle()
    const allow = root.querySelector<HTMLInputElement>('input[aria-label^="本机允许购买公会 Boss"]')!
    expect(allow.checked).toBe(false)
    allow.click()
    await settle()
    expect(settingsState.value.params.guildboss.allow_local_paid).toBe(false)
    expect(native.invoke).not.toHaveBeenCalled()
    await click('保存参数')
    expect(native.invoke).toHaveBeenCalledWith('save_task_parameters', {
      revision: 'revision-1', key: 'guildboss', patch: expect.objectContaining({ buy_limit: 1, allow_local_paid: true }),
    })
  })
  it('only saves the Tower first purchase opt-in through direct local parameter save', async () => {
    taskKey.value = 'tower'
    settingsState.value.taskSource = 'local'
    mount()
    await settle()
    const allow = root.querySelector<HTMLInputElement>('input[aria-label^="本机允许购买通天塔"]')!
    expect(allow.checked).toBe(false)
    allow.click()
    await settle()
    expect(settingsState.value.params.tower.allow_local_paid).toBe(false)
    expect(native.invoke).not.toHaveBeenCalled()
    await fill('[aria-label="单项参数预设名称"]', '日常塔')
    await click('保存为参数预设')
    expect(native.invoke).toHaveBeenLastCalledWith('save_parameter_preset', {
      revision: 'revision-1', task: 'tower', name: '日常塔', patch: expect.objectContaining({ times: 3 }),
    })
    expect(native.invoke.mock.lastCall?.[1].patch).not.toHaveProperty('allow_local_paid')
    expect(native.invoke.mock.lastCall?.[1].patch).not.toHaveProperty('max_buy')
    expect(settingsState.value.params.tower.allow_local_paid).toBe(false)
    expect(allow.checked).toBe(true)
    await click('保存参数')
    expect(native.invoke).toHaveBeenLastCalledWith('save_task_parameters', {
      revision: 'revision-2', key: 'tower', patch: expect.objectContaining({ max_buy: 1, allow_local_paid: true }),
    })
  })
  it('does not show or submit the Tower local purchase switch in an imported workspace', async () => {
    taskKey.value = 'tower'
    settingsState.value.taskSource = 'legacy'
    settingsState.value.params.tower.allow_local_paid = true
    mount()
    await settle()
    expect(root.querySelector('input[aria-label^="本机允许购买通天塔"]')).toBeNull()
    await fill('#param-tower-times', '2')
    await click('保存参数')
    expect(native.invoke).toHaveBeenLastCalledWith('save_task_parameters', {
      revision: 'revision-1', key: 'tower', patch: expect.objectContaining({ times: 2, max_buy: 1 }),
    })
    expect(native.invoke.mock.lastCall?.[1].patch).not.toHaveProperty('allow_local_paid')
  })
  it('does not enable the local star dungeon spending switch until the saved edit', async () => {
    taskKey.value = 'stonedun'
    settingsState.value.taskSource = 'local'
    mount()
    await settle()
    const allow = root.querySelector<HTMLInputElement>('input[aria-label^="本机工作区允许付费扫荡"]')!
    expect(allow.checked).toBe(false)
    expect(settingsState.value.params.stonedun.star_full).toBe(true)
    allow.click()
    await settle()
    expect(native.invoke).not.toHaveBeenCalled()
    await click('保存参数')
    expect(native.invoke).toHaveBeenCalledWith('save_task_parameters', {
      revision: 'revision-1', key: 'stonedun', patch: expect.objectContaining({ star_full: true, allow_local_paid: true }),
    })
  })
  it('keeps local pass purchases off on reset and saves an explicit cap with the switch', async () => {
    taskKey.value = 'battlepass'
    settingsState.value.taskSource = 'local'
    settingsState.value.params.battlepass.unlock_profitable = false
    mount()
    await settle()
    const unlock = root.querySelector<HTMLInputElement>('[aria-label="鑽石開通即回本初級戰令"]')!
    expect(unlock.checked).toBe(false)
    unlock.click()
    await settle()
    expect(unlock.checked).toBe(true)
    await click('恢复默认')
    expect(unlock.checked).toBe(false)
    expect(native.invoke).not.toHaveBeenCalled()
    unlock.click()
    await fill('#param-battlepass-max_unlock_cost', '150')
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
    await settle()
    expect(native.invoke).toHaveBeenCalledWith('save_task_parameters', {
      revision: 'revision-1', key: 'battlepass',
      patch: expect.objectContaining({ unlock_profitable: true, max_unlock_cost: 150 }),
    })
  })
  it('keeps task parameters in draft while migration blocks parameter and preset writes',async()=>{
    taskKey.value='festivalclaim'
    const migrationBlocked=ref(false)
    mount(false,migrationBlocked);await settle()
    migrationBlocked.value=true;await settle()
    const free=root.querySelector<HTMLInputElement>('[aria-label="领当前活动免费奖励"]')!
    free.click();await settle()
    expect(free.checked).toBe(false)
    expect(button('保存参数').disabled).toBe(true)
    expect(button('保存为参数预设').disabled).toBe(true)
    root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
    expect(native.invoke).not.toHaveBeenCalled()
    expect(settingsState.value.params.festivalclaim.do_holiday).toBe(true)
    migrationBlocked.value=false;await settle()
    expect(native.invoke).not.toHaveBeenCalled()
    root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
    expect(native.invoke).toHaveBeenCalledWith('save_task_parameters',{
      revision:'revision-1',key:'festivalclaim',patch:{...baseline.params.festivalclaim,do_holiday:false},
    })
  })
  async function mountUndo(){
    const saved={...cloneSettings(baseline),revision:'daily-applied',dailyPresetUndo:{name:'夜间方案',changedTasks:2},
      selected:['sign'],presets:{daily:{name:'夜间方案',tasks:['sign'],params:{}}}}
    settingsState.value=saved
    const blocked=ref(false),record=vi.fn()
    native.invoke.mockImplementation(async cmd=>{
      if(cmd==='workspace_settings')return cloneSettings(saved)
      if(cmd==='revert_daily_preset')return {...cloneSettings(saved),revision:'undone',dailyPresetUndo:undefined}
      if(cmd==='save_workspace_settings')return {...cloneSettings(saved),revision:'workspace-saved',dailyPresetUndo:undefined}
      throw Error(cmd)
    })
    root=document.createElement('div');document.body.append(root)
    app=createApp(defineComponent({setup:()=>()=>h(WorkspaceSettings,{dailyPresetBlocked:blocked.value,onRecord:record})}));app.mount(root);await settle()
    return {blocked,record}
  }
  it('restores every task parameter only after confirmation and keeps unsaved workspace edits',async()=>{
    const {record}=await mountUndo()
    const dense=root.querySelector<HTMLInputElement>('[aria-label="紧凑列表"]')!
    const changed=!dense.checked
    dense.click();await settle()
    const revised=cloneSettings(settingsState.value)
    revised.revision='reset-saved';revised.params.date.times=1
    native.invoke.mockClear().mockResolvedValueOnce({settings:revised,changedTasks:2})
    await click('全部恢复默认')
    expect(root.querySelector('[role="dialog"]')?.textContent).toContain('不会执行任务')
    expect(native.invoke).not.toHaveBeenCalled()
    await click('确认恢复')
    expect(native.invoke.mock.calls).toEqual([['reset_task_parameter_defaults',{revision:'daily-applied'}]])
    expect(settingsState.value.selected).toEqual(['sign'])
    expect(dense.checked).toBe(changed)
    expect(settingsBusy.value).toBe(false)
    expect(root.querySelector('[role="status"]')?.textContent).toBe('已恢复 2 项任务的默认参数')
    expect(record.mock.lastCall).toEqual(['恢复默认任务参数','success','已恢复 2 项任务的默认参数'])
  })
  it.each(['cancel','busy','stale'])('discards a task parameter reset confirmation when %s',async factor=>{
    const {blocked}=await mountUndo()
    native.invoke.mockClear()
    await click('全部恢复默认')
    if(factor==='cancel')await click('取消')
    if(factor==='busy')blocked.value=true
    if(factor==='stale')applySettings({...cloneSettings(settingsState.value),revision:'somewhere-else'})
    await settle()
    expect(root.querySelector('[role="dialog"]')).toBeNull()
    expect(native.invoke).not.toHaveBeenCalled()
  })
  it('undo uses the confirmed revision, consumes its entry, preserves selection and unrelated dirty workspace controls',async()=>{
    const {record}=await mountUndo()
    const dense=root.querySelector<HTMLInputElement>('[aria-label="紧凑列表"]')!
    dense.checked=false;dense.dispatchEvent(new Event('change',{bubbles:true}));await settle()
    await click('撤销上次参数套用')
    expect(root.querySelector('[role="dialog"]')?.textContent).toContain('「夜间方案」之前的 2 项任务参数；保留当前任务勾选')
    expect(root.querySelector('[role="dialog"]')?.textContent).toContain('后来改过，整次撤销将取消')
    expect(native.invoke.mock.calls.map(c=>c[0])).toEqual(['workspace_settings'])
    await click('确认撤销')
    expect(native.invoke.mock.calls.at(-1)).toEqual(['revert_daily_preset',{revision:'daily-applied'}])
    expect(settingsState.value.revision).toBe('undone');expect(settingsState.value.selected).toEqual(['sign']);expect(dense.checked).toBe(false)
    expect(root.textContent).not.toContain('撤销上次参数套用');expect(record.mock.lastCall?.[1]).toBe('success')
    await click('保存')
    expect(native.invoke.mock.calls.at(-1)?.[1]).toMatchObject({revision:'undone',workspace:{dense:false},selected:['sign']})
  })
  it.each(['revision','operation','entry','cancel'])('invalidates undo confirmation on a changed %s',async factor=>{
    const {blocked}=await mountUndo()
    const chooser=root.querySelector<HTMLSelectElement>('[aria-label="选择日常预设"]')!
    chooser.value='daily';chooser.dispatchEvent(new Event('change',{bubbles:true}));await settle()
    await click('撤销上次参数套用')
    if(factor==='revision')applySettings({...cloneSettings(settingsState.value),revision:'new'})
    if(factor==='operation')blocked.value=true
    if(factor==='entry')settingsState.value.dailyPresetUndo={name:'另一份',changedTasks:1}
    if(factor==='cancel')await click('取消')
    await settle();expect(root.querySelector('[role="dialog"]')).toBeNull()
    if(factor==='operation'){
      expect(button('撤销上次参数套用').disabled).toBe(true);expect(button('套用').disabled).toBe(true)
      await click('撤销上次参数套用');await click('套用')
    }
    expect(native.invoke.mock.calls.map(c=>c[0])).toEqual(['workspace_settings'])
  })
  it('reports a native undo conflict without dropping the undo entry or claiming a write',async()=>{
    const {record}=await mountUndo()
    native.invoke.mockRejectedValueOnce('参数后来改过，未撤销')
    await click('撤销上次参数套用');await click('确认撤销')
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('参数后来改过，未撤销')
    expect(button('撤销上次参数套用').disabled).toBe(false);expect(settingsState.value.revision).toBe('daily-applied');expect(record).not.toHaveBeenCalled()
  })
  it('keeps a newer revision and synchronizes a valid undo after leaving settings',async()=>{
    const {record}=await mountUndo()
    let resolve!:(value:unknown)=>void
    const reply={...cloneSettings(settingsState.value),revision:'undo-reply',dailyPresetUndo:undefined}
    native.invoke.mockImplementationOnce(()=>new Promise(done=>resolve=done))
    await click('撤销上次参数套用');await click('确认撤销')
    const newer={...cloneSettings(settingsState.value),revision:'newer'}
    applySettings(newer)
    resolve(reply);await settle()
    expect(settingsState.value.revision).toBe('newer');expect(record).not.toHaveBeenCalled()
    native.invoke.mockImplementationOnce(()=>new Promise(done=>resolve=done))
    await click('撤销上次参数套用');await click('确认撤销')
    app!.unmount();app=undefined;resolve(reply);await settle()
    expect(settingsState.value.revision).toBe('undo-reply');expect(record).not.toHaveBeenCalled()
  })
  function samplePresets(){
    settingsState.value.presets={
      daily:{name:'日常方案',tasks:['mail'],params:{}},
      'parameters:材料':{name:'材料',tasks:['exchange','blackshop'],params:{exchange:{items:'9:1',max_items:0,auto:false,internal:'preserve'},blackshop:{items:'50:1'}}},
      'parameters:其余':{name:'其余',tasks:['blackshop'],params:{blackshop:{items:'51:1'}}},
    }
  }
  async function choosePreset(value:string){
    const select=root.querySelector<HTMLSelectElement>('[aria-label="选择单项参数预设"]')!
    select.value=value;select.dispatchEvent(new Event('change',{bubbles:true}));await settle()
  }
  it('loads regular Tower preset fields without opting in to a local purchase', async () => {
    taskKey.value = 'tower'
    settingsState.value.taskSource = 'local'
    settingsState.value.params.tower.max_buy = 0
    settingsState.value.presets = {
      'parameters:旧塔': { name: '旧塔', tasks: ['tower'], params: { tower: { times: 2, max_buy: 1, allow_local_paid: true } } },
    }
    mount()
    await settle()
    await choosePreset('parameters:旧塔')
    await click('载入草稿')
    expect(root.querySelector<HTMLInputElement>('#param-tower-times')!.value).toBe('2')
    expect(root.querySelector<HTMLInputElement>('input[aria-label^="本机允许购买通天塔"]')!.checked).toBe(false)
    expect(native.invoke).not.toHaveBeenCalled()
    await click('保存参数')
    expect(native.invoke.mock.calls).toEqual([
      ['save_task_parameters', { revision: 'revision-1', key: 'tower', patch: { times: 2 } }],
    ])
  })
  const pressDelete=async()=>{root.querySelector<HTMLButtonElement>('[aria-label="删除单项参数预设"]')!.click();await settle()}
  function mockPresetHost(handler:(command:string,args:Record<string,unknown>)=>Promise<unknown>){
    native.invoke.mockImplementation((cmd,args)=>cmd==='shop_plan_edit'
      ?Promise.resolve({text:args.query.text,rows:[]}):handler(cmd,args));taskKey.value='exchange'
  }
  it('loads only declared current-task fields into the draft, preserving zero, false, prior raw options and task selection',async()=>{
    samplePresets()
    mockPresetHost(async(cmd)=>{
      if(cmd==='save_task_parameters')return {...cloneSettings(settingsState.value),revision:'saved'}
      throw Error(cmd)
    })
    const original=cloneSettings(settingsState.value);mount();await settle();await settle()
    expect([...root.querySelectorAll('[aria-label="选择单项参数预设"] option')].map(e=>e.textContent)).toEqual(['材料','其余'])
    await choosePreset('parameters:其余');expect(button('载入草稿').disabled).toBe(true)
    await choosePreset('parameters:材料');await click('载入草稿');await settle()
    expect(root.querySelector<HTMLInputElement>('#param-exchange-items')!.value).toBe('9:1')
    expect(settingsState.value).toEqual(original)
    expect(native.invoke.mock.calls.some(c=>c[0]!=='shop_plan_edit')).toBe(false)
    await click('保存参数')
    expect(native.invoke.mock.calls.find(c=>c[0]==='save_task_parameters')?.[1]).toEqual({revision:'revision-1',key:'exchange',patch:{items:'9:1',max_items:0,auto:false}})
    expect(settingsState.value.selected).toEqual(original.selected)
  })
  it('adopts preset save and delete revisions while preserving an edited task draft; same name sends declared fields only',async()=>{
    samplePresets()
    settingsState.value.params.exchange={...settingsState.value.params.exchange,hiddenFlags:['preserve']}
    mockPresetHost(async(cmd,args)=>{
      const saved=cloneSettings(settingsState.value)
      if(cmd==='save_parameter_preset'){saved.revision='preset-saved';saved.presets['parameters:材料'].params.exchange={...saved.presets['parameters:材料'].params.exchange,...args.patch as object}}
      else if(cmd==='delete_task_preset'){saved.revision='preset-deleted';delete saved.presets['parameters:材料']}
      else if(cmd==='save_task_parameters')saved.revision='task-saved'
      else throw Error(cmd)
      return saved
    })
    mount();await settle();await settle();await choosePreset('parameters:材料')
    await fill('#param-exchange-items','43:6*3');await settle();await settle();await click('保存为参数预设');await settle();await settle()
    const saved=native.invoke.mock.calls.find(c=>c[0]==='save_parameter_preset')?.[1]
    expect(saved).toMatchObject({revision:'revision-1',task:'exchange',name:'材料',patch:{items:'43:6*3'}});expect(saved.patch).not.toHaveProperty('hiddenFlags')
    expect(settingsState.value.presets['parameters:材料'].params.blackshop).toEqual({items:'50:1'});expect(settingsState.value.params.exchange.items).not.toBe('43:6*3')
    await pressDelete();expect(root.querySelector('[role="dialog"]')?.textContent).toContain('「材料」及其中所有任务')
    await click('确认删除');await settle()
    expect(native.invoke.mock.calls.find(c=>c[0]==='delete_task_preset')?.[1]).toEqual({revision:'preset-saved',key:'parameters:材料'})
    expect(root.querySelector<HTMLInputElement>('#param-exchange-items')!.value).toBe('43:6*3')
    await click('保存参数');expect(native.invoke.mock.calls.find(c=>c[0]==='save_task_parameters')?.[1]).toEqual({revision:'preset-deleted',key:'exchange',patch:{items:'43:6*3'}})
  })
  it('invalidates a captured deletion on revision change and rejects a late preset mutation after switching tasks',async()=>{
    samplePresets();let resolve!:(v:unknown)=>void
    mockPresetHost(async(cmd)=>{
      if(cmd==='save_parameter_preset')return new Promise(done=>resolve=done)
      throw Error(cmd)
    })
    mount();await settle();await settle();await choosePreset('parameters:材料');await pressDelete()
    expect(root.querySelector('[role="dialog"]')).not.toBeNull()
    settingsState.value={...cloneSettings(settingsState.value),revision:'advanced'};await settle();await settle()
    expect(root.querySelector('[role="dialog"]')).toBeNull();expect(native.invoke.mock.calls.some(c=>c[0]==='delete_task_preset')).toBe(false)
    await choosePreset('parameters:材料');await click('保存为参数预设')
    expect(button('保存参数').disabled).toBe(true);expect(button('取消更改').disabled).toBe(true)
    taskKey.value='blackshop';await settle()
    resolve({...cloneSettings(settingsState.value),revision:'late'});await settle();await settle()
    expect(settingsState.value.revision).toBe('advanced')
    expect(root.querySelector<HTMLInputElement>('#param-blackshop-items')).not.toBeNull()
  })
  it('leaves imported invalid preset values out of the current draft and keeps parameter presets out of the daily chooser',async()=>{
    samplePresets()
    settingsState.value.presets['parameters:材料'].params.exchange.max_items='invalid'
    mockPresetHost(async()=>{throw Error('Unexpected request')})
    mount();await settle();await settle();await choosePreset('parameters:材料');await click('载入草稿')
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('未修改草稿')
    app!.unmount();root.remove()
    native.invoke.mockImplementation(async cmd=>cmd==='workspace_settings'?cloneSettings(settingsState.value):null)
    root=document.createElement('div');document.body.append(root);app=createApp(WorkspaceSettings);app.mount(root);await settle()
    expect([...root.querySelectorAll('[aria-label="选择日常预设"] option')].map(e=>e.textContent)).toEqual(['日常方案'])
  })
  it('ordinary task presets stay usable after an external refresh and save only declared changed values',async()=>{
    taskKey.value='festivalclaim'
    settingsState.value.params.festivalclaim={...settingsState.value.params.festivalclaim,opaque:{original:true}}
    settingsState.value.presets={'parameters:仅领':{name:'仅领',tasks:['festivalclaim'],params:{festivalclaim:{do_festival:false,opaque:'no'}}}}
    native.invoke.mockImplementation(async(cmd,args)=>{
      const saved=cloneSettings(settingsState.value)
      if(cmd==='save_parameter_preset'){saved.revision='ordinary-preset';return saved}
      if(cmd==='save_task_parameters'){saved.revision='ordinary-task';Object.assign(saved.params.festivalclaim,args.patch);return saved}
      throw Error(cmd)
    })
    mount();await settle()
    const changed=cloneSettings(settingsState.value);changed.revision='external-refresh';changed.params.festivalclaim.do_holiday=false;applySettings(changed);await settle()
    await choosePreset('parameters:仅领');expect(button('载入草稿').disabled).toBe(false);await click('载入草稿')
    const field=()=>root.querySelector<HTMLInputElement>('[aria-label="领盛典活躍挑戰"]')!
    expect(field().checked).toBe(false)
    await click('保存为参数预设');expect(field().checked).toBe(false);expect(settingsState.value.params.festivalclaim.do_festival).toBe(true)
    expect(native.invoke.mock.calls[0]?.[1]).toMatchObject({revision:'external-refresh',name:'仅领',task:'festivalclaim'})
    await click('保存参数')
    expect(native.invoke.mock.calls.find(c=>c[0]==='save_task_parameters')?.[1]).toEqual({revision:'ordinary-preset',key:'festivalclaim',patch:{do_festival:false}})
    expect(settingsState.value.params.festivalclaim.opaque).toEqual({original:true});expect(settingsState.value.params.festivalclaim.do_holiday).toBe(false)
  })
  const role=(rid:number)=>({generation:7,connected:true,selected:{rid,serverId:'scope',name:'Test',level:5}} as LoginSnapshot)
  async function mountShop(){
    taskKey.value='exchange'
    const scope=ref(role(17)),pending=ref(false),events=vi.fn(),executed=vi.fn()
    let finish!:(data:unknown)=>void
    native.invoke.mockImplementation((cmd:string,args?:{query?:{text:string}})=>{
      if(cmd==='shop_plan_edit')return Promise.resolve({text:args?.query?.text,rows:[]})
      if(cmd==='shop_catalog_query')return new Promise(resolve=>finish=resolve)
      if(cmd==='stop_foreground_request')return Promise.resolve(true)
      throw Error(cmd)
    })
    root=document.createElement('div');document.body.append(root)
    app=createApp(defineComponent({setup:()=>()=>h('div',[
      h(TaskParameters,{taskKey:taskKey.value,session:scope.value,onShopPending:(v:boolean)=>{pending.value=v;events(v)}}),
      h('button',{disabled:pending.value,onClick:executed},'单独执行'),
    ])}));app.mount(root);await settle();await settle()
    return {scope,events,executed,complete:()=>finish({current:{generation:7,rid:17,serverId:'scope'},sources:[{ok:true,returned:0}],shopOffers:[]})}
  }
  it('mounted shop parameter controls cannot discard or enable run during an outstanding catalog read',async()=>{
    const {scope,events,executed,complete}=await mountShop()
    const original=root.querySelector('.shop-plan'),calls=native.invoke.mock.calls.length
    await click('读取当前角色货架')
    expect(events.mock.calls.at(-1)).toEqual([true])
    for(const label of ['恢复默认','取消更改','保存参数','单独执行']){
      expect(button(label).disabled).toBe(true);await click(label)
    }
    expect(root.querySelector<HTMLInputElement>('#param-exchange-items')?.disabled).toBe(true)
    await fill('#param-exchange-items','9:1')
    root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}))
    // A normal poll can replace the snapshot object without changing its owner.
    scope.value={...scope.value,phase:'connected'};await settle()
    expect(root.querySelector('.shop-plan')).toBe(original)
    expect(native.invoke.mock.calls.slice(calls).map(c=>c[0])).toEqual(['shop_catalog_query'])
    expect(executed).not.toHaveBeenCalled();expect(button('单独执行').disabled).toBe(true)
    complete();await settle();await settle()
    expect(button('单独执行').disabled).toBe(false)
    expect(button('取消更改').disabled).toBe(false)
    expect(root.textContent).toContain('当前没有商品')
    await click('单独执行');expect(executed).toHaveBeenCalledOnce()
  })
  it('mandatory role reset discards unsaved shop parameters and keeps run blocked until the old read settles',async()=>{
    settingsState.value.params.exchange={...cloneSettings(baseline.params.exchange),items:'34:2*2'}
    const {scope,events,executed,complete}=await mountShop()
    await fill('#param-exchange-items','9:1');await settle();await settle()
    const original=root.querySelector('.shop-plan');await click('读取当前角色货架');events.mockClear()
    scope.value=role(18);await settle();await settle()
    expect(root.querySelector<HTMLInputElement>('#param-exchange-items')?.value).toBe('34:2*2')
    expect(root.querySelector('.shop-plan')).toBe(original)
    expect(events.mock.calls).not.toContainEqual([false])
    expect(button('单独执行').disabled).toBe(true);await click('单独执行');expect(executed).not.toHaveBeenCalled()
    complete();await settle();await settle()
    expect(root.textContent).not.toContain('当前没有商品');expect(button('单独执行').disabled).toBe(false)
    expect(native.invoke.mock.calls.some(c=>c[0]==='save_task_parameters')).toBe(false)
  })
  it('saving an explicit cart edit leaves hidden exchange item bindings and budgets untouched',async()=>{
    taskKey.value='exchange'
    settingsState.value.params.exchange={...cloneSettings(baseline.params.exchange),items:'34:4*2',expected_items:{'34:4':76001},allow_diamond:false}
    native.invoke.mockImplementation((cmd:string)=>{
      if(cmd==='shop_plan_edit')return Promise.resolve({text:'34:4*2',rows:[]})
      if(cmd==='save_task_parameters')return Promise.resolve({...cloneSettings(settingsState.value),revision:'revision-2'})
      throw Error(cmd)
    })
    mount();await settle()
    await fill('#param-exchange-items','34:4*1');await settle();await click('保存参数')
    expect(native.invoke.mock.calls.filter(c=>c[0]==='save_task_parameters')).toEqual([
      ['save_task_parameters',{revision:'revision-1',key:'exchange',patch:{items:'34:4*1'}}]
    ])
  })
  it('blackshop paid refresh is independent of permission for diamond items',async()=>{
    taskKey.value='blackshop'
    settingsState.value.params.blackshop={...cloneSettings(baseline.params.blackshop),auto_refresh:false,allow_paid:true,allow_diamonds:false}
    native.invoke.mockResolvedValue({text:'',rows:[]});mount();await settle()
    expect(root.querySelector<HTMLInputElement>('#param-blackshop-max_refresh')?.disabled).toBe(true)
    expect(root.querySelector<HTMLInputElement>('#param-blackshop-diamond_budget')?.disabled).toBe(true)
    expect(native.invoke.mock.calls.some(c=>['save_task_parameters','shop_catalog_query'].includes(c[0]))).toBe(false)
  })
  it('dispatch free refresh edits the current draft only and saves just the changed original parameters',async()=>{
    taskKey.value='dispatch'
    const raw={...cloneSettings(baseline.params.dispatch),pick_mode:'auto',task_ids:'91001',want_ids:'',block_ids:'99999',quality_min:2,
      auto_refresh:false,stop_on_coin:false,refresh_first:true,refresh_max:40}
    native.invoke.mockImplementation((cmd:string)=>{
      if(cmd==='dispatch_editor_state')return Promise.resolve({revision:settingsState.value.revision,fields:raw})
      if(cmd==='save_task_parameters')return Promise.resolve({...cloneSettings(settingsState.value),revision:'revision-2'})
      throw Error(cmd)
    })
    mount();await settle();await click('开启免费刷新');await click('取消更改')
    expect(native.invoke.mock.calls.filter(c=>c[0]==='save_task_parameters')).toHaveLength(0)
    await click('开启免费刷新');await click('保存参数')
    expect(native.invoke.mock.calls.filter(c=>c[0]==='save_task_parameters')).toEqual([
      ['save_task_parameters',{revision:'revision-1',key:'dispatch',patch:{auto_refresh:true,stop_on_coin:true,refresh_first:false}}]
    ])
    expect(settingsState.value.revision).toBe('revision-2')
  })
  it('cannot edit dispatch orders when the original revision cannot be read',async()=>{
    taskKey.value='dispatch';native.invoke.mockResolvedValue({revision:'stale',fields:cloneSettings(baseline.params.dispatch)})
    mount();await settle()
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('派遣参数')
    for(const label of ['选择派遣订单','保存参数']){
      expect(Array.from(root.querySelectorAll('button')).find(b=>b.textContent?.trim()===label)?.disabled).toBe(true)
    }
    expect(native.invoke.mock.calls.map(c=>c[0])).toEqual(['dispatch_editor_state'])
  })
  it.each([
    ['另存预设', 'save_task_preset'], ['导入旧版设置', 'import_legacy_settings'],
    ['只导入旧版预设', 'import_legacy_presets'], ['保存', 'save_workspace_settings'],
  ])('a late %s reply cannot replace the settings read by the reopened editor',async(action,command)=>{
    accountStore.value = { revision: null, accounts: [] }
    const original={...cloneSettings(baseline),revision:'opened',taskSource:command==='import_legacy_settings'?'legacy' as const:'local' as const}
    const oldReply={...cloneSettings(original),revision:'old-save',selected:['sign']}
    const newest={...cloneSettings(original),revision:'reopened',workspace:{dense:false,autoReconnect:false},selected:['fund']}
    let saved=original, finish!:(value:typeof oldReply)=>void
    native.invoke.mockImplementation((name:string)=>{
      if(name==='workspace_settings')return Promise.resolve(saved)
      if(name===command)return new Promise(resolve=>{finish=resolve})
      throw new Error(`unexpected command: ${name}`)
    })
    function open(){root=document.createElement('div');document.body.append(root);app=createApp(WorkspaceSettings);app.mount(root)}
    open();await settle()
    if(command==='save_task_preset')await fill('input[placeholder="新预设名称"]','晚间')
    await click(action)
    app!.unmount();root.remove();saved=newest
    open();await settle();expect(settingsState.value.revision).toBe('reopened')
    finish(oldReply);await settle()
    expect(settingsState.value).toEqual(newest)
    expect(root.querySelector<HTMLInputElement>('[aria-label="断线自动重连"]')!.checked).toBe(false)
    expect(native.invoke.mock.calls.map(([name])=>name)).toEqual(['workspace_settings',command,'workspace_settings'])
  })
  it('saving a preset cannot pair stale workspace switches with the new revision',async()=>{
    const original={...cloneSettings(baseline),revision:'opened',workspace:{dense:true,autoReconnect:true}}
    const external={...cloneSettings(original),revision:'changed',workspace:{dense:true,autoReconnect:false}}
    const presetSaved={...cloneSettings(external),revision:'preset-saved'}
    native.invoke.mockImplementation(async command=>command==='workspace_settings'?original:presetSaved)
    root=document.createElement('div');document.body.append(root);app=createApp(WorkspaceSettings);app.mount(root);await settle()
    const dense=root.querySelector<HTMLInputElement>('[aria-label="紧凑列表"]')!
    dense.checked=false;dense.dispatchEvent(new Event('change',{bubbles:true}));await settle()
    applySettings(external);await fill('input[placeholder="新预设名称"]','晚间')
    await click('另存预设')
    expect(native.invoke.mock.calls.find(([name])=>name==='save_task_preset')?.[1]).toEqual({revision:'changed',name:'晚间'})
    await click('保存')
    expect(native.invoke.mock.calls.find(([name])=>name==='save_workspace_settings')?.[1]).toMatchObject({
      revision:'preset-saved',workspace:{dense:false,autoReconnect:false},
    })
  })
  it('festivalclaim saves each original false switch and preview without changing child rows', async () => {
    taskKey.value = 'festivalclaim'
    const children = cloneSettings({ festival: settingsState.value.params.festival, actclaim: settingsState.value.params.actclaim, hangji: settingsState.value.params.hangji })
    mount(); await settle()
    for (const label of ['领盛典活躍挑戰', '领当前活动免费奖励', '领掛機獎勵']) {
      const input = root.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)!
      expect(input.checked).toBe(true); input.checked = false; input.dispatchEvent(new Event('change', { bubbles: true }))
    }
    const preview = root.querySelector<HTMLInputElement>('[aria-label="只查看不操作"]')!
    preview.checked = true; preview.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    expect(settingsState.value.params.festivalclaim.do_festival).toBe(true)
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', { revision: 'revision-1', key: 'festivalclaim', patch: {
      ...baseline.params.festivalclaim, do_festival: false, do_holiday: false, do_hook: false, dry_run: true,
    } }])
    expect({ festival: settingsState.value.params.festival, actclaim: settingsState.value.params.actclaim, hangji: settingsState.value.params.hangji }).toEqual(children)
    expect(native.invoke.mock.calls.some(call => /execute|start|login/.test(call[0]))).toBe(false)
  })
  it('festivalclaim cancel restores saved false and preserves original child task rows', async () => {
    taskKey.value = 'festivalclaim'; settingsState.value.params.festivalclaim = { ...baseline.params.festivalclaim, do_hook: false }
    const children = cloneSettings({ festival: settingsState.value.params.festival, actclaim: settingsState.value.params.actclaim, hangji: settingsState.value.params.hangji })
    mount(); await settle(); const input = root.querySelector<HTMLInputElement>('[aria-label="领掛機獎勵"]')!
    expect(input.checked).toBe(false); input.checked = true; input.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    await click('取消更改'); expect(root.querySelector<HTMLInputElement>('[aria-label="领掛機獎勵"]')!.checked).toBe(false)
    expect({ festival: settingsState.value.params.festival, actclaim: settingsState.value.params.actclaim, hangji: settingsState.value.params.hangji }).toEqual(children); expect(native.invoke).not.toHaveBeenCalled()
  })
  it('festivalclaim late parameter response cannot replace a newly selected source', async () => {
    taskKey.value = 'festivalclaim'; mount(); await settle()
    let resolve!: (value: unknown) => void
    native.invoke.mockImplementationOnce(() => new Promise(done => { resolve = done }))
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    settingsState.value = { ...cloneSettings(settingsState.value), revision: 'source-2' }
    resolve({ ...cloneSettings(baseline), revision: 'late-source-1' }); await settle()
    expect(settingsState.value.revision).toBe('source-2'); expect(root.querySelector('[role="alert"]')?.textContent).toContain('设置已更新')
  })
  it('battlepass saves a zero shared claim limit and false claim without starting execution', async () => {
    taskKey.value = 'battlepass'; mount(); await settle()
    await fill('#param-battlepass-max_claim', '0')
    const claim = root.querySelector<HTMLInputElement>('[aria-label="一键领取"]')!
    expect(claim).not.toBeNull()
    claim.checked = false
    claim.dispatchEvent(new Event('change', { bubbles: true }))
    await settle()
    expect(settingsState.value.params.battlepass.max_claim).toBe(50)
    expect(settingsState.value.params.battlepass.claim).toBe(true)
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
    await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', {
      revision: 'revision-1', key: 'battlepass',
      patch: { ...baseline.params.battlepass, max_claim: 0, claim: false },
    }])
    expect(native.invoke.mock.calls.some(call => /execute|start|login/.test(call[0]))).toBe(false)
  })
  it.each(['dramabox', 'online', 'ts'])('%s exposes and saves its supported read-only switch explicitly', async key => {
    taskKey.value = key; mount(); await settle()
    const preview = root.querySelector<HTMLInputElement>('[aria-label="仅查询"]')!
    expect(preview).not.toBeNull()
    preview.checked = true; preview.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    expect(settingsState.value.params[key].dry_run).toBe(false)
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', {
      revision:'revision-1', key, patch:{dry_run:true},
    }])
  })
  it('hallows keeps submit, shared budget and preview as independent saved controls', async () => {
    taskKey.value = 'hallows'; mount(); await settle()
    const submit = root.querySelector<HTMLInputElement>('[aria-label="提交已完成任务"]')!
    const preview = root.querySelector<HTMLInputElement>('[aria-label="只查看不操作"]')!
    expect(submit.checked).toBe(true); expect(preview.checked).toBe(false)
    submit.checked = false; submit.dispatchEvent(new Event('change', { bubbles: true }))
    await fill('#param-hallows-max_claim', '0')
    expect(settingsState.value.params.hallows).toEqual(baseline.params.hallows)
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', {
      revision:'revision-1', key:'hallows', patch:{submit:false,max_claim:0,dry_run:false},
    }])
    expect(native.invoke.mock.calls.some(call => /execute|start|login/.test(call[0]))).toBe(false)
  })
  it('homepet keeps event claiming and the saved event limit independent of preview', async () => {
    taskKey.value = 'homepet'; mount(); await settle()
    const claim = root.querySelector<HTMLInputElement>('[aria-label="领事件奖励"]')!
    const preview = root.querySelector<HTMLInputElement>('[aria-label="只查看不操作"]')!
    expect(claim.checked).toBe(true); expect(preview.checked).toBe(false)
    claim.checked = false; claim.dispatchEvent(new Event('change', { bubbles: true }))
    await fill('#param-homepet-max_events', '0')
    expect(settingsState.value.params.homepet).toEqual(baseline.params.homepet)
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', {
      revision: 'revision-1', key: 'homepet', patch: { claim: false, max_events: 0, dry_run: false },
    }])
    expect(native.invoke.mock.calls.some(call => /execute|start|login/.test(call[0]))).toBe(false)
  })
  it('festival preserves its native default sixty and full two-hundred limit', async () => {
    taskKey.value = 'festival'; mount(); await settle()
    expect(root.querySelector<HTMLInputElement>('#param-festival-max_claim')!.value).toBe('60')
    await fill('#param-festival-max_claim', '200')
    expect(settingsState.value.params.festival.max_claim).toBe(60)
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', {
      revision: 'revision-1', key: 'festival', patch: { max_claim: 200, dry_run: false },
    }])
    expect(native.invoke.mock.calls.some(call => /execute|start|login/.test(call[0]))).toBe(false)
  })
  it('new-order submission and reward switches remain independent saved options', async () => {
    taskKey.value = 'orderact'; mount(); await settle()
    const claim = root.querySelector<HTMLInputElement>('[aria-label="领取奖励"]')!
    const submit = root.querySelector<HTMLInputElement>('[aria-label="提交已完成任务"]')!
    expect(claim.checked).toBe(true); expect(submit.checked).toBe(true)
    submit.checked = false; submit.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    await fill('#param-orderact-max_claim', '1')
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', {
      revision: 'revision-1', key: 'orderact', patch: { claim: true, submit_tasks: false, max_claim: 1, dry_run: false },
    }])
    expect(native.invoke.mock.calls.some(call => /execute|start|login/.test(call[0]))).toBe(false)
  })
  it('gift codes preserve pasted lines and the preview default without redeeming on save', async () => {
    taskKey.value = 'giftcode'; mount(); await settle()
    const preview = root.querySelector<HTMLInputElement>('[aria-label="只查看不操作"]')!
    expect(preview.checked).toBe(true)
    const pasted = 'FIXTURE_FIRST\nFIXTURE_SECOND'
    await fill('#param-giftcode-codes', pasted)
    expect(settingsState.value.params.giftcode).toEqual(baseline.params.giftcode)
    expect(native.invoke.mock.calls).toHaveLength(0)
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', {
      revision: 'revision-1', key: 'giftcode', patch: { codes: pasted, codes_file: '', dry_run: true, read_directory_codes: true },
    }])
    expect(native.invoke.mock.calls).toHaveLength(1)
  })
  it('gift code file selection replaces a stale path only in the draft until explicit save', async () => {
    const original = { codes: 'FIXTURE_SAVED', codes_file: 'external-giftcodes.txt', dry_run: true }
    settingsState.value.params.giftcode = original
    const fallback = native.invoke.getMockImplementation()!
    let finish!: (value: string | null) => void
    native.invoke.mockImplementation((command, input) => command === 'pick_gift_codes'
      ? new Promise(resolve => { finish = resolve }) : fallback(command, input))
    taskKey.value = 'giftcode'; mount(); await settle()
    const merged = 'FIXTURE_FILE\nFIXTURE_EXISTING'
    await fill('#param-giftcode-codes', 'FIXTURE_EXISTING')
    button('用 TXT 替换原码表引用').click(); button('用 TXT 替换原码表引用').click(); await settle()
    expect(native.invoke.mock.calls).toEqual([['pick_gift_codes', { revision: 'revision-1', codes: 'FIXTURE_EXISTING' }]])
    expect(button('保存参数').disabled).toBe(true)
    finish(merged); await settle()
    expect(root.querySelector<HTMLTextAreaElement>('#param-giftcode-codes')?.value).toBe(merged)
    expect(root.querySelector<HTMLInputElement>('#param-giftcode-codes_file')?.value).toBe('')
    expect(button('导入 TXT 码表')).toBeTruthy()
    expect(settingsState.value.params.giftcode).toEqual(original)
    expect(native.invoke.mock.calls).toHaveLength(1)
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[1]).toEqual(['save_task_parameters', {
      revision: 'revision-1', key: 'giftcode', patch: { codes: merged, codes_file: '', dry_run: true },
    }])
    expect(native.invoke.mock.calls).toHaveLength(2)
  })
  it('gift code file cancellation, rejection and a late result never replace the editor draft', async () => {
    const original = { codes: 'FIXTURE_SAVED', codes_file: 'external-giftcodes.txt', dry_run: true }
    settingsState.value.params.giftcode = original
    native.invoke.mockResolvedValueOnce(null).mockRejectedValueOnce('礼包码文件格式错误')
    let finish!: (value: string) => void
    native.invoke.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
    taskKey.value = 'giftcode'; mount(); await settle()
    const assertDraft = (code: string, path: string) => {
      expect(root.querySelector<HTMLTextAreaElement>('#param-giftcode-codes')?.value).toBe(code)
      expect(root.querySelector<HTMLInputElement>('#param-giftcode-codes_file')?.value).toBe(path)
    }
    await fill('#param-giftcode-codes', 'FIXTURE_DRAFT')
    await click('用 TXT 替换原码表引用'); assertDraft('FIXTURE_DRAFT', original.codes_file)
    await click('用 TXT 替换原码表引用'); assertDraft('FIXTURE_DRAFT', original.codes_file)
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('礼包码文件格式错误')
    await click('用 TXT 替换原码表引用')
    const reset = { ...original, codes: 'FIXTURE_NEW_REVISION' }
    settingsState.value = { ...settingsState.value, revision: 'revision-2', params: { ...settingsState.value.params, giftcode: reset } }
    await settle()
    finish('FIXTURE_LATE'); await settle()
    assertDraft(reset.codes, reset.codes_file)
    expect(native.invoke.mock.calls.map(([command]) => command)).toEqual(Array(3).fill('pick_gift_codes'))
  })
  it('daily activity exposes the original optional chest claim and saves it only explicitly', async () => {
    taskKey.value = 'actdaily'; mount(); await settle()
    const claim = root.querySelector<HTMLInputElement>('[aria-label="领取已达标宝箱"]')!
    expect(claim.checked).toBe(true)
    claim.checked = false; claim.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    expect(settingsState.value.params.actdaily.claim_chest).toBe(true)
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', {
      revision:'revision-1', key:'actdaily', patch:{dry_run:false,claim_chest:false},
    }])
    expect(native.invoke.mock.calls.some(call => /execute|start|login/.test(call[0]))).toBe(false)
  })
  it.each(['7goal', '7goallev', 'eliteclaim'])('%s preserves its per-round limit without starting a claim', async key => {
    taskKey.value = key; mount(); await settle()
    await fill(`#param-${key}-max_claim`, '0')
    expect(settingsState.value.params[key].max_claim).toBe(baseline.params[key].max_claim)
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', {
      revision:'revision-1', key, patch:{...baseline.params[key], max_claim:0},
    }])
    expect(native.invoke.mock.calls.some(call => /execute|start|login/.test(call[0]))).toBe(false)
  })
  it('replay collection remains opt-in independently of the like limit', async () => {
    taskKey.value = 'vediolike'; mount(); await settle()
    const collect = root.querySelector<HTMLInputElement>('[aria-label="收藏第一条"]')!
    expect(collect.checked).toBe(false)
    await fill('#param-vediolike-max_like', '1')
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', {
      revision:'revision-1', key:'vediolike', patch:{like:true,collect:false,max_like:1,dry_run:false},
    }])
  })
  it('pvp preserves saved one-fight flags without starting a query', async () => {
    taskKey.value = 'pvp'
    settingsState.value.params.pvp = { fight: true, dry_run: false }
    mount(); await settle()
    const fight = root.querySelector<HTMLInputElement>('[aria-label="每类最多挑战一场"]')!
    expect(fight).not.toBeNull(); expect(fight.checked).toBe(true)
    fight.checked = false; fight.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    expect(settingsState.value.params.pvp).toEqual({ fight: true, dry_run: false })
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', {
      revision: 'revision-1', key: 'pvp', patch: { fight: false, dry_run: false },
    }])
    expect(native.invoke.mock.calls.some(call => /execute|start|login/.test(call[0]))).toBe(false)
  })
  it('parameter edits and defaults remain drafts until an explicit save', async () => {
    mount(); await settle()
    await fill('#param-lucky-max_claim', '23')
    expect(settingsState.value.params.lucky.max_claim).toBe(baseline.params.lucky.max_claim)
    await click('取消更改')
    expect(root.querySelector<HTMLInputElement>('#param-lucky-max_claim')!.value).toBe(String(baseline.params.lucky.max_claim))
    await click('恢复默认'); expect(native.invoke).not.toHaveBeenCalled()
    await fill('#param-lucky-max_claim', '17')
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[0]).toEqual(['save_task_parameters', { revision: 'revision-1', key: 'lucky', patch: { ...baseline.params.lucky, max_claim: 17 } }])
  })
  it('a late parameter save cannot replace another task draft or its revision', async () => {
    let resolve!: (value: unknown) => void
    native.invoke.mockImplementationOnce(() => new Promise(done => { resolve = done }))
    mount(); await settle()
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    taskKey.value = 'fund'; await settle()
    resolve({ ...cloneSettings(settingsState.value), revision: 'late-revision' }); await settle()
    await fill('#param-fund-max_claim', '8')
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls[1][1].revision).toBe('revision-1')
    expect(native.invoke.mock.calls[1][1].key).toBe('fund')
  })
  it.each([false, true])('a late parameter response keeps newer global settings and gift preview revision (unmounted=%s)', async unmount => {
    let finish!: (value: unknown) => void
    const showEditor = ref(true)
    const oldSaved = { ...cloneSettings(settingsState.value), revision: 'old-saved-revision' }
    native.invoke.mockImplementation(command => command === 'save_task_parameters'
      ? new Promise(resolve => { finish = resolve })
      : Promise.resolve({ detail: '', evidence: [{ codes: ['FIXTURE_NEW'] }] }))
    root = document.createElement('div'); document.body.append(root)
    app = createApp(defineComponent({ setup: () => () => h('div', [
      showEditor.value ? h(TaskParameters, { taskKey: 'lucky' }) : null,
      h(GiftCodePreview),
    ]) }))
    app.mount(root); await settle()
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    if (unmount) { showEditor.value = false; await settle() }
    const latest = { ...cloneSettings(settingsState.value), revision: 'newer-saved-revision' }
    latest.params.giftcode.codes = 'FIXTURE_NEW'
    applySettings(latest); await settle()
    finish(oldSaved); await settle()
    expect(settingsState.value.revision).toBe('newer-saved-revision')
    expect(settingsState.value.params.giftcode.codes).toBe('FIXTURE_NEW')
    root.querySelector<HTMLButtonElement>('.gift-code-preview button')!.click(); await settle()
    expect(native.invoke.mock.calls.at(-1)).toEqual(['preview_gift_codes', { revision: 'newer-saved-revision' }])
  })
  it('caretaker saves the loaded scope token and allows a name-only target', async () => {
    native.invoke.mockImplementation(command => Promise.resolve(command === 'care_profile'
      ? { revision: 'profile-revision', profileKey: 'role-token-a', value: cloneSettings(baseline.care) }
      : { ...cloneSettings(settingsState.value), revision: 'revision-2' }))
    mount(true); await settle(); await scope('account-a')
    await fill('[aria-label="专杀目标名字"]', '叶落翩然')
    await click('保存方案')
    const args = native.invoke.mock.calls.find(call => call[0] === 'save_care_profile')![1]
    expect(args.revision).toBe('profile-revision'); expect(args.profileKey).toBe('role-token-a'); expect(args.accountId).toBe('account-a')
    expect(args.value.gem.target_name).toBe('叶落翩然'); expect(args.value.gem.target_rid).toBe(0)
    expect(native.invoke.mock.calls.some(call => /start|login|execute/.test(call[0]))).toBe(false)
  })
  it('failed scope loading cannot save the previous account draft or clear its profile', async () => {
    mount(true); await settle()
    native.invoke.mockRejectedValueOnce('方案读取失败')
    await scope('account-a')
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('读取失败')
    expect(button('保存方案').disabled).toBe(true); expect(button('使用全局').disabled).toBe(true)
    await click('保存方案'); await click('使用全局')
    expect(native.invoke.mock.calls.map(call => call[0])).toEqual(['care_profile', 'care_profile'])
  })
  it('cancel reloads the profile and does not persist edits', async () => {
    mount(true); await settle(); await fill('[aria-label="专杀目标名字"]', 'discard-this')
    await click('取消更改')
    expect(root.querySelector<HTMLInputElement>('[aria-label="专杀目标名字"]')!.value).toBe('')
    expect(native.invoke.mock.calls.map(call => call[0])).toEqual(['care_profile', 'care_profile'])
  })
  it('profile save conflicts leave the draft editable and the shared state untouched', async () => {
    mount(true); await settle(); await fill('[aria-label="专杀目标名字"]', 'unsaved')
    native.invoke.mockRejectedValueOnce('账号绑定角色已变化')
    await click('保存方案')
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('已变化')
    expect(root.querySelector<HTMLInputElement>('[aria-label="专杀目标名字"]')!.value).toBe('unsaved')
    expect(settingsState.value.revision).toBe('revision-1'); expect(settingsState.value.care).toEqual(baseline.care)
  })
  it('restoring the global profile remains explicit and uses the loaded account scope', async () => {
    native.invoke.mockImplementation(command => Promise.resolve(command === 'care_profile'
      ? { revision: 'profile-revision', profileKey: 'role-token-a', value: cloneSettings(baseline.care) }
      : { ...cloneSettings(settingsState.value), revision: 'revision-2' }))
    mount(true); await settle(); await scope('account-a'); await click('使用全局')
    expect(native.invoke.mock.calls.find(call => call[0] === 'clear_care_profile')).toEqual(['clear_care_profile', { revision: 'profile-revision', accountId: 'account-a', profileKey: 'role-token-a' }])
    expect(root.querySelector('[role="alert"]')).toBeNull()
  })
  it.each([
    ['保存方案', 'save_care_profile'],
    ['使用全局', 'clear_care_profile'],
  ])('a delayed %s response cannot replace more recent settings', async (action, command) => {
    let finish!: (value: unknown) => void
    native.invoke.mockImplementation(name => name === command
      ? new Promise(resolve => { finish = resolve })
      : Promise.resolve({ revision: 'profile-revision', profileKey: 'role-token-a', value: cloneSettings(baseline.care) }))
    mount(true); await settle(); await scope('account-a')
    await fill('[aria-label="专杀目标名字"]', 'local-draft')
    await click(action)
    const newer = { ...cloneSettings(settingsState.value), revision: 'newer-saved-revision' }
    newer.params.giftcode.codes = 'FIXTURE_NEW'
    applySettings(newer)
    finish({ ...cloneSettings(baseline), revision: 'late-care-response' })
    await settle()
    expect(settingsState.value.revision).toBe('newer-saved-revision')
    expect(settingsState.value.params.giftcode.codes).toBe('FIXTURE_NEW')
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('已保留当前版本')
    expect(root.querySelector<HTMLInputElement>('[aria-label="专杀目标名字"]')!.value).toBe('local-draft')
  })
})
