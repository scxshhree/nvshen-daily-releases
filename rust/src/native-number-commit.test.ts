import { afterEach, describe, expect, it } from 'vitest'
import { createApp, h, nextTick, ref, type App } from 'vue'
import { NInputNumber } from 'naive-ui'

let app: App | undefined
let root: HTMLDivElement | undefined
afterEach(() => { app?.unmount(); app = undefined; root?.remove(); root = undefined })

function mount() {
  const value = ref(2)
  root = document.createElement('div')
  document.body.append(root)
  app = createApp({ setup: () => () => h(NInputNumber, {
    value: value.value, min: 0, max: 12, precision: 0,
    'onUpdate:value': (next: number | null) => { if (next !== null) value.value = next },
  }) })
  app.mount(root)
  return { value, input: root.querySelector('input')! }
}

function type(input: HTMLInputElement, text: string) {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, text)
  input.dispatchEvent(new Event('input', { bubbles: true }))
  input.dispatchEvent(new Event('change', { bubbles: true }))
}

function commit(input: HTMLInputElement) {
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))
}

describe('native selfcheck real Naive UI numeric commit', () => {
  it('commits zero with the normal Enter handler without requiring native window focus', async () => {
    const { value, input } = mount()
    type(input, '0')
    await nextTick()
    expect(value.value).toBe(2)
    commit(input)
    await nextTick()
    expect(value.value).toBe(0)
  })

  it('retains the real control bounds when committing programmatic input', async () => {
    const { value, input } = mount()
    for (const [text, expected] of [['13', 12], ['-1', 0]] as const) {
      type(input, text)
      commit(input)
      await nextTick()
      expect(value.value).toBe(expected)
    }
  })
})
