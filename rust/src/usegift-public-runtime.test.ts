import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, type App } from 'vue'
import TaskParameters from './components/TaskParameters.vue'
import TaskOutcome from './components/TaskOutcome.vue'
import { applySettings, cloneSettings, settingsLoaded, settingsState, type SettingsSnapshot } from './settings'
import { runnableKeys } from './task-runtime'
import type { CoreStatus, TaskOutcome as Outcome } from './types'
import catalog from '../data/tasks.json'

const native = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: native.invoke }))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({ props: ['disabled', 'attrType', 'loading'], setup: (p, { slots, attrs }) => () => h('button', { ...attrs, type: p.attrType || 'button', disabled: p.disabled || p.loading }, slots.default?.()) }),
  NSwitch: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (p, { emit, attrs }) => () => h('input', { ...attrs, type: 'checkbox', checked: p.value, disabled: p.disabled, onChange: (e: Event) => emit('update:value', (e.target as HTMLInputElement).checked) }) }),
  NInputNumber: defineComponent({ props: ['value', 'disabled', 'min', 'max', 'precision'], emits: ['update:value'], setup: (p, { emit, attrs }) => () => h('input', { ...attrs, type: 'number', value: p.value ?? '', disabled: p.disabled, min: p.min, max: p.max, onInput: (e: Event) => { const value = (e.target as HTMLInputElement).value; emit('update:value', value === '' ? null : Number(value)) } }) }),
  NInput: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (p, { emit, attrs }) => () => h('input', { ...attrs, value: p.value, disabled: p.disabled, onInput: (e: Event) => emit('update:value', (e.target as HTMLInputElement).value) }) }),
  NSelect: defineComponent({ setup: () => () => null }),
  NTag: defineComponent({ setup: (_, { slots }) => () => h('span', slots.default?.()) }),
}))

const original43 = ['resources', 'sign', 'mail', 'dailygift', 'online', 'goldtouch', 'mainquest', 'feat',
  '7day', 'yueka', 'actbox', 'fund', 'vipgift', 'gapscan', 'bag', 'friendenergy', 'dramabox', 'hallows',
  'shops', 'hangji', 'lucky', 'eliteclaim', 'actdaily', 'actchest', '7goal', '7goallev', 'vediolike',
  'pvp', 'homepet', 'ts', 'festival', 'orderact', 'giftcode', 'donate', 'tower', 'equipmake', 'dailytask',
  'date', 'fastcombat', 'battlepass', 'dispatch', 'stonedun', 'arena']
const public44 = [...original43, 'usegift', 'guildboss']
const core: CoreStatus = { version: 'public44', transport: 'fixture', sendProtocols: 0, receiveProtocols: 0,
  tasks: 86, executableTasks: 45, executableTaskKeys: public44, codecVerified: true }
const baseline = cloneSettings(settingsState.value)
let app: App | undefined
let root: HTMLDivElement
async function settle() { await Promise.resolve(); await nextTick(); await Promise.resolve(); await nextTick() }
function mountParameters() {
  root = document.createElement('div'); document.body.append(root)
  app = createApp(TaskParameters, { taskKey: 'usegift' }); app.mount(root)
}
function mountOutcome(outcome: Outcome) {
  root = document.createElement('div'); document.body.append(root)
  app = createApp(TaskOutcome, { outcome }); app.mount(root)
}
function submit() { root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })) }
function number(name: string, value: string) {
  const input = root.querySelector<HTMLInputElement>(`#param-usegift-${name}`)!
  input.value = value; input.dispatchEvent(new Event('input', { bubbles: true }))
}
beforeEach(() => {
  settingsState.value = cloneSettings(baseline); settingsState.value.revision = 'revision-public44'
  settingsState.value.params.usegift = { use: false, sub_bid: 0, sort_id: 1, max_use: 1, dry_run: true }
  settingsLoaded.value = true; native.invoke.mockReset()
  native.invoke.mockImplementation((command, args) => {
    if (command !== 'save_task_parameters') return Promise.reject(new Error(`Unexpected IPC ${command}`))
    const saved = cloneSettings(settingsState.value); saved.revision = 'revision-saved44'
    saved.params.usegift = cloneSettings(args.patch)
    return Promise.resolve(saved)
  })
})
afterEach(() => { app?.unmount(); app = undefined; root?.remove() })

describe('normal public44 usegift functional entry', () => {
  it('requires the backend44 capability for single and batch selections while keeping recruit and Boss closed', () => {
    expect(public44.slice(0, 43)).toEqual(original43); expect(new Set(public44).size).toBe(45)
    expect(runnableKeys(['usegift'], core)).toBe(true)
    expect(runnableKeys(['resources', 'usegift'], core)).toBe(true)
    expect(runnableKeys(['usegift'], { ...core, executableTasks: 43, executableTaskKeys: original43 })).toBe(false)
    for (const keys of [[], ['usegift', 'usegift'], ['usegift', 'recruit'], ['usegift', 'sweep']]) expect(runnableKeys(keys, core)).toBe(false)
    expect(runnableKeys(['usegift'], null)).toBe(false)
    expect(catalog.find(task => task.key === 'usegift')?.selectedByDefault).toBe(false)
  })
  it('renders the existing safe default controls without saving or executing', async () => {
    mountParameters(); await settle()
    const switches = [...root.querySelectorAll<HTMLInputElement>('input[type=checkbox]')]
    expect(switches.map(input => input.checked)).toEqual([false, true])
    expect(root.querySelector<HTMLInputElement>('#param-usegift-sub_bid')!.value).toBe('0')
    expect(root.querySelector<HTMLInputElement>('#param-usegift-sort_id')!.value).toBe('1')
    expect(root.querySelector<HTMLInputElement>('#param-usegift-max_use')!.value).toBe('1')
    expect(native.invoke.mock.calls).toEqual([])
  })
  it('saves exact visible false and zero fields through the revision IPC without sending hidden fields or task commands', async () => {
    mountParameters(); await settle()
    const dry = root.querySelector<HTMLInputElement>('input[aria-label="只查看不操作"]')!
    dry.checked = false; dry.dispatchEvent(new Event('change', { bubbles: true }))
    number('sub_bid', '0'); number('sort_id', '0'); number('max_use', '0'); await settle()
    submit(); await settle()
    expect(native.invoke.mock.calls).toEqual([['save_task_parameters', {
      revision: 'revision-public44', key: 'usegift', patch: { use: false, sub_bid: 0, sort_id: 0, max_use: 0, dry_run: false },
    }]])
    expect(settingsState.value.params.usegift).toEqual({ use: false, sub_bid: 0, sort_id: 0, max_use: 0, dry_run: false })
    expect(settingsState.value.revision).toBe('revision-saved44')
    expect(native.invoke.mock.calls.some(call => /execute|batch|login/.test(call[0]))).toBe(false)
  })
  it('discards a late save response after the original settings revision changes', async () => {
    let finish!: (saved: SettingsSnapshot) => void
    native.invoke.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
    mountParameters(); await settle(); submit(); await settle()
    const current = cloneSettings(settingsState.value); current.revision = 'revision-new-source'
    current.params.usegift.max_use = 5; applySettings(current)
    const old = cloneSettings(baseline); old.revision = 'revision-obsolete'
    old.params.usegift = { use: false, sub_bid: 0, sort_id: 0, max_use: 0, dry_run: false }
    finish(old); await settle()
    expect(settingsState.value.revision).toBe('revision-new-source'); expect(settingsState.value.params.usegift.max_use).toBe(5)
    expect(root.textContent).toContain('设置已更新，请重新读取当前参数')
    expect(native.invoke.mock.calls.map(call => call[0])).toEqual(['save_task_parameters'])
  })
  it('shows unknown attempts as pending verification and retains the confirmed prefix without calling them claimable rewards', () => {
    mountOutcome({ task: 'usegift', kind: 'pending', done: 1, remainingRewards: 1,
      detail: '已确认1个；后续原生尝试待核实，原记录保留且未重发' })
    expect(root.textContent).toContain('待核实'); expect(root.textContent).toContain('已确认 1 项')
    expect(root.textContent).toContain('未完成 1 项'); expect(root.textContent).toContain('未重发')
    expect(root.textContent).not.toContain('待领取'); expect(root.textContent).not.toContain('已完成')
    expect(native.invoke.mock.calls).toEqual([])
  })
  it('renders a fully confirmed gift result with its confirmed count after settlement', () => {
    mountOutcome({ task: 'usegift', kind: 'completed', done: 1, remainingRewards: 0, detail: '自選信物已确认使用1个' })
    expect(root.textContent).toContain('已完成'); expect(root.textContent).toContain('已确认 1 项')
    expect(root.textContent).not.toContain('待核实'); expect(root.textContent).not.toContain('待领取')
    expect(native.invoke.mock.calls).toEqual([])
  })
})
