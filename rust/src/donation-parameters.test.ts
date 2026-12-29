import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App } from 'vue'
import TaskParameters from './components/TaskParameters.vue'
import TaskOutcome from './components/TaskOutcome.vue'
import { applySettings, cloneSettings, settingsLoaded, settingsState } from './settings'

const native = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: native.invoke }))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({ props: ['disabled', 'attrType', 'loading'], setup: (p, { slots, attrs }) => () => h('button', { ...attrs, type: p.attrType || 'button', disabled: p.disabled || p.loading }, slots.default?.()) }),
  NSwitch: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (p, { emit, attrs }) => () => h('input', { ...attrs, type: 'checkbox', checked: p.value, disabled: p.disabled, onChange: (e: Event) => emit('update:value', (e.target as HTMLInputElement).checked) }) }),
  NInput: defineComponent({ setup: () => () => null }),
  NInputNumber: defineComponent({ setup: () => () => null }),
  NSelect: defineComponent({ setup: () => () => null }),
  NTag: defineComponent({ setup: (_, { slots }) => () => h('span', slots.default?.()) }),
}))

const baseline = cloneSettings(settingsState.value)
const key = ref('donate')
let app: App | undefined
let root: HTMLDivElement
async function settle() { await Promise.resolve(); await nextTick(); await Promise.resolve(); await nextTick() }
function mount() {
  root = document.createElement('div'); document.body.append(root)
  app = createApp(defineComponent({ setup: () => () => h(TaskParameters, { taskKey: key.value }) }))
  app.mount(root)
}
function button(text: string) { return [...root.querySelectorAll('button')].find(node => node.textContent === text)! }
function formSubmit() { root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })) }
function flags() { return [...root.querySelectorAll<HTMLInputElement>('input[type=checkbox]')].map(node => node.checked) }
function state(overrides = {}) {
  return { revision: 'revision-1', doDonate: true, coinTypeEnabled: true, claim: false, dryRun: true, ...overrides }
}
beforeEach(() => {
  settingsState.value = cloneSettings(baseline); settingsState.value.revision = 'revision-1'
  settingsState.value.params.donate = { do_donate: false, claim: true, dry_run: false }
  settingsLoaded.value = true; key.value = 'donate'
  native.invoke.mockReset()
  native.invoke.mockImplementation(command => Promise.resolve(command === 'donation_parameter_state'
    ? state() : { ...cloneSettings(settingsState.value), revision: 'revision-2' }))
})
afterEach(() => { app?.unmount(); app = undefined; root?.remove() })

describe('original donation parameter projection', () => {
  it('loads original flags rather than projected defaults without saving or running', async () => {
    mount(); await settle()
    expect(flags()).toEqual([true, false, true])
    expect(native.invoke.mock.calls).toEqual([['donation_parameter_state', { revision: 'revision-1' }]])
    expect(settingsState.value.params.donate).toEqual({ do_donate: false, claim: true, dry_run: false })
  })
  it('preserves a requested flag with disabled original types and saves only explicit switches', async () => {
    native.invoke.mockImplementation(command => Promise.resolve(command === 'donation_parameter_state'
      ? state({ coinTypeEnabled: false }) : { ...cloneSettings(settingsState.value), revision: 'revision-2' }))
    mount(); await settle()
    expect(root.textContent).toContain('金币捐献类型未启用')
    expect(flags()).toEqual([true, false, true])
    formSubmit(); await settle()
    expect(native.invoke.mock.calls.find(call => call[0] === 'save_task_parameters')).toEqual([
      'save_task_parameters', { revision: 'revision-1', key: 'donate', patch: { do_donate: true, claim: false, dry_run: true } },
    ])
    expect(native.invoke.mock.calls.some(call => /execute|start|login/.test(call[0]))).toBe(false)
  })
  it('read failures block save and never repair hidden options using defaults', async () => {
    native.invoke.mockRejectedValue('原始捐献类型无效')
    mount(); await settle()
    expect(root.textContent).toContain('原始捐献类型无效')
    expect(button('保存参数').disabled).toBe(true)
    formSubmit(); await settle()
    expect(native.invoke.mock.calls.map(call => call[0])).toEqual(['donation_parameter_state'])
  })
  it.each([
    { revision: 'foreign' }, { doDonate: 1 }, { coinTypeEnabled: null }, { claim: 'true' }, { dryRun: undefined },
  ])('rejects a malformed or wrong-revision projection %o', async invalid => {
    native.invoke.mockResolvedValue(state(invalid))
    mount(); await settle()
    expect(button('保存参数').disabled).toBe(true)
    expect(root.textContent).toContain('捐献参数与当前保存版本不一致')
    expect(settingsState.value.params.donate.do_donate).toBe(false)
  })
  it('a late donation read cannot replace another task draft', async () => {
    let finish!: (value: unknown) => void
    native.invoke.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
    mount(); await settle()
    key.value = 'sign'; await settle()
    finish(state()); await settle()
    expect(root.textContent).not.toContain('金币捐献')
    formSubmit(); await settle()
    const saved = native.invoke.mock.calls.find(call => call[0] === 'save_task_parameters')
    expect(saved?.[1].key).toBe('sign')
    expect(saved?.[1].patch).toEqual(baseline.params.sign)
  })
  it('global revision changes discard the old projection and read the new original state', async () => {
    let finish!: (value: unknown) => void
    native.invoke.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
    mount(); await settle()
    const later = cloneSettings(settingsState.value); later.revision = 'revision-current'
    native.invoke.mockResolvedValue(state({ revision: 'revision-current', doDonate: false, claim: true, dryRun: false }))
    applySettings(later); await settle()
    finish(state()); await settle()
    expect(flags()).toEqual([false, true, false])
    expect(native.invoke.mock.calls.at(-1)).toEqual(['donation_parameter_state', { revision: 'revision-current' }])
  })
  it('unmounting discards the pending read without saving', async () => {
    let finish!: (value: unknown) => void
    native.invoke.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
    mount(); await settle()
    app!.unmount(); app = undefined
    finish(state()); await settle()
    expect(settingsState.value.params.donate.do_donate).toBe(false)
    expect(native.invoke.mock.calls.map(call => call[0])).toEqual(['donation_parameter_state'])
  })
  it('default reset remains draft-only and cancel rereads saved original flags', async () => {
    mount(); await settle()
    button('恢复默认').click(); await settle()
    expect(flags()).toEqual([false, true, false])
    expect(native.invoke.mock.calls.map(call => call[0])).toEqual(['donation_parameter_state'])
    button('取消更改').click(); await settle()
    expect(flags()).toEqual([true, false, true])
    expect(native.invoke.mock.calls.map(call => call[0])).toEqual(['donation_parameter_state', 'donation_parameter_state'])
  })
  it('failed donation outcome preserves confirmed prefix and labels remaining actions', () => {
    root = document.createElement('div'); document.body.append(root)
    app = createApp(TaskOutcome, { outcome: {
      task: 'donate', kind: 'failed', done: 1, remainingRewards: 2, detail: '后续宝箱应答未确认',
    } })
    app.mount(root)
    expect(root.textContent).toContain('已确认 1 项')
    expect(root.textContent).toContain('未完成 2 项')
    expect(root.textContent).toContain('后续宝箱应答未确认')
  })
})
