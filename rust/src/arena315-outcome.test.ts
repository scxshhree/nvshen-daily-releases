import { afterEach, describe, expect, it } from 'vitest'
import { createApp, type App } from 'vue'
import TaskOutcome from './components/TaskOutcome.vue'
import type { TaskOutcome as Outcome } from './types'

let app: App | undefined
let root: HTMLDivElement
afterEach(() => { app?.unmount(); root?.remove(); app = undefined })
function render(outcome: Outcome) {
  root = document.createElement('div'); document.body.append(root)
  app = createApp(TaskOutcome, { outcome }); app.mount(root)
  return root.textContent || ''
}
describe('native arena outcomes', () => {
  it('retains confirmed battles and labels unresolved results without offering claim or replay', () => {
    const text = render({ task: 'arena', kind: 'pending', done: 2, remainingRewards: 1,
      detail: '競技場已确认2场，后续结果待核实，原收据保留且未重发' })
    expect(text).toContain('待核实'); expect(text).toContain('已确认 2 项')
    expect(text).toContain('未完成 1 项'); expect(text).not.toContain('待领取')
    expect(text).not.toContain('已完成')
  })
  it('keeps native condition previews separate from completed combat', () => {
    const text = render({ task: 'arena', kind: 'queried', done: 0, remainingRewards: 0,
      detail: '競技場条件已查询，未挑战、购买、刷新或领奖' })
    expect(text).toContain('已查询'); expect(text).not.toContain('已完成')
    expect(text).not.toContain('已确认')
  })
  it('only presents confirmed terminal combat as complete', () => {
    const text = render({ task: 'arena', kind: 'completed', done: 3, remainingRewards: 0,
      detail: '競技場已确认3场、胜3场；已达到保存目标' })
    expect(text).toContain('已完成'); expect(text).toContain('已确认 3 项')
    expect(text).not.toContain('待领取'); expect(text).not.toContain('待核实')
  })
})
