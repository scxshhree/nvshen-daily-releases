import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, type App } from 'vue'
import GiftCodePreview from './components/GiftCodePreview.vue'
import { settingsLoaded, settingsState } from './settings'

const native = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: native.invoke }))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({ props: ['disabled', 'loading'], setup: (p, { slots, attrs }) =>
    () => h('button', { ...attrs, disabled: p.disabled || p.loading }, slots.default?.()) }),
}))
let app: App | undefined
let root: HTMLDivElement
async function settle() { await Promise.resolve(); await nextTick(); await Promise.resolve(); await nextTick() }
function mount() { root = document.createElement('div'); document.body.append(root); app = createApp(GiftCodePreview); app.mount(root) }
beforeEach(() => { settingsLoaded.value = true; settingsState.value.revision = 'saved'; native.invoke.mockReset() })
afterEach(() => { app?.unmount(); root?.remove() })
describe('offline supplied-code preview', () => {
  it('opening the preview panel does not request files or create a session', async () => {
    mount(); await settle()
    expect(native.invoke).not.toHaveBeenCalled()
    expect(root.querySelector('code')).toBeNull()
  })
  it('uses only the revision-checked local preview IPC without login or redemption', async () => {
    native.invoke.mockResolvedValue({ detail: '', evidence: [{ codes: ['FIXTURE_A', 'FIXTURE_B'] }] })
    mount(); root.querySelector('button')!.click(); await settle()
    expect(native.invoke.mock.calls).toEqual([['preview_gift_codes', { revision: 'saved' }]])
    expect([...root.querySelectorAll('code')].map(node => node.textContent)).toEqual(['FIXTURE_A', 'FIXTURE_B'])
    expect(root.textContent).toContain('（2）')
  })
  it('discards old results when saved source options change during a preview', async () => {
    let finish!: (value: unknown) => void
    native.invoke.mockReturnValue(new Promise(resolve => { finish = resolve }))
    mount(); root.querySelector('button')!.click(); await settle()
    settingsState.value.revision = 'changed'; await settle()
    finish({ detail: '', evidence: [{ codes: ['OLD_FIXTURE'] }] }); await settle()
    expect(root.querySelector('code')).toBeNull()
  })
  it('shows a source error and never substitutes bundled success for unreadable input', async () => {
    native.invoke.mockRejectedValue('指定的禮包碼文件不存在')
    mount(); root.querySelector('button')!.click(); await settle()
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('文件不存在')
    expect(root.querySelector('code')).toBeNull()
  })
  it('discards an old error after saved options change', async () => {
    let fail!: (value: unknown) => void
    native.invoke.mockReturnValue(new Promise((_, reject) => { fail = reject }))
    mount(); root.querySelector('button')!.click(); await settle()
    settingsState.value.revision = 'newer'; await settle()
    fail('OLD_SOURCE_ERROR'); await settle()
    expect(root.querySelector('[role="alert"]')).toBeNull()
    expect(root.querySelector('code')).toBeNull()
  })
  it('ignores an in-flight response when its panel has closed', async () => {
    let finish!: (value: unknown) => void
    native.invoke.mockReturnValue(new Promise(resolve => { finish = resolve }))
    mount(); root.querySelector('button')!.click(); await settle()
    app!.unmount(); app = undefined
    finish({ detail: '', evidence: [{ codes: ['OLD_FIXTURE'] }] }); await settle()
    expect(root.textContent).toBe('')
    expect(native.invoke.mock.calls).toHaveLength(1)
  })
})
