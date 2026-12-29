import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, type App } from 'vue'
import EnvironmentSelfcheck from './components/EnvironmentSelfcheck.vue'

const host = vi.hoisted(() => ({ native: true, invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: host.invoke, isTauri: () => host.native }))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({
    props: ['disabled', 'loading'],
    setup: (props, { slots }) => () => h('button', { disabled: props.disabled || props.loading }, slots.default?.()),
  }),
}))
let root: HTMLDivElement, app: App
const status = () => root.querySelector('[role="status"]')?.textContent
const run = () => root.querySelector('button')!
const rows = () => [...root.querySelectorAll('dd')].map(row => row.textContent)

async function settle() {
  await Promise.resolve()
  await Promise.resolve()
  await nextTick()
}

function mount() {
  root = document.createElement('div')
  document.body.append(root)
  app = createApp(EnvironmentSelfcheck)
  app.mount(root)
}

beforeEach(() => {
  host.native = true
  host.invoke.mockReset()
})
afterEach(() => { app.unmount(); root.remove() })

it('runs only on demand and accepts a healthy first run with no saved data', async () => {
  host.invoke.mockResolvedValue({ core: 'ready', directory: 'notSaved', settings: 'notSaved', accounts: 'notSaved' })
  mount()
  expect(status()).toBe('尚未运行')
  expect(host.invoke).not.toHaveBeenCalled()
  run().click()
  run().click()
  await settle()
  expect(host.invoke.mock.calls).toEqual([['environment_selfcheck']])
  expect(status()).toBe('自检完成，未发现异常')
  expect(rows()).toEqual(['正常', '尚未建立', '尚未保存，使用默认设置', '尚未保存账号'])
})

it('separates unavailable data from skipped checks and replaces stale results on retry', async () => {
  host.invoke.mockResolvedValueOnce({
    core: 'ready', directory: 'unavailable', settings: 'notChecked', accounts: 'notChecked', path: 'private path',
  })
  mount()
  run().click()
  await settle()
  expect(status()).toBe('自检发现需要处理的项目')
  expect(rows()).toEqual(['正常', '不可读取', '未检查', '未检查'])
  expect(root.textContent).not.toContain('private path')
  host.invoke.mockRejectedValue('private transport error')
  run().click()
  await nextTick()
  expect(rows()).toEqual([])
  await settle()
  expect(status()).toBe('环境自检未完成')
  expect(root.textContent).not.toContain('private transport error')
})

it('does not attempt a native check in the browser preview', () => {
  host.native = false
  mount()
  expect(run()).toBeNull()
  expect(status()).toBe('仅原生客户端可运行环境自检')
  expect(host.invoke).not.toHaveBeenCalled()
})
