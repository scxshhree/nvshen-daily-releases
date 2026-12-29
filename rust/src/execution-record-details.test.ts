import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App } from 'vue'
import ExecutionRecordDetails from './components/ExecutionRecordDetails.vue'
import type { ExecutionRecord } from './types'

const native = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: native }))

const record = (): ExecutionRecord => ({
  id: 'run-a', at: '2026-11-21T01:00:00Z', generation: 2,
  role: { rid: 7, serverId: 'ns_300', name: '角色甲', level: 70 },
  stepSource: 'selectedTasks', resourcesQueried: 0,
  stopReason: '原回包未到', remaining: ['mail'],
  verification: [{ task: 'dispatch', writeResultUnknown: true, mirrorFinalizationPending: true }],
  steps: [
    { task: 'dispatch', phase: 'completed', detail: '已确认第一单' },
    { task: 'dispatch', phase: 'pending', detail: '第二单结果待核实' },
  ],
  results: [
    { task: 'resources', kind: 'queried', done: 0, detail: '读回了角色资源' },
    { task: 'dispatch', kind: 'pending', done: 1, remainingRewards: 2, detail: '未重发',
      observations: [{ label: '派遣', state: 'pending', detail: '留在原收据' }] },
    { task: 'fund', kind: 'pending', done: 0, remainingRewards: 3, detail: '尚可领取' },
  ],
})
const taskNames: Record<string, string> = { dispatch: '派遣任务', mail: '邮件', resources: '资源', fund: '基金' }
const current = ref(record())
const writeText = vi.fn<(text: string) => Promise<void>>()
let clipboard: PropertyDescriptor | undefined
let root: HTMLDivElement
let app: App
const copy = () => [...root.querySelectorAll('button')].find(button => button.textContent?.trim() === '复制详情')!
async function settle() { await nextTick(); await Promise.resolve(); await nextTick() }

beforeEach(() => {
  current.value = record()
  writeText.mockReset().mockResolvedValue(undefined)
  native.mockReset().mockImplementation((command: string) =>
    Promise.resolve(command === 'execution_history_copy' ? current.value : undefined))
  clipboard = Object.getOwnPropertyDescriptor(navigator, 'clipboard')
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } })
  root = document.createElement('div')
  document.body.append(root)
  app = createApp(defineComponent({ setup: () => () => h(ExecutionRecordDetails, {
    record: current.value, taskName: key => taskNames[key] ?? key,
  }) }))
  app.mount(root)
})
afterEach(() => {
  app.unmount()
  root.remove()
  vi.restoreAllMocks()
  if (clipboard) Object.defineProperty(navigator, 'clipboard', clipboard)
  else Reflect.deleteProperty(navigator, 'clipboard')
})

describe('copy saved execution details', () => {
  it('shows and copies the unconfirmed mail result without relabeling a confirmed step of the same task', async () => {
    current.value = {
      ...record(),
      verification: [{ task: 'mail', writeResultUnknown: true, mirrorFinalizationPending: false }],
      results: [
        { task: 'mail', kind: 'completed', done: 1, detail: '第一次已确认' },
        { task: 'mail', kind: 'failed', done: 0, remainingRewards: 1, detail: '第二次回包未到' },
      ],
    }
    await settle()
    expect([...root.querySelectorAll('.task-outcome .n-tag')].map(node => node.textContent)).toEqual(['已完成','待核实'])
    copy().click()
    await settle()
    expect(native.mock.calls[1][1].text).toContain('邮件 · 待核实\n未完成 1 项\n第二次回包未到')
    expect(native.mock.calls[1][1].text).not.toContain('待领取')
  })

  it('copies the entire original report while the issue filter hides confirmed steps', async () => {
    root.querySelector<HTMLInputElement>('input[value="issues"]')!.click()
    await settle()
    expect(root.textContent).not.toContain('已确认第一单')
    expect(root.textContent).not.toContain('读回了角色资源')
    expect(root.textContent).toContain('第二单结果待核实')
    copy().click()
    await settle()
    expect(native).toHaveBeenNthCalledWith(1, 'execution_history_copy', {
      id: 'run-a', generation: 2, rid: 7, serverId: 'ns_300',
    })
    expect(native).toHaveBeenNthCalledWith(2, 'application_write_clipboard', { text: expect.any(String) })
    expect(writeText).not.toHaveBeenCalled()
    const text = native.mock.calls[1][1].text
    for (const line of [
      '角色甲 · 执行详情', '角色：ns_300 / 7', '执行编号：run-a',
      '资源查询：0 项', '停止原因：原回包未到', '未执行：邮件',
      '派遣任务：原操作结果待核实', '派遣任务：本地记录待核实',
      '已确认第一单\n派遣任务 · 待核实\n第二单结果待核实', '资源 · 已查询\n读回了角色资源',
      '已确认 1 项\n未完成 2 项\n未重发', '派遣 · 待核实：留在原收据',
      '基金 · 待领取\n待领取 3 项',
    ]) expect(text).toContain(line)
    expect(text).not.toContain('账号日志')
    expect(root.querySelector('.muted-label')?.textContent).toBe('已复制详情')
  })

  it('drops stale clipboard feedback after a record changes and reports a current clipboard failure', async () => {
    let finish!: () => void
    native.mockResolvedValueOnce(record()).mockImplementationOnce(() => new Promise<void>(resolve => { finish = resolve }))
    copy().click()
    await settle()
    expect(copy().disabled).toBe(true)
    current.value = { ...record(), id: 'run-b', role: { ...record().role, rid: 8, name: '角色乙' },
      steps: [], results: [], remaining: [], verification: [], stopReason: '未开始' }
    await settle()
    finish()
    await settle()
    expect(root.querySelector('.muted-label')).toBeNull()
    expect(copy().disabled).toBe(false)
    native.mockResolvedValueOnce(current.value).mockRejectedValueOnce(new Error('clipboard blocked'))
    copy().click()
    await settle()
    expect(native.mock.calls[3][1].text).toContain('角色乙 · 执行详情')
    expect(native.mock.calls[3][1].text).not.toContain('run-a')
    expect(root.querySelector('[role="alert"]')?.textContent).toBe('未能写入剪贴板，请回到此窗口重试')
    expect(copy().disabled).toBe(false)
  })

  it('uses only the native redacted snapshot and refuses a reply for the prior record', async () => {
    current.value.results[0].detail = 'sample private screen value'
    native.mockResolvedValueOnce(record())
    copy().click()
    await settle()
    expect(native.mock.calls[1][1].text).toContain('读回了角色资源')
    expect(native.mock.calls[1][1].text).not.toContain('sample private screen value')

    let resolve!: (row: ExecutionRecord) => void
    native.mockImplementationOnce(() => new Promise(ok => { resolve = ok }))
    copy().click()
    await settle()
    current.value = { ...record(), id: 'run-b' }
    await settle()
    resolve(record())
    await settle()
    expect(native.mock.calls.filter(call => call[0] === 'application_write_clipboard')).toHaveLength(1)
    expect(root.querySelector('.muted-label')).toBeNull()

    native.mockResolvedValueOnce(record())
    copy().click()
    await settle()
    expect(native.mock.calls.filter(call => call[0] === 'application_write_clipboard')).toHaveLength(1)
    expect(root.querySelector('[role="alert"]')?.textContent).toBe('无法安全复制这条记录')
  })

  it('does not copy unsanitized details when native record preparation fails', async () => {
    native.mockRejectedValueOnce(new Error('record preparation blocked'))
    copy().click()
    await settle()
    expect(native.mock.calls.map(([command]) => command)).toEqual(['execution_history_copy'])
    expect(writeText).not.toHaveBeenCalled()
    expect(root.querySelector('[role="alert"]')?.textContent).toBe('无法安全复制这条记录')
  })

  it.each(['Windows', 'Android'])('uses the native clipboard without relying on the %s user agent', async (platform) => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(platform)
    writeText.mockRejectedValueOnce(new Error('browser clipboard unavailable'))
    native.mockResolvedValueOnce(record()).mockResolvedValueOnce(undefined)
    copy().click()
    await settle()
    expect(native.mock.calls[1]).toEqual(['application_write_clipboard', {
      text: expect.stringContaining('派遣任务：原操作结果待核实'),
    }])
    expect(native.mock.calls[1][1].text).toContain('已确认第一单')
    expect(writeText).not.toHaveBeenCalled()
    expect(root.querySelector('.muted-label')?.textContent).toBe('已复制详情')
  })
})
