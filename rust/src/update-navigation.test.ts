import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, type App } from 'vue'
import AppRoot from './App.vue'
import { applySettings, cloneSettings, settingsState } from './settings'
import type { UpdateSnapshot } from './update-runtime'
import type { AccountBatchSnapshot, LoginSnapshot, ManualDailyStep, SavedAccount, TaskBatch } from './types'
import { batchBusy, gemOccupationRunId } from './batch'

const native = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: native.invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen: native.listen }))
// Static bitmap loading is outside this mounted App/IPC navigation scenario.
vi.mock('/app-icon.png', () => ({ default: '/app-icon.png' }))
vi.mock('./components/WorkspaceSettings.vue', () => ({ default: defineComponent({
  props: { canRunPreset: Function }, emits: ['runPreset'],
  setup: (props, { emit }) => () => h('section', ['原工作区设置',
    h('button', { disabled: !props.canRunPreset?.('fixture-preset'), onClick: () => emit('runPreset', 'fixture-preset') }, '套用并跑全流程')]),
}) }))
vi.mock('./components/StarGodEquipment.vue', () => ({ default: defineComponent({
  props: ['connected', 'disabled'],
  setup: props => () => h('button', { disabled: !props.connected || props.disabled }, '星神穿戴'),
}) }))
vi.mock('./components/AccountBatch.vue', () => ({ default: defineComponent({ setup: () => () => null }) }))
vi.mock('naive-ui', () => {
  const wrap = defineComponent({ setup: (_, { slots, attrs }) => () => h('div', attrs, [slots.trigger?.(), slots.default?.(), slots.footer?.()]) })
  const input = defineComponent({ props: ['value', 'disabled', 'inputProps'], emits: ['update:value'], setup: (props, { emit, attrs }) => () => h('input', { ...attrs, ...props.inputProps, value: props.value ?? '', disabled: props.disabled, onInput: (event: Event) => emit('update:value', (event.target as HTMLInputElement).value) }) })
  const numberInput = defineComponent({ props: ['value', 'disabled', 'inputProps'], emits: ['update:value'], setup: (props, { emit, attrs }) => () => h('input', { ...attrs, ...props.inputProps, value: props.value ?? '', disabled: props.disabled, onInput: (event: Event) => { const raw = (event.target as HTMLInputElement).value; emit('update:value', raw ? Number(raw) : null) } }) })
  const select = defineComponent({ props: ['value', 'options', 'disabled'], emits: ['update:value'], setup: (props, { emit, attrs }) => () => h('select', { ...attrs, value: props.value, disabled: props.disabled, onChange: (event: Event) => emit('update:value', (event.target as HTMLSelectElement).value) }, (props.options || []).map((option: { value: string; label: string }) => h('option', { value: option.value }, option.label))) })
  const empty = defineComponent({ setup: () => () => null })
  const table = defineComponent({
    props: ['data', 'rowKey', 'columns', 'expandedRowKeys'], emits: ['update:expanded-row-keys', 'update:checked-row-keys'],
    setup: (props, { slots, emit }) => () => {
      if (!props.data?.length) return h('div', slots.empty?.())
      const entries = props.rowKey ? props.data.map(props.rowKey) : []
      if (props.columns?.some((column: { type?: string; multiple?: boolean }) => column.type === 'selection' && column.multiple === false)) {
        return h('div', props.data.map((row: { name: string }, index: number) =>
          h('button', { onClick: () => emit('update:checked-row-keys', [entries[index]]) }, row.name)))
      }
      const expand = props.columns?.find((column: { type?: string }) => column.type === 'expand')
      return h('div', { 'data-row-keys': props.rowKey ? entries.join(',') : undefined }, expand && props.rowKey
        ? props.data.map((row: unknown, index: number) => h('div', { key: entries[index] }, [
          h('button', { 'aria-label': `展开 ${entries[index]}`, onClick: () => emit('update:expanded-row-keys', [entries[index]]) }),
          props.expandedRowKeys?.includes(entries[index]) ? expand.renderExpand(row) : null,
        ])) : [])
    },
  })
  const drawer = defineComponent({ props: ['show'], setup: (props, { slots }) => () => props.show ? h('div', [slots.default?.(), slots.footer?.()]) : null })
  const modal = defineComponent({ props: ['show', 'positiveText'], emits: ['positive-click'], setup: (props, { emit, slots }) => () => props.show ? h('div', [slots.default?.(), slots.footer?.(), props.positiveText ? h('button', { onClick: () => emit('positive-click') }, props.positiveText) : null]) : null })
  return { NConfigProvider: wrap, NMessageProvider: wrap, NDialogProvider: wrap, NTag: wrap, NTooltip: wrap, NDrawerContent: wrap, NEmpty: wrap,
    NDataTable: table, NDatePicker: input, NDrawer: drawer, NModal: modal, NSelect: select, NInput: input, NInputNumber: numberInput,
    NRadioGroup: wrap, NRadioButton: wrap, NPagination: empty,
    NAlert: wrap, NCard: wrap, NCheckboxGroup: wrap, NForm: wrap, NFormItem: wrap, NSpace: wrap,
    NButton: defineComponent({ props: ['disabled', 'loading', 'attrType'], setup: (props, { slots, attrs }) => () => h('button', { ...attrs, type: props.attrType || 'button', disabled: props.disabled || props.loading }, slots.default?.()) }),
    NSwitch: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (props, { emit, attrs }) => () => h('input', { ...attrs, type: 'checkbox', checked: props.value, disabled: props.disabled, onChange: (event: Event) => emit('update:value', (event.target as HTMLInputElement).checked) }) }),
    NCheckbox: defineComponent({ props: ['checked', 'disabled'], emits: ['update:checked'], setup: (props, { emit, slots, attrs }) => () => h('label', [
      h('input', { ...attrs, type: 'checkbox', checked: props.checked, disabled: props.disabled, onChange: (event: Event) => emit('update:checked', (event.target as HTMLInputElement).checked) }), slots.default?.(),
    ]) }), darkTheme: {},
  }
})
const baseline = cloneSettings(settingsState.value)
const policyRelease = { version: '0.3.0', build: 'normal-update-fixture', sequence: 2, size: 100, sha256: 'a'.repeat(64), notes: '签名发行说明', architecture: 'x86_64' as const,
  required: true, rollback: false, minimumSequence: 2, allowRollback: false, policyRevision: 10 }
const initial = (): UpdateSnapshot => ({ observation: 0, generation: 1, phase: 'available', busy: false, cancelRequested: false, installedSequence: 1,
  release: { ...policyRelease }, downloaded: 0, total: 100, error: null, nextCheckAt: null })
const login = { generation: 1, phase: 'idle', roles: [], discoveryComplete: false, failedServers: [], selected: null, assets: null, connected: false, autoReconnect: false }
let app: App | undefined, root: HTMLDivElement, update: UpdateSnapshot, observation: number, downloadFinish: ((snapshot: UpdateSnapshot) => void) | undefined
async function settle() { for (let index = 0; index < 12; index++) { await Promise.resolve(); await nextTick() } }
function button(text: string) { return [...root.querySelectorAll<HTMLButtonElement>('button')].find(node => node.textContent?.trim() === text)! }
function value(selector: string, text: string) { const node = root.querySelector<HTMLInputElement>(selector)!; node.value = text; node.dispatchEvent(new Event('input', { bubbles: true })) }
const view = () => ({ ...update, observation: ++observation })
const dailyStep = (payload: ManualDailyStep & { progressId?: string; taskIndex?: number }) => {
  const listener = native.listen.mock.calls.find(([topic]) => topic === 'manual-daily-step')?.[1]
  expect(listener).toBeTypeOf('function')
  listener({ payload })
}
const progressArgument = { progressId: expect.stringMatching(/^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/) }
const foregroundProgress = () => root.querySelector('[data-foreground-progress]')?.textContent
beforeEach(() => {
  vi.useFakeTimers(); localStorage.clear(); observation = 0; update = initial(); downloadFinish = undefined
  applySettings(cloneSettings(baseline)); gemOccupationRunId.value = null; native.invoke.mockReset()
  native.listen.mockReset().mockImplementation(async () => () => {})
  native.invoke.mockImplementation(async (command: string) => {
    if (command === 'core_status') return { version: '0.2.0', transport: 'native', sendProtocols: 1, receiveProtocols: 1, tasks: 86, executableTasks: 45, executableTaskKeys: ['resources'], codecVerified: true }
    if (command === 'workspace_settings') return cloneSettings(baseline)
    if (command === 'migration_snapshot') return { busy: false, paused: false, restartRequired: false }
    if (command === 'saved_accounts') return { revision: null, accounts: [] }
    if (command === 'append_session_log') return
    if (command === 'account_batch_snapshot') return { runId: null, mode: null, active: false, stopping: false, holdsSessions: false, concurrency: 12, keys: [], rows: [] }
    if (command === 'login_snapshot') return { ...login }
    if (command === 'query_login_roles') throw '当前版本必须更新，未启动游戏连接'
    if (command === 'update_snapshot') return view()
    if (command === 'update_check_now') { update = { ...initial(), generation: update.generation + 1 }; return view() }
    if (command === 'update_download') {
      update = { ...update, generation: update.generation + 1, phase: 'downloading', busy: true, downloaded: 25 }
      return new Promise<UpdateSnapshot>(resolve => { downloadFinish = resolve })
    }
    if (command === 'update_cancel') {
      update = { ...update, phase: 'cancelled', busy: false, cancelRequested: true }; const cancelled = view(); downloadFinish?.(cancelled); downloadFinish = undefined; return view()
    }
    if (command === 'update_install_after_exit') { update = { ...update, generation: update.generation + 1, phase: 'shuttingDown' }; return }
    throw new Error(`Unexpected normal-app IPC: ${command}`)
  })
})
afterEach(() => { app?.unmount(); app = undefined; root?.remove(); vi.clearAllTimers(); vi.useRealTimers(); batchBusy.value = false; applySettings(cloneSettings(baseline)) })
async function mountApp() { root = document.createElement('div'); document.body.append(root); app = createApp(AppRoot); app.mount(root); await settle() }

it('shows the saved selection and native capability as separate overview instrument readings', async () => {
  const normal = native.invoke.getMockImplementation()!
  let healthy = true
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'workspace_settings') return { ...cloneSettings(baseline), selected: ['sign'] }
    if (command === 'core_status') return { ...await normal(command, args), codecVerified: healthy }
    return normal(command, args)
  })
  await mountApp()
  const overview = root.querySelector('[aria-label="工作区状态"]')!
  const length = (selector: string) => Number(overview.querySelector(selector)?.getAttribute('stroke-dasharray')?.split(' ')[0])
  expect(overview.querySelector('[data-overview-selected]')?.textContent).toMatch(/^1\s*\//)
  expect(overview.textContent).toContain('内核支持 45 项')
  expect(length('[data-selection-arc]')).toBeGreaterThan(0)
  expect(length('[data-core-arc]')).toBeGreaterThan(length('[data-selection-arc]'))
  expect(overview.querySelector('.signal-good')?.textContent).toBe('通过')

  healthy = false
  overview.querySelector<HTMLButtonElement>('button[aria-label="运行内核检查"]')!.click()
  await settle()
  expect(overview.querySelector('.signal-error')?.textContent).toBe('失败')
  expect(native.invoke.mock.calls.filter(([name]) => name === 'core_status')).toHaveLength(2)
  expect(native.invoke.mock.calls.some(([name]) => name === 'execute_tasks' || name.startsWith('save_'))).toBe(false)
})

describe('hidden Star God entry', () => {
  const overview = () => root.querySelector<HTMLButtonElement>('nav button[title="概览"]')!
  const notice = () => root.querySelector('footer [role="status"]')
  async function clickOverview(times: number) {
    for (let i = 0; i < times; i++) { overview().click(); await settle() }
  }

  it.each(['Windows', 'Android'])('keeps the first nine %s clicks silent and only reveals the entry for the current window', async platform => {
    const userAgent = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(platform)
    try {
      await mountApp()
      expect(button('星神穿戴')).toBeUndefined()
      const calls = native.invoke.mock.calls.length
      for (let i = 0; i < 9; i++) {
        await clickOverview(1)
        expect(button('星神穿戴')).toBeUndefined()
        expect(notice()).toBeNull()
      }
      await clickOverview(1)
      expect(button('星神穿戴').disabled).toBe(true)
      expect(notice()?.textContent).toBe('高级模式已开启')
      expect(native.invoke.mock.calls.slice(calls)).toHaveLength(0)
      await vi.advanceTimersByTimeAsync(5000)
      expect(notice()).toBeNull()
      expect(button('星神穿戴')).toBeDefined()
      app!.unmount(); app = undefined; root.remove()
      await mountApp()
      expect(button('星神穿戴')).toBeUndefined()
    } finally { userAgent.mockRestore() }
  })

  it.each(['delay', 'navigation'])('resets the consecutive clicks after %s', async interruption => {
    const clock = vi.spyOn(performance, 'now').mockReturnValue(1000)
    try {
      await mountApp()
      await clickOverview(9)
      if (interruption === 'delay') clock.mockReturnValue(3000)
      else { root.querySelector<HTMLButtonElement>('nav button[title="账号管理"]')!.click(); await settle() }
      await clickOverview(9)
      expect(button('星神穿戴')).toBeUndefined()
      expect(notice()).toBeNull()
      await clickOverview(1)
      expect(button('星神穿戴')).toBeDefined()
    } finally { clock.mockRestore() }
  })
})

describe('activity discovery', () => {
  async function openActivities(enabled: boolean) {
    const normal = native.invoke.getMockImplementation()!
    let saved = { ...cloneSettings(baseline), revision: 'discovery-fixture', activityDiscoveryEnabled: enabled }
    let role = { rid: 7, serverId: 'ns_300', name: 'Fixture', level: 70 }
    const event = { bid: 9, campId: 0, panelType: 1, cliType: 0, title: '发现测试', subtitle: '', rule: '', timeLabel: '', endsAt: 10008, remainingSeconds: 8, claimable: 0 }
    let epoch = 1
    native.invoke.mockImplementation(async (command, args) => {
      if (command === 'workspace_settings') return cloneSettings(saved)
      if (command === 'migration_snapshot') return { busy: false, paused: false, restartRequired: false }
      if (command === 'login_snapshot') return { ...login, generation: 5, connected: true, selected: role, activityEpoch: epoch }
      if (command === 'query_activity_snapshot') {
        const delta = { first: true, capturedAt: 10000, added: ['9'], removed: [], changed: [] }
        return { role, generation: 5, epoch, serverTime: 10000, observedAt: '2026-11-20T10:00:00Z', activities: [event],
          discovery: { ...delta, delay: 10, history: [delta] } }
      }
      if (command === 'save_activity_discovery_enabled') {
        saved = { ...saved, revision: 'discovery-saved', activityDiscoveryEnabled: args.enabled }
        return cloneSettings(saved)
      }
      return normal(command, args)
    })
    await mountApp()
    root.querySelector<HTMLButtonElement>('nav button[title="活动"]')!.click()
    await settle()
    return { push: () => { epoch++ }, switchRole: () => { role = { ...role, rid: 8, name: 'Other' } } }
  }
  const catalogs = () => native.invoke.mock.calls.filter(([name]) => name === 'query_activity_snapshot')
  const toggle = () => [...root.querySelectorAll('label')].find(label => label.textContent?.includes('自动发现活动'))!.querySelector('input')!

  it('honors a saved off switch and leaves manual refresh available', async () => {
    await openActivities(false)
    await vi.advanceTimersByTimeAsync(6000); await settle()
    expect(toggle().checked).toBe(false)
    expect(catalogs()).toHaveLength(0)
    root.querySelector<HTMLButtonElement>('button[aria-label="刷新活动"]')!.click(); await settle()
    expect(catalogs()).toHaveLength(1)
    expect(catalogs()[0]![1].force).toBe(true)
    toggle().click(); await settle()
    expect(native.invoke.mock.calls.find(([name]) => name === 'save_activity_discovery_enabled')?.[1]).toEqual({ revision: 'discovery-fixture', enabled: true })
    expect(toggle().checked).toBe(true)
  })

  it('polls at the server expiry boundary and immediately on a catalog push', async () => {
    const start = Date.now()
    const clock = vi.spyOn(performance, 'now').mockImplementation(() => Date.now() - start)
    try {
      const source = await openActivities(true)
      await vi.advanceTimersByTimeAsync(1500); await settle()
      expect(catalogs()).toHaveLength(1)
      expect(catalogs()[0]![1].force).toBe(false)
      await vi.advanceTimersByTimeAsync(9000); await settle()
      expect(catalogs()).toHaveLength(1)
      await vi.advanceTimersByTimeAsync(1500); await settle()
      expect(catalogs()).toHaveLength(2)
      expect(catalogs()[1]![1].force).toBe(true)
      source.push()
      await vi.advanceTimersByTimeAsync(1500); await settle()
      expect(catalogs()).toHaveLength(3)
      expect(native.invoke.mock.calls.some(([name]) => name === 'execute_tasks')).toBe(false)
    } finally { clock.mockRestore() }
  })

  it('hides the earlier role history after switching roles with discovery disabled', async () => {
    const source = await openActivities(false)
    await vi.advanceTimersByTimeAsync(1500); await settle()
    const refresh = () => root.querySelector<HTMLButtonElement>('button[aria-label="刷新活动"]')!
    const history = () => root.querySelector<HTMLButtonElement>('button[aria-label="活动变更记录"]')
    refresh().click(); await settle()
    history()!.click(); await settle()
    expect(root.textContent).toContain('新增：9')
    source.switchRole()
    await vi.advanceTimersByTimeAsync(1500); await settle()
    expect(history()).toBeNull()
    expect(root.textContent).not.toContain('新增：9')
    expect(catalogs()).toHaveLength(1)
  })
})

function shortcut(key: string, init: KeyboardEventInit = {}, target: EventTarget = document.body) {
  const event = new KeyboardEvent('keydown', { key, ctrlKey: true, bubbles: true, cancelable: true, ...init })
  target.dispatchEvent(event)
  return event
}

it('keeps ordinary scheduling available while transfer status is unread and blocks a known pause', async () => {
  const normal = native.invoke.getMockImplementation()!
  let migrationState: 'unavailable' | 'paused' | 'ready' = 'unavailable'
  native.invoke.mockImplementation(async (name, ...args) => {
    if (name === 'migration_snapshot') {
      if (migrationState === 'unavailable') throw new Error('migration status unavailable')
      return { busy: false, paused: migrationState === 'paused', restartRequired: false }
    }
    if (name === 'task_catalog') return []
    if (name === 'scheduler_snapshot') return { profiles: { revision: 'plans', rows: [], imported: false }, active: false, paused: false, currentAccountIds: [], runs: [], error: null }
    return normal(name, ...args)
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="定时任务"]')!.click()
  await settle()
  expect(button('新增计划').disabled).toBe(false)
  migrationState = 'paused'
  button('刷新').click()
  await settle()
  expect(button('新增计划').disabled).toBe(true)
  migrationState = 'ready'
  button('刷新').click()
  await settle()
  expect(button('新增计划').disabled).toBe(false)
  expect(native.invoke.mock.calls.filter(([name]) => name === 'migration_snapshot')).toHaveLength(3)
  expect(native.invoke.mock.calls.filter(([name]) => name === 'scheduler_snapshot')).toHaveLength(3)
})

it('lets the native login command handle an unavailable transfer snapshot', async () => {
  const normal = native.invoke.getMockImplementation()!
  native.invoke.mockImplementation(async (name, ...args) => {
    if (name === 'migration_snapshot') throw new Error('migration status unavailable')
    if (name === 'query_login_roles') throw '本机处于迁移暂停或正在传输，请查看跨设备迁移状态'
    return normal(name, ...args)
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="账号管理"]')!.click(); await settle()
  value('input[name="temporary-account"]', 'fixture-account')
  value('input[name="temporary-password"]', 'fixture-password'); await settle()
  expect(button('查询角色').disabled).toBe(false)
  root.querySelector('form.login-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
  await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'query_login_roles')).toHaveLength(1)
  expect(root.textContent).toContain('本机处于迁移暂停或正在传输')
})

it.each(['cancel','review','paused'])('handles the host status event before a settings picker reply (%s)', async (mode) => {
  const normal = native.invoke.getMockImplementation()!
  let finish!: (result: unknown) => void
  native.invoke.mockImplementation(async (name, ...args) => {
    if (name === 'settings_backup_inspect') return new Promise(resolve => { finish = resolve })
    if (name === 'settings_backup_discard') return
    return normal(name, ...args)
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="设置"]')!.click()
  await settle()
  button('检查设置备份').click(); await settle()
  const reads = () => native.invoke.mock.calls.filter(([name]) => name === 'migration_snapshot').length
  const before = reads()
  const notify = native.listen.mock.calls.find(([topic]) => topic === 'migration-transfer-changed')?.[1]
  notify({ payload: { busy: false, paused: mode === 'paused', restartRequired: false, error: null } })
  await settle()
  finish(mode === 'cancel'
    ? { cancelled: true, files: [], token: null }
    : { cancelled: false, files: ['whitelist.json'], token: 'original-ticket' })
  await settle()
  expect(reads()).toBe(before)
  expect(root.textContent?.includes('已取消文件选择。')).toBe(mode === 'cancel')
  expect(!!button('确认恢复所列设置')).toBe(mode === 'review')
  expect(native.invoke.mock.calls.filter(([name]) => name === 'settings_backup_discard'))
    .toEqual(mode === 'paused' ? [['settings_backup_discard', { token: 'original-ticket' }]] : [])
})

describe('legacy desktop navigation shortcuts', () => {
  const currentPage = () => root.querySelector('nav [aria-current="page"]')?.getAttribute('title')

  it('reaches each existing view without running tasks, querying the game or saving settings', async () => {
    const normal = native.invoke.getMockImplementation()!
    native.invoke.mockImplementation(async (name, ...args) => {
      if (name === 'formation_global_plan') return { revision: null, plan: 0 }
      if (name === 'task_catalog') return []
      if (name === 'scheduler_snapshot') return { profiles: { revision: null, rows: [], imported: false }, active: false, paused: false, currentAccountIds: [], runs: [], error: null }
      return normal(name, ...args)
    })
    await mountApp()
    const calls = native.invoke.mock.calls.length
    expect(root.querySelector('nav button[title="游戏内容"]')).toBeNull()
    for (const title of ['玩家公开资料', '布阵', '戰體洗練']) {
      expect(root.querySelector(`nav button[title="${title}"]`)).not.toBeNull()
    }
    for (const key of ['G', '1', '2', '3', '5', '6', '7', '8']) {
      expect(shortcut(key).defaultPrevented).toBe(false)
    }
    await settle()
    expect(currentPage()).toBe('概览')
    expect(native.invoke.mock.calls.slice(calls)).toHaveLength(0)
    expect(shortcut('4').defaultPrevented).toBe(true)
    await settle()
    expect(currentPage()).toBe('布阵')
    expect(shortcut('t').defaultPrevented).toBe(true)
    await settle()
    expect(currentPage()).toBe('定时任务')
    const readOnly = new Set(['formation_global_plan', 'saved_accounts', 'task_catalog', 'scheduler_snapshot'])
    expect(native.invoke.mock.calls.slice(calls).every(([name]) => readOnly.has(name))).toBe(true)
  })

  it('does not intercept typing, composition, repeat, other modifiers, dialogs or an unmounted window', async () => {
    await mountApp()
    const editor = document.createElement('input')
    const dialog = document.createElement('div')
    dialog.setAttribute('aria-modal', 'true')
    root.append(editor)
    expect(shortcut('4', {}, editor).defaultPrevented).toBe(false)
    for (const init of [{ ctrlKey: false }, { altKey: true }, { shiftKey: true }, { metaKey: true }, { isComposing: true }, { repeat: true }]) {
      expect(shortcut('4', init).defaultPrevented).toBe(false)
    }
    root.append(dialog)
    expect(shortcut('4').defaultPrevented).toBe(false)
    await settle()
    expect(currentPage()).toBe('概览')
    app!.unmount()
    app = undefined
    dialog.remove()
    expect(shortcut('4').defaultPrevented).toBe(false)
  })

  it('leaves Android hardware keyboard handling unchanged', async () => {
    const userAgent = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Android')
    try {
      await mountApp()
      expect(shortcut('4').defaultPrevented).toBe(false)
      await settle()
      expect(currentPage()).toBe('概览')
    } finally {
      userAgent.mockRestore()
    }
  })
})

it('saves a checked task-center scope without duplicate runs and preserves compatibility tasks when clearing it', async () => {
  const normal = native.invoke.getMockImplementation()!
  let saved = { ...cloneSettings(baseline), revision: 'initial-choices', selected: ['reset_2day', 'reset_weekly'] }
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'save_workspace_settings') {
      saved = { ...saved, revision: 'saved-choices', selected: args.selected }
      return cloneSettings(saved)
    }
    return normal(command, args)
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
  const header = root.querySelector<HTMLInputElement>('input[aria-label="选择当前任务"]')!
  header.click(); await settle()
  expect(header.checked).toBe(true)
  button('保存选择').click(); await settle()
  expect(saved.selected).toContain('endless2')
  for (const key of ['endless', 'interstellar', 'labyrinth']) expect(saved.selected).not.toContain(key)
  expect(root.querySelectorAll('input[aria-label="选择無盡試煉"]')).toHaveLength(1)
  expect(saved.selected).toContain('reset_2day')
  button('清空普通任务').click(); await settle()
  button('保存选择').click(); await settle()
  expect(saved.selected).toEqual(['reset_2day', 'reset_weekly'])
  expect(native.invoke.mock.calls.some(([name]) => name === 'execute_tasks')).toBe(false)
})

it('keeps task-center selection editable without saving it during migration pause', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'original-selection', selected: ['sign'] }
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'save_workspace_settings') return { ...saved, revision: 'new-selection', selected: args.selected }
    return normal(command, args)
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
  const notify = native.listen.mock.calls.find(([topic]) => topic === 'migration-transfer-changed')?.[1]
  notify({ payload: { busy: false, paused: true, restartRequired: false } }); await settle()
  const mail = root.querySelector<HTMLInputElement>('[data-task-key="mail"] input')!
  mail.click(); await settle()
  expect(mail.checked).toBe(true)
  expect(button('保存选择').disabled).toBe(true)
  button('保存选择').click(); await settle()
  expect(native.invoke.mock.calls.some(([command]) => command === 'save_workspace_settings')).toBe(false)
  notify({ payload: { busy: false, paused: false, restartRequired: false } }); await settle()
  expect(native.invoke.mock.calls.some(([command]) => command === 'save_workspace_settings')).toBe(false)
  button('保存选择').click(); await settle()
  expect(native.invoke.mock.calls.filter(([command]) => command === 'save_workspace_settings')).toEqual([
    ['save_workspace_settings', { revision: saved.revision, workspace: saved.workspace, selected: ['sign', 'mail'] }],
  ])
  expect(settingsState.value.selected).toEqual(['sign', 'mail'])
})

it('keeps newer task selection edits when the earlier save commits', async () => {
  const normal = native.invoke.getMockImplementation()!
  let saved = { ...cloneSettings(baseline), revision: 'previous-selection', selected: ['sign'] }
  let finishSave: (() => void) | undefined
  const checkbox = (key: string) => root.querySelector<HTMLInputElement>(`[data-task-key="${key}"] input`)!
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'save_workspace_settings') {
      const submitted = [...args.selected]
      return new Promise(resolve => { finishSave = () => {
        saved = { ...saved, revision: `saved-${submitted.length}`, selected: submitted }
        resolve(cloneSettings(saved))
      } })
    }
    return normal(command, args)
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
  checkbox('mail').click(); await settle()
  button('保存选择').click(); await settle()
  expect(button('保存选择').disabled).toBe(true)
  checkbox('friendenergy').click(); await settle()
  expect(checkbox('friendenergy').checked).toBe(true)
  finishSave!(); await settle()
  expect(settingsState.value.selected).toEqual(['sign', 'mail'])
  expect(checkbox('friendenergy').checked).toBe(true)
  expect(native.invoke.mock.calls.filter(([name]) => name === 'save_workspace_settings')).toHaveLength(1)
  expect(native.invoke).toHaveBeenCalledWith('append_session_log', { rows: [
    expect.objectContaining({ name: '保存任务选择', state: 'success', detail: '已保存 2 项，未执行任务' }),
  ] })
  button('保存选择').click(); await settle(); finishSave!(); await settle()
  expect(settingsState.value.selected).toEqual(['sign', 'mail', 'friendenergy'])
  expect(native.invoke.mock.calls.some(([name]) => name === 'execute_tasks')).toBe(false)
})

it('still displays a newer settings selection read when the old save replies late', async () => {
  const normal = native.invoke.getMockImplementation()!
  let saved = { ...cloneSettings(baseline), revision: 'previous-selection', selected: ['sign'] }
  let finishSave: (() => void) | undefined
  const checkbox = (key: string) => root.querySelector<HTMLInputElement>(`[data-task-key="${key}"] input`)!
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'save_workspace_settings') {
      const committed = { ...cloneSettings(saved), revision: 'old-answer', selected: [...args.selected] }
      return new Promise(resolve => { finishSave = () => resolve(committed) })
    }
    return normal(command, args)
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
  checkbox('mail').click(); await settle()
  button('保存选择').click(); await settle()
  saved = { ...saved, revision: 'new-selection', selected: ['friendenergy'] }
  const refresh = native.listen.mock.calls.find(([topic]) => topic === 'desktop-lifecycle-changed')?.[1]
  refresh({ payload: null }); await settle()
  finishSave!(); await settle()
  expect(settingsState.value.selected).toEqual(['friendenergy'])
  expect(checkbox('mail').checked).toBe(false)
  expect(checkbox('friendenergy').checked).toBe(true)
})

describe('remembering the executed selection', () => {
  async function openTasks() {
    const normal = native.invoke.getMockImplementation()!
    let saved = { ...cloneSettings(baseline), revision: 'checked-run', selected: ['sign', 'guildrace'] }
    const role = { rid: 7, serverId: 'ns_300', name: 'Fixture', level: 70 }
    let finish: (() => void) | undefined
    let committed: (() => void) | undefined
    native.invoke.mockImplementation(async (command, args) => {
      if (command === 'core_status') return { ...await normal(command), executableTaskKeys: ['sign', 'recruit'] }
      if (command === 'workspace_settings') return cloneSettings(saved)
      if (command === 'login_snapshot') return { ...login, generation: 5, connected: true, selected: role }
      if (command === 'preview_manual_task_spending') return { token: 'checked-paid', items: [{ key: 'recruit', estimatedDiamonds: null }] }
      if (command === 'execute_tasks') {
        const settings = { ...saved, revision: 'checked-saved', selected: [args.keys[0], 'guildrace', ...args.keys.slice(1)] }
        const notify = native.listen.mock.calls.find(([event]) => event === 'task-selection-saved')?.[1]
        saved = settings
        committed = () => notify({ payload: { progressId: args.progressId, previousRevision: args.revision, settings: cloneSettings(settings) } })
        return new Promise<TaskBatch>(resolve => { finish = () => resolve({
          role, generation: 5, resources: null, inventory: null, remaining: [], stopReason: null, historyError: null,
          historyId: 'checked-run-record', results: [{ task: 'recruit', kind: 'pending', done: 0, detail: '待核实', writeResultUnknown: true }],
        }) })
      }
      return normal(command, args)
    })
    await mountApp(); await vi.advanceTimersByTimeAsync(1500)
    root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
    const checkbox = (key: string) => root.querySelector<HTMLInputElement>(`[data-task-key="${key}"] input`)!
    expect(checkbox('guildrace').checked && checkbox('guildrace').disabled).toBe(true)
    checkbox('recruit').click(); await settle()
    button('执行所选').click(); await settle()
    return { checkbox, commit: () => committed!(), finish: () => finish!(), replace: () => {
      saved = { ...saved, revision: 'other-edit', selected: ['mail'] }
      applySettings(cloneSettings(saved))
    } }
  }
  const calls = (command: string) => native.invoke.mock.calls.filter(([name]) => name === command)

  it('runs only visible checks in task-center order and remembers all checks in saved order', async () => {
    const normal = native.invoke.getMockImplementation()!
    const saved = { ...cloneSettings(baseline), revision: 'visible-checks', selected: ['sign', 'resources', 'mail', 'guildrace'] }
    const role = { rid: 7, serverId: 'ns_300', name: 'Fixture', level: 70 }
    native.invoke.mockImplementation(async (command, args) => {
      if (command === 'core_status') return { ...await normal(command), executableTaskKeys: ['resources', 'mail', 'sign'] }
      if (command === 'workspace_settings') return cloneSettings(saved)
      if (command === 'login_snapshot') return { ...login, generation: 5, connected: true, selected: role }
      if (command === 'execute_tasks') {
        const listener = native.listen.mock.calls.find(([name]) => name === 'task-selection-saved')?.[1]
        listener({ payload: { progressId: args.progressId, previousRevision: args.revision,
          settings: { ...saved, revision: 'visible-committed' } } })
        return { role, generation: 5, resources: null, inventory: null, results: [], remaining: [],
          stopReason: null, historyError: null, historyId: null }
      }
      return normal(command, args)
    })
    await mountApp(); await vi.advanceTimersByTimeAsync(1500)
    root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
    value('input[placeholder="搜索任务"]', '日常'); await settle()
    button('执行所选').click(); await settle()
    expect(calls('execute_tasks')).toEqual([['execute_tasks', {
      keys: ['mail', 'sign'], selectionKeys: ['sign', 'resources', 'mail'], rememberSelection: true,
      generation: 5, rid: 7, serverId: 'ns_300', revision: 'visible-checks', ...progressArgument,
    }]])
    expect(settingsState.value.selected).toEqual(saved.selected)
    expect(settingsState.value.revision).toBe('visible-committed')
    value('input[placeholder="搜索任务"]', '旧公会副本'); await settle()
    expect(button('执行所选').disabled).toBe(true)
    expect(calls('save_workspace_settings')).toEqual([])
    expect(calls('execute_tasks')).toHaveLength(1)
  })

  it('keeps the original spending confirmation and remembers only the accepted checks, not a later draft', async () => {
    const task = await openTasks()
    expect(calls('save_workspace_settings')).toHaveLength(0)
    button('确认消费并执行').click(); await settle()
    expect(calls('execute_tasks')).toEqual([['execute_tasks', {
      keys: ['sign', 'recruit'], generation: 5, rid: 7, serverId: 'ns_300', revision: 'checked-run', spendToken: 'checked-paid', rememberSelection: true, ...progressArgument,
    }]])
    expect(calls('save_workspace_settings')).toHaveLength(0)
    task.checkbox('mail').click(); await settle()
    task.commit(); await settle()
    expect(settingsState.value.selected).toEqual(['sign', 'guildrace', 'recruit'])
    expect(task.checkbox('mail').checked).toBe(true)
    task.finish(); await settle()
    expect(calls('save_workspace_settings')).toHaveLength(0)
    expect(calls('execute_tasks')).toHaveLength(1)
  })

  it('does not remember cancelled confirmations or overwrite newer saved settings', async () => {
    const task = await openTasks()
    const modal = button('确认消费并执行').parentElement!
    ;[...modal.querySelectorAll('button')].find(node => node.textContent === '取消')!.click(); await settle()
    expect(calls('execute_tasks')).toHaveLength(0)
    expect(calls('save_workspace_settings')).toHaveLength(0)
    button('执行所选').click(); await settle()
    button('确认消费并执行').click(); await settle()
    task.replace(); task.commit(); task.finish(); await settle()
    expect(calls('save_workspace_settings')).toHaveLength(0)
    expect(settingsState.value.selected).toEqual(['mail'])
  })

  it('invalidates a spending confirmation when the checked filter changes', async () => {
    await openTasks()
    const confirm = button('确认消费并执行')
    expect(confirm).toBeDefined()
    value('input[placeholder="搜索任务"]', 'sign'); await settle()
    expect(button('确认消费并执行')).toBeUndefined()
    confirm.click(); await settle()
    expect(calls('execute_tasks')).toEqual([])
    expect(calls('save_workspace_settings')).toEqual([])
  })
})

it('reads the confirmed batch selection without discarding later edits or accepting a stale revision', async () => {
  const normal = native.invoke.getMockImplementation()!
  const initial = { ...cloneSettings(baseline), revision: 'batch-initial', selected: ['sign', 'guildrace'] }
  native.invoke.mockImplementation(async (command, args) => command === 'workspace_settings' ? cloneSettings(initial) : normal(command, args))
  await mountApp()
  const nav = (title: string) => root.querySelector<HTMLButtonElement>(`nav button[title="${title}"]`)!.click()
  const toggle = (key: string) => root.querySelector<HTMLInputElement>(`[data-task-key="${key}"] input`)!
  nav('任务中心'); await settle()
  toggle('mail').click(); await settle()
  nav('账号管理'); await settle()
  batchBusy.value = true
  nav('任务中心'); await settle()
  toggle('friendenergy').click(); await settle()
  const listener = native.listen.mock.calls.find(([event]) => event === 'batch-task-selection-saved')?.[1]
  const settings = { ...initial, revision: 'batch-committed', selected: ['sign', 'guildrace', 'mail'] }
  listener({ payload: { previousRevision: 'different', settings } }); await settle()
  expect(settingsState.value.revision).toBe('batch-initial')
  listener({ payload: { previousRevision: initial.revision, settings } }); await settle()
  expect(settingsState.value.selected).toEqual(['sign', 'guildrace', 'mail'])
  expect(toggle('friendenergy').checked).toBe(true)
  applySettings({ ...settings, revision: 'later-settings', selected: ['friendenergy'] })
  listener({ payload: { previousRevision: initial.revision, settings } }); await settle()
  expect(settingsState.value.revision).toBe('later-settings')
  expect(settingsState.value.selected).toEqual(['friendenergy'])
})

it('applies a bulk preset using the visible search and category scope with one click', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'task-center', selected: ['sign'],
    presets: { 'parameters:材料': { name: '材料', tasks: ['blackshop', 'exchange'], params: { blackshop: { items: '50:1' }, exchange: { max_items: 0 } } } } }
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'apply_bulk_parameter_preset') return { settings: { ...cloneSettings(saved), revision: 'task-center-applied' }, changedTasks: 1 }
    return normal(command, args)
  })
  await mountApp(); await vi.advanceTimersByTimeAsync(1500)
  root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
  const chooser = root.querySelector<HTMLSelectElement>('select[aria-label="选择批量参数预设"]')!
  chooser.value = 'parameters:材料'; chooser.dispatchEvent(new Event('change', { bubbles: true })); await settle()
  value('input[placeholder="搜索任务"]', '兌換商店'); await settle()
  button('日常').click(); await settle(); expect(button('套用到筛选').disabled).toBe(true)
  button('资源').click(); await settle(); expect(button('套用到筛选').disabled).toBe(false)
  button('套用到筛选').click(); await settle()
  expect(native.invoke).toHaveBeenCalledWith('apply_bulk_parameter_preset', { revision: 'task-center', key: 'parameters:材料', keys: ['exchange'] })
  expect(native.invoke.mock.calls.some(([command]) => command === 'execute_tasks')).toBe(false)
  expect(settingsState.value.selected).toEqual(['sign'])
})

it('runs the ordinary task filter without touching the saved selection or starting the retired task', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'task-filter', selected: ['sign', 'guildrace'] }
  const role = { rid: 7, serverId: 'ns_300', name: 'Fixture', level: 70 }
  const keys = ['chains', 'guildboss', 'endless2', 'practise', 'pvp', 'tower', 'arena', 'sweep',
    'crossarena', 'crossladder', 'arenateam', 'arenamany', 'elitematch']
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), executableTaskKeys: [...keys, 'guildrace', 'sign'] }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation: 5, connected: true, selected: role }
    if (command === 'execute_tasks') return {
      role, generation: 5, resources: null, results: [], remaining: [], stopReason: null, historyId: null, inventory: null,
    }
    return normal(command, args)
  })
  await mountApp(); await vi.advanceTimersByTimeAsync(1500)
  root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
  button('战斗').click(); await settle()
  button('运行当前筛选').click(); await settle()
  const defaultOnly = root.querySelector<HTMLInputElement>('input[aria-label="只显示默认启用"]')!
  expect(defaultOnly.checked).toBe(false)
  defaultOnly.click(); await settle()
  expect(root.querySelector('[data-task-key="guildrace"]')).toBeNull()
  expect(root.querySelector<HTMLInputElement>('[data-task-key="chains"] input')?.checked).toBe(false)
  value('input[placeholder="搜索任务"]', '战斗'); await settle()
  button('运行当前筛选').click(); await settle()
  defaultOnly.click(); await settle()
  value('input[placeholder="搜索任务"]', ' CROSSARENA '); await settle()
  button('运行当前筛选').click(); await settle()
  value('input[placeholder="搜索任务"]', '旧公会副本'); await settle()
  expect(button('运行当前筛选').disabled).toBe(true)
  const retired = root.querySelector<HTMLElement>('[data-task-key="guildrace"]')!
  expect(retired.querySelector('input')?.checked && retired.querySelector('input')?.disabled).toBe(true)
  expect(retired.textContent).toContain('已停用')
  retired.querySelector<HTMLButtonElement>('.task-name')!.click(); await settle()
  expect(button('单独执行').disabled).toBe(true)
  expect(native.invoke.mock.calls.filter(([command]) => command === 'execute_tasks')).toEqual(
    [keys, ['chains', 'guildboss', 'tower', 'arena'], ['crossarena']].map(scope => ['execute_tasks', { keys: scope, generation: 5, rid: 7, serverId: 'ns_300', revision: saved.revision, ...progressArgument }]),
  )
  expect(settingsState.value.selected).toEqual(saved.selected)
  expect(native.invoke.mock.calls.some(([command]) => command === 'save_workspace_settings')).toBe(false)
})

describe('blackshop save and run', () => {
  async function openBlackshop() {
    const normal = native.invoke.getMockImplementation()!
    const before = { ...cloneSettings(baseline), revision: 'blackshop-before', selected: ['sign'], taskSource: 'local' as const }
    let saved = before
    let generation = 5
    let account = 'fixture-a'
    const role = { rid: 7, serverId: 'ns_300', name: 'Fixture', level: 70 }
    let finish!: (success: boolean) => void
    native.invoke.mockImplementation(async (command, args) => {
      if (command === 'core_status') return { ...await normal(command), executableTaskKeys: ['blackshop', 'sign'] }
      if (command === 'workspace_settings') return cloneSettings(saved)
      if (command === 'login_snapshot') return { ...login, generation, account, channel: 'gjx', connected: true, selected: role }
      if (command === 'shop_plan_edit') return { text: args.query.text, rows: [] }
      if (command === 'save_task_parameters') return new Promise((resolve, reject) => {
        finish = success => {
          if (!success) return reject('保存失败')
          saved = { ...cloneSettings(before), revision: 'blackshop-saved' }
          Object.assign(saved.params.blackshop, args.patch)
          resolve(cloneSettings(saved))
        }
      })
      if (command === 'execute_tasks') return {
        role, generation, resources: null, inventory: null, historyId: 'blackshop-ledger', stopReason: null,
        remaining: [], results: [{ task: 'blackshop', kind: 'pending', done: 0, detail: '结果未知，未重发' }],
      }
      return normal(command, args)
    })
    await mountApp(); await vi.advanceTimersByTimeAsync(1500)
    root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
    root.querySelector<HTMLButtonElement>('[data-task-key="blackshop"] button.task-name')!.click(); await settle()
    value('#param-blackshop-items', '50x1'); await settle()
    return {
      finish: (success: boolean) => finish(success),
      changeSession: () => { account = 'fixture-b'; ++generation },
    }
  }
  const calls = (key: string) => native.invoke.mock.calls.filter(([command]) => command === key)

  it('saves just the edited blackshop parameters, then runs the saved version once', async () => {
    const source = await openBlackshop()
    expect(button('单独执行').disabled).toBe(true)
    const action = button('保存并执行')
    expect(action.disabled).toBe(false)
    action.click(); action.click(); await settle()
    expect(calls('save_task_parameters')).toEqual([
      ['save_task_parameters', { revision: 'blackshop-before', key: 'blackshop', patch: { items: '50x1' } }],
    ])
    expect(calls('execute_tasks')).toHaveLength(0)
    source.finish(true); await settle()
    expect(settingsState.value.selected).toEqual(['sign'])
    expect(settingsState.value.params.blackshop.items).toBe('50x1')
    expect(calls('execute_tasks')).toEqual([
      ['execute_tasks', { keys: ['blackshop'], generation: 5, rid: 7, serverId: 'ns_300', revision: 'blackshop-saved', ...progressArgument }],
    ])
    await vi.advanceTimersByTimeAsync(1500); await settle()
    expect(calls('execute_tasks')).toHaveLength(1)
  })

  it.each(['save fails', 'session changes', 'newer settings arrive', 'leaves the page'])('does not run when %s', async cause => {
    const source = await openBlackshop()
    button('保存并执行').click()
    if (cause === 'session changes') {
      source.changeSession()
      await vi.advanceTimersByTimeAsync(1500); await settle()
    }
    if (cause === 'newer settings arrive')
      applySettings({ ...cloneSettings(settingsState.value), revision: 'newer-than-blackshop' })
    if (cause === 'leaves the page') {
      root.querySelector<HTMLButtonElement>('nav button[title="设置"]')!.click()
      await settle()
    }
    source.finish(cause !== 'save fails'); await settle()
    expect(calls('execute_tasks')).toHaveLength(0)
    if (cause === 'save fails') expect(root.textContent).toContain('保存失败')
    if (cause === 'newer settings arrive') expect(settingsState.value.revision).toBe('newer-than-blackshop')
  })
})

it('runs the dungeon lobby in order without saving selections and finds the ordinary guild dungeon', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'dungeon-lobby', selected: ['sign'] }
  const role = { rid: 7, serverId: 'ns_300', name: 'Dungeon fixture', level: 70 }
  const keys = ['stonedun','endless2','interstellar','primus','gemrealm','element','heaven','bossrealm','heavenruins',
    'festival','orderact','battlepass','labyrinth','trial','guildsecret','yanfu',
    'arena','crossarena','arenateam','arenamany','elitematch','crossladder','guildboss',
    'hangji','mail','sign','goldtouch','friendenergy']
  let generation = 5
  let connected = true
  let finish!: (result: TaskBatch) => void
  const run = (task: string) => ({
    generation, role, resources: null, inventory: null, historyId: 'dungeon-history', historyError: null,
    remaining: [], stopReason: null, results: [{ task, kind: 'pending' as const, done: 0, detail: '原请求结果未知，未重发' }],
  })
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), executableTaskKeys: keys }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation, connected, selected: role }
    if (command === 'query_activity_snapshot') return { role, generation, activities: [] }
    if (command === 'execute_tasks') return new Promise<TaskBatch>(resolve => { finish = resolve })
    if (command === 'cancel_login') return
    return normal(command, args)
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="日常副本"]')!.click(); await settle()
  const row = (key: string) => root.querySelector<HTMLElement>(`[data-dungeon-key="${key}"]`)!
  const sent = () => native.invoke.mock.calls.filter(([name]) => name === 'execute_tasks').map(([,args]) => args)
  const request = (keys: string[]) => ({ keys, generation, rid: 7, serverId: 'ns_300', revision: 'dungeon-lobby', dungeonLobby: true, ...progressArgument })
  expect([...root.querySelectorAll<HTMLElement>('[data-dungeon-key]')].map(node => node.dataset.dungeonKey)).toEqual(keys)
  expect(row('stonedun').querySelector('button[aria-label]')!.hasAttribute('disabled')).toBe(true)
  expect([...root.querySelectorAll('button')].some(node => node.textContent?.trim() === '日常 Plus')).toBe(false)
  expect(button('宝石专杀')).toBeUndefined()
  expect(keys.every(key => !row(key).querySelector<HTMLInputElement>('input')!.checked)).toBe(true)
  await vi.advanceTimersByTimeAsync(1500); await settle()
  row('guildboss').querySelector<HTMLInputElement>('input')!.click()
  row('endless2').querySelector<HTMLInputElement>('input')!.click(); await settle()
  const group = root.querySelector<HTMLSelectElement>('select[aria-label="副本分组"]')!
  const setGroup = (name: string) => {
    group.value = name
    group.dispatchEvent(new Event('change', { bubbles: true }))
  }
  const searched = '[aria-label="搜索副本任务"]'
  setGroup('战斗'); await settle()
  value(searched, '找不到'); await settle()
  expect(root.querySelector('[data-dungeon-key]')).toBeNull()
  expect(button('运行当前筛选').disabled).toBe(true)
  expect(button('运行勾选项 (0)').disabled).toBe(true)
  value(searched, ' 公会副本 '); await settle()
  expect([...root.querySelectorAll<HTMLElement>('[data-dungeon-key]')].map(node => node.dataset.dungeonKey)).toEqual(['guildboss'])
  expect(button('运行勾选项 (1)').disabled).toBe(false)
  button('运行当前筛选').click(); await settle()
  expect(sent()).toEqual([request(['guildboss'])])
  dailyStep({ task: 'guildboss', phase: 'started', detail: '开始执行', rid: role.rid, serverId: role.serverId,
    roleName: role.name, progressId: sent()[0].progressId, taskIndex: 0 })
  await settle()
  expect(foregroundProgress()).toBe('1 / 1 · 公會Boss · 正在执行')
  finish(run('guildboss')); await settle()
  expect(foregroundProgress()).toBeUndefined()
  button('运行勾选项 (1)').click(); await settle()
  expect(sent()[1]).toEqual(request(['guildboss']))
  finish(run('guildboss')); await settle()
  value(searched, ''); setGroup(''); await settle()
  button('运行勾选项 (2)').click(); button('运行勾选项 (2)').click(); await settle()
  expect(sent()[2]).toEqual(request(['endless2','guildboss']))
  button('停止副本').click(); button('停止副本').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'cancel_login')).toHaveLength(1)
  finish(run('endless2')); await settle()
  expect(row('endless2').textContent).toContain('待核实')
  expect(row('endless2').textContent).toContain('原请求结果未知，未重发')
  button('运行全部').click(); await settle()
  expect(sent()[3]).toEqual(request(keys))
  connected = false
  finish({ ...run('stonedun'), remaining: ['stonedun', 'endless2'], stopReason: '本项请求结果待核实，后续任务未执行' }); await settle()
  expect(root.querySelector('.history-remaining')?.textContent).toContain('未结清：')
  expect(root.textContent).toContain('2 项未结清')
  expect(row('stonedun').textContent).toContain('待核实')
  expect(button('运行全部').disabled).toBe(true)
  connected = true
  await vi.advanceTimersByTimeAsync(1500); await settle()
  row('guildboss').querySelector<HTMLButtonElement>('button[aria-label]')!.click(); await settle()
  expect(sent()[4]).toEqual(request(['guildboss']))
  finish(run('guildboss')); await settle()
  button('跨服天梯').click(); await settle()
  expect(sent()[5]).toEqual(request(['crossladder']))
  finish(run('crossladder')); await settle()
  expect(row('crossladder').querySelector('.task-outcome')).not.toBeNull()
  generation++
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(row('crossladder').querySelector('.task-outcome')).toBeNull()
  expect(settingsState.value.selected).toEqual(['sign'])
  expect(native.invoke.mock.calls.some(([name]) => name.startsWith('save_'))).toBe(false)
})

it('runs Daily Plus for the bound role, stops once and keeps native task outcomes separate', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'dungeon-plus', selected: ['sign'] }
  const role = { rid: 7, serverId: 'ns_300', name: 'Plus fixture', level: 70 }
  let generation = 5
  let finish!: (result: TaskBatch) => void
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), dailyPlus: true, executableTaskKeys: ['interstellar', 'labyrinth', 'reset_2day'] }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation, connected: true, selected: role }
    if (command === 'query_activity_snapshot') return { role, generation, activities: [] }
    if (command === 'execute_tasks') return new Promise<TaskBatch>(resolve => { finish = resolve })
    if (command === 'cancel_login') return
    return normal(command, args)
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="日常副本"]')!.click(); await settle()
  expect(button('日常 Plus').disabled).toBe(true)
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(button('日常 Plus').disabled).toBe(false)
  button('日常 Plus').click(); button('日常 Plus').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'execute_tasks')).toEqual([
    ['execute_tasks', { keys: ['reset_2day'], generation: 5, rid: 7, serverId: 'ns_300', revision: 'dungeon-plus', ...progressArgument }],
  ])
  button('停止副本').click(); button('停止副本').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'cancel_login')).toHaveLength(1)
  const answer: TaskBatch = {
    generation: 5, role, resources: null, inventory: null, historyId: 'plus-history', historyError: null,
    remaining: ['reset_2day'], stopReason: '日常 Plus 未结清',
    results: [{
      task: 'reset_2day', kind: 'pending', done: 0, detail: '每2天探索：已确认0项',
      observations: [
        { label: '星際開拓', state: 'info', detail: '本轮已确认完成' },
        { label: '隕落迷宮', state: 'pending', detail: '原请求结果未知，未重发' },
      ],
    }],
  }
  finish(answer); await settle()
  const outcome = () => root.querySelector('[aria-label="日常副本大厅"] .task-outcome')
  expect(outcome()?.textContent).toContain('星際開拓')
  expect(outcome()?.textContent).toContain('本轮已确认完成')
  expect(outcome()?.textContent).toContain('隕落迷宮')
  expect(outcome()?.textContent).toContain('原请求结果未知，未重发')
  expect(root.querySelector('.history-remaining')?.textContent).toContain('未结清')
  button('日常 Plus').click(); await settle()
  generation++
  await vi.advanceTimersByTimeAsync(1500); await settle()
  finish(answer); await settle()
  expect(outcome()).toBeNull()
  expect(root.querySelector('section[aria-label="日常副本大厅"] [role="alert"]')).toBeNull()
  expect(settingsState.value.selected).toEqual(['sign'])
  expect(native.invoke.mock.calls.some(([name]) => name.startsWith('save_'))).toBe(false)
})

it('binds each Gem Hunt confirmation to the original role and keeps the input out of saved settings', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'hunt-settings', selected: ['sign'] }
  const role = { rid: 7, serverId: 'ns_300', name: 'Gem fixture', level: 70 }
  let generation = 5
  const keys = ['gemrealm']
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), gemShortcut: true, executableTaskKeys: keys }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation, connected: true, selected: role }
    if (command === 'query_activity_snapshot') return { role, generation, activities: [] }
    if (command === 'execute_tasks') return {
      generation, role, resources: null, inventory: null, historyId: 'gem-hunt-history', historyError: null,
      remaining: [], stopReason: null, results: [{ task: 'gemrealm', kind: 'ready', done: 0, detail: '未找到指定目标' }],
    } satisfies TaskBatch
    return normal(command, args)
  })
  const sent = () => native.invoke.mock.calls.filter(([name]) => name === 'execute_tasks').map(([,args]) => args)
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="日常副本"]')!.click(); await settle()
  expect(button('宝石专杀').disabled).toBe(true)
  await vi.advanceTimersByTimeAsync(1500); await settle()
  button('宝石专杀').click(); await settle()
  expect(button('开始普通占坑与掠夺')).toBeDefined()
  expect(sent()).toEqual([])
  value('[aria-label="精确目标名字"]', '甲'.repeat(129)); await settle()
  expect(button('开始专杀').disabled).toBe(true)
  value('[aria-label="精确目标名字"]', '  叶落翩然  '); await settle()
  const cutoff = '[aria-label="目标剩余占坑时间阈值（小时）"]'
  expect(root.querySelector<HTMLInputElement>(cutoff)?.value).toBe('7')
  value(cutoff, '25'); await settle()
  expect(button('开始专杀').disabled).toBe(true)
  expect(sent()).toEqual([])
  value(cutoff, '5.5'); await settle()
  button('开始专杀').click(); await settle()
  expect(sent()).toEqual([{
    keys, generation: 5, rid: 7, serverId: 'ns_300', revision: 'hunt-settings',
    gemShortcut: { targetName: '叶落翩然', cutoffHours: 5.5 }, ...progressArgument,
  }])
  expect(root.querySelector('[data-dungeon-key="gemrealm"] .task-outcome')?.textContent).toContain('未找到指定目标')
  button('宝石专杀').click(); await settle()
  value('[aria-label="精确目标名字"]', '上一角色草稿'); await settle()
  generation++
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(button('开始专杀')).toBeUndefined()
  expect(sent()).toHaveLength(1)
  button('宝石专杀').click(); await settle()
  expect(root.querySelector<HTMLInputElement>('[aria-label="精确目标名字"]')?.value).toBe('')
  button('开始普通占坑与掠夺').click(); await settle()
  expect(sent()[1]).toEqual({
    keys, generation: 6, rid: 7, serverId: 'ns_300', revision: 'hunt-settings',
    gemShortcut: { targetName: '', cutoffHours: 7 }, ...progressArgument,
  })
  expect(settingsState.value.selected).toEqual(['sign'])
  expect(native.invoke.mock.calls.some(([name]) => name.startsWith('save_'))).toBe(false)
})

it('runs the weekly lobby in its visible cycle scope and never runs duplicate cards twice', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'weekly-lobby', selected: ['sign'] }
  const role = { rid: 7, serverId: 'ns_300', name: 'Weekly fixture', level: 70 }
  const weekly = ['reset_weekly', 'act_weekly', 'valentine', 'bossrealm', 'guildboss', 'yanfu']
  let generation = 5
  let finish!: (result: TaskBatch) => void
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), executableTaskKeys: weekly }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation, connected: true, selected: role }
    if (command === 'query_activity_snapshot') return { role, generation, activities: [] }
    if (command === 'execute_tasks') return new Promise<TaskBatch>(resolve => { finish = resolve })
    if (command === 'cancel_login') return
    return normal(command, args)
  })
  const run = (task: string): TaskBatch => ({
    generation, role, resources: null, inventory: null, historyId: 'weekly-history', historyError: null,
    remaining: [], stopReason: null, results: [{ task, kind: 'pending', done: 0, detail: '原请求结果未知，未重发' }],
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="周活动"]')!.click(); await settle()
  const sent = () => native.invoke.mock.calls.filter(([name]) => name === 'execute_tasks').map(([,args]) => args)
  const request = (keys: string[]) => ({ keys, generation, rid: 7, serverId: 'ns_300', revision: 'weekly-lobby', dungeonLobby: true, ...progressArgument })
  const rows = () => [...root.querySelectorAll<HTMLElement>('[data-weekly-key]')].map(node => node.dataset.weeklyKey)
  const namedRows = () => [...root.querySelectorAll<HTMLElement>('[data-weekly-key="yanfu"]')]
  expect(rows()).toHaveLength(35)
  expect(root.querySelectorAll('[data-weekly-period]')).toHaveLength(6)
  expect(button('运行全部').disabled).toBe(true)
  await vi.advanceTimersByTimeAsync(1500); await settle()
  const period = root.querySelector<HTMLSelectElement>('select[aria-label="周活动周期"]')!
  const setPeriod = (value: string) => {
    period.value = value; period.dispatchEvent(new Event('change', { bubbles: true }))
  }
  const search = '[aria-label="搜索周活动"]'
  setPeriod('weekly'); await settle()
  expect(rows()).toEqual(weekly)
  button('运行当前筛选').click(); await settle()
  expect(sent()).toEqual([request(weekly)])
  dailyStep({ task: 'reset_weekly', phase: 'started', detail: '开始执行', rid: role.rid, serverId: role.serverId,
    roleName: role.name, progressId: sent()[0].progressId, taskIndex: 0 })
  await settle()
  expect(foregroundProgress()).toBe(`1 / ${weekly.length} · 每周重置 · 正在执行`)
  finish(run('reset_weekly')); await settle()
  expect(foregroundProgress()).toBeUndefined()
  value(search, ' 找不到 '); await settle()
  expect(rows()).toEqual([])
  expect(button('运行当前筛选').disabled).toBe(true)
  value(search, ' YANFU '); setPeriod(''); await settle()
  expect(rows()).toEqual(['yanfu','yanfu'])
  namedRows()[1]!.querySelector<HTMLInputElement>('input')!.click(); await settle()
  expect(namedRows()[0]!.querySelector<HTMLInputElement>('input')!.checked).toBe(true)
  button('运行勾选项 (1)').click(); await settle()
  expect(sent()[1]).toEqual(request(['yanfu']))
  root.querySelector<HTMLButtonElement>('nav button[title="日常副本"]')!.click(); await settle()
  expect(button('停止副本')).toBeUndefined()
  expect(button('运行全部').disabled).toBe(true)
  root.querySelector<HTMLButtonElement>('nav button[title="周活动"]')!.click(); await settle()
  button('停止周活动').click(); button('停止周活动').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'cancel_login')).toHaveLength(1)
  const reply = run('yanfu')
  finish(reply); await settle()
  expect(namedRows().every(row => row.querySelector('.task-outcome')?.textContent?.includes('原请求结果未知，未重发'))).toBe(true)
  namedRows()[0]!.querySelector<HTMLButtonElement>('button[aria-label]')!.click(); await settle()
  expect(sent()[2]).toEqual(request(['yanfu']))
  generation++
  await vi.advanceTimersByTimeAsync(1500); await settle()
  finish(reply); await settle()
  expect(namedRows().every(row => !row.querySelector('.task-outcome'))).toBe(true)
  expect(settingsState.value.selected).toEqual(['sign'])
  expect(native.invoke.mock.calls.some(([name]) => name.startsWith('save_'))).toBe(false)
})

it('requires confirmation for occupation but views selected saved main roles in one click without purchasing', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'gem-settings', selected: ['sign'] }
  const main = (id: string, rid: number, enabled = true): SavedAccount => ({
    id, account: id, channel: 'gjx', enabled, hasPassword: true, note: '',
    primaryRole: { rid, name: id, serverId: 'ns_300' },
  })
  let accountRevision = 'gem-accounts'
  const accounts = [main('原角色', 7), main('第二角色', 8), main('停用账号', 9, false), { ...main('未绑定', 10), primaryRole: null }]
  const idle: AccountBatchSnapshot = { runId: null, mode: null, active: false, stopping: false, holdsSessions: false, concurrency: 12, keys: [], rows: [] }
  let batch = idle
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), gemAutoOccupy: true, executableTaskKeys: ['gemrealm'] }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'saved_accounts') return { revision: accountRevision, accounts }
    if (command === 'account_batch_snapshot') return batch
    if (command === 'start_auto_gem_batch') {
      const row = accounts[0]!
      batch = { ...idle, runId: 'gem-occupy-run', mode: 'tasks', active: true, concurrency: 1, keys: ['gemrealm'], rows: [{
        id: row.id, account: row.account, channel: row.channel, role: row.primaryRole!, status: 'running', phase: 'runningTask',
        connected: true, detail: 'VIP 6，保留已有占领（房间 2，坑位 1）', results: [], remaining: [],
        historyId: null, historyError: null, resourcesQueried: 0,
      }] }
      return batch.runId
    }
    if (command === 'stop_account_batch') { batch = { ...batch, stopping: true }; return }
    return normal(command, args)
  })
  const sent = () => native.invoke.mock.calls.filter(([name]) => name === 'start_auto_gem_batch')
  await mountApp()
  const nav = (name: string) => root.querySelector<HTMLButtonElement>(`nav button[title="${name}"]`)!
  nav('自动上宝石').click(); await settle()
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect([...root.querySelectorAll<HTMLElement>('[data-gem-account]')].map(row => row.dataset.gemAccount)).toEqual(['原角色','第二角色'])
  root.querySelector<HTMLInputElement>('[aria-label="勾选第二角色"]')!.click(); await settle()
  const labelledCheck = (name: string) => [...root.querySelectorAll<HTMLLabelElement>('label')].find(label => label.textContent?.trim() === name)!.querySelector<HTMLInputElement>('input')!
  labelledCheck('次数不足购买').click()
  value('[aria-label="每号最多购买"]', '3'); await settle()
  button('运行所选 (1)').click(); await settle()
  expect(button('开始占领')).toBeDefined()
  expect(sent()).toHaveLength(0)
  accountRevision = 'updated-gem-accounts'
  const { refreshAccountStore } = await import('./accounts')
  await refreshAccountStore(); await settle()
  expect(button('开始占领')).toBeUndefined()
  labelledCheck('仅查看').click(); await settle()
  expect(labelledCheck('次数不足购买').disabled).toBe(true)
  button('查看坑位 (1)').click(); await settle()
  expect(sent()).toEqual([['start_auto_gem_batch', { input: {
    ids: ['原角色'], accountRevision, settingsRevision: 'gem-settings', dryRun: true, vipGate: 5, buy: false, maxBuy: 0,
  } }]])
  expect(root.querySelector('[data-gem-account="原角色"]')?.textContent).toContain('保留已有占领')
  nav('概览').click(); await settle()
  nav('自动上宝石').click(); await settle()
  button('停止占领批次').click(); button('停止占领批次').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'stop_account_batch')).toEqual([
    ['stop_account_batch', { runId: 'gem-occupy-run' }],
  ])
  expect(settingsState.value.selected).toEqual(['sign'])
  expect(native.invoke.mock.calls.some(([name]) => name.startsWith('save_'))).toBe(false)
})

it('arms native Gem Occupation repetition without launching work from Vue and only stops its own run', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'gem-repeat-settings' }
  const binding = { rid: 7, name: '已绑定主角色', serverId: 'ns_300' }
  const account: SavedAccount = { id: 'gem-account', account: 'fixture', channel: 'gjx', enabled: true, hasPassword: true, note: '', primaryRole: binding }
  const idle: AccountBatchSnapshot = { runId: null, mode: null, active: false, stopping: false, holdsSessions: false, concurrency: 12, keys: [], rows: [] }
  let batch = idle
  const selection = { ids: ['gem-account'], accountRevision: 'gem-repeat-accounts', settingsRevision: 'gem-repeat-settings',
    dryRun: false, vipGate: 5, buy: false, maxBuy: 0 }
  let repeat: { armed: boolean; nextAtMs: number | null; runId: string | null; error: string | null; selection: typeof selection | null } = {
    armed: false, nextAtMs: null, runId: null, error: null, selection: null,
  }
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), gemAutoOccupy: true, executableTaskKeys: ['gemrealm'] }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'saved_accounts') return { revision: 'gem-repeat-accounts', accounts: [account] }
    if (command === 'account_batch_snapshot') return batch
    if (command === 'auto_gem_repeat_snapshot') return {
      ...repeat, selection: repeat.selection && { ...repeat.selection, ids: [...repeat.selection.ids] },
    }
    if (command === 'set_auto_gem_repeat') {
      repeat = { ...repeat, armed: !!args.input, nextAtMs: args.input ? Date.now() + 29_100_000 : null, selection: args.input ?? null }
      return { ...repeat }
    }
    if (command === 'stop_auto_gem_repeat') {
      repeat = { ...repeat, armed: false, nextAtMs: null, selection: null }
      batch = { ...batch, stopping: true }
      return { ...repeat }
    }
    if (command === 'start_auto_gem_batch') {
      repeat = { ...repeat, runId: 'gem-manual-while-armed', nextAtMs: null }
      batch = { ...idle, runId: repeat.runId, mode: 'tasks', active: true, concurrency: 1, keys: ['gemrealm'] }
      return repeat.runId
    }
    return normal(command, args)
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="自动上宝石"]')!.click(); await settle()
  await vi.advanceTimersByTimeAsync(1500); await settle()
  button('开启定时').click(); await settle()
  expect(native.invoke.mock.calls.some(([name]) => name === 'set_auto_gem_repeat')).toBe(false)
  button('确认开启定时').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'set_auto_gem_repeat')).toEqual([
    ['set_auto_gem_repeat', { input: selection }],
  ])
  expect(native.invoke.mock.calls.some(([name]) => name === 'start_auto_gem_batch')).toBe(false)
  expect(button('运行所选 (1)').disabled).toBe(false)
  expect(root.querySelector<HTMLInputElement>('input[aria-label="VIP 分界"]')!.disabled).toBe(true)
  button('运行所选 (1)').click(); await settle()
  await vi.advanceTimersByTimeAsync(1500); await settle()
  button('开始占领').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'start_auto_gem_batch')).toEqual([
    ['start_auto_gem_batch', { input: selection }],
  ])
  repeat = { ...repeat, nextAtMs: Date.now() + 29_100_000 }
  batch = { ...batch, active: false }
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(root.textContent).toContain('下次自动：')
  batch = { ...idle, runId: 'another-batch', mode: 'tasks', active: true }
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(button('停止占领批次')).toBeUndefined()
  batch = { ...batch, runId: 'native-auto-gem-round', concurrency: 1, keys: ['gemrealm'] }
  repeat = { ...repeat, runId: batch.runId, nextAtMs: null }
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(root.textContent).toContain('等待当前批次收尾')
  button('停止占领批次').click(); button('停止占领批次').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'stop_auto_gem_repeat')).toHaveLength(1)
  expect(native.invoke.mock.calls.some(([name]) => name === 'stop_account_batch')).toBe(false)
  expect(native.invoke.mock.calls.filter(([name]) => name === 'start_auto_gem_batch')).toHaveLength(1)
  batch = { ...batch, active: false, stopping: false }
  repeat = { ...repeat, error: '上次占领批次有结果待核实，定时已停止' }
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(root.textContent).toContain(repeat.error!)
})

it('runs only the overview gap scan for the connected role, without saving task selections', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'daily-scan-fixture', selected: ['sign'] }
  const role = { rid: 7, serverId: 'ns_300', name: 'Fixture', level: 70 }
  let held = false
  let resolveScan!: (result: unknown) => void
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), executableTaskKeys: ['gapscan'] }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation: 5, connected: true, selected: role }
    if (command === 'account_batch_snapshot') return { ...await normal(command), holdsSessions: held }
    if (command === 'query_activity_snapshot') return { role, generation: 5, activities: [] }
    if (command === 'execute_tasks') return new Promise(resolve => { resolveScan = resolve })
    return normal(command, args)
  })
  await mountApp()
  expect(button('查漏补缺').disabled).toBe(true)
  held = true
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(button('查漏补缺').disabled).toBe(true)
  held = false
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(button('查漏补缺').disabled).toBe(false)
  button('查漏补缺').click(); button('查漏补缺').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'execute_tasks')).toEqual([
    ['execute_tasks', { keys: ['gapscan'], generation: 5, rid: 7, serverId: 'ns_300', revision: 'daily-scan-fixture', ...progressArgument }],
  ])
  expect(button('停止')).toBeTruthy()
  resolveScan({
    generation: 5, role, resources: null, inventory: null, remaining: [], historyId: 'scan',
    stopReason: null, historyError: null, results: [{
      task: 'gapscan', kind: 'queried', done: 0, detail: '查漏补缺完成',
      observations: [{ label: '日常宝箱', state: 'ready', detail: '25 点档可领取' }],
    }],
  })
  await settle()
  expect(root.querySelector('.task-outcome')?.textContent).toContain('25 点档可领取')
  expect(root.querySelector('[data-overview-selected]')?.textContent).toMatch(/^1\s*\//)
  expect(settingsState.value.selected).toEqual(['sign'])
  expect(native.invoke.mock.calls.some(([name]) => name.startsWith('save_'))).toBe(false)
})

describe('daily preset run', () => {
  async function openPreset() {
    const normal = native.invoke.getMockImplementation()!
    const original = { ...cloneSettings(baseline), revision: 'preset-before', taskSource: 'local' as const, selected: ['sign'],
      presets: { 'fixture-preset': { name: '原顺序', tasks: ['date', 'guildrace', 'recruit', 'date', 'recruit'], params: { date: { times: 3 } } } },
    }
    const role = { rid: 7, serverId: 'ns_300', name: 'Fixture', level: 70 }
    let generation = 5, selectedRole = role
    let saved = original
    let finish!: () => void
    native.invoke.mockImplementation(async (command, args) => {
      if (command === 'core_status') return { ...await normal(command), executableTaskKeys: ['recruit', 'date', 'sign', 'guildrace'] }
      if (command === 'workspace_settings') return cloneSettings(saved)
      if (command === 'login_snapshot') return { ...login, generation, connected: true, selected: selectedRole }
      if (command === 'apply_task_preset') return new Promise(resolve => {
        finish = () => {
          saved = { ...original, revision: 'preset-applied', params: { ...original.params, date: { times: 3 } } }
          resolve(cloneSettings(saved))
        }
      })
      if (command === 'preview_manual_task_spending') return {
        items: [{ key: 'recruit', estimatedDiamonds: 220 }, { key: 'recruit', estimatedDiamonds: 220 }], token: 'preset-spend',
      }
      if (command === 'execute_tasks') return {
        role, generation, resources: null, results: [], remaining: [], stopReason: null, historyError: null, historyId: null, inventory: null,
      }
      return normal(command, args)
    })
    await mountApp()
    await vi.advanceTimersByTimeAsync(1500)
    root.querySelector<HTMLButtonElement>('nav button[title="设置"]')!.click()
    await settle()
    return {
      finish: () => finish(),
      switchRole: () => { selectedRole = { ...role, rid: 8, name: 'Other' }; generation++ },
    }
  }
  const calls = (key: string) => native.invoke.mock.calls.filter(([command]) => command === key)

  it('retains saved checks and uses the preset order and the ordinary spending confirmation', async () => {
    const source = await openPreset()
    const run = button('套用并跑全流程')
    expect(run.disabled).toBe(false)
    run.click(); run.click(); await settle()
    expect(calls('apply_task_preset')).toEqual([
      ['apply_task_preset', { revision: 'preset-before', key: 'fixture-preset', parametersOnly: true }],
    ])
    expect(calls('preview_manual_task_spending')).toHaveLength(0)
    source.finish(); await settle()
    expect(settingsState.value.selected).toEqual(['sign'])
    expect(settingsState.value.params.date?.times).toBe(3)
    const plan = { keys: ['date', 'recruit', 'date', 'recruit'], generation: 5, rid: 7, serverId: 'ns_300', revision: 'preset-applied', presetKey: 'fixture-preset' }
    expect(calls('preview_manual_task_spending')).toEqual([
      ['preview_manual_task_spending', { input: { kind: 'foreground', ...plan } }],
    ])
    expect(calls('execute_tasks')).toHaveLength(0)
    button('确认消费并执行').click(); await settle()
    expect(calls('execute_tasks')).toEqual([['execute_tasks', { ...plan, spendToken: 'preset-spend', ...progressArgument }]])
  })

  it('saves parameters but never launches if the role changes during the save', async () => {
    const source = await openPreset()
    button('套用并跑全流程').click()
    source.switchRole()
    await vi.advanceTimersByTimeAsync(1500)
    source.finish(); await settle()
    expect(settingsState.value.revision).toBe('preset-applied')
    expect(calls('preview_manual_task_spending')).toHaveLength(0)
    expect(calls('execute_tasks')).toHaveLength(0)
  })
})

describe('manual task spending', () => {
  async function openTasks(token: string | null = 'paid-preview', migration = () => ({ busy: false, paused: false, restartRequired: false })) {
    const normal = native.invoke.getMockImplementation()!
    const saved = { ...cloneSettings(baseline), revision: 'spending-fixture', selected: ['recruit', 'date'] }
    const role = { rid: 7, serverId: 'ns_300', name: 'Fixture', level: 70 }
    native.invoke.mockImplementation(async (command, args) => {
      if (command === 'core_status') return { ...await normal(command), executableTaskKeys: ['recruit', 'date'] }
      if (command === 'workspace_settings') return cloneSettings(saved)
      if (command === 'login_snapshot') return { ...login, generation: 5, connected: true, selected: role }
      if (command === 'migration_snapshot') return migration()
      if (command === 'preview_manual_task_spending') return { items: token ? [{ key: 'recruit', estimatedDiamonds: null }] : [], token }
      if (command === 'execute_tasks') return {
        role, generation: 5, resources: null, results: [], remaining: [], stopReason: null, historyError: null, historyId: null, inventory: null,
      }
      return normal(command, args)
    })
    await mountApp()
    await vi.advanceTimersByTimeAsync(1500)
    root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click()
    await settle()
  }
  const sent = () => native.invoke.mock.calls.filter(([name]) => name === 'execute_tasks')

  it('requires a confirmed migration state, and expires confirmation when a recheck loses it', async () => {
    let state: 'unavailable' | 'ready' | 'restart' = 'unavailable'
    await openTasks('paid-preview', () => {
      if (state === 'unavailable') throw new Error('migration read failed')
      return { busy: false, paused: false, restartRequired: state === 'restart' }
    })
    expect(button('执行所选').disabled).toBe(true)
    button('执行所选').click()
    expect(native.invoke.mock.calls.some(([name]) => name === 'preview_manual_task_spending')).toBe(false)
    state = 'ready'
    button('重读迁移状态').click(); await settle()
    expect(button('执行所选').disabled).toBe(false)
    button('执行所选').click(); await settle()
    const stale = button('确认消费并执行')
    expect(stale).toBeTruthy()
    state = 'restart'
    const notify = native.listen.mock.calls.find(([topic]) => topic === 'migration-transfer-changed')?.[1]
    notify({ payload: null }); stale.click(); await settle()
    expect(button('执行所选').disabled).toBe(true)
    expect(button('确认消费并执行')).toBeUndefined()
    expect(sent()).toHaveLength(0)
  })

  it('reuses the workspace migration reader from settings and restores task availability with one read', async () => {
    let readable = false
    await openTasks('paid-preview', () => {
      if (!readable) throw new Error('migration read failed')
      return { busy: false, paused: false, restartRequired: false }
    })
    expect(button('执行所选').disabled).toBe(true)
    const countReads = () => native.invoke.mock.calls.filter(([name]) => name === 'migration_snapshot').length
    const initial = countReads()
    root.querySelector<HTMLButtonElement>('nav button[title="设置"]')!.click(); await settle()
    expect(countReads()).toBe(initial)
    readable = true
    button('重新读取迁移状态').click(); await settle()
    expect(countReads()).toBe(initial + 1)
    root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
    expect(button('执行所选').disabled).toBe(false)
    expect(sent()).toHaveLength(0)
  })

  it('refreshes the shared migration state when resume completes after leaving the settings page', async () => {
    const normal = native.invoke.getMockImplementation()!
    let paused = true
    let finish!: () => void
    native.invoke.mockImplementation(async (name, ...args) => {
      if (name === 'migration_snapshot') return { busy: false, paused, restartRequired: false, error: null }
      if (name === 'migration_resume_device') return new Promise<void>(resolve => { finish = resolve })
      return normal(name, ...args)
    })
    await mountApp()
    root.querySelector<HTMLButtonElement>('nav button[title="设置"]')!.click(); await settle()
    const acknowledgement = [...root.querySelectorAll('label')]
      .find(node => node.textContent?.includes('已停止接收设备的角色任务'))!
    acknowledgement.querySelector<HTMLInputElement>('input')!.click(); await settle()
    button('恢复本机运行').click(); await settle()
    expect(native.invoke.mock.calls.filter(([name]) => name === 'migration_resume_device')).toHaveLength(1)
    root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
    expect(button('重读迁移状态')).toBeUndefined()
    expect(button('查看跨设备迁移')).toBeTruthy()
    expect(button('执行所选').disabled).toBe(true)
    paused = false; finish(); await settle()
    expect(button('重读迁移状态')).toBeUndefined()
    expect(button('查看跨设备迁移')).toBeUndefined()
    expect(native.invoke.mock.calls.filter(([name]) => name === 'migration_snapshot')).toHaveLength(2)
    expect(sent()).toHaveLength(0)
  })

  it('starts only once after confirming the preview for this role and task selection', async () => {
    await openTasks()
    button('执行所选').click(); button('执行所选').click()
    await settle()
    expect(native.invoke.mock.calls.filter(([name]) => name === 'preview_manual_task_spending')).toEqual([
      ['preview_manual_task_spending', { input: { kind: 'foreground', keys: ['recruit', 'date'], generation: 5, rid: 7, serverId: 'ns_300', revision: 'spending-fixture' } }],
    ])
    expect(root.textContent).toContain('Fixture · ns_300')
    expect(sent()).toHaveLength(0)
    const confirm = button('确认消费并执行')
    confirm.click(); confirm.click()
    await settle()
    expect(sent()).toEqual([['execute_tasks', { keys: ['recruit', 'date'], generation: 5, rid: 7, serverId: 'ns_300', revision: 'spending-fixture', spendToken: 'paid-preview', rememberSelection: true, ...progressArgument }]])
  })

  it('discards the preview when saved settings change before confirmation', async () => {
    await openTasks()
    button('执行所选').click()
    await settle()
    const stale = button('确认消费并执行')
    applySettings({ ...cloneSettings(settingsState.value), revision: 'changed' })
    stale.click()
    await settle()
    expect(button('确认消费并执行')).toBeUndefined()
    expect(sent()).toHaveLength(0)
  })

  it('asks on single-task execution and closes without sending when the user cancels', async () => {
    await openTasks()
    const entry = root.querySelector<HTMLButtonElement>('[data-task-key="recruit"] .task-name')!
    entry.click(); await settle()
    button('单独执行').click(); await settle()
    expect(native.invoke.mock.calls.find(([name]) => name === 'preview_manual_task_spending')?.[1].input.keys).toEqual(['recruit'])
    const modal = button('确认消费并执行').parentElement!
    const cancel = [...modal.querySelectorAll('button')].find(node => node.textContent === '取消')!
    cancel.click(); await settle()
    expect(button('确认消费并执行')).toBeUndefined()
    expect(sent()).toHaveLength(0)
  })

  it('continues a free-only preview without showing a spending warning', async () => {
    await openTasks(null)
    button('执行所选').click()
    await settle()
    expect(button('确认消费并执行')).toBeUndefined()
    expect(sent()).toEqual([['execute_tasks', { keys: ['recruit', 'date'], generation: 5, rid: 7, serverId: 'ns_300', revision: 'spending-fixture', rememberSelection: true, ...progressArgument }]])
  })
})

describe('manual guildsecret opening', () => {
  const role = { rid: 7, serverId: 'ns_300', name: 'Guild fixture', level: 70 }
  const scope = { keys: ['guildsecret'], generation: 5, rid: 7, serverId: 'ns_300', revision: 'guild-settings' }
  const quote = { token: 'guild-preview', items: [{ key: 'guildsecret', estimatedDiamonds: null, guildBossId: 91001, guildVitality: 1500 }] }
  const calls = (name: string) => native.invoke.mock.calls.filter(([command]) => command === name)

  async function open(taskSource: 'local' | 'legacy' = 'local', allow = true, preview: unknown = quote) {
    const normal = native.invoke.getMockImplementation()!
    const saved = { ...cloneSettings(baseline), revision: scope.revision, taskSource, activityDiscoveryEnabled: false,
      params: { ...baseline.params, guildsecret: { boss_id: 91001, start: true, dry_run: false, allow_guild_spend: allow } } }
    let selectedRole = role
    native.invoke.mockImplementation(async (command, args) => {
      if (command === 'core_status') return { ...await normal(command), executableTaskKeys: [...scope.keys, 'guildbox'] }
      if (command === 'workspace_settings') return cloneSettings(saved)
      if (command === 'login_snapshot') return { ...login, generation: 5, connected: true, selected: selectedRole, account: 'guild-fixture', channel: 'gjx' }
      if (command === 'save_task_parameters') {
        saved.revision = 'guild-settings-updated'
        saved.params.guildsecret = { ...saved.params.guildsecret, ...args.patch }
        return cloneSettings(saved)
      }
      if (command === 'preview_manual_task_spending') return preview === quote ? {
        ...quote, items: [{ ...quote.items[0], guildBossId: saved.params.guildsecret.boss_id }],
      } : preview
      if (command === 'execute_tasks') return {
        generation: 5, role, resources: null, inventory: null, historyId: 'guild-history', historyError: null,
        remaining: [], stopReason: null,
        results: [args.dungeonLobby
          ? { task: 'guildsecret', kind: 'completed', done: 1, detail: '已领取开放秘境奖励' }
          : { task: 'guildsecret', kind: 'pending', done: 0, detail: '开启请求结果未知，未重发' }],
      }
      return normal(command, args)
    })
    await mountApp()
    await vi.advanceTimersByTimeAsync(1500)
    root.querySelector<HTMLButtonElement>('nav button[title="日常副本"]')!.click(); await settle()
    const row = root.querySelector<HTMLElement>('[data-dungeon-key="guildsecret"]')!
    row.querySelector<HTMLButtonElement>('.task-name')!.click(); await settle()
    return { row, changeRole: () => { selectedRole = { ...role, rid: 9, name: 'Other guild fixture' } } }
  }

  it('quotes shared vitality and sends the one-use token only for the explicitly confirmed role and boss', async () => {
    const { row } = await open()
    const begin = button('开启公会秘境')
    begin.click(); begin.click(); await settle()
    expect(calls('preview_manual_task_spending')).toEqual([['preview_manual_task_spending', { input: { kind: 'foreground', ...scope } }]])
    expect(root.textContent).toContain('Guild fixture · ns_300')
    expect(root.textContent).toContain('秘境正義主教 · 普通1（91001）')
    expect(root.textContent).toContain('消耗公会共享活跃 1,500 点')
    expect(root.textContent).not.toContain('可能消费，金额取决于剩余次数和游戏价格')
    expect(calls('execute_tasks')).toEqual([])
    const confirm = button('确认开启')
    confirm.click(); confirm.click(); await settle()
    expect(calls('execute_tasks')).toEqual([['execute_tasks', { ...scope, spendToken: 'guild-preview', ...progressArgument }]])
    expect(row.textContent).toContain('开启请求结果未知，未重发')
    expect(row.textContent).toContain('待核实')
    expect(calls('save_task_parameters')).toEqual([])
  })

  it('keeps ordinary lobby runs free of shared vitality authorization even if opening is configured', async () => {
    const { row } = await open()
    value('input[aria-label="搜索副本任务"]', '公會秘境'); await settle()
    button('运行当前筛选').click(); await settle()
    row.querySelector<HTMLButtonElement>('button[aria-label]')!.click(); await settle()
    button('单独执行').click(); await settle()
    expect(calls('execute_tasks')).toEqual(Array.from({ length: 3 }, () => ['execute_tasks', { ...scope, dungeonLobby: true, ...progressArgument }]))
    expect(calls('preview_manual_task_spending')).toEqual([])
  })

  it('runs an already open guild secret from each weekly single-task entry without starting one', async () => {
    await open()
    root.querySelector<HTMLButtonElement>('nav button[title="周活动"]')!.click(); await settle()
    value('input[aria-label="搜索周活动"]', 'guildsecret'); await settle()
    const row = root.querySelector<HTMLElement>('[data-weekly-key="guildsecret"]')!
    button('运行当前筛选').click(); await settle()
    row.querySelector<HTMLInputElement>('input')!.click(); await settle()
    button('运行勾选项 (1)').click(); await settle()
    row.querySelector<HTMLButtonElement>('button[aria-label]')!.click(); await settle()
    row.querySelector<HTMLButtonElement>('.task-name')!.click(); await settle()
    button('单独执行').click(); await settle()
    expect(calls('execute_tasks')).toEqual(Array.from({ length: 4 }, () => ['execute_tasks', { ...scope, dungeonLobby: true, ...progressArgument }]))
    expect(calls('preview_manual_task_spending')).toEqual([])
    expect(row.textContent).toContain('已领取开放秘境奖励')
  })

  it('keeps opening out of a mixed weekly run and reports a separately confirmed opening in the weekly row', async () => {
    await open()
    root.querySelector<HTMLButtonElement>('nav button[title="周活动"]')!.click(); await settle()
    const row = root.querySelector<HTMLElement>('[data-weekly-key="guildsecret"]')!
    root.querySelector<HTMLInputElement>('[data-weekly-key="guildbox"] input')!.click()
    row.querySelector<HTMLInputElement>('input')!.click(); await settle()
    button('运行勾选项 (2)').click(); await settle()
    expect(calls('execute_tasks')).toEqual([['execute_tasks', { ...scope, keys: ['guildbox', 'guildsecret'], dungeonLobby: true, ...progressArgument }]])
    expect(calls('preview_manual_task_spending')).toEqual([])
    row.querySelector<HTMLButtonElement>('.task-name')!.click(); await settle()
    button('开启公会秘境').click(); await settle()
    expect(calls('execute_tasks')).toHaveLength(1)
    button('确认开启').click(); await settle()
    expect(calls('execute_tasks')[1]).toEqual(['execute_tasks', { ...scope, spendToken: 'guild-preview', ...progressArgument }])
    expect(row.textContent).toContain('开启请求结果未知，未重发')
  })

  it('expires confirmations after cancellation, settings changes, or a role switch', async () => {
    const { changeRole } = await open()
    button('开启公会秘境').click(); await settle()
    const cancelled = button('确认开启')
    button('取消').click(); await settle()
    button('开启公会秘境').click(); await settle()
    cancelled.click(); await settle()
    expect(calls('execute_tasks')).toEqual([])
    const staleSettings = button('确认开启')
    applySettings({ ...cloneSettings(settingsState.value), revision: 'guild-updated' })
    staleSettings.click(); await settle()
    expect(button('确认开启')).toBeUndefined()
    button('开启公会秘境').click(); await settle()
    const staleRole = button('确认开启')
    changeRole(); await vi.advanceTimersByTimeAsync(1500); await settle()
    staleRole.click(); await settle()
    expect(button('确认开启')).toBeUndefined()
    expect(calls('execute_tasks')).toEqual([])
  })

  it.each([
    ['another boss', { ...quote, items: [{ ...quote.items[0], guildBossId: 91002 }] }],
    ['another price', { ...quote, items: [{ ...quote.items[0], guildVitality: 1501 }] }],
    ['an unexpected free quote', { token: null, items: [] }],
  ])('refuses %s rather than sending without the displayed authorization', async (_, preview) => {
    await open('local', true, preview)
    button('开启公会秘境').click(); await settle()
    expect(button('确认开启')).toBeUndefined()
    expect(calls('execute_tasks')).toEqual([])
  })

  it('does not request opening without the saved shared-vitality permission', async () => {
    await open('local', false)
    expect(button('开启公会秘境').disabled).toBe(true)
    button('开启公会秘境').click(); await settle()
    expect(calls('preview_manual_task_spending')).toEqual([])
    expect(calls('execute_tasks')).toEqual([])
  })

  it('uses the named boss selector without executing or authorizing an unsaved draft', async () => {
    await open()
    const chooser = root.querySelector<HTMLSelectElement>('select[aria-label="领主"]')!
    expect(chooser.value).toBe('91001')
    expect(chooser.selectedOptions[0].textContent).toBe('秘境正義主教 · 普通1')
    chooser.value = '91002'; chooser.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    expect(button('开启公会秘境').disabled).toBe(true)
    button('开启公会秘境').click(); await settle()
    expect(calls('preview_manual_task_spending')).toEqual([])
    button('保存参数').closest('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(calls('save_task_parameters')).toEqual([['save_task_parameters', {
      revision: scope.revision, key: 'guildsecret', patch: { boss_id: 91002, start: true, dry_run: false, allow_guild_spend: true },
    }]])
    expect(calls('execute_tasks')).toEqual([])
    button('开启公会秘境').click(); await settle()
    expect(calls('preview_manual_task_spending')).toEqual([['preview_manual_task_spending', {
      input: { kind: 'foreground', ...scope, revision: 'guild-settings-updated' },
    }]])
    expect(root.textContent).toContain('秘境正義主教 · 普通2（91002）')
  })

  it('uses the same shared-vitality confirmation from the task center single-run button', async () => {
    await open()
    root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
    root.querySelector<HTMLButtonElement>('[data-task-key="guildsecret"] .task-name')!.click(); await settle()
    button('单独执行').click(); await settle()
    expect(calls('preview_manual_task_spending')).toEqual([['preview_manual_task_spending', { input: { kind: 'foreground', ...scope } }]])
    button('确认开启').click(); await settle()
    expect(calls('execute_tasks')).toEqual([['execute_tasks', { ...scope, spendToken: quote.token, ...progressArgument }]])
  })
})

describe('overview resource and inventory refresh', () => {
  const role = { rid: 7, serverId: 'ns_300', name: 'Refresh fixture', level: 70 }
  const saved = { ...cloneSettings(baseline), revision: 'refresh-fixture', selected: ['sign'] }
  let session: LoginSnapshot
  let holdsSessions: boolean
  let resolveRefresh: (batch: TaskBatch) => void
  let rejectRefresh: (error: string) => void
  const calls = (name: string) => native.invoke.mock.calls.filter(([command]) => command === name)
  const tick = async () => { await vi.advanceTimersByTimeAsync(1500); await settle() }
  const result = (): TaskBatch => ({
    role, generation: 5, remaining: [], historyId: 'fixture-refresh', historyError: null, stopReason: null,
    resources: {
      role, generation: 5, observedAt: '2026-11-19T00:00:00Z', serverTime: 0, sequence: 0, querySequence: 0,
      source: 'sessionPush', kind: 'queried', fields: [{ key: 'coin', label: '刷新测试铜币', value: 100 }],
    },
    inventory: {
      role, generation: 5, epoch: 2, observedAt: '2026-11-19T00:00:00Z', requestedPages: 1, minQuantity: 1,
      pages: [{ page: 1, label: '材料', capacity: 30, openTimes: 0, instances: 1, packets: 1 }],
      items: [{ page: 1, baseId: 12, name: '刷新测试道具', quantity: 3, instances: 1 }],
    },
    results: [{ task: 'bag', kind: 'queried', done: 0, detail: '核对背包' }],
  })
  beforeEach(() => {
    const normal = native.invoke.getMockImplementation()!
    session = { ...login, generation: 5, connected: true, account: 'refresh', channel: 'gjx', selected: role, inventoryEpoch: 2 }
    holdsSessions = false
    native.invoke.mockImplementation(async (command, args) => {
      if (command === 'core_status') return { ...await normal(command), executableTaskKeys: ['resources', 'bag'] }
      if (command === 'workspace_settings') return cloneSettings(saved)
      if (command === 'login_snapshot') return { ...session }
      if (command === 'account_batch_snapshot') return { ...await normal(command), holdsSessions }
      if (command === 'query_activity_snapshot') return { role, generation: 5, activities: [] }
      if (command === 'execute_tasks') return new Promise<TaskBatch>((resolve, reject) => { resolveRefresh = resolve; rejectRefresh = reject })
      if (command === 'cancel_login') return
      return normal(command, args)
    })
  })

  it('pins both read-only keys to the connected role, displays both results, and preserves task selection', async () => {
    holdsSessions = true
    await mountApp()
    expect(button('刷新资源/背包').disabled).toBe(true)
    await tick()
    expect(button('刷新资源/背包').disabled).toBe(true)
    holdsSessions = false
    await tick()
    expect(button('刷新资源/背包').disabled).toBe(false)
    button('刷新资源/背包').click(); button('刷新资源/背包').click(); await settle()
    expect(calls('execute_tasks')).toEqual([
      ['execute_tasks', { keys: ['resources', 'bag'], generation: 5, rid: 7, serverId: 'ns_300', revision: 'refresh-fixture' }],
    ])
    expect(button('停止刷新')).toBeTruthy()
    resolveRefresh(result()); await settle()
    expect(root.querySelector('.task-resources')?.textContent).toContain('刷新测试铜币')
    button('背包道具').click(); await settle()
    expect(root.querySelector('.task-inventory [data-row-keys]')?.getAttribute('data-row-keys')).toBe('1:12')
    session.inventoryEpoch = 3; await tick()
    expect(root.querySelector('.task-inventory')).toBeNull()
    button('资源面板').click(); await settle()
    expect(root.querySelector('.task-resources')?.textContent).toContain('刷新测试铜币')
    expect(settingsState.value.selected).toEqual(['sign'])
    expect(native.invoke.mock.calls.some(([name]) => name.startsWith('save_'))).toBe(false)
  })

  it('keeps the confirmed resources when a stop leaves the bag unread, and sends cancellation once', async () => {
    await mountApp(); await tick()
    button('刷新资源/背包').click(); await settle()
    button('停止刷新').click(); button('停止刷新').click(); await settle()
    expect(calls('cancel_login')).toHaveLength(1)
    resolveRefresh({ ...result(), inventory: null, results: [], remaining: ['bag'], stopReason: '已停止，背包未读取' }); await settle()
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('背包未读取')
    expect(root.querySelector('.task-resources')?.textContent).toContain('刷新测试铜币')
    button('背包道具').click(); await settle()
    expect(root.querySelector('.task-inventory')).toBeNull()
  })

  it('does not reveal an old result after the account changes during a pending refresh', async () => {
    await mountApp(); await tick()
    button('刷新资源/背包').click(); await settle()
    session.account = 'new-account'; await tick()
    resolveRefresh(result()); await settle()
    expect(button('查看结果')).toBeUndefined()
    expect(root.querySelector('.task-resources')).toBeNull()
    expect(root.querySelector('.task-inventory')).toBeNull()
  })

  it('shows a rejected read without using the previous successful snapshot', async () => {
    await mountApp(); await tick()
    button('刷新资源/背包').click(); await settle()
    resolveRefresh(result()); await settle()
    expect(root.querySelector('.task-resources')?.textContent).toContain('刷新测试铜币')
    button('刷新资源/背包').click(); await settle()
    rejectRefresh('当前无法读取资源'); await settle()
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('当前无法读取资源')
    expect(root.querySelector('.task-resources')).toBeNull()
  })
})

it('starts daily from one click with current role and inline options, cancels once, and reports an unresolved write', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'manual-daily-fixture', selected: ['sign'] }
  saved.care.dispatch = { diamond_refresh: true }
  const role = { rid: 7, serverId: 'ns_300', name: 'Manual fixture', level: 70 }
  let generation = 5
  let resolveDaily!: (result: unknown) => void
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), manualDaily: true }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation, account: 'manual-fixture', channel: 'gjx', connected: true, selected: role }
    if (command === 'query_activity_snapshot') return { role, generation, activities: [] }
    if (command === 'execute_manual_daily') return new Promise(resolve => { resolveDaily = resolve })
    if (command === 'cancel_login') return
    return normal(command, args)
  })
  await mountApp(); await vi.advanceTimersByTimeAsync(1500); await settle()
  const checkbox = () => [...root.querySelectorAll('label')].find(label => label.textContent === '派遣钻刷')!.querySelector('input')!
  expect(checkbox().checked).toBe(true)
  generation = 6
  await vi.advanceTimersByTimeAsync(1500); await settle()
  applySettings({ ...cloneSettings(saved), revision: 'manual-daily-updated' }); await settle()
  checkbox().click(); await settle()
  expect(native.invoke.mock.calls.some(([name]) => name === 'execute_manual_daily')).toBe(false)
  const start = button('一键日常')
  start.click(); start.click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'execute_manual_daily')).toEqual([
    ['execute_manual_daily', { generation: 6, rid: 7, serverId: 'ns_300', revision: 'manual-daily-updated', dispatchRefreshDiamonds: false }],
  ])
  dailyStep({ rid: 7, serverId: 'ns_300', roleName: role.name, task: 'goldtouch', phase: 'started', detail: '开始检查并执行' })
  await settle()
  expect(button('停止日常')).toBeTruthy()
  expect(root.querySelector('.recent-row')?.textContent).toContain('Manual fixture · ns_300 · 7 · 开始检查并执行')
  button('停止日常').click(); button('停止日常').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'cancel_login')).toHaveLength(1)
  expect(button('正在停止日常').disabled).toBe(true)
  resolveDaily({
    generation: 6, role, resources: null, inventory: null, historyId: 'manual-daily', historyError: null,
    remaining: ['hangji'], stopReason: '交易结果待核实，未重发',
    results: [{ task: 'goldtouch', kind: 'pending', done: 0, detail: '免费点金结果未知' }],
  })
  await settle()
  expect(root.textContent).toContain('交易结果待核实，未重发')
  expect(root.querySelector('.history-outcome')).toBeNull()
  button('日常结果').click(); await settle()
  expect(root.textContent).toContain('免费点金结果未知')
  expect(root.querySelector('.history-outcome .task-outcome')?.textContent).toContain('待核实')
  expect(root.querySelector('.history-outcome .task-outcome')?.textContent).not.toContain('待领取')
  expect(root.textContent).toContain('未结清：')
  expect(root.textContent).not.toContain('全部完成')
  expect(settingsState.value.selected).toEqual(['sign'])
  expect(settingsState.value.care.dispatch).toEqual({ diamond_refresh: true })
  expect(native.invoke.mock.calls.some(([name]) => name.startsWith('save_'))).toBe(false)
  generation = 7
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(button('日常结果')).toBeUndefined()
})

it.each([
  ['loadingActivities', 'run'],
  ['checkingPolicy', 'run'],
  ['checkingPolicy', 'cancel'],
  ['loadingActivities', 'role changed'],
])('queues one-click daily behind a background read in %s: %s', async (readPhase, outcome) => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'queued-daily', selected: ['sign'], activityDiscoveryEnabled: true }
  const role = { rid: 7, serverId: 'ns_300', name: 'Queued role', level: 70 }
  let generation = 5
  let phase = 'idle'
  let finishRead!: (result: unknown) => void
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), manualDaily: true }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation, phase, account: 'fixture', channel: 'gjx', connected: true, selected: role }
    if (command === 'query_activity_snapshot' && !finishRead) {
      phase = readPhase
      return new Promise(resolve => { finishRead = resolve })
    }
    if (command === 'execute_manual_daily') return {
      generation, role, resources: null, inventory: null, historyId: 'queued', historyError: null,
      remaining: [], stopReason: null, results: [],
    }
    return normal(command, args)
  })
  await mountApp(); await vi.advanceTimersByTimeAsync(3000); await settle()
  expect(finishRead).toBeTypeOf('function')
  expect(button('一键日常').disabled).toBe(false)
  button('一键日常').click(); await settle()
  const sends = () => native.invoke.mock.calls.filter(([name]) => name === 'execute_manual_daily')
  expect(sends()).toHaveLength(0)
  expect(button('取消等待')).toBeTruthy()
  if (outcome === 'cancel') {
    button('取消等待').click(); await settle()
    expect(native.invoke.mock.calls.some(([name]) => name === 'cancel_login')).toBe(false)
  }
  if (outcome === 'role changed') {
    generation++
    await vi.advanceTimersByTimeAsync(1500); await settle()
  }
  phase = 'idle'
  finishRead({ role, generation: 5, activities: [], serverTime: 1793621913 }); await settle()
  expect(sends()).toHaveLength(outcome === 'run' ? 1 : 0)
  if (outcome === 'run') expect(sends()[0]?.[1]).toMatchObject({ generation: 5, rid: role.rid, serverId: role.serverId, revision: saved.revision })
})

it.each(['older poll', 'older task readback', 'older failure'] as const)(
  'starts the next Daily for the new role despite an %s',
  async stale => {
    const normal = native.invoke.getMockImplementation()!
    const saved = { ...cloneSettings(baseline), revision: 'role-switch-daily', activityDiscoveryEnabled: false }
    const before = { rid: 7, serverId: 'ns_300', name: 'Before Daily', level: 70 }
    const after = { rid: 8, serverId: 'ns_301', name: 'After Daily', level: 70 }
    const snapshot = (generation: number, selected: typeof before): LoginSnapshot => ({
      ...login, generation, account: 'fixture', channel: 'gjx', connected: true, selected, roles: [before, after],
    })
    let reads = 0, dailyRuns = 0
    let releaseOld!: () => void
    native.invoke.mockImplementation(async (command, args) => {
      if (command === 'core_status') return { ...await normal(command), manualDaily: true }
      if (command === 'workspace_settings') return cloneSettings(saved)
      if (command === 'login_snapshot') {
        reads++
        if (reads === 1) return snapshot(5, before)
        if (reads === 2) return new Promise<LoginSnapshot>((resolve, reject) => {
          releaseOld = () => stale === 'older failure' ? reject('旧状态未读到') : resolve(snapshot(5, before))
        })
        return snapshot(6, after)
      }
      if (command === 'execute_manual_daily') {
        const role = ++dailyRuns === 1 && stale === 'older task readback' ? before : after
        return { generation: role === before ? 5 : 6, role, results: [], remaining: [], stopReason: null }
      }
      return normal(command, args)
    })
    await mountApp(); await vi.advanceTimersByTimeAsync(1500); await settle()
    if (stale === 'older task readback') {
      button('一键日常').click(); await settle()
    } else {
      await vi.advanceTimersByTimeAsync(1500); await settle()
    }
    expect(releaseOld).toBeTypeOf('function')
    await vi.advanceTimersByTimeAsync(1500); await settle()
    expect(root.textContent).toContain('After Daily · ns_301')
    releaseOld(); await settle()
    expect(root.textContent).toContain('After Daily · ns_301')
    expect(button('一键日常').disabled).toBe(false)
    button('一键日常').click(); await settle()
    const calls = native.invoke.mock.calls.filter(([name]) => name === 'execute_manual_daily')
    expect(calls).toHaveLength(stale === 'older task readback' ? 2 : 1)
    expect(calls.at(-1)?.[1]).toMatchObject({ generation: 6, rid: after.rid, serverId: after.serverId, revision: saved.revision })
  },
)

it('clicks Daily for the newly connected role immediately after returning from Accounts', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'connected-role-daily', activityDiscoveryEnabled: false }
  const before = { rid: 7, serverId: 'ns_300', name: 'Before connection', level: 70 }
  const after = { rid: 8, serverId: 'ns_301', name: 'After connection', level: 70 }
  const original: LoginSnapshot = {
    ...login, generation: 5, account: 'fixture', channel: 'gjx', connected: true, selected: before, roles: [before, after],
  }
  const connected: LoginSnapshot = { ...original, generation: 6, selected: after }
  let reads = 0
  let releaseOld!: () => void
  let failedRead = false
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), manualDaily: true }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') {
      if (++reads === 2) return new Promise<LoginSnapshot>(resolve => { releaseOld = () => resolve(original) })
      if (reads > 2 && failedRead) throw '状态暂时未读到'
      return original
    }
    if (command === 'enter_login_role') return connected
    if (command === 'execute_manual_daily') return {
      generation: connected.generation, role: after, results: [], remaining: [], stopReason: null,
    }
    return normal(command, args)
  })
  await mountApp(); await vi.advanceTimersByTimeAsync(3000); await settle()
  expect(releaseOld).toBeTypeOf('function')
  root.querySelector<HTMLButtonElement>('nav button[title="账号管理"]')!.click(); await settle()
  button(after.name).click(); await settle()
  button('连接角色').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'enter_login_role')).toEqual([
    ['enter_login_role', { generation: 5, rid: 8, serverId: 'ns_301' }],
  ])
  const activeRole = () => root.querySelector('.zone-connections .instrument-line strong')?.textContent
  root.querySelector<HTMLButtonElement>('nav button[title="概览"]')!.click(); await settle()
  expect(activeRole()).toContain('After connection · ns_301')
  releaseOld(); await settle()
  expect(activeRole()).toContain('After connection · ns_301')
  failedRead = true
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(activeRole()).toContain('After connection · ns_301')
  button('一键日常').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'execute_manual_daily')).toEqual([
    ['execute_manual_daily', { generation: 6, rid: 8, serverId: 'ns_301', revision: saved.revision, dispatchRefreshDiamonds: true }],
  ])
})

it('runs one-click daily from the dungeon lobby and shows a role-scoped refusal', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'lobby-manual-daily', selected: ['sign'] }
  saved.care.dispatch = { diamond_refresh: true }
  const role = { rid: 7, serverId: 'ns_300', name: 'Lobby daily fixture', level: 70 }
  let generation = 5
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), manualDaily: true }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation, connected: true, selected: role }
    if (command === 'query_activity_snapshot') return { role, generation, activities: [] }
    if (command === 'execute_manual_daily') throw '当前角色有待核实结果，未启动日常'
    return normal(command, args)
  })
  await mountApp(); await vi.advanceTimersByTimeAsync(1500); await settle()
  root.querySelector<HTMLButtonElement>('nav button[title="日常副本"]')!.click(); await settle()
  expect(root.textContent).toContain('Lobby daily fixture · ns_300')
  const dispatch = [...root.querySelectorAll('label')].find(label => label.textContent === '派遣钻刷')!.querySelector('input')!
  expect(dispatch.checked).toBe(true)
  dispatch.click(); await settle()
  button('一键日常').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'execute_manual_daily')).toEqual([
    ['execute_manual_daily', { generation: 5, rid: 7, serverId: 'ns_300', revision: 'lobby-manual-daily', dispatchRefreshDiamonds: false }],
  ])
  const alert = () => root.querySelector('main [role="alert"]')?.textContent
  expect(alert()).toBe('当前角色有待核实结果，未启动日常')
  expect(button('日常结果')).toBeUndefined()
  expect(settingsState.value.care.dispatch).toEqual({ diamond_refresh: true })
  expect(native.invoke.mock.calls.some(([name]) => name === 'execute_tasks' || name.startsWith('save_'))).toBe(false)
  generation = 6
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(alert()).toBeUndefined()
})

it('advances foreground task progress only for the current invocation and keeps late steps out of a rerun', async () => {
  const normal = native.invoke.getMockImplementation()!
  const keys = ['sign', 'mail']
  const saved = { ...cloneSettings(baseline), revision: 'foreground-progress', selected: keys }
  const role = { rid: 7, serverId: 'ns_300', name: 'Same role', level: 70 }
  let generation = 5
  let finish!: (result: TaskBatch) => void
  const result = (): TaskBatch => ({
    role, generation, resources: null, results: [], remaining: [], stopReason: null,
    historyError: null, historyId: null, inventory: null,
  })
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), executableTaskKeys: keys }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation, connected: true, selected: role }
    if (command === 'query_activity_snapshot') return { role, generation, activities: [] }
    if (command === 'execute_tasks') return new Promise<TaskBatch>(resolve => { finish = resolve })
    return normal(command, args)
  })
  const sent = () => native.invoke.mock.calls.filter(([name]) => name === 'execute_tasks').map(([, args]) => args)
  const step = { rid: role.rid, serverId: role.serverId, roleName: role.name, detail: '原结果' }
  await mountApp()
  await vi.advanceTimersByTimeAsync(1500); await settle()
  root.querySelector<HTMLButtonElement>('nav button[title="任务中心"]')!.click(); await settle()
  button('执行所选').click(); await settle()
  const firstId = sent()[0].progressId
  expect(firstId).toEqual(progressArgument.progressId)
  expect(foregroundProgress()).toBe('正在准备 2 项任务')
  dailyStep({ ...step, task: 'sign', taskIndex: 1, phase: 'started' }) // Same-role multi-open event.
  dailyStep({ ...step, task: 'sign', taskIndex: 1, phase: 'started', rid: 8, progressId: firstId })
  await settle()
  expect(foregroundProgress()).toBe('正在准备 2 项任务')
  dailyStep({ ...step, task: 'mail', taskIndex: 0, phase: 'started', progressId: firstId })
  await settle()
  expect(foregroundProgress()).toBe('1 / 2 · 郵件 · 正在执行')
  dailyStep({ ...step, task: 'sign', taskIndex: 1, phase: 'pending', progressId: firstId })
  dailyStep({ ...step, task: 'sign', taskIndex: 1, phase: 'started', progressId: firstId })
  dailyStep({ ...step, task: 'mail', taskIndex: 0, phase: 'completed', progressId: firstId })
  await settle()
  expect(foregroundProgress()).toBe('2 / 2 · 每日簽到 · 待核实')
  finish(result()); await settle()
  expect(foregroundProgress()).toBeUndefined()

  button('执行所选').click(); await settle()
  const secondId = sent()[1].progressId
  expect(secondId).not.toBe(firstId)
  dailyStep({ ...step, task: 'sign', taskIndex: 1, phase: 'completed', progressId: firstId })
  dailyStep({ ...step, task: 'mail', phase: 'started', progressId: secondId })
  await settle()
  expect(foregroundProgress()).toBe('正在准备 2 项任务')
  dailyStep({ ...step, task: 'mail', taskIndex: 0, phase: 'started', progressId: secondId })
  await settle()
  expect(foregroundProgress()).toContain('正在执行')
  generation++
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(foregroundProgress()).toBeUndefined()
  finish(result()); await settle()
  expect(sent()).toHaveLength(2)
  expect(native.invoke.mock.calls.some(([name]) => name.startsWith('save_'))).toBe(false)
})

it('keeps same-name batch roles distinct in ordered step logs without running or settling anything from an event', async () => {
  await mountApp()
  const initialCalls = native.invoke.mock.calls.length
  const open = { rid: 7, serverId: 'ns_300', roleName: '同名角色', task: 'goldtouch' }
  dailyStep({ ...open, phase: 'started', detail: '开始检查并执行' })
  dailyStep({ ...open, rid: 8, phase: 'completed', detail: '免费点金独立确认 1 次' })
  dailyStep({ ...open, phase: 'pending', detail: '原结果待核实，未重发' })
  await settle()
  const calls = native.invoke.mock.calls.slice(initialCalls)
  expect(calls.map(([name]) => name)).toEqual(['append_session_log'])
  expect(calls[0]![1].rows).toMatchObject([
    { name: expect.stringMatching(/ · 开始$/), state: 'warning', detail: '同名角色 · ns_300 · 7 · 开始检查并执行' },
    { name: expect.stringMatching(/ · 已完成$/), state: 'success', detail: '同名角色 · ns_300 · 8 · 免费点金独立确认 1 次' },
    { name: expect.stringMatching(/ · 待核实$/), state: 'warning', detail: '同名角色 · ns_300 · 7 · 原结果待核实，未重发' },
  ])
  expect(root.querySelector('.recent-row')?.textContent).toContain('原结果待核实，未重发')
  root.querySelector<HTMLButtonElement>('nav button[title="执行记录"]')!.click(); await settle()
  button('本次会话').click(); await settle()
  const normal = native.invoke.getMockImplementation()!
  native.invoke.mockImplementation((name, ...args) => name === 'export_session_log' ? Promise.resolve(true) : normal(name, ...args))
  button('保存日志').click(); await settle()
  const exported = native.invoke.mock.calls.find(([name]) => name === 'export_session_log')?.[1].rows
  expect(exported.slice(-3)).toEqual(calls[0]![1].rows)
  button('清空日志').click(); await settle()
  expect(root.textContent).toContain('当前会话尚无操作记录')
  expect(native.invoke.mock.calls.filter(([name]) => name === 'append_session_log')).toHaveLength(2)
})

it('previews saved activity rewards before sending the one-time confirmation, then retains an unresolved result', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'activity-claim', selected: ['sign'] }
  saved.params.actclaim = { dry_run: true, bids: [101] }
  const role = { rid: 7, serverId: 'ns_300', name: 'Activity reward fixture', level: 70 }
  let generation = 5
  let activityEpoch = 4
  let finish!: (result: TaskBatch) => void
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), executableTaskKeys: ['actclaim'] }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation, connected: true, selected: role, activityEpoch }
    if (command === 'query_activity_snapshot') return { role, generation, epoch: activityEpoch, activities: [] }
    if (command === 'preview_activity_claims') {
      const previewOnly = args?.revision === saved.revision
      return { previewOnly, token: previewOnly ? null : 'activity-preview-token', rows: [{ bid: 101, title: '当前活动奖励', available: 3 }] }
    }
    if (command === 'execute_tasks') return new Promise<TaskBatch>(resolve => { finish = resolve })
    if (command === 'cancel_login') return
    return normal(command, args)
  })
  await mountApp(); await vi.advanceTimersByTimeAsync(1500); await settle()
  root.querySelector<HTMLButtonElement>('nav button[title="活动"]')!.click(); await settle()
  button('领取可用奖励').click(); await settle()
  expect(root.textContent).toContain('只查看，未领取')
  expect(root.textContent).toContain('当前活动奖励（101） · 3 项')
  expect(button('确认领奖')).toBeUndefined()
  expect(native.invoke.mock.calls.find(([name]) => name === 'preview_activity_claims')).toEqual([
    'preview_activity_claims', { generation: 5, rid: 7, serverId: 'ns_300', revision: 'activity-claim', requestId: expect.any(String) },
  ])
  const sent = () => native.invoke.mock.calls.filter(([name]) => name === 'execute_tasks')
  expect(sent()).toEqual([])
  button('关闭').click(); await settle()
  expect(sent()).toEqual([])
  button('领取可用奖励').click(); await settle()
  const next = cloneSettings(saved)
  next.params.actclaim.dry_run = false
  applySettings({ ...next, revision: 'activity-claim-ready' }); await settle()
  expect(button('确认领奖')).toBeUndefined()
  button('领取可用奖励').click(); await settle()
  const staleConfirm = button('确认领奖')
  expect(staleConfirm).toBeDefined()
  activityEpoch = 5
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(button('确认领奖')).toBeUndefined()
  expect(sent()).toEqual([])
  button('领取可用奖励').click(); await settle()
  expect(root.textContent).toContain('当前活动奖励（101） · 3 项')
  staleConfirm.click(); await settle()
  expect(sent()).toEqual([])
  button('确认领奖').click(); button('确认领奖').click(); await settle()
  expect(sent()).toEqual([['execute_tasks', { keys: ['actclaim'], generation: 5, rid: 7, serverId: 'ns_300', revision: 'activity-claim-ready', activityClaimToken: 'activity-preview-token' }]])
  button('停止领奖').click(); button('停止领奖').click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'cancel_login')).toHaveLength(1)
  finish({
    role, generation, resources: null, inventory: null, historyId: 'activity-history', historyError: null,
    remaining: [], stopReason: '活动结果待核实，未重发',
    results: [{ task: 'actclaim', kind: 'pending', done: 0, detail: '已发送的奖励结果未知' }],
  })
  await settle()
  expect(root.textContent).toContain('活动结果待核实，未重发')
  expect(root.querySelector('.task-outcome')?.textContent).toContain('待核实')
  expect(settingsState.value.params.actclaim).toEqual({ dry_run: false, bids: [101] })
  expect(native.invoke.mock.calls.some(([name]) => name.startsWith('save_'))).toBe(false)
  expect(native.invoke.mock.calls.some(([name,args]) => name === 'query_activity_snapshot' && args.force)).toBe(false)
  generation = 6
  await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(root.textContent).not.toContain('活动结果待核实，未重发')
  expect(root.querySelector('.task-outcome')).toBeNull()
})

it('stops only the current activity reward preview and never executes an empty reward list', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'activity-preview-stop', selected: ['sign'] }
  const role = { rid: 7, serverId: 'ns_300', name: 'Preview stop fixture', level: 70 }
  const previewResolvers: ((result: unknown) => void)[] = []
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), executableTaskKeys: ['actclaim'] }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, connected: true, selected: role, activityEpoch: 4 }
    if (command === 'query_activity_snapshot') return { role, generation: login.generation, epoch: 4, activities: [] }
    if (command === 'preview_activity_claims') return new Promise(resolve => { previewResolvers.push(resolve) })
    if (command === 'stop_foreground_request') return true
    return normal(command, args)
  })
  await mountApp(); await vi.advanceTimersByTimeAsync(1500); await settle()
  root.querySelector<HTMLButtonElement>('nav button[title="活动"]')!.click(); await settle()
  button('领取可用奖励').click(); await settle()
  expect(root.textContent).toContain('正在读取可领取的活动奖励')
  const requestId = native.invoke.mock.calls.find(([name]) => name === 'preview_activity_claims')?.[1]?.requestId
  expect(requestId).toEqual(expect.any(String))
  const staleStop = button('停止预览')
  staleStop.click(); staleStop.click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'stop_foreground_request')).toEqual([['stop_foreground_request', { requestId }]])
  previewResolvers[0]({ previewOnly: false, token: 'stopped-token', rows: [{ bid: 101, title: '停掉的奖励', available: 3 }] })
  await settle()
  expect(button('确认领奖')).toBeUndefined()
  expect(root.textContent).not.toContain('停掉的奖励')
  button('领取可用奖励').click(); await settle()
  staleStop.click(); await settle()
  expect(native.invoke.mock.calls.filter(([name]) => name === 'stop_foreground_request')).toHaveLength(1)
  previewResolvers[1]({ previewOnly: false, token: null, rows: [] })
  await settle()
  expect(root.textContent).toContain('当前没有可领取的活动奖励')
  expect(button('确认领奖')).toBeUndefined()
  expect(native.invoke.mock.calls.some(([name]) => name === 'execute_tasks' || name === 'cancel_login')).toBe(false)
})

it('previews the entire selected activity cadence and never confirms a response outside it', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'cadence-claim', selected: ['sign'] }
  saved.params.actclaim = { bids: [101, 102, 203] }
  const role = { rid: 7, serverId: 'ns_300', name: 'Cadence claim fixture', level: 70 }
  const event = { campId: 1, panelType: 16, cliType: 0, subtitle: '', rule: '', timeLabel: '', remainingSeconds: 0, endsAt: null }
  let generation = 5, malformed = true
  const catalog = { role, epoch: 4, observedAt: '2026-11-20T12:00:00Z', serverTime: 1795137600, activities: [
    { ...event, bid: 101, title: '活动甲', claimable: 1 }, { ...event, bid: 102, title: '活动乙', claimable: 0 },
    { ...event, bid: 203, title: '活动丙', claimable: 1 },
  ], cadenceByBid: { 101: 'weekly', 102: 'weekly', 203: 'daily' } }
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), executableTaskKeys: ['actclaim'] }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation, connected: true, selected: role, activityEpoch: 4 }
    if (command === 'query_activity_snapshot') return { ...catalog, generation }
    if (command === 'preview_activity_claims') return { previewOnly: false, token: 'cadence-token', rows: [
      malformed ? { bid: 203, title: '活动丙', available: 1 } : { bid: 102, title: '活动乙', available: 1 },
    ] }
    if (command === 'execute_tasks') return { role, generation, resources: null, inventory: null, historyId: 'cadence-history', historyError: null,
      remaining: [], stopReason: null, results: [{ task: 'actclaim', kind: 'completed', done: 1, detail: '已确认领取一项' }] }
    return normal(command, args)
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="活动"]')!.click()
  for (let index = 0; index < 3 && !root.querySelector('[data-row-keys]'); index++) {
    await vi.advanceTimersByTimeAsync(1500); await settle()
  }
  const chooser = root.querySelector<HTMLSelectElement>('select[aria-label="活动周期"]')!
  chooser.value = 'weekly'; chooser.dispatchEvent(new Event('change', { bubbles: true }))
  value('input[placeholder="搜索活动"]', '甲'); await settle()
  expect(root.querySelector('[data-row-keys]')?.getAttribute('data-row-keys')).toBe('101')
  button('领取每周活动奖励').click(); await settle()
  const preview = { generation: 5, rid: 7, serverId: 'ns_300', revision: 'cadence-claim', requestedBids: [101, 102], requestId: expect.any(String) }
  expect(native.invoke).toHaveBeenCalledWith('preview_activity_claims', preview)
  expect(root.textContent).toContain('活动预览范围已变化')
  expect(button('确认领奖')).toBeUndefined()
  const sent = () => native.invoke.mock.calls.filter(([name]) => name === 'execute_tasks')
  expect(sent()).toEqual([])
  button('关闭').click(); await settle(); malformed = false
  button('领取每周活动奖励').click(); await settle()
  expect(root.textContent).toContain('活动乙（102） · 1 项')
  const stale = button('确认领奖')
  generation++; await vi.advanceTimersByTimeAsync(1500); await settle()
  expect(button('确认领奖')).toBeUndefined(); stale.click(); await settle()
  expect(sent()).toEqual([])
  for (let index = 0; index < 3 && button('领取每周活动奖励').disabled; index++) {
    await vi.advanceTimersByTimeAsync(1500); await settle()
  }
  expect(button('领取每周活动奖励').disabled).toBe(false)
  button('领取每周活动奖励').click(); await settle()
  button('确认领奖').click(); await settle()
  expect(sent()).toEqual([['execute_tasks', { keys: ['actclaim'], generation: 6, rid: 7, serverId: 'ns_300', revision: 'cadence-claim', activityClaimToken: 'cadence-token' }]])
  expect(native.invoke.mock.calls.filter(([name,args]) => name === 'query_activity_snapshot' && args.force)).toEqual([
    ['query_activity_snapshot', { generation: 6, rid: 7, serverId: 'ns_300', force: true, requestId: expect.any(String) }],
  ])
  expect(settingsState.value.params.actclaim).toEqual({ bids: [101, 102, 203] })
  expect(native.invoke.mock.calls.some(([name]) => name.startsWith('save_'))).toBe(false)
})

it('opens the native preview for the expanded activity only and reads its new status after confirmation', async () => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'single-claim', selected: ['sign'] }
  const role = { rid: 7, serverId: 'ns_300', name: 'Single claim fixture', level: 70 }
  const event = { bid: 101, campId: 1, panelType: 16, cliType: 0, title: '单项活动', subtitle: '', rule: '', timeLabel: '',
    remainingSeconds: 0, endsAt: null, claimable: 1, detailRoute: 'general' }
  const group = { role, generation: 5, epoch: 4, observedAt: '2026-11-20T12:00:00Z', serverTime: 1795137600 }
  let claimed = false
  native.invoke.mockImplementation(async (command, args) => {
    if (command === 'core_status') return { ...await normal(command), executableTaskKeys: ['actclaim'] }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation: 5, connected: true, selected: role, activityEpoch: 4 }
    if (command === 'query_activity_snapshot') return { ...group, activities: [{ ...event, claimable: claimed ? 0 : 1 },
      { ...event, bid: 102, title: '未选活动', claimable: 0, detailRoute: 'unavailable' }],
    }
    if (command === 'query_activity_detail') return { ...group, event, route: 'general', finish: 1, expiresAt: null, cacheAgeSeconds: 0,
      rows: [{ aim: 1, condition: '条件已满足', status: claimed ? '已领取' : '可领取', rewards: [{ bid: 3, name: '钻石', num: 10 }] }], observations: [],
    }
    if (command === 'preview_activity_claims') return { previewOnly: false, token: 'single-token', rows: [{ bid: 101, title: event.title, available: 1 }] }
    if (command === 'execute_tasks') {
      claimed = true
      return { role, generation: 5, resources: null, inventory: null, historyId: 'claimed-history', historyError: null,
        remaining: [], stopReason: null, results: [{ task: 'actclaim', kind: 'completed', done: 1, detail: '已确认领取一项' }] }
    }
    return normal(command, args)
  })
  await mountApp();root.querySelector<HTMLButtonElement>('nav button[title="活动"]')!.click()
  for (let index = 0; index < 3 && !root.querySelector('[aria-label="展开 101"]'); index++) {
    await vi.advanceTimersByTimeAsync(1500); await settle()
  }
  root.querySelector<HTMLButtonElement>('[aria-label="展开 101"]')!.click(); await settle()
  button('领取本活动奖励').click(); await settle()
  expect(native.invoke).toHaveBeenCalledWith('preview_activity_claims', {
    generation: 5, rid: 7, serverId: 'ns_300', revision: 'single-claim', requestedBids: [101], requestId: expect.any(String),
  })
  expect(native.invoke.mock.calls.some(([name]) => name === 'execute_tasks')).toBe(false)
  expect(root.textContent).toContain('单项活动（101） · 1 项')
  button('确认领奖').click(); await settle()
  expect(native.invoke).toHaveBeenCalledWith('query_activity_detail', {
    generation: 5, rid: 7, serverId: 'ns_300', bid: 101, force: true, requestId: expect.any(String),
  })
  expect(root.querySelector('.activity-detail')?.textContent).toContain('已领取')
  expect(button('领取本活动奖励')).toBeUndefined()
})

it.each([
  { bid: 97006, panelType: 112, cliType: 15, detailRoute: 'ailiTrial', title: '阿璃试炼', aim: 2, pending: false },
  { bid: 97060, panelType: 106, cliType: 54, detailRoute: 'treasureDial', title: '夺宝奇兵', aim: 4, pending: true },
] as const)('binds the $title confirmation and readback to a single reward tier', async ({ aim, pending, ...identity }) => {
  const normal = native.invoke.getMockImplementation()!
  const saved = { ...cloneSettings(baseline), revision: 'tier-claim', selected: ['sign'], activityDiscoveryEnabled: false }
  saved.params.actclaim = { bids: [101] }
  const role = { rid: 7, serverId: 'ns_300', name: 'Tier claim fixture', level: 70 }
  const event = { ...identity, campId: 3, subtitle: '', rule: '', timeLabel: '', remainingSeconds: 300, endsAt: 1795137900, claimable: 1 }
  const generation = 6
  const reward = { aim, condition: '进度已达标', status: '可领取', rewards: [{ bid: 8, name: '试炼奖品', num: 12 }] }
  let epoch = 4, claimed = false, wrongAim = true
  native.invoke.mockImplementation(async (command, args) => {
    const group = { role, generation, epoch, serverTime: 1795137600, observedAt: '2026-11-20T01:20:00Z' }
    if (command === 'core_status') return { ...await normal(command), executableTaskKeys: ['actclaim'] }
    if (command === 'workspace_settings') return cloneSettings(saved)
    if (command === 'login_snapshot') return { ...login, generation, connected: true, selected: role, activityEpoch: epoch }
    if (command === 'query_activity_snapshot') return { ...group, activities: [{ ...event, claimable: claimed ? 0 : 1 }] }
    if (command === 'query_activity_detail') return { ...group, event, route: event.detailRoute, finish: 3,
      expiresAt: event.endsAt, cacheAgeSeconds: 0, observations: [],
      rows: [{ ...reward, status: claimed ? '已领取' : '可领取' }, { ...reward, aim: aim + 1, status: '未达成' }] }
    if (command === 'preview_activity_claims') return {
      token: 'exact-tier-token', previewOnly: false,
      rows: [{ ...reward, bid: event.bid, title: event.title, available: 1, aim: wrongAim ? aim + 1 : aim }],
    }
    if (command === 'execute_tasks') {
      if (!pending) { claimed = true; epoch++ }
      return { role, generation, resources: null, inventory: null, historyId: 'tier-history', historyError: null, remaining: [],
        stopReason: pending ? '该档奖励结果待核实，未重发' : null,
        results: [{ task: 'actclaim', kind: pending ? 'pending' : 'completed', done: pending ? 0 : 1, detail: pending ? '结果未知' : '档位已确认领取' }],
      }
    }
    return normal(command, args)
  })
  await mountApp()
  root.querySelector<HTMLButtonElement>('nav button[title="活动"]')!.click()
  await vi.advanceTimersByTimeAsync(1500); await settle()
  root.querySelector<HTMLButtonElement>('button[aria-label="刷新活动"]')!.click(); await settle()
  root.querySelector<HTMLButtonElement>(`[aria-label="展开 ${event.bid}"]`)!.click(); await settle()
  const tierControl = () => root.querySelector<HTMLButtonElement>(`button[aria-label="领取第 ${aim} 档奖励"]`)
  const sent = () => native.invoke.mock.calls.filter(([name]) => name === 'execute_tasks')
  expect(root.querySelectorAll('button[aria-label^="领取第"]')).toHaveLength(1)
  tierControl()!.click(); await settle()
  expect(native.invoke).toHaveBeenCalledWith('preview_activity_claims', {
    generation, rid: role.rid, serverId: role.serverId, revision: 'tier-claim',
    requestedBids: [event.bid], requestedTier: { bid: event.bid, aim }, requestId: expect.any(String),
  })
  expect(root.textContent).toContain('活动奖励档位已变化')
  expect(button('确认领奖')).toBeUndefined()
  expect(sent()).toEqual([])
  button('关闭').click(); wrongAim = false; await settle()
  tierControl()!.click(); await settle()
  expect(root.querySelector('.activity-claim-rows')?.textContent).toContain(`档位 ${aim}`)
  expect(root.querySelector('.activity-claim-rows')?.textContent).toContain('试炼奖品 × 12')
  const confirm = button('确认领奖')
  confirm.click(); confirm.click(); await settle()
  expect(sent()).toEqual([['execute_tasks', { keys: ['actclaim'], generation, rid: role.rid,
    serverId: role.serverId, revision: 'tier-claim', activityClaimToken: 'exact-tier-token' }]])
  if (pending) {
    expect(root.textContent).toContain('该档奖励结果待核实，未重发')
    expect(native.invoke.mock.calls.some(([cmd,args]) => cmd === 'query_activity_detail' && args.force)).toBe(false)
  } else {
    expect(native.invoke).toHaveBeenCalledWith('query_activity_detail', { generation, rid: role.rid, serverId: role.serverId,
      bid: event.bid, force: true, requestId: expect.any(String) })
    root.querySelector<HTMLButtonElement>(`[aria-label="展开 ${event.bid}"]`)!.click(); await settle()
    expect(root.querySelector('.activity-detail')?.textContent).toContain('已领取')
  }
  expect(tierControl()).toBeNull()
  expect(settingsState.value.params.actclaim).toEqual(saved.params.actclaim)
})

describe('mounted activity count and scoped stop',()=>{
  const refresh=()=>root.querySelector<HTMLButtonElement>('button[aria-label="刷新活动"]')!
  const countOnRefresh=()=>root.querySelector<HTMLInputElement>('input[aria-label="刷新时统计任务数"]')!

  it('reads only the refreshed catalog in order after explicitly opting into task counts',async()=>{
    const previous=native.invoke.getMockImplementation()!
    const role={rid:7,serverId:'ns_300',name:'Fixture',level:70}
    const catalog=(ids:number[])=>({role,generation:1,epoch:4,serverTime:1800000000,observedAt:'',activities:
      ids.map(bid=>({bid,campId:1,panelType:16,cliType:15,title:`活动${bid}`,subtitle:'',rule:'',timeLabel:'',
        endsAt:null,remainingSeconds:0,claimable:0,detailRoute:bid===4?'unavailable':bid===5?'exchange':'general'}))})
    let snapshot=catalog([1])
    let finishCatalog:((value:unknown)=>void)|undefined
    let finishDetail:((value:unknown)=>void)|undefined
    native.invoke.mockImplementation(async(command:string,args?:Record<string,unknown>)=>{
      if(command==='workspace_settings')return {...cloneSettings(baseline),activityDiscoveryEnabled:false}
      if(command==='login_snapshot')return {...login,connected:true,selected:role,activityEpoch:4}
      if(command==='query_activity_snapshot')return new Promise(resolve=>{finishCatalog=resolve})
      if(command==='query_activity_detail'){
        const event=snapshot.activities.find(row=>row.bid===args?.bid)
        const reply={...snapshot,event,expiresAt:null,cacheAgeSeconds:0,route:'general',finish:0,taskCount:1,rows:[],observations:[]}
        if(args?.bid===2)return new Promise(resolve=>{finishDetail=()=>resolve(reply)})
        return reply
      }
      return previous(command,args)
    })
    const details=()=>native.invoke.mock.calls.filter(([name])=>name==='query_activity_detail').map(([,args])=>[args.bid,args.force])
    await mountApp();root.querySelector<HTMLButtonElement>('nav button[title="活动"]')!.click()
    await vi.advanceTimersByTimeAsync(1500);await settle()
    expect(countOnRefresh().checked).toBe(false)
    refresh().click();await settle();finishCatalog!(snapshot);await settle()
    expect(details()).toEqual([])

    countOnRefresh().click();await settle()
    expect(details()).toEqual([])
    refresh().click();await settle()
    expect(details()).toEqual([])
    snapshot=catalog([2,4,5,3]);finishCatalog!(snapshot);await settle()
    expect(details()).toEqual([[2,true]])
    finishDetail!(null);await settle()
    expect(details()).toEqual([[2,true],[3,true]])
    expect(native.invoke.mock.calls.some(([cmd])=>cmd==='execute_tasks'||cmd==='preview_activity_claims')).toBe(false)

    refresh().click();await settle()
    root.querySelector<HTMLButtonElement>('nav button[title="概览"]')!.click();await settle()
    root.querySelector<HTMLButtonElement>('nav button[title="活动"]')!.click();await settle()
    finishCatalog!(catalog([6]));await settle()
    expect(details()).toEqual([[2,true],[3,true]])
  })

  it.each([false,true])('stops the exact active detail and skips the remaining reads (refresh=%s)',async(withRefresh)=>{
    const previous=native.invoke.getMockImplementation()!
    const role={rid:7,serverId:'ns_300',name:'Fixture',level:70}
    const events=[1,2].map(bid=>({bid,campId:1,panelType:16,cliType:15,title:`活动${bid}`,subtitle:'',rule:'',timeLabel:'',endsAt:null,remainingSeconds:0,claimable:0,detailRoute:'general'}))
    let finish:((value:unknown)=>void)|undefined
    native.invoke.mockImplementation(async(command:string,args?:Record<string,unknown>)=>{
      if(command==='workspace_settings')return {...cloneSettings(baseline),activityDiscoveryEnabled:false}
      if(command==='login_snapshot')return {...login,connected:true,selected:role,activityEpoch:4}
      if(command==='query_activity_snapshot')return {role,generation:1,epoch:4,serverTime:1800000000,observedAt:'2026-11-18T08:00:00Z',activities:events}
      if(command==='query_activity_detail')return new Promise(resolve=>{finish=resolve})
      if(command==='stop_foreground_request')return true
      return previous(command,args)
    })
    await mountApp();root.querySelector<HTMLButtonElement>('button[title="活动"]')!.click()
    await vi.advanceTimersByTimeAsync(1500);await settle()
    if(withRefresh)countOnRefresh().click()
    refresh().click();await settle()
    if(!withRefresh){
      const count=root.querySelector<HTMLButtonElement>('[aria-label="读取筛选活动条数"]')!
      expect(count.disabled).toBe(false);count.click();await settle()
    }
    const first=native.invoke.mock.calls.find(([name])=>name==='query_activity_detail')!
    expect(first[1]).toMatchObject({bid:1,rid:7,generation:1,requestId:expect.any(String)})
    root.querySelector<HTMLButtonElement>('[aria-label="停止活动查询"]')!.click();await settle()
    expect(native.invoke).toHaveBeenCalledWith('stop_foreground_request',{requestId:first[1].requestId})
    finish!({role,generation:1,epoch:4,event:events[0],serverTime:1800000000,expiresAt:null,cacheAgeSeconds:0,observedAt:'',route:'general',finish:0,taskCount:1,rows:[],observations:[]})
    await settle();await vi.advanceTimersByTimeAsync(4500);await settle()
    expect(native.invoke.mock.calls.filter(([cmd])=>cmd==='query_activity_detail')).toHaveLength(1)
    expect(native.invoke.mock.calls.some(([cmd])=>cmd==='cancel_login')).toBe(false)
  })
})

describe('mounted normal App update route before successful login', () => {
  it('shows Android PackageManager metadata in normal settings, with explicit reload and no desktop update controls', async () => {
    const normal = native.invoke.getMockImplementation()!
    const installed = { packageName: 'test.mobile', versionName: '1.2.3-local', versionCode: '42', installerPackage: null as string | null }
    native.invoke.mockImplementation((name, ...args) => name === 'update_snapshot' ? Promise.resolve({ platform: 'android', installed: { ...installed } }) : normal(name, ...args))
    await mountApp(); root.querySelector<HTMLButtonElement>('nav button[title="设置"]')!.click(); await settle()
    const panel = root.querySelector<HTMLElement>('section[aria-label="软件更新"]')!
    expect(panel.textContent).toContain('已安装版本1.2.3-local'); expect(panel.textContent).toContain('版本码42')
    expect(panel.textContent).toContain('应用包名test.mobile'); expect(panel.textContent).toContain('安装程序系统未提供')
    expect(panel.textContent).not.toContain('检查更新'); expect(panel.textContent).not.toContain('退出并安装')
    expect(native.invoke.mock.calls.filter(([name]) => name.startsWith('update_'))).toEqual([['update_snapshot']])
    installed.installerPackage = 'com.android.shell'
    button('重新读取安装信息').click(); await settle(); await vi.advanceTimersByTimeAsync(2000); await settle()
    expect(panel.textContent).toContain('安装程序com.android.shell')
    expect(native.invoke.mock.calls.filter(([name]) => name.startsWith('update_'))).toEqual([['update_snapshot'], ['update_snapshot']])
  })
  it('exports only visible session fields on explicit save, and does not retry a cancelled choice',async()=>{
    await mountApp()
    root.querySelector<HTMLButtonElement>('nav button[title="执行记录"]')!.click();await settle()
    button('本次会话').click();await settle()
    const normal=native.invoke.getMockImplementation()!
    let finish!:(saved:boolean)=>void
    native.invoke.mockImplementation((name,...args)=>name==='export_session_log'?new Promise(resolve=>{finish=resolve}):normal(name,...args))
    expect(native.invoke.mock.calls.filter(([name])=>name==='export_session_log')).toHaveLength(0)
    button('保存日志').click();button('保存日志').click();await settle()
    expect(button('清空日志').disabled).toBe(true)
    const calls=native.invoke.mock.calls.filter(([name])=>name==='export_session_log')
    expect(calls).toHaveLength(1)
    const rows=calls[0]![1].rows as Record<string,unknown>[]
    expect(rows.length).toBeGreaterThan(0)
    for(const row of rows)expect(Object.keys(row).sort()).toEqual(['detail','name','state','time'])
    expect(rows.some(row=>row.name==='内核检查')).toBe(true)
    finish(false);await settle();expect(root.textContent).toContain('已取消导出')
    button('保存日志').click();await settle();finish(true);await settle()
    expect(root.textContent).toContain(`已导出 ${rows.length} 条会话记录`)
    expect(native.invoke.mock.calls.filter(([name])=>name==='export_session_log')).toHaveLength(2)
  })
  it('clears only the current session view and keeps row keys unique when timestamps match', async () => {
    await mountApp()
    const checkCore = root.querySelector<HTMLButtonElement>('button[aria-label="检查内核"]')!
    checkCore.click(); await settle()
    checkCore.click(); await settle()
    root.querySelector<HTMLButtonElement>('nav button[title="执行记录"]')!.click(); await settle()
    button('本次会话').click(); await settle()
    const keys = root.querySelector('[data-row-keys]')!.getAttribute('data-row-keys')!.split(',')
    expect(keys.length).toBeGreaterThan(1)
    expect(new Set(keys).size).toBe(keys.length)
    const normal = native.invoke.getMockImplementation()!
    native.invoke.mockImplementation((name, ...args) => name === 'export_session_log' ? Promise.resolve(false) : normal(name, ...args))
    button('保存日志').click(); await settle()
    expect(root.textContent).toContain('已取消导出')
    const calls = native.invoke.mock.calls.length
    button('清空日志').click(); await settle()
    expect(native.invoke.mock.calls).toHaveLength(calls)
    expect(root.textContent).toContain('当前会话尚无操作记录')
    expect(root.textContent).not.toContain('已取消导出')
    expect(button('保存日志').disabled).toBe(true)
    expect(button('清空日志').disabled).toBe(true)
    checkCore.click(); await settle()
    expect(button('保存日志').disabled).toBe(false)
    expect(keys).not.toContain(root.querySelector('[data-row-keys]')!.getAttribute('data-row-keys'))
  })
  it('automatically saves ordered session rows, leaves the view usable after a disk failure, and never retries that write', async () => {
    const normal = native.invoke.getMockImplementation()!
    let fail!: (reason: string) => void
    let writes = 0
    native.invoke.mockImplementation((name, ...args) => {
      if (name === 'append_session_log' && ++writes === 1) return new Promise((_, reject) => { fail = reject })
      return normal(name, ...args)
    })
    await mountApp()
    const checkCore = root.querySelector<HTMLButtonElement>('button[aria-label="检查内核"]')!
    const calls = () => native.invoke.mock.calls.filter(([name]) => name === 'append_session_log')
    expect(calls()).toHaveLength(1)
    checkCore.click(); await settle(); checkCore.click(); await settle()
    expect(calls()).toHaveLength(1)
    fail('fixture disk full'); await settle()
    expect(calls()).toHaveLength(2)
    expect(calls()[0]![1].rows).toHaveLength(1)
    expect(calls()[1]![1].rows.map((row: Record<string, unknown>) => row.name)).toEqual(['内核检查', '内核检查'])
    expect(Object.keys(calls()[1]![1].rows[0]).sort()).toEqual(['detail', 'name', 'state', 'time'])
    root.querySelector<HTMLButtonElement>('nav button[title="执行记录"]')!.click(); await settle()
    button('本次会话').click(); await settle()
    expect(root.textContent).toContain('会话日志自动保存失败，界面日志仍保留')
    expect(root.textContent).not.toContain('fixture disk full')
    expect(root.querySelector('[data-row-keys]')!.getAttribute('data-row-keys')).toBe('3,2,1')
    button('清空日志').click(); await settle()
    expect(calls()).toHaveLength(2)
    expect(root.textContent).toContain('当前会话尚无操作记录')
  })
  it('after the actual LoginPanel mandatory rejection opens normal settings and uses the exact five updater IPC through download cancel and exit-install', async () => {
    await mountApp(); root.querySelector<HTMLButtonElement>('nav button[title="账号管理"]')!.click(); await settle()
    value('input[name="temporary-account"]', 'fixture-account'); value('input[name="temporary-password"]', 'fixture-password'); await settle()
    root.querySelector('form.login-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle()
    expect(native.invoke.mock.calls.filter(row => row[0] === 'query_login_roles')).toEqual([['query_login_roles', { account: 'fixture-account', password: 'fixture-password', channel: 'gjx', serverId: null }]])
    expect(root.textContent).toContain('当前版本必须更新，未启动游戏连接'); expect(native.invoke.mock.calls.some(row => row[0] === 'enter_login_role')).toBe(false)
    root.querySelector<HTMLButtonElement>('[aria-label="打开软件更新"]')!.click(); await settle(); expect(root.querySelector('h1')?.textContent).toBe('设置')
    expect(document.activeElement?.getAttribute('aria-label')).toBe('更新操作')
    expect(root.querySelector('[aria-label="软件更新"]')?.textContent).toContain('必须更新后才能继续登录')
    expect(native.invoke.mock.calls.some(row => row[0] === 'update_check_now' || row[0] === 'update_download' || row[0] === 'update_install_after_exit')).toBe(false)
    button('检查更新').click(); await settle(); const selected = { generation: update.generation, sequence: update.release!.sequence, sha256: update.release!.sha256 }
    button('下载更新').click(); await settle(); await vi.advanceTimersByTimeAsync(1000); await settle(); expect(root.textContent).toContain('25%')
    expect(native.invoke.mock.calls.filter(row => row[0] === 'update_download')).toEqual([['update_download', selected]])
    button('取消更新操作').click(); await settle(); expect(native.invoke.mock.calls.filter(row => row[0] === 'update_cancel')).toEqual([['update_cancel']])
    button('重新检查更新').click(); await settle(); button('下载更新').click(); await settle()
    update = { ...update, phase: 'staged', busy: false, downloaded: 100, cancelRequested: false }; downloadFinish?.(view()); downloadFinish = undefined; await settle()
    const staged = { generation: update.generation, sequence: update.release!.sequence, sha256: update.release!.sha256 }
    button('退出并安装').click(); button('退出并安装').click(); await settle(); await vi.advanceTimersByTimeAsync(1000); await settle()
    expect(native.invoke.mock.calls.filter(row => row[0] === 'update_install_after_exit')).toEqual([['update_install_after_exit', { ...staged, restart: true }]])
    expect(root.textContent).toContain('正在等待任务和连接完成收尾'); expect(root.textContent).not.toContain('已安装完成')
    expect(new Set(native.invoke.mock.calls.filter(row => row[0].startsWith('update_')).map(row => row[0]))).toEqual(new Set(['update_snapshot', 'update_check_now', 'update_download', 'update_cancel', 'update_install_after_exit']))
  })
  it('uses normal sidebar settings navigation and disposes all root updater polling without game activity', async () => {
    await mountApp(); root.querySelector<HTMLButtonElement>('nav button[title="设置"]')!.click(); await settle()
    expect(root.querySelector('h1')?.textContent).toBe('设置'); expect(button('检查更新').disabled).toBe(false)
    expect(native.invoke.mock.calls.every(row => !['update_download', 'update_install_after_exit', 'query_login_roles', 'execute_tasks'].includes(row[0]))).toBe(true)
    await vi.advanceTimersByTimeAsync(1000); await settle(); const reads = native.invoke.mock.calls.filter(row => row[0] === 'update_snapshot').length
    app!.unmount(); app = undefined; await vi.advanceTimersByTimeAsync(5000); await settle(); expect(native.invoke.mock.calls.filter(row => row[0] === 'update_snapshot')).toHaveLength(reads)
  })
})
