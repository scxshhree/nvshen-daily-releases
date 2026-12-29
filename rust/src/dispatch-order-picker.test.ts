import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App } from 'vue'
import DispatchOrderPicker from './components/DispatchOrderPicker.vue'
const host = vi.hoisted(() => ({ native: true, invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => host.native, invoke: host.invoke }))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({ props: ['disabled'], setup: (p, { slots }) => () => h('button', { disabled: p.disabled }, slots.default?.()) }),
  NModal: defineComponent({ props: ['show'], setup: (p, { slots }) => () => p.show ? h('div', { role: 'dialog' }, [slots.default?.(), slots.footer?.()]) : null }),
  NInput: defineComponent({ props: ['value'], emits: ['update:value'], setup: (p, { emit }) => () => h('input', {
    value: p.value, onInput: (e: Event) => emit('update:value', (e.target as HTMLInputElement).value),
  }) }),
  NSelect: defineComponent({ props: ['value','options'], emits: ['update:value'], setup: (p, { emit }) => () => h('select', {
    value: p.value, onChange: (e: Event) => emit('update:value', p.options.find((o: {value: unknown}) => String(o.value) === (e.target as HTMLSelectElement).value)?.value),
  }, p.options.map((o: {value: unknown; label: string}) => h('option', { value: o.value }, o.label))) }),
}))
const row = (id: number, name: string, quality: number, qualityName: string) => ({
  id, name, quality, qualityName, durationSeconds: 7200, rewards: [{ id: 3, name: '钻石', amount: 100 }], costs: [{ id: 7, name: '情报', amount: 50 }],
})
const orders = [row(201, '山谷巡查', 5, '不朽'), row(301, '山谷兑换', 4, '传说'), row(101, '荒原巡查', 3, '史诗'), row(102, '荒原勘探', 3, '史诗')]
let app: App | undefined, root: HTMLDivElement
const draft = ref<Record<string,unknown>>({}), revision = ref<string|null>('rev'), disabled = ref(false), patch = vi.fn()
beforeEach(() => { host.native = true; host.invoke.mockReset().mockResolvedValue(orders); draft.value = {}; revision.value = 'rev'; disabled.value = false; patch.mockReset() })
afterEach(() => { app?.unmount(); app = undefined; root.remove() })
function mount(value: Record<string,unknown> = {}) {
  draft.value = value; root = document.createElement('div'); document.body.append(root)
  app = createApp(defineComponent({setup: () => () => h(DispatchOrderPicker, { draft: draft.value, disabled: disabled.value, revision: revision.value, onPatch: patch })})); app.mount(root)
}
const button = (text: string) => Array.from(root.querySelectorAll('button')).find(b => b.textContent === text)!
const checkbox = (id: number) => Array.from(root.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')).find(el => el.getAttribute('aria-label')?.endsWith(` ${id}`))!
async function flush() { for (let n = 0; n < 3; n++) { await Promise.resolve(); await nextTick() } }
async function click(name: string) { button(name).click(); await flush() }
async function change(name: string, value: string) {
  const el = root.querySelector<HTMLInputElement | HTMLSelectElement>(`[aria-label="${name}"]`)!
  el.value = value; el.dispatchEvent(new Event(el.tagName === 'INPUT' ? 'input' : 'change', {bubbles: true})); await flush()
}
it('loads only the native offline catalog on open; shows names, ID, quality, duration, reward and cost', async () => {
  mount({pick_mode: 'auto', quality_min: 3}); expect(host.invoke).not.toHaveBeenCalled()
  await click('选择派遣订单'); expect(host.invoke.mock.calls).toEqual([['dispatch_order_catalog']])
  expect(root.querySelector('form')).toBeNull()
  for (const text of ['山谷巡查', '201', '不朽', '2 小时', '钻石 × 100', '情报 × 50', '原自动规则']) expect(root.textContent).toContain(text)
  await change('搜索订单','史诗'); expect(root.querySelectorAll('tbody tr')).toHaveLength(2)
  await change('搜索订单',' 301 '); expect(root.querySelectorAll('tbody tr')).toHaveLength(1); expect(checkbox(301)).toBeDefined()
  await click('应用到草稿'); expect(patch).not.toHaveBeenCalled()
})
it('keeps hidden and unknown selections across search, invert, select-all, clear and best quality', async () => {
  mount({pick_mode:'white', want_ids:'101，99999,opaque', block_ids:'301', quality_min:3}); await click('选择派遣订单')
  expect(root.textContent).toContain('保留目录外条目 2 项')
  await change('搜索订单','山谷'); await click('全选'); expect(checkbox(301).checked).toBe(true)
  await click('反选'); expect(checkbox(201).checked).toBe(false)
  await click('只选最高品质'); expect(checkbox(201).checked).toBe(true); expect(checkbox(301).checked).toBe(false)
  await change('搜索订单','勘探'); await click('全选'); await click('全不选')
  await change('搜索订单','荒原'); expect(checkbox(101).checked).toBe(true)
  await change('订单最低品质','0'); await click('应用到草稿')
  expect(patch.mock.calls).toEqual([[{ want_ids:'101,99999,opaque,201', quality_min:0 }]])
  expect(draft.value.want_ids).toBe('101，99999,opaque')
})
it('preserves edits in independent lists across modes and sends only explicitly changed fields', async () => {
  mount({pick_mode:'white', want_ids:[101,999], block_ids:[102], task_ids:[101], dry_run:true, unlimited:false}); await click('选择派遣订单')
  checkbox(201).click(); await change('订单筛选模式','black'); expect(checkbox(102).checked).toBe(true); expect(checkbox(201).checked).toBe(false)
  checkbox(301).click(); await change('订单筛选模式','all'); expect(checkbox(101).disabled).toBe(true); expect(button('全选').disabled).toBe(true)
  expect(root.textContent).toContain('仍按旧版订单 ID 限定'); await change('订单筛选模式','white')
  expect(checkbox(201).checked).toBe(true); await click('应用到草稿')
  expect(patch.mock.calls).toEqual([[{want_ids:'101,999,201',block_ids:'102,301'}]])
})
it('imports legacy task_ids as the effective whitelist without mutating it or silently restoring a cleared whitelist', async () => {
  mount({pick_mode:'white', task_ids:[101], want_ids:'', block_ids:[], quality_min:2}); await click('选择派遣订单')
  expect(checkbox(101).checked).toBe(true); await click('全不选')
  expect(button('应用到草稿').disabled).toBe(true); expect(root.textContent).toContain('清空后会重新使用旧版订单 ID')
  checkbox(201).click(); await flush(); await click('应用到草稿')
  expect(patch.mock.calls).toEqual([[{want_ids:'201'}]])
})
it('retains opaque imported formats and inactive arrays on unrelated quality or mode edits', async () => {
  mount({pick_mode:'black',block_ids:[{unsupported:1}],want_ids:[101],quality_min:2}); await click('选择派遣订单')
  expect(checkbox(101).disabled).toBe(true); await change('订单最低品质','4'); await click('应用到草稿')
  expect(patch.mock.calls).toEqual([[{quality_min:4}]])
})
it('does not apply cancelled edits, a late response after reopening, or a replaced draft', async () => {
  let done!: (v: unknown) => void; host.invoke.mockImplementationOnce(() => new Promise(resolve => done = resolve))
  mount({pick_mode:'white', want_ids:'101'}); await click('选择派遣订单'); await click('取消')
  await click('选择派遣订单'); checkbox(301).click(); await flush()
  done([row(999,'失效目录',5,'不朽')]); await flush(); expect(root.textContent).not.toContain('失效目录')
  await click('取消'); await click('选择派遣订单'); expect(checkbox(301).checked).toBe(false)
  draft.value.quality_min = 2; await flush(); expect(root.querySelector('[role="dialog"]')).toBeNull(); expect(patch).not.toHaveBeenCalled()
})
it.each(['revision','blocked','unmount'])('drops catalog response if %s invalidates its source', async which => {
  let done!: (v: unknown) => void; host.invoke.mockImplementation(() => new Promise(resolve => done = resolve))
  mount({pick_mode:'white'}); await click('选择派遣订单')
  if (which === 'revision') revision.value = 'changed'
  if (which === 'blocked') { disabled.value = true; await flush(); disabled.value = false }
  if (which === 'unmount') { app!.unmount(); app = undefined }
  await flush(); done(orders); await flush(); expect(root.querySelector('[role="dialog"]')).toBeNull(); expect(patch).not.toHaveBeenCalled()
})
it.each(['malformed','duplicate','error'])('refuses to apply a %s catalog', async which => {
  if (which === 'error') host.invoke.mockRejectedValue('private sample')
  else host.invoke.mockResolvedValue(which === 'duplicate' ? [orders[0],orders[0]] : [{...orders[0], costs:null}])
  mount(); await click('选择派遣订单'); expect(button('应用到草稿').disabled).toBe(true)
  expect(root.querySelector('[role="alert"]')).not.toBeNull(); expect(root.textContent).not.toContain('private sample')
  await click('应用到草稿'); expect(patch).not.toHaveBeenCalled()
})
it('enables only free refresh with a minimum of eight; preserves higher limits, budgets and dry run', async () => {
  mount({auto_refresh:false, stop_on_coin:false, refresh_first:true, refresh_max:2, dry_run:true, gold_budget:29})
  await click('开启免费刷新'); expect(patch.mock.calls).toEqual([[{auto_refresh:true,stop_on_coin:true,refresh_first:false,refresh_max:8}]])
  draft.value = {...draft.value,refresh_max:99,stop_on_coin:true}; await flush(); await click('开启免费刷新')
  expect(patch.mock.calls[1]).toEqual([{auto_refresh:true,refresh_first:false}])
  draft.value = {...draft.value, auto_refresh:true}; await flush(); await click('停止自动刷新')
  expect(patch.mock.calls[2]).toEqual([{auto_refresh:false,refresh_first:false}]); expect(host.invoke).not.toHaveBeenCalled()
})
it('does not broaden an empty whitelist or apply a corrupt refresh limit', async () => {
  mount({pick_mode:'default',refresh_max:'invalid'}); await click('开启免费刷新'); expect(patch).not.toHaveBeenCalled()
  await click('选择派遣订单'); await change('订单筛选模式','white'); expect(button('应用到草稿').disabled).toBe(true)
  checkbox(102).click(); await flush(); await click('应用到草稿'); expect(patch.mock.calls).toEqual([[{pick_mode:'white',want_ids:'102'}]])
})
it('does not expose actions or invoke native commands in a browser preview', () => {
  host.native = false; mount(); expect(root.querySelector('button')).toBeNull(); expect(host.invoke).not.toHaveBeenCalled()
})
const confirmClear = async () => { root.querySelector<HTMLInputElement>('[aria-label="确认清空未使用的名单"]')!.click(); await flush() }
it.each([
  ['white', {block_ids:''}, '黑名单：101、998、future'],
  ['black', {want_ids:''}, '白名单：101、999'],
  ['all', {want_ids:'',block_ids:''}, '黑名单：101、998、future'],
] as const)('requires consent to clear exactly the inactive %s-mode fields and leaves legacy IDs and refresh settings untouched', async (target, expected, list) => {
  mount({pick_mode:'auto',want_ids:[101,999],block_ids:'101,998,future',task_ids:'201',stop_on_coin:true})
  await click('选择派遣订单'); await change('订单筛选模式',target)
  expect(root.textContent).toContain(list)
  if (target === 'all') expect(root.textContent).toContain('白名单：101、999')
  expect(button('应用到草稿').disabled).toBe(true); await click('应用到草稿'); expect(patch).not.toHaveBeenCalled()
  await confirmClear(); await click('应用到草稿'); expect(patch.mock.calls).toEqual([[{pick_mode:target,...expected}]])
  expect(draft.value.task_ids).toBe('201'); expect(draft.value.block_ids).toBe('101,998,future')
})
it('mode changes and close/reopen revoke consent; no-op Apply keeps both lists and identifies overlapping IDs', async () => {
  mount({pick_mode:'white',want_ids:'101,201',block_ids:'101,999',task_ids:'301'}); await click('选择派遣订单')
  expect(root.textContent).toContain('也在黑名单中，不会被派遣：101')
  expect(root.querySelector('[aria-label="确认清空未使用的名单"]')).toBeNull(); await click('应用到草稿'); expect(patch).not.toHaveBeenCalled()
  await click('选择派遣订单'); await change('订单筛选模式','black'); await confirmClear(); await change('订单筛选模式','all')
  expect(button('应用到草稿').disabled).toBe(true); await confirmClear(); await click('取消')
  await click('选择派遣订单'); await change('订单筛选模式','all'); expect(button('应用到草稿').disabled).toBe(true)
  await click('取消'); expect(patch).not.toHaveBeenCalled()
})
it('never clears legacy IDs on a mode switch without writable IDs, and identifies an unsaved list discarded by a mode switch', async () => {
  mount({pick_mode:'white',want_ids:'',block_ids:'',task_ids:[101]}); await click('选择派遣订单'); await change('订单筛选模式','all')
  expect(root.textContent).toContain('仍按旧版订单 ID 限定'); expect(root.querySelector('[aria-label="确认清空未使用的名单"]')).toBeNull()
  await click('应用到草稿'); expect(patch.mock.calls).toEqual([[{pick_mode:'all'}]])
  await click('选择派遣订单'); checkbox(201).click(); await change('订单筛选模式','all')
  expect(root.textContent).toContain('将放弃本次对白名单的勾选：101、201'); expect(button('应用到草稿').disabled).toBe(true)
  await confirmClear(); await click('应用到草稿'); expect(patch.mock.calls[1]).toEqual([{pick_mode:'all'}])
})
it('will not normalize an inactive imported structure when it cannot list exactly what would be removed', async () => {
  mount({pick_mode:'white',want_ids:'101',block_ids:[{}]}); await click('选择派遣订单'); await change('订单筛选模式','all')
  expect(root.textContent).toContain('不能在此清空'); expect(button('应用到草稿').disabled).toBe(true)
  expect(root.querySelector('[aria-label="确认清空未使用的名单"]')).toBeNull(); expect(patch).not.toHaveBeenCalled()
})
