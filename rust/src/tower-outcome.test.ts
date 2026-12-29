import { afterEach, describe, expect, it } from 'vitest'
import { createApp, type App } from 'vue'
import TaskOutcome from './components/TaskOutcome.vue'
import type { TaskOutcome as Outcome } from './types'

let app: App | undefined
let root: HTMLDivElement | undefined
afterEach(() => { app?.unmount(); root?.remove(); app = undefined; root = undefined })
function render(outcome: Outcome) {
  root = document.createElement('div')
  document.body.append(root)
  app = createApp(TaskOutcome, { outcome })
  app.mount(root)
  return root.textContent || ''
}

describe('Tower remaining actions', () => {
  it('keeps failed partial sweeps as unfinished actions, not claimable rewards', () => {
    const text = render({
      task: 'tower', kind: 'failed', done: 1, remainingRewards: 2,
      detail: '通天塔执行中止，第二次扫荡结果未确认',
    })
    expect(text).toContain('失败')
    expect(text).toContain('已确认 1 项')
    expect(text).toContain('未完成 2 项')
    expect(text).not.toContain('待领取')
    expect(text).not.toContain('已完成')
  })

  it('keeps two confirmed free sweeps when a purchase cannot proceed', () => {
    const text = render({
      task: 'tower', kind: 'deferred', done: 2, remainingRewards: 1,
      detail: '未获得原始付费设置授权，未购买次数',
    })
    expect(text).toContain('暂缓执行')
    expect(text).toContain('已确认 2 项')
    expect(text).toContain('未完成 1 项')
    expect(text).not.toContain('待领取')
    expect(text).not.toContain('已完成')
  })

  it('leaves actual unclaimed achievement rewards labelled as rewards', () => {
    const text = render({
      task: 'feat', kind: 'pending', done: 1, remainingRewards: 2,
      detail: '达到本轮领取上限',
    })
    expect(text).toContain('待领取 2 项')
    expect(text).not.toContain('未完成')
  })
})
