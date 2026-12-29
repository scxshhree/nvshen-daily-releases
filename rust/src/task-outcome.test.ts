import { afterEach, describe, expect, it } from 'vitest'
import { createApp, type App } from 'vue'
import TaskOutcome from './components/TaskOutcome.vue'
import type { TaskOutcome as Outcome } from './types'
let app:App|undefined
let root:HTMLDivElement
afterEach(()=>{app?.unmount();root?.remove()})
function mount(outcome:Outcome, manualDaily = false) {
  root=document.createElement('div');document.body.append(root)
  app=createApp(TaskOutcome,{outcome,manualDaily});app.mount(root)
}
describe('task outcome reporting',()=>{
  it.each(['mail','sign','dailygift'])('uses native unknown-write proof for %s even after a transport error',task=>{
    const outcome = {task,kind:'failed' as const,done:1,remainingRewards:1,detail:'原回包未到',writeResultUnknown:true}
    mount(outcome)
    expect(root.querySelector('.n-tag')?.textContent).toBe('待核实')
    expect(root.textContent).toContain('已确认 1 项')
    expect(root.textContent).toContain('未完成 1 项')
    expect(root.textContent).not.toContain('待领取')
  })

  it.each(['blackshop','exchange','mallbuy_daily','stargodup','wish','recruit','crossarena','trial','guildwar','homeworld','actclaim','actchain','reset_2day'])('keeps %s native unknown results and confirmed prefixes distinct from available claims',task=>{
    mount({task,kind:'pending',done:2,remainingRewards:1,detail:'已确认前缀保留；原操作结果未知，未重发',observations:[{label:'原操作',state:'pending',detail:'待核实原收据'}]})
    const tags=[...root.querySelectorAll('.n-tag')].map(node=>node.textContent)
    expect(tags).toEqual(['待核实','待核实']); expect(root.textContent).toContain('已确认 2 项'); expect(root.textContent).toContain('未完成 1 项')
    expect(root.textContent).not.toContain('待领取'); expect(root.textContent).not.toContain('已完成'); expect(root.querySelector('button')).toBeNull()
  })

  it('deferred conditions keep confirmed progress without claiming completion',()=>{
    mount({task:'hallows',kind:'deferred',done:3,remainingRewards:4,detail:'后续任务需先激活上一把星舰'})
    expect(root.textContent).toContain('暂缓执行')
    expect(root.textContent).toContain('已确认 3 项')
    expect(root.textContent).toContain('待领取 4 项')
    expect(root.textContent).not.toContain('已完成')
  })
  it('shows actionable scan observations without treating them as completed claims',()=>{
    mount({task:'gapscan',kind:'queried',done:0,detail:'只读检查',
      observations:[{label:'好友贈送',state:'pending',detail:'进度 1/5'},
        {label:'合縱連橫',state:'ready',detail:'挑戰期，剩余5次，可领宝箱1档'}]})
    expect(root.textContent).toContain('好友贈送')
    expect(root.textContent).toContain('进度 1/5')
    expect(root.textContent).toContain('可领取')
    expect(root.textContent).not.toContain('已完成')
  })
  it('remaining claimable rewards are not presented as a completed run',()=>{
    mount({task:'feat',kind:'pending',done:1,remainingRewards:2,detail:'达到本轮上限'})
    expect(root.textContent).toContain('待领取 2 项')
    expect(root.textContent).toContain('已确认 1 项')
    expect(root.textContent).not.toContain('已完成')
  })
  it('manual daily pending holds the original point-gold result without advertising another claim',()=>{
    mount({task:'goldtouch',kind:'pending',done:0,remainingRewards:1,detail:'原操作结果仍待核实',
      observations:[{label:'点金',state:'pending',detail:'未重发'}]}, true)
    expect([...root.querySelectorAll('.n-tag')].map(node=>node.textContent)).toEqual(['待核实','待核实'])
    expect(root.textContent).toContain('未完成 1 项')
    expect(root.textContent).not.toContain('待领取')
  })
  it('retains confirmed partial progress while showing a failed result',()=>{
    mount({task:'goldtouch',kind:'failed',done:1,detail:'第二次结果未确认'})
    expect(root.textContent).toContain('失败')
    expect(root.textContent).toContain('已确认 1 项')
    expect(root.textContent).toContain('第二次结果未确认')
    expect(root.textContent).not.toContain('已完成')
  })
  it('read-only queries are not described as completed reward claims',()=>{
    mount({task:'dailygift',kind:'queried',done:0,detail:'可免费领取'})
    expect(root.textContent).toContain('已查询')
    expect(root.textContent).not.toContain('已完成')
    expect(root.textContent).not.toContain('已确认')
  })
  it('gift codes expose per-code outcomes without displaying internal packet evidence',()=>{
    mount({task:'giftcode',kind:'failed',done:1,remainingRewards:2,
      detail:'禮包碼部分完成',
      observations:[
        {label:'禮包碼 FIXTURE_ACCEPTED',state:'info',detail:'服务端已受理兑换；物品、钻石到账未独立核实'},
        {label:'禮包碼 FIXTURE_UNKNOWN',state:'failed',detail:'兑换结果未知，已保留待核实记录'},
        {label:'禮包碼 FIXTURE_LATER',state:'pending',detail:'本轮未处理，前项未完成或任务已停止'},
      ]})
    expect(root.querySelectorAll('.task-observations > div')).toHaveLength(3)
    expect(root.textContent).toContain('FIXTURE_ACCEPTED')
    expect(root.textContent).toContain('物品、钻石到账未独立核实')
    expect(root.textContent).toContain('兑换结果未知')
    expect(root.textContent).toContain('本轮未处理')
    expect(root.textContent).toContain('已确认 1 项')
    expect(root.textContent).toContain('未完成 2 项')
    expect(root.textContent).not.toContain('待领取')
    expect(root.textContent).not.toContain('查询失败')
    expect(root.textContent).not.toContain('10945')
    expect(root.textContent).not.toContain('attemptId')
  })
})
