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

const original44 = ["resources", "sign", "mail", "dailygift", "online", "goldtouch", "mainquest", "feat", "7day", "yueka", "actbox", "fund", "vipgift", "gapscan", "bag", "friendenergy", "dramabox", "hallows", "shops", "hangji", "lucky", "eliteclaim", "actdaily", "actchest", "7goal", "7goallev", "vediolike", "pvp", "homepet", "ts", "festival", "orderact", "giftcode", "donate", "tower", "equipmake", "dailytask", "date", "fastcombat", "battlepass", "dispatch", "stonedun", "arena", "usegift"]
const public45 = [...original44, 'guildboss']
const core: CoreStatus = { version: 'public45', transport: 'fixture', sendProtocols: 0, receiveProtocols: 0,
  tasks: 86, executableTasks: 45, executableTaskKeys: public45, codecVerified: true }
const baseline = cloneSettings(settingsState.value)
let app: App | undefined
let root: HTMLDivElement
async function settle() { await Promise.resolve(); await nextTick(); await Promise.resolve(); await nextTick() }
function mountParameters() {
  root = document.createElement('div'); document.body.append(root)
  app = createApp(TaskParameters, { taskKey: 'guildboss' }); app.mount(root)
}
function mountOutcome(outcome: Outcome) { root = document.createElement('div'); document.body.append(root); app = createApp(TaskOutcome, { outcome }); app.mount(root) }
function submit() { root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })) }
function number(name: string, value: string) {
  const input = root.querySelector<HTMLInputElement>(`#param-guildboss-${name}`)!
  input.value = value; input.dispatchEvent(new Event('input', { bubbles: true }))
}
beforeEach(() => {
  settingsState.value = cloneSettings(baseline); settingsState.value.revision = 'boss-revision45'
  settingsState.value.params.guildboss = { want: 3, dry_run: false, buy_limit: 1, times: 3, formation_type: 0, race_sweep: true }
  settingsLoaded.value = true; native.invoke.mockReset()
  native.invoke.mockImplementation((command, args) => {
    if (command !== 'save_task_parameters') return Promise.reject(new Error(`Unexpected IPC ${command}`))
    const saved = cloneSettings(settingsState.value); saved.revision = 'boss-saved45'; Object.assign(saved.params.guildboss, cloneSettings(args.patch))
    return Promise.resolve(saved)
  })
})
afterEach(() => { app?.unmount(); app = undefined; root?.remove() })

describe('normal public45 Boss entry', () => {
  it('retains all44 capabilities and admits only the exact45th Boss key while keeping recruit sweep and race closed', () => {
    expect(public45.slice(0, 44)).toEqual(original44); expect(public45[42]).toBe('arena'); expect(public45[43]).toBe('usegift')
    expect(public45[44]).toBe('guildboss'); expect(new Set(public45).size).toBe(45)
    expect(runnableKeys(['guildboss'], core)).toBe(true); expect(runnableKeys(['resources', 'guildboss', 'usegift'], core)).toBe(true)
    expect(runnableKeys(['guildboss'], { ...core, executableTaskKeys: original44, executableTasks: 44 })).toBe(false)
    for (const keys of [[], ['guildboss', 'guildboss'], ['guildboss', 'recruit'], ['guildboss', 'sweep'], ['guildrace']]) expect(runnableKeys(keys, core)).toBe(false)
    expect(runnableKeys(['guildboss'], null)).toBe(false); expect(catalog.find(task => task.key === 'guildboss')?.selectedByDefault).toBe(true)
  })
  it('renders ordinary Boss settings without presenting the retired race switch', async () => {
    mountParameters(); await settle()
    expect([...root.querySelectorAll<HTMLInputElement>('input[type=checkbox]')].map(input => input.checked)).toEqual([false])
    expect(root.textContent).not.toContain('竞态')
    for (const [key, value] of Object.entries({ want: '3', buy_limit: '1', times: '3', formation_type: '0' })) expect(root.querySelector<HTMLInputElement>(`#param-guildboss-${key}`)!.value).toBe(value)
    expect(native.invoke.mock.calls).toEqual([])
  })
  it('saves explicit zero and false without writing the retained race field or sending any gameplay request', async () => {
    mountParameters(); await settle(); number('want', '0'); number('buy_limit', '0'); number('times', '6'); number('formation_type', '0'); await settle()
    submit(); await settle()
    expect(native.invoke.mock.calls).toEqual([['save_task_parameters', { revision: 'boss-revision45', key: 'guildboss',
      patch: { want: 0, dry_run: false, buy_limit: 0, times: 6, formation_type: 0 } }]])
    expect(settingsState.value.params.guildboss).toEqual({ want: 0, dry_run: false, buy_limit: 0, times: 6, formation_type: 0, race_sweep: true })
    expect(settingsState.value.revision).toBe('boss-saved45'); expect(native.invoke.mock.calls.some(call => /execute|batch|login/.test(call[0]))).toBe(false)
  })
  it('retains current settings when a source revision changes before the old save response returns', async () => {
    let finish!: (saved: SettingsSnapshot) => void
    native.invoke.mockImplementationOnce(() => new Promise(resolve => { finish = resolve })); mountParameters(); await settle(); submit(); await settle()
    const current = cloneSettings(settingsState.value); current.revision = 'boss-current-source'; current.params.guildboss.want = 0; applySettings(current)
    const old = cloneSettings(baseline); old.revision = 'boss-obsolete'; finish(old); await settle()
    expect(settingsState.value.revision).toBe('boss-current-source'); expect(settingsState.value.params.guildboss.want).toBe(0)
    expect(root.textContent).toContain('设置已更新，请重新读取当前参数'); expect(native.invoke.mock.calls.map(call => call[0])).toEqual(['save_task_parameters'])
  })
  it('reports a confirmed Boss prefix and later unknown attempt as pending verification without claiming reward availability', () => {
    mountOutcome({ task: 'guildboss', kind: 'pending', done: 1, remainingRewards: 1, detail: '公會Boss确认1次，原尝试待核实且未重发' })
    expect(root.textContent).toContain('待核实'); expect(root.textContent).toContain('已确认 1 项'); expect(root.textContent).toContain('未完成 1 项')
    expect(root.textContent).not.toContain('待领取'); expect(root.textContent).not.toContain('已完成'); expect(native.invoke.mock.calls).toEqual([])
  })
  it('shows one independently settled Boss action as confirmed without claiming a kill or separate rewards', () => {
    mountOutcome({ task: 'guildboss', kind: 'completed', done: 1, remainingRewards: 0, detail: '公會Boss确认挑战0次、扫荡1次；购买0次，钻石支出0；日常仍有待办' })
    expect(root.textContent).toContain('已完成'); expect(root.textContent).toContain('已确认 1 项'); expect(root.textContent).toContain('钻石支出0')
    expect(root.textContent).not.toContain('已击杀'); expect(root.textContent).not.toContain('待领取'); expect(native.invoke.mock.calls).toEqual([])
  })
})
