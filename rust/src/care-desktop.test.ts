// UNRUN mounted definitions. The mock is the IPC boundary, not a fake run timer.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App, type Ref } from 'vue'
import CareSettings from './components/CareSettings.vue'
import AppRoot from './App.vue'
import { createCareRuntime, type CareLegacyOption, type CareReadRecoveryOption, type CareView } from './care-runtime'
import { settingsState, settingsLoaded, settingsError, cloneSettings } from './settings'
import { accountStore } from './accounts'
import { batchState } from './batch'
import type { AccountBatchSnapshot } from './types'

const native = vi.hoisted(() => ({ value: true, invoke: vi.fn() }))
const bridge = vi.hoisted(() => ({ runtime: null as ReturnType<typeof createCareRuntime> | null }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: native.invoke, isTauri: () => native.value }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
vi.mock('/app-icon.png', () => ({ default: '/app-icon.png' }))
vi.mock('./components/StarGodEquipment.vue', () => ({ default: defineComponent({ setup: () => () => null }) }))
vi.mock('./components/AccountBatch.vue', () => ({ default: defineComponent({ setup: () => () => null }) }))
vi.mock('./care-runtime', async original => {
  const actual = await original<typeof import('./care-runtime')>()
  return { ...actual, careRuntime: new Proxy({} as ReturnType<typeof createCareRuntime>, { get: (_, key) => bridge.runtime?.[key as keyof ReturnType<typeof createCareRuntime>] }) }
})
vi.mock('naive-ui', () => {
  const wrap = defineComponent({ setup: (_, { attrs, slots }) => () => h('div', attrs, [slots.trigger?.(), slots.default?.(), slots.footer?.()]) })
  const empty = defineComponent({ setup: () => () => null })
  const drawer = defineComponent({ props: ['show'], setup: (props, { slots }) => () => props.show ? h('div', [slots.default?.(), slots.footer?.()]) : null })
  return {
  NConfigProvider: wrap, NMessageProvider: wrap, NDialogProvider: wrap, NTag: wrap, NTooltip: wrap, NDrawerContent: wrap, NEmpty: wrap,
  NDatePicker: empty, NPagination: empty,
  NDataTable: empty, NDrawer: drawer, NModal: drawer, darkTheme: {},
  NCheckbox: defineComponent({ props: ['checked', 'disabled'], emits: ['update:checked'], setup: (props, { emit, slots }) => () => h('label', [h('input', { type: 'checkbox', checked: props.checked, disabled: props.disabled, onChange: (event: Event) => emit('update:checked', (event.target as HTMLInputElement).checked) }), slots.default?.()]) }),
  NButton: defineComponent({ props: ['disabled', 'loading'], setup: (props, { attrs, slots }) => () => h('button', { ...attrs, disabled: props.disabled || props.loading }, slots.default?.()) }),
  NInput: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (props, { attrs, emit }) => () => h('input', { ...attrs, value: props.value, disabled: props.disabled, onInput: (event: Event) => emit('update:value', (event.target as HTMLInputElement).value) }) }),
  NInputNumber: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (props, { attrs, emit }) => () => h('input', { ...attrs, type: 'number', value: props.value, disabled: props.disabled, onInput: (event: Event) => emit('update:value', Number((event.target as HTMLInputElement).value)) }) }),
  NSwitch: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (props, { attrs, emit }) => () => h('input', { ...attrs, type: 'checkbox', checked: props.value, disabled: props.disabled, onChange: (event: Event) => emit('update:value', (event.target as HTMLInputElement).checked) }) }),
  NSelect: defineComponent({ props: ['value', 'options', 'disabled'], emits: ['update:value'], setup: (props, { attrs, emit }) => () => h('select', { ...attrs, value: props.value, disabled: props.disabled, onChange: (event: Event) => emit('update:value', (event.target as HTMLSelectElement).value) }, (props.options || []).map((option: { value: string; label: string }) => h('option', { value: option.value }, option.label))) }),
  NTabs: defineComponent({ setup: (_, { slots }) => () => h('div', slots.default?.()) }), NTabPane: defineComponent({ setup: (_, { slots }) => () => h('div', slots.default?.()) }),
  }
})

const baseline = cloneSettings(settingsState.value)
let app: App | undefined, root: HTMLDivElement, view: CareView, batch: AccountBatchSnapshot
let recoveryOptions: CareReadRecoveryOption[], recoveryRevision: string | null
let legacyOptions: CareLegacyOption[]
function confirmed() {
  const account = view.roles[0]!.account
  return { accountId: account.id, account: account.account, channel: account.channel, role: account.primaryRole!, originalBatch: 'confirmed-maintenance' }
}
function empty(): CareView {
  return { observation: 1, storeReadable: true, readError: null, accountRevision: 'accounts-1', settingsRevision: 'settings-1', runtimeRevision: 'runtime-1', globalProfile: cloneSettings(baseline.care), runtimeEnabled: false, pendingId: null, runtime: { roles: {} },
    roles: [{ account: { id: 'a', account: 'fixture', channel: 'gjx', enabled: true, hasPassword: true, note: '', primaryRole: { rid: 7, serverId: 'ns_300', name: '主号' } }, profileKey: 'role-a', profileScope: 'role', effectiveProfile: { ...cloneSettings(baseline.care), concurrency: 1 }, runtime: null, blockers: [] }],
    owner: null, blockers: [], dailyNativeKeys: ['arena', 'guildboss'], dailyDeferredKeys: ['sign', 'element'], dailyFinalizationAvailable: false }
}
async function settle() { for (let i = 0; i < 6; i++) { await Promise.resolve(); await nextTick() } }
function mount(props?: Record<string, unknown>) { root = document.createElement('div'); document.body.append(root); app = createApp(CareSettings, props); app.mount(root) }
function mountMigration(blocked: Ref<boolean>) {
  root = document.createElement('div'); document.body.append(root)
  app = createApp(defineComponent({ setup: () => () => h(CareSettings, { migrationBlocked: blocked.value }) }))
  app.mount(root)
}
function button(text: string) { const result = [...root.querySelectorAll('button')].find(item => item.textContent?.trim() === text)!; expect(result).toBeDefined(); return result }
async function click(text: string) { button(text).click(); await settle() }
beforeEach(() => {
  settingsState.value = cloneSettings(baseline); settingsState.value.revision = 'settings-1'; settingsLoaded.value = true; settingsError.value = ''
  view = empty(); accountStore.value = { revision: 'accounts-1', accounts: [view.roles[0]!.account] }
  batch = { runId: null, mode: null, active: false, stopping: false, holdsSessions: false, concurrency: 12, keys: [], rows: [] }
  batchState.value = structuredClone(batch)
  recoveryOptions = []; recoveryRevision = null; legacyOptions = []
  native.value = true; native.invoke.mockReset(); bridge.runtime = createCareRuntime(native.invoke, () => native.value)
  native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    if (command === 'care_profile') return { revision: settingsState.value.revision, profileKey: args?.accountId ? 'role-a' : null, value: cloneSettings(baseline.care) }
    if (command === 'care_snapshot') return structuredClone({ ...view, observation: ++view.observation })
    if (command === 'care_history') return { rows: [], total: 0 }
    if (command === 'legacy_execution_history') return { available: true, archiveSupported: true, sourceRevision: 'a'.repeat(64), rows: [], scanned: 0, matched: 0, nextOffset: null, complete: true }
    if (command === 'care_read_recovery_options') return structuredClone({ accountRevision: view.accountRevision,
      settingsRevision: view.settingsRevision, runtimeRevision: recoveryRevision || view.runtimeRevision, options: recoveryOptions, legacyOptions })
    if (command === 'core_status') return { version: '0.2.0', transport: 'native', sendProtocols: 1, receiveProtocols: 1, tasks: 86, executableTasks: 45, executableTaskKeys: ['resources'], codecVerified: true }
    if (command === 'workspace_settings') return cloneSettings(settingsState.value)
    if (command === 'saved_accounts') return cloneSettings(accountStore.value)
    if (command === 'account_batch_snapshot') return structuredClone(batch)
    if (command === 'login_snapshot') return { generation: 1, phase: 'idle', connected: false, roles: [], selected: null, assets: null, autoReconnect: false }
    if (command === 'desktop_lifecycle_snapshot') return { supported: false, trayAvailable: false, powerNotifications: false, phase: 'running', sleepHeld: false, error: null }
    if (command === 'migration_snapshot') return { busy: false, paused: false, restartRequired: false, error: null }
    if (command === 'export_migration_package') return null
    if (command === 'update_snapshot') return { observation: ++view.observation, generation: 0, phase: 'idle', busy: false, cancelRequested: false, installedSequence: 1, release: null, downloaded: 0, total: 0, error: null, nextCheckAt: null }
    if (command === 'save_care_profile') { view.settingsRevision = 'settings-2'; return { ...cloneSettings(settingsState.value), revision: 'settings-2', care: args?.value } }
    if (command === 'start_care') { view.owner = { id: 'original-owner', phase: 'waiting', stopping: false, completedRounds: 0, lastRunId: null, nextAt: null, error: null }; view.runtimeEnabled = true; return 'original-owner' }
    if (command === 'stop_care') { view.owner = null; if (view.storeReadable) view.runtimeEnabled = false; return undefined }
    if (command === 'start_care_read_recovery' || command === 'start_care_legacy_reconciliation' || command === 'start_care_status_query') {
      const input = args?.input as { accountId: string; kind?: string }
      const account = view.roles.find(({ account }) => account.id === input.accountId)!.account
      const legacy = command === 'start_care_legacy_reconciliation'
      const query = command === 'start_care_status_query'
      const key = query ? `status:${input.kind}` : legacy ? input.kind! : 'dispatch'
      batch = { active: true, stopping: false, holdsSessions: true, concurrency: 1, runId: 'new-read-run', mode: 'readRecovery', keys: [key],
        rows: [{ id: account.id, account: account.account, channel: account.channel, role: account.primaryRole!, status: 'running', phase: 'runningTask',
          connected: true, detail: query ? '正在查询当前状态' : legacy ? '只读核查旧版记录' : '只读核查已确认操作的末态',
          results: [], remaining: [key], historyId: null, historyError: null, resourcesQueried: 0 }] }
      return batch.runId
    }
    if (command === 'stop_account_batch') {
      const legacy = batch.mode === 'readRecovery' && batch.keys[0] !== 'dispatch'
      batch = { ...batch, active: false, holdsSessions: false, caretakerError: legacy ? null : '停用意图尚未保存', rows: batch.rows.map(row => ({ ...row, status: 'cancelled', detail: '已停止，原记录继续保留' })) }
      return undefined
    }
    if (command === 'disconnect_account_batch') {
      view.runtimeEnabled = false
      batch = { ...batch, caretakerError: null }
      return undefined
    }
    throw new Error(`Unexpected caretaking IPC ${command}`)
  })
})
afterEach(() => { app?.unmount(); app = undefined; root?.remove(); vi.useRealTimers() })

describe('normal desktop caretaker settings and control path', () => {
  it('opens legacy history only on request, keeps migration restrictions and returns to current reservations', async () => {
    const refresh = vi.fn()
    view.pendingId = 'original-reservation'
    mount({ legacyArchiveBlockedReason: '迁移暂停，未归档。', onRefreshMigration: refresh })
    await settle()
    await click('托管执行历史')
    await vi.waitFor(() => expect(native.invoke.mock.calls.some(([command]) => command === 'care_history')).toBe(true))
    expect(native.invoke.mock.calls.some(([command]) => command === 'legacy_execution_history')).toBe(false)
    await click('旧版记录')
    await vi.waitFor(() => expect(root.textContent).toContain('迁移暂停，未归档。'))
    expect(root.querySelector<HTMLButtonElement>('[aria-label="归档30天前旧版记录"]')?.disabled).toBe(true)
    root.querySelector<HTMLButtonElement>('[aria-label="刷新旧版执行历史"]')!.click()
    await settle()
    expect(refresh).toHaveBeenCalledOnce()
    await click('查看原预约')
    await vi.waitFor(() => expect(native.invoke).toHaveBeenCalledWith('care_history', { query: {
      offset: 0, limit: 20, search: 'original-reservation', issuesOnly: false, dateFrom: null, dateTo: null,
    } }))
    expect(native.invoke.mock.calls.some(([command]) => command === 'legacy_execution_history_archive' || command === 'start_care')).toBe(false)
  })
  it('opens original pending reservation through the read-only history IPC', async () => {
    view.pendingId = 'original-reservation'
    mount(); await settle()
    await click('查看原预约')
    await vi.waitFor(() => expect(native.invoke.mock.calls.some(call => call[0] === 'care_history')).toBe(true))
    expect(native.invoke.mock.calls.filter(call => call[0] === 'care_history')).toEqual([
      ['care_history', { query: { offset: 0, limit: 20, search: 'original-reservation', issuesOnly: false, dateFrom: null, dateTo: null } }],
    ])
    expect(native.invoke.mock.calls.map(call => call[0]).sort()).toEqual(['care_history', 'care_profile', 'care_snapshot'])
  })
  it('mount reads real scope and status without starting and displays whole-run gaps', async () => {
    mount(); await settle(); expect(native.invoke.mock.calls.map(call => call[0]).sort()).toEqual(['care_profile', 'care_snapshot'])
    expect(root.textContent).toContain('全部启用账号'); expect(root.textContent).toContain('单角色完整方案'); expect(root.textContent).toContain('尚未接入托管'); expect(root.textContent).toContain('活跃宝箱'); expect(root.textContent).not.toContain('全部完成')
  })
  it('describes independent free goldtouch separately from daily migration gaps', async () => {
    view.dailyDeferredKeys = ['goldtouch']
    mount(); await settle()
    expect(root.textContent).toContain('免费点金由独立计划调度')
    expect(root.textContent).not.toContain('尚未接入托管')
  })
  it('save then start uses the freshly loaded saved settings revision and all-enabled scope', async () => {
    mount(); await settle(); await click('保存方案'); await click('开启托管')
    expect(native.invoke.mock.calls.find(call => call[0] === 'start_care')).toEqual(['start_care', { input: { accountRevision: 'accounts-1', settingsRevision: 'settings-2', runtimeRevision: 'runtime-1' } }])
    expect(root.textContent).toContain('等待到期任务'); await click('停止托管或重试收尾'); expect(root.textContent).toContain('托管未启动')
  })
  it('preserves a role plan draft and allows offline inspection during a migration pause', async () => {
    const migrationBlocked = ref(false)
    mountMigration(migrationBlocked); await settle()
    const select = root.querySelector<HTMLSelectElement>('[aria-label="托管方案范围"]')!
    select.value = 'a'; select.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    const concurrency = root.querySelector<HTMLInputElement>('input.concurrency')!
    concurrency.value = '2'; concurrency.dispatchEvent(new Event('input', { bubbles: true })); await settle()
    migrationBlocked.value = true; await settle()
    for (const label of ['保存方案', '使用全局', '开启托管']) {
      expect(button(label).disabled).toBe(true)
      await click(label)
    }
    expect(concurrency.value).toBe('2')
    expect(button('读取有效方案与状态').disabled).toBe(false)
    expect(button('托管执行历史').disabled).toBe(false)
    expect(native.invoke.mock.calls.some(([command]) => ['save_care_profile', 'clear_care_profile', 'start_care'].includes(command))).toBe(false)
    migrationBlocked.value = false; await settle()
    expect(native.invoke.mock.calls.some(([command]) => ['save_care_profile', 'start_care'].includes(command))).toBe(false)
    await click('保存方案')
    expect(native.invoke).toHaveBeenCalledWith('save_care_profile', expect.objectContaining({
      accountId: 'a', profileKey: 'role-a', value: expect.objectContaining({ concurrency: 2 }),
    }))
  })
  it('does not start a new maintenance read while paused but can stop the original owner', async () => {
    view.runtimeEnabled = true; recoveryOptions = [confirmed()]
    view.owner = { id: 'original-owner', phase: 'waiting', stopping: false, completedRounds: 0, lastRunId: null, nextAt: null, error: null }
    mountMigration(ref(true)); await settle()
    expect(button('只读核查末态').disabled).toBe(true)
    await click('只读核查末态')
    expect(button('停止托管或重试收尾').disabled).toBe(false)
    await click('停止托管或重试收尾')
    expect(native.invoke).toHaveBeenCalledWith('stop_care', { input: { target: 'owner', id: 'original-owner' } })
    expect(native.invoke.mock.calls.some(([command]) => command === 'start_care_read_recovery' || command === 'start_care')).toBe(false)
  })
  it('role editor scope never becomes the global caretaker account selection', async () => {
    mount(); await settle(); const select = root.querySelector<HTMLSelectElement>('[aria-label="托管方案范围"]')!; select.value = 'a'; select.dispatchEvent(new Event('change', { bubbles: true })); await settle(); await click('开启托管')
    const input = native.invoke.mock.calls.find(call => call[0] === 'start_care')![1].input
    expect(input).toEqual({ accountRevision: 'accounts-1', settingsRevision: 'settings-1', runtimeRevision: 'runtime-1' }); expect(Object.keys(input)).not.toContain('accountId')
  })
  it('unsupported default blockers remain visible and prevent the explicit start button', async () => {
    view.blockers = ['宝石秘境托管运行链尚未接入', '星際開拓托管运行链尚未接入']; mount(); await settle(); expect(button('开启托管').disabled).toBe(true)
    expect(root.textContent).toContain('宝石秘境托管运行链尚未接入'); expect(native.invoke.mock.calls.some(call => call[0] === 'start_care')).toBe(false)
  })
  it('original pending and retry facts remain visible without labelling a round full completion', async () => {
    view.pendingId = 'original-pending'; view.blockers = ['原批次待核实']; view.roles[0]!.runtime = { daily_state: 'blocked', daily_retry: ['sign'], daily_blocked: { element: '结果未知' }, maintenance_state: 'reserved' }
    mount(); await settle(); expect(root.textContent).toContain('original-pending'); expect(root.textContent).toContain('结果未知'); expect(root.textContent).toContain('原预约尚未结束'); expect(button('开启托管').disabled).toBe(true)
  })
  it('distinguishes a finished daily round from its unresolved finalization for the same role', async () => {
    const first = view.roles[0]!
    const observed = 1_795_000_000
    const date = new Date(observed * 1000).toLocaleString('zh-CN', { timeZone: 'Asia/Shanghai' })
    first.runtime = { daily_state: 'done', daily_day: '2026-11-20', daily_reason: '原日常步骤已收尾',
      daily_observed_at: observed, daily_attempts: 2, daily_attempt_day: '2026-11-20', daily_finalization_blocked: true,
      daily_retry: ['sign'], daily_blocked: { element: '原分项结果未知' } }
    const other = { ...first, account: { ...first.account, id: 'b', account: 'other', primaryRole: { rid: 8, serverId: 'ns_301', name: '主号' } },
      runtime: { daily_state: 'done', daily_success_at: observed, daily_finalization_blocked: false } }
    view.roles.push(other)
    mount(); await settle()
    const panels = () => [...root.querySelectorAll('[aria-label="托管日常状态"]')].map(panel => panel.textContent)
    expect(panels()[0]).toContain('日常收尾待核实，未重复提交')
    expect(panels()[0]).toContain('原日常步骤已收尾')
    expect(panels()[0]).toContain('2 次（2026-11-20）')
    expect(panels()[0]).toContain('原分项结果未知')
    expect(panels()[0]).toContain(`末次状态查询${date}`)
    expect(panels()[1]).not.toContain('日常收尾待核实')
    expect(panels()[1]).toContain(`上次成功${date}`)
    first.runtime = null
    await click('读取有效方案与状态')
    expect(panels()[0]).not.toContain('日常收尾待核实')
    expect(panels()[0]).toContain('末次状态查询尚无记录')
    expect(panels()[1]).toContain(`上次成功${date}`)
    expect(native.invoke.mock.calls.map(call => call[0]).sort()).toEqual(['care_profile', 'care_snapshot', 'care_snapshot'])
  })
  it('never promotes runtime flags, stale options or a pending reservation into permission to recheck', async () => {
    view.runtimeEnabled = true
    const role = view.roles[0]!
    role.runtime = { maintenance_state: 'blocked', maintenance_read_check_required: true }
    mount(); await settle()
    expect(root.textContent).not.toContain('只读核查末态')
    recoveryOptions = [confirmed()]
    recoveryRevision = 'stale-runtime'
    await click('读取有效方案与状态')
    expect(root.textContent).not.toContain('只读核查末态')
    recoveryRevision = null
    view.pendingId = 'unknown-write-reservation'
    await click('读取有效方案与状态')
    expect(root.textContent).not.toContain('只读核查末态')
    expect(native.invoke.mock.calls.some(call => call[0] === 'start_care_read_recovery')).toBe(false)
  })
  it('submits only the original bound role and visible tracked case, then observes and stops the same batch', async () => {
    view.runtimeEnabled = true
    recoveryOptions = [confirmed()]
    mount(); await settle(); await click('只读核查末态')
    expect(native.invoke.mock.calls.filter(call => call[0] === 'start_care_read_recovery')).toEqual([
      ['start_care_read_recovery', { input: { accountId: 'a', originalBatch: 'confirmed-maintenance',
        accountRevision: 'accounts-1', settingsRevision: 'settings-1', runtimeRevision: 'runtime-1' } }],
    ])
    expect(root.textContent).toContain('主号 · ns_300：执行中；只读核查已确认操作的末态')
    expect(button('只读核查末态').disabled).toBe(true)
    await click('停止核查并停用托管')
    expect(native.invoke.mock.calls.filter(call => call[0] === 'stop_account_batch')).toEqual([
      ['stop_account_batch', { runId: 'new-read-run' }],
    ])
    expect(root.textContent).toContain('已停止，原记录继续保留')
    expect(root.textContent).toContain('停用意图尚未保存')
    await click('重试核查收尾')
    expect(native.invoke.mock.calls.filter(call => call[0] === 'disconnect_account_batch')).toEqual([
      ['disconnect_account_batch', { runId: 'new-read-run' }],
    ])
    expect(root.textContent).not.toContain('只读核查末态')
    expect(native.invoke.mock.calls.some(call => ['start_care', 'start_account_batch', 'execute_tasks'].includes(call[0]))).toBe(false)
  })
  it('only offers native-confirmed legacy checks for the exact binding and can query with the saved plan off', async () => {
    const account = view.roles[0]!.account
    const first = { accountId: account.id, account: account.account, channel: account.channel, role: account.primaryRole! }
    view.legacyReconciliationAvailable = true
    view.roles.push({ ...view.roles[0]!, account: { ...account, id: 'b', account: 'other', primaryRole: { ...account.primaryRole!, rid: 8 } } })
    legacyOptions = [{ ...first, kinds: ['daily', 'maintenance'] }, { ...first, accountId: 'b', account: 'other', kinds: ['gem'] }]
    mount(); await settle()
    expect(root.textContent).not.toContain('只读核查宝石秘境')
    expect(root.textContent).not.toContain('只读核查末态')
    expect(button('只读核查日常').disabled).toBe(false)
    button('只读核查日常').click()
    button('只读核查挂机与派遣').click()
    await settle()
    expect(native.invoke.mock.calls.filter(call => call[0] === 'start_care_legacy_reconciliation')).toEqual([
      ['start_care_legacy_reconciliation', { input: { accountId: 'a', kind: 'daily',
        accountRevision: 'accounts-1', settingsRevision: 'settings-1', runtimeRevision: 'runtime-1' } }],
    ])
    expect(button('只读核查日常').disabled).toBe(true)
    expect(root.querySelector('[aria-label="旧版待核实事项核查结果"]')?.textContent).toContain('日常：正在只读核查')
    expect(native.invoke.mock.calls.some(call => ['start_care', 'start_account_batch', 'execute_tasks'].includes(call[0]))).toBe(false)
  })
  it('stops only the legacy read and leaves the saved caretaker enabled', async () => {
    view.runtimeEnabled = true
    view.legacyReconciliationAvailable = true
    const { originalBatch: _, ...original } = confirmed()
    legacyOptions = [{ ...original, kinds: ['daily'] }]
    mount(); await settle(); await click('只读核查日常')
    expect(root.textContent).not.toContain('停止核查并停用托管')
    await click('停止本次核查')
    expect(native.invoke).toHaveBeenCalledWith('stop_account_batch', { runId: 'new-read-run' })
    expect(native.invoke.mock.calls.some(([command]) => command === 'stop_care')).toBe(false)
    expect(view.runtimeEnabled).toBe(true)
    expect(root.textContent).toContain('已停止，原记录继续保留')
  })
  it('never queries a legacy item with a stale revision, another reservation or a migration pause', async () => {
    view.legacyReconciliationAvailable = true
    const { originalBatch: _, ...original } = confirmed()
    legacyOptions = [{ ...original, kinds: ['daily'] }]
    recoveryRevision = 'stale'
    const blocked = ref(true)
    mountMigration(blocked); await settle()
    expect(root.textContent).not.toContain('只读核查日常')
    recoveryRevision = null
    await click('读取有效方案与状态')
    expect(button('只读核查日常').disabled).toBe(true)
    blocked.value = false
    view.pendingId = 'original-pending-reservation'
    await click('读取有效方案与状态')
    expect(root.textContent).not.toContain('只读核查日常')
    expect(native.invoke.mock.calls.some(call => call[0] === 'start_care_legacy_reconciliation')).toBe(false)
  })
  it('queries the selected role and project without an old caretaker record, and stops only the query', async () => {
    view.runtimeRevision = null
    view.runtimeEnabled = true
    view.pendingId = 'unconfirmed-original-reservation'
    const bound = view.roles[0]!.account
    view.roles.push({ ...view.roles[0]!, account: { ...bound, id: 'b', account: 'other',
      primaryRole: { rid: 8, serverId: 'ns_301', name: '另一个角色' } } })
    mount(); await settle()
    const select = root.querySelectorAll<HTMLSelectElement>('[aria-label="托管状态查询项目"]')[1]!
    select.value = 'gem'
    select.dispatchEvent(new Event('change'))
    await settle()
    const query = [...root.querySelectorAll('button')].filter(item => item.textContent?.trim() === '查询当前状态')
    query[1]!.click(); query[0]!.click(); await settle()
    expect(native.invoke.mock.calls.filter(([command]) => command === 'start_care_status_query')).toEqual([
      ['start_care_status_query', { input: { accountId: 'b', kind: 'gem', accountRevision: 'accounts-1', settingsRevision: 'settings-1' } }],
    ])
    const result = root.querySelector('[aria-label="托管状态查询结果"]')
    expect(result?.textContent).toContain('另一个角色 · ns_301')
    expect(result?.textContent).toContain('宝石秘境：正在查询')
    expect(result?.textContent).not.toContain('停止核查并停用托管')
    await click('停止本次查询')
    expect(native.invoke).toHaveBeenCalledWith('stop_account_batch', { runId: 'new-read-run' })
    expect(root.textContent).toContain('已停止，原记录继续保留')
    expect(view.runtimeEnabled).toBe(true)
    expect(view.pendingId).toBe('unconfirmed-original-reservation')
    expect(native.invoke.mock.calls.some(([command]) => ['start_care', 'stop_care', 'execute_tasks', 'start_care_legacy_reconciliation'].includes(command))).toBe(false)
  })
  it('prevents status queries during migration and hides an earlier result after rebind', async () => {
    const blocked = ref(true)
    mountMigration(blocked); await settle()
    expect(button('查询当前状态').disabled).toBe(true)
    blocked.value = false; await settle()
    await click('查询当前状态')
    batch = { ...batch, active: false, holdsSessions: false, rows: batch.rows.map(row => ({
      ...row, status: 'completed', connected: false, detail: '待领取 2 单',
    })) }
    batchState.value = structuredClone(batch)
    await settle()
    expect(root.querySelector('[aria-label="托管状态查询结果"]')?.textContent).toContain('待领取 2 单')
    const account = view.roles[0]!.account
    account.primaryRole = { rid: 9, serverId: 'ns_305', name: '新绑定' }
    view.accountRevision = 'accounts-2'
    await click('读取有效方案与状态')
    expect(root.querySelector('[aria-label="托管状态查询结果"]')?.textContent).not.toContain('待领取 2 单')
  })
  it('observes the four maintenance records in each bound role and never schedules a protected record', async () => {
    const next = 1_795_000_000
    const renderedNext = new Date(next * 1000).toLocaleString('zh-CN', { timeZone: 'Asia/Shanghai' })
    const first = view.roles[0]!
    first.effectiveProfile = { ...first.effectiveProfile, gem: { enabled: true }, goldtouch: { enabled: true },
      exploration: { enabled: true, interstellar: true, labyrinth: false } }
    view.runtimeEnabled = true
    view.owner = { id: 'owner', phase: 'waiting', stopping: false, completedRounds: 0, lastRunId: null, nextAt: next, error: null }
    first.runtime = {
      gem_state: 'blocked', gem_reason: '宝石结果仍待核实', gem_next_at: next,
      goldtouch_state: 'done', goldtouch_reason: '本轮点金已核对', goldtouch_next_at: next,
      interstellar_state: 'reserved', interstellar_next_at: next,
    }
    view.roles.push({ ...first, account: { ...first.account, id: 'b', primaryRole: { rid: 8, serverId: 'ns_301', name: '主号' } }, runtime: { labyrinth_state: 'done', labyrinth_reason: '迷宫本轮记录', labyrinth_next_at: next } })
    mount(); await settle()
    const panels = [...root.querySelectorAll('[aria-label="角色维护任务"]')]
    expect(panels).toHaveLength(2)
    function items(index: number) { return [...panels[index]!.querySelectorAll('dd')].map(row => row.textContent) }
    expect(items(0)).toEqual([
      '待核实，保留原记录；下次检查 已暂停自动执行；最近记录：宝石结果仍待核实',
      `本轮记录已结束；下次检查 ${renderedNext}；最近记录：本轮点金已核对`,
      '原预约尚未结束；下次检查 已暂停自动执行',
      '尚无本轮记录；下次检查 方案未启用',
    ])
    expect(items(1)).toEqual([
      '尚无本轮记录；下次检查 等待服务器时间与下一轮计划',
      '尚无本轮记录；下次检查 等待服务器时间与下一轮计划',
      '尚无本轮记录；下次检查 等待服务器时间与下一轮计划',
      '本轮记录已结束；下次检查 方案未启用；最近记录：迷宫本轮记录',
    ])
    first.runtime = null
    view.owner = null
    await click('读取有效方案与状态')
    expect(items(0).every(item => item?.startsWith('尚无本轮记录'))).toBe(true)
    expect(items(0)[1]).toContain('托管当前未调度')
    expect(items(1)[3]).toContain('迷宫本轮记录')
    expect(native.invoke.mock.calls.map(call => call[0]).sort()).toEqual(['care_profile', 'care_read_recovery_options', 'care_read_recovery_options', 'care_snapshot', 'care_snapshot'])
  })
  it('shows each role’s saved gem observations without interpreting absent or partial observations as zero', async () => {
    const owner = view.roles[0]!
    const expires = 1_795_000_000, observed = expires - 3600
    const date = (value: number) => new Date(value * 1000).toLocaleString('zh-CN', { timeZone: 'Asia/Shanghai' })
    owner.runtime = { gem_state: 'blocked', gem_success_at: observed - 100, gem_observed_at: observed, reconcile_reason: '已核查，原预约仍待核实',
      gem_snapshot: { occupy_page_id: 2, occupy_hole_id: 4, end_time: expires, rob_cnt: 0, rob_free_cnt: 2 } }
    const another = { ...owner, account: { ...owner.account, id: 'b', account: 'other', primaryRole: { rid: 8, serverId: 'ns_301', name: '主号' } },
      runtime: { gem_snapshot: { occupy_page_id: 0, occupy_hole_id: 0, end_time: expires, rob_cnt: 0, rob_free_cnt: 0 } } }
    view.roles.push(another)
    mount(); await settle()
    const panels = () => [...root.querySelectorAll('[aria-label="宝石秘境观测"]')]
    const values = (index: number) => [...panels()[index]!.querySelectorAll('dd')].map(row => row.textContent)
    expect(values(0)).toEqual(['中级', date(expires), '2', date(observed - 100), date(observed)])
    expect(values(1)).toEqual(['未占领', '无', '0', '尚无记录', '尚无记录'])
    expect(root.textContent?.match(/已核查，原预约仍待核实/g)).toHaveLength(1)
    another.runtime.gem_snapshot = { occupy_page_id: 0, occupy_hole_id: 3, end_time: expires, rob_cnt: 0, rob_free_cnt: -1 }
    owner.runtime = null
    await click('读取有效方案与状态')
    expect(values(0)).toEqual(Array(5).fill('尚无记录'))
    expect(values(1)).toEqual(Array(5).fill('尚无记录'))
    expect(root.textContent).not.toContain('已核查，原预约仍待核实')
    expect(native.invoke.mock.calls.map(call => call[0]).sort()).toEqual(['care_profile', 'care_snapshot', 'care_snapshot'])
  })
  it('shows the saved dispatch observations separately for each bound role without querying the game', async () => {
    const first = view.roles[0]!
    const next = 1_795_000_000, order = next + 3600, observed = next - 3600
    const date = (value: number) => new Date(value * 1000).toLocaleString('zh-CN', { timeZone: 'Asia/Shanghai' })
    first.effectiveProfile = { ...first.effectiveProfile, dispatch: { enabled: false, idle_enabled: true } }
    first.runtime = { maintenance_state: 'done', next_at: next, maintenance_reason: '已有观测',
      maintenance_success_at: observed, maintenance_observed_at: observed, energy: 0, spend_day: '2026-11-14', spent: 30,
      maintenance_snapshot: { energy: 0, capacity: 2500, pending_energy: 125, next_order_at: order } }
    view.roles.push({ ...first, account: { ...first.account, id: 'b', account: 'other', primaryRole: { rid: 8, serverId: 'ns_301', name: '主号' } },
      runtime: { maintenance_state: 'blocked', next_at: next, daily_reason: '等待原日常记录', energy: 28,
        spend_day: '2026-11-13', spent: 0, maintenance_snapshot: { pending_energy: -1, next_order_at: null } } })
    view.runtimeEnabled = true
    view.owner = { id: 'owner', phase: 'waiting', stopping: false, completedRounds: 0, lastRunId: null, nextAt: null, error: null }
    mount(); await settle()
    const panels = () => [...root.querySelectorAll('[aria-label="挂机与派遣状态"]')]
    function values(index: number) { return [...panels()[index]!.querySelectorAll('dd')].map(row => row.textContent) }
    expect(values(0)).toEqual([
      '本轮记录已结束；已有观测', date(observed), date(next), '0 / 2500', '125', date(order), '30 钻（2026-11-14）', date(observed),
    ])
    expect(values(1)).toEqual([
      '待核实，保留原记录；关联日常：等待原日常记录', '尚无记录', '已暂停自动执行', '28', '尚无记录', '尚无记录', '0 钻（2026-11-13）', '尚无记录',
    ])
    expect(native.invoke.mock.calls.map(call => call[0]).sort()).toEqual(['care_profile', 'care_read_recovery_options', 'care_snapshot'])

    first.effectiveProfile = { ...first.effectiveProfile, dispatch: { enabled: false, idle_enabled: false } }
    await click('读取有效方案与状态')
    expect(values(0)[2]).toBe('方案未启用')
    first.effectiveProfile = { ...first.effectiveProfile, dispatch: { enabled: true, idle_enabled: false } }
    view.owner = null
    await click('读取有效方案与状态')
    expect(values(0)[2]).toBe('托管当前未调度')
    first.runtime = null
    await click('读取有效方案与状态')
    expect(values(0)[3]).toBe('尚无记录')
    expect(values(0)[6]).toBe('尚无记录')
    expect(values(1)[3]).toBe('28')
    expect(native.invoke.mock.calls.every(call => ['care_profile', 'care_read_recovery_options', 'care_snapshot'].includes(call[0]))).toBe(true)
  })
  it('observes ordered dispatch steps for each exact role in the current caretaker round', async () => {
    const first = view.roles[0]!
    view.roles.push({ ...first, account: { ...first.account, id: 'b', account: 'other', primaryRole: { rid: 8, serverId: 'ns_301', name: '主号' } } })
    for (const role of view.roles) role.runtime = { maintenance_state: 'reserved', next_at: 1_795_000_000 }
    view.owner = { id: 'owner', phase: 'running', stopping: false, completedRounds: 0, lastRunId: 'maintenance-1', nextAt: null, error: null }
    const rows: AccountBatchSnapshot['rows'] = view.roles.map(({ account }) => ({
      id: account.id, account: account.account, channel: account.channel, role: account.primaryRole!, status: 'running', phase: 'runningTask',
      connected: true, detail: '执行维护', results: [], remaining: [], historyId: null, historyError: null, resourcesQueried: 0,
      steps: [{ task: 'dispatch', phase: 'started', detail: `核对${account.primaryRole!.serverId}派遣状态` }],
    }))
    batch = { ...batch, mode: 'maintenance', runId: 'maintenance-1', active: true, rows }
    batchState.value = structuredClone(batch)
    mount(); await settle()
    const panels = () => [...root.querySelectorAll<HTMLElement>('[aria-label="本轮托管派遣"]')]
    expect(panels()).toHaveLength(2)
    expect(panels()[0]?.textContent).toContain('核对ns_300派遣状态')
    expect(panels()[0]?.textContent).not.toContain('核对ns_301派遣状态')
    expect(panels()[1]?.textContent).toContain('核对ns_301派遣状态')
    const observations = () => [...root.querySelectorAll('[aria-label="挂机与派遣状态"]')]
    expect(observations()[0]?.querySelectorAll('dd')[0]?.textContent).toBe('执行中')
    expect(observations()[0]?.querySelectorAll('dd')[2]?.textContent).toBe('等待本轮收尾')

    rows[0]!.status = 'pending'
    rows[0]!.steps!.push({ task: 'dispatch', phase: 'pending', detail: '领奖回包未确认，未重发' })
    batchState.value = structuredClone({ ...batch, active: false })
    await settle()
    expect([...panels()[0]!.querySelectorAll('li p')].map(el => el.textContent)).toEqual(['核对ns_300派遣状态', '领奖回包未确认，未重发'])
    expect(panels()[0]?.textContent).toContain('结果待核实')
    expect(panels()[1]?.textContent).not.toContain('领奖回包未确认')
    expect(observations()[0]?.querySelectorAll('dd')[0]?.textContent).toBe('原预约尚未结束')
    expect(observations()[0]?.querySelectorAll('dd')[2]?.textContent).toBe('已暂停自动执行')
    expect(native.invoke.mock.calls.map(call => call[0]).sort()).toEqual(['care_profile', 'care_snapshot'])
  })
  it('drops dispatch steps from another batch, an old owner or a changed role binding', async () => {
    const account = view.roles[0]!.account
    view.owner = { id: 'owner', phase: 'running', stopping: false, completedRounds: 0, lastRunId: 'maintenance-1', nextAt: null, error: null }
    batch = { ...batch, mode: 'maintenance', runId: 'maintenance-1', active: true, rows: [{
      id: account.id, account: account.account, channel: account.channel, role: { ...account.primaryRole! }, status: 'running', phase: 'runningTask',
      connected: true, detail: '执行维护', results: [], remaining: [], historyId: null, historyError: null, resourcesQueried: 0,
      steps: [{ task: 'dispatch', phase: 'started', detail: '上一身份的派遣步骤' }],
    }] }
    batchState.value = structuredClone(batch)
    mount(); await settle()
    expect(root.textContent).toContain('上一身份的派遣步骤')
    batchState.value = structuredClone({ ...batch, mode: 'manualDaily' }); await settle()
    expect(root.textContent).not.toContain('上一身份的派遣步骤')
    batchState.value = structuredClone({ ...batch, runId: 'another-run' }); await settle()
    expect(root.textContent).not.toContain('上一身份的派遣步骤')
    batchState.value = structuredClone(batch); await settle()
    account.primaryRole = { ...account.primaryRole!, rid: 9 }
    await click('读取有效方案与状态')
    expect(root.textContent).not.toContain('上一身份的派遣步骤')
    account.primaryRole = { ...account.primaryRole, rid: 7 }
    view.owner = null
    await click('读取有效方案与状态')
    expect(root.textContent).not.toContain('上一身份的派遣步骤')
  })
  it('unmount and revisit re-observe the same background owner without implicit stop', async () => {
    mount(); await settle(); await click('开启托管'); app!.unmount(); app = undefined; root.remove()
    expect(native.invoke.mock.calls.some(call => call[0] === 'stop_care')).toBe(false); mount(); await settle(); expect(root.textContent).toContain('等待到期任务'); await click('停止托管或重试收尾')
    expect(native.invoke.mock.calls.find(call => call[0] === 'stop_care')?.[1]).toEqual({ input: { target: 'owner', id: 'original-owner' } })
  })
  it('unreadable store facts keep the real stop owner visible without claiming an empty runtime', async () => {
    view = { ...view, storeReadable: false, readError: '设置库暂时不可读', runtimeEnabled: null, globalProfile: null, runtime: null, roles: [], owner: { id: 'retained-owner', phase: 'stopRequired', stopping: true, completedRounds: 0, lastRunId: null, nextAt: null, error: '停止保存未完成' } }
    mount(); await settle(); expect(root.textContent).toContain('设置库暂时不可读'); expect(button('开启托管').disabled).toBe(true); expect(button('停止托管或重试收尾').disabled).toBe(false)
    expect(root.textContent).not.toContain('本次运行范围：0'); await click('停止托管或重试收尾')
    expect(native.invoke.mock.calls.find(call => call[0] === 'stop_care')?.[1]).toEqual({ input: { target: 'owner', id: 'retained-owner' } })
  })
  it('non-Tauri view has no enabled native start or background invocation', async () => {
    native.value = false; mount(); await settle(); expect(native.invoke).not.toHaveBeenCalled(); expect(button('开启托管').disabled).toBe(true); expect(root.textContent).toContain('未连接原生托管')
  })
  it('normal App requests export with saved enabled intent intact, while an actual caretaker owner still blocks the form', async () => {
    vi.useFakeTimers(); localStorage.clear(); view.runtimeEnabled = true; view.pendingId = 'retained-pending'
    await bridge.runtime!.refresh()
    root = document.createElement('div'); document.body.append(root); app = createApp(AppRoot); app.mount(root); await settle()
    root.querySelector<HTMLButtonElement>('nav button[title="设置"]')!.click(); await settle()
    for (const label of ['迁移密码', '确认迁移密码']) {
      const input = root.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!
      expect(input.disabled).toBe(false); input.value = 'temporary-transfer-passphrase'
      input.dispatchEvent(new Event('input', { bubbles: true })); await settle()
    }
    const stopped = root.querySelector<HTMLInputElement>('[aria-label="跨设备迁移"] input[type="checkbox"]')!
    stopped.checked = true; stopped.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    expect(button('选择位置并加密导出').disabled).toBe(false)
    view.owner = { id: 'retained-owner', phase: 'stopRequired', stopping: true, completedRounds: 0, lastRunId: null, nextAt: null, error: '原任务仍在收尾' }
    await bridge.runtime!.refresh(); await settle()
    expect(button('选择位置并加密导出').disabled).toBe(true); button('选择位置并加密导出').click(); await settle()
    expect(native.invoke.mock.calls.some(call => call[0] === 'export_migration_package')).toBe(false)
    view.owner = null; await bridge.runtime!.refresh(); await settle()
    expect(button('选择位置并加密导出').disabled).toBe(false); await click('选择位置并加密导出')
    expect(native.invoke.mock.calls.filter(call => call[0] === 'export_migration_package')).toEqual([
      ['export_migration_package', { input: { password: 'temporary-transfer-passphrase', sourceStopped: true } }],
    ])
    expect(view.runtimeEnabled).toBe(true); expect(view.pendingId).toBe('retained-pending')
    expect(bridge.runtime!.view.value?.runtimeEnabled).toBe(true); expect(bridge.runtime!.view.value?.pendingId).toBe('retained-pending')
    expect(native.invoke.mock.calls.some(call => ['start_care', 'stop_care', 'query_login_roles', 'execute_tasks', 'start_account_batch'].includes(call[0]))).toBe(false)
  })
  it('normal App sidebar reaches real care save-start-status-stop and revisits the native owner', async () => {
    vi.useFakeTimers(); localStorage.clear(); root = document.createElement('div'); document.body.append(root); app = createApp(AppRoot); app.mount(root); await settle()
    root.querySelector<HTMLButtonElement>('nav button[title="全天托管"]')!.click(); await settle()
    expect(root.querySelector('h1')?.textContent).toBe('全天托管'); expect(root.querySelector('[aria-label="托管运行状态"]')).not.toBeNull()
    await click('保存方案'); await click('开启托管'); expect(root.textContent).toContain('等待到期任务')
    root.querySelector<HTMLButtonElement>('nav button[title="设置"]')!.click(); await settle(); expect(native.invoke.mock.calls.some(call => call[0] === 'stop_care')).toBe(false)
    root.querySelector<HTMLButtonElement>('nav button[title="全天托管"]')!.click(); await settle(); expect(root.textContent).toContain('等待到期任务')
    await click('停止托管或重试收尾'); expect(native.invoke.mock.calls.find(call => call[0] === 'stop_care')?.[1]).toEqual({ input: { target: 'owner', id: 'original-owner' } })
    expect(native.invoke.mock.calls.some(call => ['query_login_roles', 'execute_tasks', 'start_account_batch'].includes(call[0]))).toBe(false)
    expect(native.invoke.mock.calls.filter(call => call[0] === 'start_care')).toHaveLength(1)
  })
})
