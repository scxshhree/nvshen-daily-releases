import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, inject, nextTick, provide, ref, type App } from 'vue'
import catalog from '../data/tasks.json'
import contract from '../data/settings-contract.json'
import TaskParameters from './components/TaskParameters.vue'
import { cloneSettings, settingsError, settingsLoaded, settingsState, type SettingsSnapshot } from './settings'
import { runnableKeys } from './task-runtime'
import type { CoreStatus } from './types'

const native = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: native.invoke }))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({ props: ['disabled', 'attrType', 'loading'], setup: (p, { slots, attrs }) =>
    () => h('button', { ...attrs, type: p.attrType || 'button', disabled: p.disabled || p.loading }, slots.default?.()) }),
  NInput: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (p, { emit, attrs }) =>
    () => h('input', { ...attrs, value: p.value, disabled: p.disabled,
      onInput: (event: Event) => emit('update:value', (event.target as HTMLInputElement).value) }) }),
  NInputNumber: defineComponent({ props: ['value', 'disabled', 'min', 'max', 'inputProps'], emits: ['update:value'], setup: (p, { emit, attrs }) =>
    () => h('input', { ...attrs, ...p.inputProps, type: 'number', value: p.value, min: p.min, max: p.max, disabled: p.disabled,
      onInput: (event: Event) => emit('update:value', Number((event.target as HTMLInputElement).value)) }) }),
  NSwitch: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (p, { emit, attrs }) =>
    () => h('input', { ...attrs, type: 'checkbox', checked: p.value, disabled: p.disabled,
      onChange: (event: Event) => emit('update:value', (event.target as HTMLInputElement).checked) }) }),
  NSelect: defineComponent({ props: ['value', 'options', 'disabled'], emits: ['update:value'], setup: (p, { emit, attrs }) =>
    () => h('select', { ...attrs, value: p.value, disabled: p.disabled,
      onChange: (event: Event) => emit('update:value', Number((event.target as HTMLSelectElement).value)) },
    (p.options || []).map((option: { value: number; label: string }) =>
      h('option', { value: option.value }, option.label))) }),
  NModal: defineComponent({ props: ['show', 'title'], setup: (p, { slots }) =>
    () => p.show ? h('div', { role: 'dialog', 'aria-label': p.title }, [slots.default?.(), slots.footer?.()]) : null }),
  NCheckbox: defineComponent({ props: ['checked', 'disabled'], emits: ['update:checked'], setup: (p, { attrs, emit, slots }) =>
    () => h('label', [h('input', { ...attrs, type: 'checkbox', checked: p.checked, disabled: p.disabled,
      onChange: (event: Event) => emit('update:checked', (event.target as HTMLInputElement).checked) }), slots.default?.()]) }),
  NRadioGroup: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (p, { emit, slots }) => {
    provide('date-mock-radio', { value: () => p.value, disabled: () => p.disabled, choose: (v: string) => emit('update:value', v) })
    return () => h('div', slots.default?.())
  } }),
  NRadioButton: defineComponent({ props: ['value'], setup: (p, { slots }) => {
    const group = inject<{ value: () => string; disabled: () => boolean; choose: (v: string) => void }>('date-mock-radio')!
    return () => h('button', { type: 'button', role: 'radio', 'aria-checked': group.value() === p.value,
      disabled: group.disabled(), onClick: () => group.choose(p.value) }, slots.default?.())
  } }),
}))

const old = [
  'resources', 'sign', 'mail', 'dailygift', 'online', 'goldtouch', 'mainquest', 'feat',
  '7day', 'yueka', 'actbox', 'fund', 'vipgift', 'gapscan', 'bag', 'friendenergy',
  'dramabox', 'hallows', 'shops', 'hangji', 'lucky', 'eliteclaim', 'actdaily', 'actchest',
  '7goal', '7goallev', 'vediolike', 'pvp', 'homepet', 'ts', 'festival', 'orderact',
  'giftcode', 'donate', 'tower', 'equipmake', 'dailytask',
]
const core: CoreStatus = {
  version: 'fixture', transport: 'offline', sendProtocols: 0, receiveProtocols: 0,
  tasks: 86, executableTasks: 38, executableTaskKeys: [...old, 'date'], codecVerified: true,
}
const baseline = cloneSettings(settingsState.value)
const queryBlocked = ref(false)
let app: App | undefined
let root: HTMLDivElement | undefined
async function settle() { await Promise.resolve(); await nextTick(); await Promise.resolve(); await nextTick() }
function mount() {
  root = document.createElement('div')
  document.body.append(root)
  app = createApp(defineComponent({ setup: () => () => h(TaskParameters, { taskKey: 'date', queryBlocked: queryBlocked.value }) }))
  app.mount(root)
}
beforeEach(() => {
  settingsState.value = cloneSettings(baseline)
  settingsState.value.revision = 'date-revision-1'
  settingsLoaded.value = true
  settingsError.value = ''
  queryBlocked.value = false
  native.invoke.mockReset()
  native.invoke.mockImplementation((_command, args) => {
    const saved = cloneSettings(settingsState.value)
    saved.params.date = { ...saved.params.date, ...args.patch }
    saved.revision = 'date-revision-2'
    return Promise.resolve(saved)
  })
})

const tier = (id: string, plot: number, diamonds: number, enabled: boolean, times = 5, locked = false) => ({
  id, plot, diamonds, enabled, times, locked, steps: 19, choices: ['p5选「當然」'], defaultEnabled: enabled,
})
const tiers = [tier('103_200', 103, 200, true, 2), tier('104_200', 104, 200, false, 1, true), tier('101_100', 101, 100, false)]
const editorState = (mode: 'single' | 'tiers' = 'tiers') => ({
  revision: 'date-revision-1', mode, choices: mode === 'single' ? tiers.map(row => ({ ...row, enabled:false, locked:false })) : tiers,
  retainedRows: mode === 'tiers' ? 1 : 0, retainedRuns: mode === 'tiers' ? 1 : 0, retainedDiamonds: mode === 'tiers' ? 50 : 0, dailyLimit: 5,
})
const button = (text: string) => [...root!.querySelectorAll('button')].find(el => el.textContent === text)!
const checkbox = (id: string) => root!.querySelector<HTMLInputElement>(`input[aria-label="启用 ${id}"]`)!
const dialog = () => root!.querySelector('[role="dialog"]')
async function click(text: string) { button(text).click(); await settle() }

describe('hotel date tier settings', () => {
  it('reads saved tiers offline and saves only explicitly changed IDs and counts', async () => {
    native.invoke.mockResolvedValueOnce(editorState()).mockResolvedValueOnce({ ...cloneSettings(settingsState.value), revision: 'date-revision-2' })
    mount(); await settle()
    expect(native.invoke).not.toHaveBeenCalled()
    await click('约会档位')
    expect(native.invoke.mock.calls).toEqual([['hotel_date_editor_state', { revision: 'date-revision-1' }]])
    expect(dialog()?.textContent).toContain('共 3 次，所选分支配置合计 450 钻')
    expect(dialog()?.textContent).toContain('继续保留 1 条其他已保存档位')
    expect(dialog()?.textContent).toContain('19 步 · p5选「當然」')
    expect(button('保存档位设置').disabled).toBe(true)
    expect(checkbox('104_200').disabled).toBe(true)
    await click('只选 100 档')
    const count = root!.querySelector<HTMLInputElement>('[aria-label="101_100 次数"]')!
    count.value = '6'; count.dispatchEvent(new Event('input', { bubbles: true })); await settle()
    expect(dialog()?.textContent).toContain('超过每日 5 次')
    expect(settingsState.value.revision).toBe('date-revision-1')
    expect(native.invoke.mock.calls).toHaveLength(1)
    await click('保存档位设置')
    expect(native.invoke.mock.calls[1]).toEqual(['save_hotel_date_tier_settings', {
      revision: 'date-revision-1', edit: { mode: 'tiers', choices: [
        { id: '103_200', enabled: false, times: 2 }, { id: '101_100', enabled: true, times: 6 },
      ] },
    }])
    expect(native.invoke.mock.calls).toHaveLength(2)
    expect(settingsState.value.revision).toBe('date-revision-2')
    expect(dialog()).toBeNull()
  })

  it('switches from single mode only when saved and can explicitly select no runs', async () => {
    native.invoke.mockResolvedValueOnce(editorState('single')).mockResolvedValueOnce({ ...cloneSettings(settingsState.value), revision: 'date-revision-2' })
    mount(); await settle(); await click('约会档位')
    expect(button('单档').getAttribute('aria-checked')).toBe('true')
    expect(button('保存档位设置').disabled).toBe(true)
    await click('多档'); await click('全不选'); await click('保存档位设置')
    expect(native.invoke.mock.calls[1]).toEqual(['save_hotel_date_tier_settings', {
      revision: 'date-revision-1', edit: { mode: 'tiers', choices: [] },
    }])
  })

  it('requires deliberate consent to clear old tiers and loses consent on mode switch', async () => {
    native.invoke.mockResolvedValueOnce(editorState()).mockResolvedValueOnce({ ...cloneSettings(settingsState.value), revision: 'date-revision-2' })
    mount(); await settle(); await click('约会档位'); await click('单档')
    expect(button('保存档位设置').disabled).toBe(true)
    const confirm = () => dialog()!.querySelector<HTMLInputElement>('input[type="checkbox"]')!
    expect(dialog()?.textContent).toContain('清除全部已保存档位')
    confirm().click(); await settle(); expect(button('保存档位设置').disabled).toBe(false)
    await click('多档'); await click('单档')
    expect(confirm().checked).toBe(false); expect(button('保存档位设置').disabled).toBe(true)
    confirm().click(); await settle(); await click('保存档位设置')
    expect(native.invoke.mock.calls[1]).toEqual(['save_hotel_date_tier_settings', { revision: 'date-revision-1', edit: { mode: 'single' } }])
  })

  it('does not overwrite a dirty single-tier draft or save a cancelled tier draft', async () => {
    native.invoke.mockResolvedValue(editorState())
    mount(); await settle()
    const input = root!.querySelector<HTMLInputElement>('#param-date-times')!
    input.value = '0'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle()
    expect(button('约会档位').disabled).toBe(true)
    await click('约会档位'); expect(native.invoke).not.toHaveBeenCalled()
    await click('取消更改'); await click('约会档位'); await click('全选'); await click('取消')
    expect(dialog()).toBeNull()
    await click('约会档位')
    expect(checkbox('101_100').checked).toBe(false)
    expect(native.invoke.mock.calls.map(call => call[0])).toEqual(['hotel_date_editor_state', 'hotel_date_editor_state'])
  })

  it.each(['revision', 'running'] as const)('discards a read response after the %s changes', async change => {
    let reply!: (data: unknown) => void
    native.invoke.mockImplementationOnce(() => new Promise(resolve => reply = resolve))
    mount(); await settle(); await click('约会档位')
    expect(dialog()?.textContent).toContain('读取约会档位')
    if (change === 'revision') settingsState.value.revision = 'changed'
    else queryBlocked.value = true
    await settle()
    reply(editorState()); await settle()
    expect(dialog()).toBeNull()
    expect(native.invoke.mock.calls.map(call => call[0])).toEqual(['hotel_date_editor_state'])
  })

  it('keeps draft and original revision on rejected save and never repeats it automatically', async () => {
    native.invoke.mockResolvedValueOnce(editorState()).mockRejectedValueOnce('revision changed')
    mount(); await settle(); await click('约会档位')
    await click('全不选'); await click('保存档位设置')
    expect(dialog()?.querySelector('[role="alert"]')?.textContent).toContain('保存失败')
    expect(checkbox('103_200').checked).toBe(false)
    expect(settingsState.value.revision).toBe('date-revision-1')
    expect(native.invoke.mock.calls).toHaveLength(2)
  })

  it('does not replace a newer settings revision with a late save response', async () => {
    let reply!: (data: SettingsSnapshot) => void
    native.invoke.mockResolvedValueOnce(editorState()).mockImplementationOnce(() => new Promise(resolve => reply = resolve))
    mount(); await settle(); await click('约会档位')
    await click('恢复档位默认'); await click('保存档位设置')
    const original = cloneSettings(settingsState.value)
    const newer = 'date-current-revision'
    settingsState.value.revision = newer; await settle()
    reply({ ...original, revision: 'date-stale-response' }); await settle()
    expect(settingsState.value.revision).toBe(newer)
    expect(dialog()).toBeNull()
    expect(native.invoke.mock.calls.map(call => call[0])).toEqual(['hotel_date_editor_state', 'save_hotel_date_tier_settings'])
  })
  it('reconciles a successful save after the running state closes the editor', async () => {
    let reply!: (data: SettingsSnapshot) => void
    native.invoke.mockResolvedValueOnce(editorState()).mockImplementationOnce(() => new Promise(resolve => reply = resolve))
    mount(); await settle(); await click('约会档位')
    expect(root!.querySelector('label[for="param-date-times"]')?.textContent).toBe('单档约会次数')
    await click('全不选'); await click('保存档位设置')
    queryBlocked.value = true; await settle()
    expect(dialog()).toBeNull()
    reply({ ...cloneSettings(settingsState.value), revision: 'date-committed' }); await settle()
    expect(settingsState.value.revision).toBe('date-committed')
    expect(root!.textContent).not.toContain('约会档位已保存')
  })
})
afterEach(() => { app?.unmount(); app = undefined; root?.remove(); root = undefined })

describe('complete public hotel date', () => {
  it('uses the canonical native date capability without changing original37 order or catalogue selection', () => {
    expect(catalog).toHaveLength(97)
    expect(catalog.find(row => row.key === 'date')?.selectedByDefault).toBe(false)
    expect(core.executableTaskKeys.slice(0, 37)).toEqual(old)
    expect(core.executableTaskKeys.at(-1)).toBe('date')
    expect(runnableKeys(['mainquest', 'date', 'resources'], core)).toBe(true)
    expect(runnableKeys(['date', 'equipmake', 'dailytask'], core)).toBe(true)
  })

  it('requires backend date capability and rejects duplicate unsupported or unadvertised mixed tasks', () => {
    expect(runnableKeys(['date'], { ...core, executableTasks: 37, executableTaskKeys: old })).toBe(false)
    expect(runnableKeys(['date'], null)).toBe(false)
    for (const key of ['dispatch', 'guildbox', 'guildwar', 'recruit', 'fx_equip']) {
      expect(runnableKeys(['date', key], core)).toBe(false)
    }
    expect(runnableKeys(['date', 'date'], core)).toBe(false)
    expect(runnableKeys([], core)).toBe(false)
    expect(native.invoke).not.toHaveBeenCalled()
  })

  it('keeps default five and explicit zero false hidden order without projecting runtime authority', () => {
    expect(Object.fromEntries(contract.params.date.fields.map(field => [field.name, field.default]))).toEqual({
      times: 5, partner: 10512, plot: 103, skip: false, dry_run: false,
    })
    expect(contract.params.date.fields.find(field => field.name === 'times')).toMatchObject({ min: 0, max: 10 })
    const original = { times: 0, partner: 0, skip: false, dry_run: false,
      tiers: [{ id: 'first', plot: 104, times: 1 }, { id: 'second', plot: 103, times: 0, enabled: false }],
      opaque: { future: 7 } }
    const before = JSON.stringify(original)
    expect(runnableKeys(['date'], core)).toBe(true)
    expect(JSON.stringify(original)).toBe(before)
    expect(native.invoke).not.toHaveBeenCalled()
  })

  it('the actual date editor keeps drafts until explicit canonical save and accepts zero without starting work', async () => {
    mount(); await settle()
    const times = root!.querySelector<HTMLInputElement>('#param-date-times')!
    expect(times.min).toBe('0'); expect(times.max).toBe('10')
    times.value = '0'; times.dispatchEvent(new Event('input', { bubbles: true }))
    const plot = root!.querySelector<HTMLSelectElement>('#param-date-plot')!
    plot.value = '104'; plot.dispatchEvent(new Event('change', { bubbles: true }))
    for (const label of ['使用「跳过」按钮（会少拿钻石）', '只查看不领取']) {
      const input = root!.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)!
      input.checked = true; input.dispatchEvent(new Event('change', { bubbles: true }))
    }
    await settle()
    expect(settingsState.value.params.date.times).toBe(5)
    expect(native.invoke).not.toHaveBeenCalled()
    root!.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
    await settle()
    expect(native.invoke.mock.calls).toEqual([['save_task_parameters', {
      revision: 'date-revision-1', key: 'date',
      patch: { times: 0, partner: 10512, plot: 104, skip: true, dry_run: true },
    }]])
    expect(settingsState.value.params.date.times).toBe(0)
    expect(settingsState.value.params.date.skip).toBe(true)
    expect(native.invoke.mock.calls.some(call => /execute|start|login/.test(call[0]))).toBe(false)
  })

  it('a date revision conflict leaves the original saved row and editable draft without executing anything', async () => {
    native.invoke.mockRejectedValueOnce('Original date revision changed')
    mount(); await settle()
    const times = root!.querySelector<HTMLInputElement>('#param-date-times')!
    times.value = '0'; times.dispatchEvent(new Event('input', { bubbles: true }))
    await settle()
    root!.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
    await settle()
    expect(root!.querySelector('[role="alert"]')?.textContent).toContain('Original date revision changed')
    expect(settingsState.value.revision).toBe('date-revision-1')
    expect(settingsState.value.params.date.times).toBe(5)
    expect(times.value).toBe('0')
    expect(native.invoke.mock.calls).toHaveLength(1)
    expect(native.invoke.mock.calls[0][0]).toBe('save_task_parameters')
  })
})
