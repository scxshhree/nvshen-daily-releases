import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, type App } from 'vue'
import LicenseStatus from './components/LicenseStatus.vue'

const host = vi.hoisted(() => ({ native: true, invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: host.invoke, isTauri: () => host.native }))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({
    props: ['disabled', 'loading'],
    setup: (props, { slots, attrs }) => () => h('button', { ...attrs, disabled: props.disabled || props.loading }, slots.default?.()),
  }),
}))
let root: HTMLDivElement, app: App
const status = () => root.querySelector('[role="status"]')?.textContent
const refresh = () => root.querySelector('button')!

async function settle() {
  await Promise.resolve()
  await Promise.resolve()
  await nextTick()
}

function mount() {
  root = document.createElement('div')
  document.body.append(root)
  app = createApp(LicenseStatus)
  app.mount(root)
}

beforeEach(() => {
  host.native = true
  host.invoke.mockReset().mockResolvedValue({ status: 'unavailable' })
})
afterEach(() => { app.unmount(); root.remove() })

it('reads only the native authorization state and supports a later read after the policy becomes available', async () => {
  mount()
  await settle()
  expect(host.invoke).not.toHaveBeenCalled()
  expect(status()).toBe('尚未查看授权状态')
  refresh().click()
  await settle()
  expect(host.invoke.mock.calls).toEqual([['license_status']])
  expect(status()).toBe('授权状态暂不可用')
  host.invoke.mockResolvedValue({ status: 'enabled' })
  refresh().click()
  refresh().click()
  await settle()
  expect(host.invoke.mock.calls).toEqual([['license_status'], ['license_status']])
  expect(status()).toBe('授权校验已启用')
})

it('shows only the public status and never displays other payload fields or a raw error', async () => {
  host.invoke.mockResolvedValue({ status: 'enabled', allow: ['private rule'] })
  mount()
  refresh().click()
  await settle()
  expect(status()).toBe('授权校验已启用')
  expect(root.textContent).not.toContain('private rule')
  host.invoke.mockRejectedValue('private transport error')
  refresh().click()
  await settle()
  expect(status()).toBe('授权状态暂不可用')
  expect(root.textContent).not.toContain('private transport error')
})

it('keeps browser preview separate from native authorization status', async () => {
  host.native = false
  mount()
  await settle()
  expect(host.invoke).not.toHaveBeenCalled()
  expect(refresh()).toBeNull()
  expect(status()).toBe('仅原生客户端可查看授权状态')
})
