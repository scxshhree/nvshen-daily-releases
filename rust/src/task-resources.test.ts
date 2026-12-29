import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App } from 'vue'
import TaskResources from './components/TaskResources.vue'
import type { ResourceSnapshot } from './types'

const native = vi.hoisted(() => ({ invoke: vi.fn(), active: false }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => native.active, invoke: native.invoke }))

const snapshot = (): ResourceSnapshot => ({
  role: { rid: 9, serverId: 'ns_300', name: '资源甲', level: 80 },
  generation: 7, sequence: 5, querySequence: 6, observedAt: '2026-11-21T00:00:00Z',
  serverTime: 1795219200, source: 'sessionPush', kind: 'queried',
  fields: [
    { key: 'coin', label: '金幣', value: 4294967295 },
    { key: 'gold', label: '鑽石', value: 0 },
    { key: 'energy', label: '派遣情報', value: 53 },
  ],
})
const current = ref(snapshot())
const writeText = vi.fn<(text: string) => Promise<void>>()
let originalClipboard: PropertyDescriptor | undefined
let root: HTMLDivElement
let app: App

beforeEach(() => {
  current.value = snapshot()
  native.active = false
  native.invoke.mockReset().mockResolvedValue(undefined)
  writeText.mockReset().mockResolvedValue(undefined)
  originalClipboard = Object.getOwnPropertyDescriptor(navigator, 'clipboard')
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } })
  root = document.createElement('div')
  document.body.append(root)
  app = createApp(defineComponent({ setup: () => () => h(TaskResources, { snapshot: current.value }) }))
  app.mount(root)
})
afterEach(() => {
  app.unmount()
  root.remove()
  vi.restoreAllMocks()
  if (originalClipboard) Object.defineProperty(navigator, 'clipboard', originalClipboard)
  else Reflect.deleteProperty(navigator, 'clipboard')
})

async function search(value: string) {
  const input = root.querySelector('input')!
  input.value = value
  input.dispatchEvent(new Event('input', { bubbles: true }))
  await nextTick()
}
const labels = () => [...root.querySelectorAll('dt')].map(row => row.textContent)
const copy = () => [...root.querySelectorAll('button')].find(button => button.textContent?.trim() === '复制全部')!
async function settle() {
  for (let i = 0; i < 4; i++) { await Promise.resolve(); await nextTick() }
}

describe('resource detail', () => {
  it('filters by key, label and exact balance, and copies all original fields', async () => {
    expect(labels()).toEqual(['金幣', '鑽石', '派遣情報'])
    expect(root.textContent).toContain('4,294,967,295')
    await search(' COIN ')
    expect(labels()).toEqual(['金幣'])
    await search('鑽石')
    expect(labels()).toEqual(['鑽石'])
    expect(root.querySelector('dd')?.textContent).toBe('0')
    await search('4294967295')
    expect(labels()).toEqual(['金幣'])
    await search('unknown')
    expect(root.textContent).toContain('没有匹配的资源')
    copy().click()
    await settle()
    expect(writeText).toHaveBeenCalledExactlyOnceWith('金幣 = 4294967295\n鑽石 = 0\n派遣情報 = 53')
    expect(native.invoke).not.toHaveBeenCalled()
    expect(root.querySelector('[role="status"]')?.textContent).toBe('已复制 3 项资源')
  })

  it('ignores old clipboard feedback after role changes and copies only the current snapshot on the next click', async () => {
    let finish!: () => void
    writeText.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
    await search('gold')
    copy().click()
    await nextTick()
    expect(copy().disabled).toBe(true)
    current.value = {
      ...snapshot(),
      generation: 8,
      role: { ...current.value.role, serverId: 'ns_301', name: '资源乙' },
      fields: [{ key: 'coin', label: '金幣', value: 7 }],
    }
    await nextTick()
    finish()
    await settle()
    expect(root.querySelector('input')?.value).toBe('')
    expect(root.querySelector('[role="status"]')).toBeNull()
    expect(copy().disabled).toBe(false)
    copy().click()
    await settle()
    expect(writeText).toHaveBeenLastCalledWith('金幣 = 7')
    expect(root.querySelector('[role="status"]')?.textContent).toBe('已复制 1 项资源')
  })

  it('reports a blocked clipboard and disables copy when no fields are available', async () => {
    writeText.mockRejectedValueOnce(new Error('clipboard blocked'))
    copy().click()
    await settle()
    expect(root.querySelector('[role="alert"]')?.textContent).toBe('未能复制资源')
    expect(copy().disabled).toBe(false)
    current.value = { ...current.value, fields: [] }
    await nextTick()
    expect(root.querySelector('[role="alert"]')).toBeNull()
    expect(copy().disabled).toBe(true)
    expect(root.textContent).toContain('没有可显示的资源')
  })

  it.each(['Windows NT 10.0', 'Android 15'])('uses the native clipboard on %s and never falls back after rejection', async userAgent => {
    native.active = true
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(userAgent)
    copy().click()
    await settle()
    expect(native.invoke).toHaveBeenCalledExactlyOnceWith('application_write_clipboard', {
      text: '金幣 = 4294967295\n鑽石 = 0\n派遣情報 = 53',
    })
    expect(writeText).not.toHaveBeenCalled()
    expect(root.querySelector('[role="status"]')?.textContent).toBe('已复制 3 项资源')

    native.invoke.mockRejectedValueOnce(new Error('window lost focus'))
    copy().click()
    await settle()
    expect(native.invoke).toHaveBeenCalledTimes(2)
    expect(root.querySelector('[role="alert"]')?.textContent).toBe('未能复制资源')
    expect(writeText).not.toHaveBeenCalled()
  })
})
