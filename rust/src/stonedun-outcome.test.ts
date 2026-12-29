import { afterEach, describe, expect, it } from 'vitest'
import { createApp, type App } from 'vue'
import TaskOutcome from './components/TaskOutcome.vue'
import type { TaskOutcome as Outcome } from './types'

let app: App | undefined
let root: HTMLDivElement
afterEach(() => {
  app?.unmount()
  root?.remove()
  app = undefined
})
function render(outcome: Outcome) {
  root = document.createElement('div')
  document.body.append(root)
  app = createApp(TaskOutcome, { outcome })
  app.mount(root)
  return root.textContent || ''
}

describe('original daily-dungeon outcomes', () => {
  it('labels an unknown native result as unverified without suggesting a claimable reward', () => {
    const text = render({
      task: 'stonedun', kind: 'pending', done: 2, remainingRewards: 1,
      detail: '日常副本已确认2次，后续结果未确认，保留原收据且未重发',
    })
    expect(text).toContain('待核实')
    expect(text).toContain('已确认 2 项')
    expect(text).toContain('未完成 1 项')
    expect(text).not.toContain('待领取')
    expect(text).not.toContain('已完成')
  })

  it('keeps a budget or stage block unfinished and preserves the confirmed prefix', () => {
    const text = render({
      task: 'stonedun', kind: 'deferred', done: 3, remainingRewards: 1,
      detail: '日常副本已确认3次，原预算或预留条件不满足，未追加消耗',
    })
    expect(text).toContain('暂缓执行')
    expect(text).toContain('已确认 3 项')
    expect(text).toContain('未完成 1 项')
    expect(text).not.toContain('待领取')
    expect(text).not.toContain('已完成')
  })

  it('retains the existing claimable-reward labels of unrelated tasks', () => {
    const text = render({
      task: 'feat', kind: 'pending', done: 1, remainingRewards: 2,
      detail: '达到本轮领取上限',
    })
    expect(text).toContain('待领取 2 项')
    expect(text).not.toContain('待核实')
    expect(text).not.toContain('未完成')
  })
})
