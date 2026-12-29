import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App, type VNodeChild } from 'vue'
import LegacyExecutionHistory from './components/LegacyExecutionHistory.vue'
import {
  boundedLegacyText, LEGACY_TEXT_LIMIT, useLegacyHistory,
  type LegacyHistoryPage, type LegacyHistoryRecord, type LegacySummary,
} from './legacy-history'

const native = vi.hoisted(() => ({ enabled: true, invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => native.enabled, invoke: native.invoke }))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({
    props: ['disabled', 'loading', 'attrType'],
    setup: (props, { attrs, slots }) => () => h('button', {
      ...attrs, type: props.attrType || 'button', disabled: props.disabled || props.loading,
    }, [slots.icon?.(), slots.default?.()]),
  }),
  NInput: defineComponent({
    props: ['value', 'disabled', 'clearable', 'maxlength'],
    emits: ['update:value'],
    setup: (props, { attrs, emit, slots }) => () => h('div', [
      slots.prefix?.(),
      h('input', {
        ...attrs, value: props.value, disabled: props.disabled, maxlength: props.maxlength,
        onInput: (event: Event) => emit('update:value', (event.target as HTMLInputElement).value),
      }),
      slots.suffix?.(),
    ]),
  }),
  NCheckbox: defineComponent({
    props: ['checked', 'disabled'], emits: ['update:checked'],
    setup: (props, { emit, slots }) => () => h('label', [
      h('input', {
        type: 'checkbox', checked: props.checked, disabled: props.disabled,
        onChange: (event: Event) => emit('update:checked', (event.target as HTMLInputElement).checked),
      }), slots.default?.(),
    ]),
  }),
  NDatePicker: defineComponent({
    props: ['formattedValue', 'disabled', 'type', 'clearable', 'valueFormat', 'format', 'startPlaceholder', 'endPlaceholder'],
    emits: ['update:formattedValue'],
    setup: (props, { attrs, emit }) => () => h('div', attrs, [0, 1].map(index => h('input', {
      type: 'date', disabled: props.disabled, value: props.formattedValue?.[index] ?? '',
      'aria-label': index === 0 ? '旧版开始日期' : '旧版结束日期',
      onChange: (event: Event) => {
        const range: [string, string] = [...(props.formattedValue ?? ['', ''])] as [string, string]
        range[index] = (event.target as HTMLInputElement).value
        emit('update:formattedValue', range.some(Boolean) ? range : null)
      },
    }))),
  }),
  NDataTable: defineComponent({
    props: ['columns', 'data', 'rowKey', 'rowProps', 'loading', 'bordered', 'scrollX', 'size'],
    setup: (props, { slots }) => () => props.data.length
      ? h('table', [
        h('thead', h('tr', props.columns.map((column: { key: string; title: string }) => h('th', { key: column.key }, column.title)))),
        h('tbody', props.data.map((row: LegacySummary) => h('tr', {
          key: props.rowKey(row), ...props.rowProps?.(row),
        }, props.columns.map((column: { key: string; render: (row: LegacySummary) => VNodeChild }) =>
          h('td', { key: column.key }, [column.render(row)]))))),
      ])
      : h('div', { 'data-testid': 'table-empty' }, slots.empty?.()),
  }),
  NDrawer: defineComponent({
    props: ['show', 'width'], emits: ['update:show'],
    setup: (props, { slots }) => () => props.show ? h('aside', { role: 'dialog' }, slots.default?.()) : null,
  }),
  NDrawerContent: defineComponent({
    props: ['title', 'closable'],
    setup: (props, { slots }) => () => h('div', [slots.header?.() ?? h('h2', props.title), slots.default?.()]),
  }),
  NModal: defineComponent({
    props: ['show', 'title'], emits: ['update:show'],
    setup: (props, { slots }) => () => props.show ? h('aside', { role: 'dialog' }, [h('h2', props.title), slots.default?.()]) : null,
  }),
  NTag: defineComponent({ setup: (_, { slots }) => () => h('span', slots.default?.()) }),
  NTooltip: defineComponent({ setup: (_, { slots }) => () => slots.trigger?.() }),
}))

let app: App | undefined
let root: HTMLDivElement | undefined

function row(source = 'one.json', label = 'Stra\u00dfe 言言', readable = true): LegacySummary {
  return { source, label, readable, at: '2026-11-05T00:00:01+08:00', kind: 'daily', state: '原始状态', hasIssue: true }
}

function page(rows: LegacySummary[] = [], patch: Partial<LegacyHistoryPage> = {}): LegacyHistoryPage {
  return {
    available: true, sourceRevision: 'original-source-revision', rows,
    scanned: rows.length, matched: rows.length, nextOffset: null, complete: true,
    ...patch,
  }
}

function record(summary = row(), patch: Record<string, unknown> = {}): LegacyHistoryRecord {
  return {
    source: summary.source, decodedSha256: 'A'.repeat(64),
    details: {
      schema: 1, at: summary.at, label: summary.label, kind: summary.kind,
      result: { state: summary.state, detail: '原始详情' }, logs: ['原始日志'], ...patch,
    },
  }
}

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason: unknown) => void
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no })
  return { promise, resolve, reject }
}

function attach() {
  root = document.createElement('div')
  document.body.append(root)
}

function mount() {
  attach()
  app = createApp(LegacyExecutionHistory)
  app.mount(root!)
}

function mountState(archiveBlocked?: () => boolean) {
  let state!: ReturnType<typeof useLegacyHistory>
  attach()
  app = createApp(defineComponent({
    setup() {
      state = useLegacyHistory(archiveBlocked)
      return () => h('div')
    },
  }))
  app.mount(root!)
  return state
}

function unmount() {
  app?.unmount()
  app = undefined
  root?.remove()
  root = undefined
}

async function settle() {
  for (let index = 0; index < 6; index++) { await Promise.resolve(); await nextTick() }
}

function button(label: string): HTMLButtonElement {
  const result = [...root!.querySelectorAll<HTMLButtonElement>('button')]
    .find(button => button.getAttribute('aria-label') === label)
  expect(result).toBeDefined()
  return result!
}

const listOffsets = () => native.invoke.mock.calls
  .filter(call => call[0] === 'legacy_execution_history')
  .map(call => call[1].query.offset)

beforeEach(() => {
  native.enabled = true
  native.invoke.mockReset()
  native.invoke.mockResolvedValue(page())
})
afterEach(unmount)

describe('read-only legacy execution history', () => {
  it('loads original native Unicode summaries without inventing account fields', async () => {
    native.invoke.mockResolvedValue(page([row('archive/original.json.gz')]))
    mount(); await settle()
    expect(native.invoke.mock.calls).toEqual([['legacy_execution_history', {
      query: { offset: 0, limit: 20, label: '', dateFrom: '', dateTo: '', issuesOnly: false },
    }]])
    expect(root!.textContent).toContain('Stra\u00dfe 言言')
    expect(root!.textContent).toContain('原始状态')
    expect(root!.textContent).not.toContain('archive/original.json.gz')
    expect(root!.textContent).not.toContain('已确认')
    expect(root!.textContent).not.toContain('角色ID')
    expect(native.invoke.mock.calls.some(call => /login|execute_tasks|account/.test(call[0]))).toBe(false)
  })

  it('does not invoke IPC or create sample rows outside Tauri', async () => {
    native.enabled = false
    mount(); await settle()
    expect(native.invoke).not.toHaveBeenCalled()
    expect(root!.textContent).toContain('未连接桌面内核')
    expect(root!.querySelector('table')).toBeNull()
    expect(button('刷新旧版执行历史').disabled).toBe(true)
    expect(root!.querySelector('button[aria-label="归档30天前旧版记录"]')).toBeNull()
  })

  it('keeps unavailable and empty complete source states distinct', async () => {
    native.invoke.mockResolvedValueOnce(page([], { available: false, sourceRevision: null }))
      .mockResolvedValueOnce(page())
    mount(); await settle()
    expect(root!.textContent).toContain('未找到旧版历史')
    expect(button('下一批旧版记录').disabled).toBe(true)
    button('刷新旧版执行历史').click(); await settle()
    expect(root!.textContent).toContain('暂无匹配记录')
    expect(root!.textContent).not.toContain('未找到旧版历史')
    unmount()
    native.invoke.mockResolvedValueOnce(page([row()], { scanned: 37, nextOffset: 37, complete: false }))
      .mockResolvedValueOnce(page([], { available: false }))
    const state = mountState(); await settle()
    await state.next()
    expect(state.index.value).toBe(0)
    expect(state.canPrevious.value).toBe(false)
  })

  it('passes exact opaque next offsets instead of matched row arithmetic', async () => {
    native.invoke.mockResolvedValueOnce(page([row()], { scanned: 37, nextOffset: 37, complete: false }))
      .mockResolvedValueOnce(page([row('two.json')]))
    const state = mountState(); await settle()
    await state.next()
    expect(listOffsets()).toEqual([0, 37])
    expect(state.page.value?.rows[0]?.source).toBe('two.json')
  })

  it('continues an empty incomplete page', async () => {
    native.invoke.mockResolvedValueOnce(page([], { scanned: 8, nextOffset: 8, complete: false }))
      .mockResolvedValueOnce(page([row('archive/matched.json.gz')]))
    mount(); await settle()
    expect(root!.textContent).toContain('当前批次无匹配记录')
    expect(button('下一批旧版记录').disabled).toBe(false)
    button('下一批旧版记录').click(); await settle()
    expect(listOffsets()).toEqual([0, 8])
    expect(root!.textContent).toContain('Stra\u00dfe 言言')
  })

  it('navigates back using previous source offsets', async () => {
    native.invoke.mockResolvedValueOnce(page([row()], { scanned: 37, nextOffset: 37, complete: false }))
      .mockResolvedValueOnce(page([row('two.json')], { scanned: 24, nextOffset: 61, complete: false }))
      .mockResolvedValueOnce(page([row()], { scanned: 37, nextOffset: 37, complete: false }))
    const state = mountState(); await settle()
    await state.next()
    expect(state.canPrevious.value).toBe(true)
    await state.previous()
    expect(listOffsets()).toEqual([0, 37, 0])
    expect(state.index.value).toBe(0)
    expect(state.canPrevious.value).toBe(false)
  })

  it('resets the source cursor chain when filters are applied', async () => {
    native.invoke.mockResolvedValueOnce(page([row()], { scanned: 37, nextOffset: 37, complete: false }))
      .mockResolvedValueOnce(page([row('two.json')], { scanned: 24, nextOffset: 61, complete: false }))
      .mockResolvedValueOnce(page([row('filtered.json')], { scanned: 7, nextOffset: 7, complete: false }))
      .mockResolvedValueOnce(page())
    const state = mountState(); await settle()
    await state.next()
    state.label.value = '新标签'
    await state.applyFilters()
    expect(state.index.value).toBe(0)
    expect(state.canPrevious.value).toBe(false)
    await state.next()
    expect(listOffsets()).toEqual([0, 37, 0, 7])
    expect(native.invoke.mock.calls.at(-1)?.[1].query.label).toBe('新标签')
  })

  it('passes original label date range and issues filters', async () => {
    const state = mountState(); await settle()
    state.label.value = ' Stra\u00dfe '
    await state.setDateRange(['2026-11-01', '2026-11-05'])
    await state.setIssuesOnly(true)
    expect(native.invoke.mock.calls.at(-1)).toEqual(['legacy_execution_history', {
      query: { offset: 0, limit: 20, label: ' Stra\u00dfe ', dateFrom: '2026-11-01', dateTo: '2026-11-05', issuesOnly: true },
    }])
    await state.setDateRange(null)
    expect(native.invoke.mock.calls.at(-1)?.[1].query).toMatchObject({ dateFrom: '', dateTo: '', issuesOnly: true })
  })

  it('refreshes the current cursor and resets changed draft filters', async () => {
    native.invoke.mockResolvedValueOnce(page([row()], { scanned: 37, nextOffset: 37, complete: false }))
      .mockResolvedValue(page([row('two.json')]))
    const state = mountState(); await settle()
    await state.next()
    await state.refresh()
    state.label.value = '草稿'
    await state.refresh()
    expect(listOffsets()).toEqual([0, 37, 37, 0])
    expect(state.index.value).toBe(0)
  })

  it('restarts at zero when the source revision changes', async () => {
    native.invoke.mockResolvedValueOnce(page([row()], { scanned: 37, nextOffset: 37, complete: false }))
      .mockResolvedValueOnce(page([row('stale-offset.json')], { sourceRevision: 'new-source' }))
      .mockResolvedValueOnce(page([row('new-first.json')], { sourceRevision: 'new-source' }))
    const state = mountState(); await settle()
    await state.next()
    expect(listOffsets()).toEqual([0, 37, 0])
    expect(state.page.value?.rows[0]?.source).toBe('new-first.json')
    expect(state.page.value?.sourceRevision).toBe('new-source')
    expect(state.index.value).toBe(0)
    expect(state.canPrevious.value).toBe(false)
  })

  it('passes archived source keys and the exact page revision to detail IPC', async () => {
    const original = row('archive/20261105-original.json.gz', '言言 \u00df')
    native.invoke.mockResolvedValueOnce(page([original], { sourceRevision: 'saved-import-revision' }))
      .mockResolvedValueOnce(record(original))
    const state = mountState(); await settle()
    await state.openDetail(original)
    expect(native.invoke.mock.calls.at(-1)).toEqual(['legacy_execution_history_record', {
      source: 'archive/20261105-original.json.gz', revision: 'saved-import-revision',
    }])
    expect(state.record.value?.details.label).toBe('言言 \u00df')
  })

  it('passes nullable source revisions without inventing a replacement', async () => {
    native.invoke.mockResolvedValueOnce(page([row()], { sourceRevision: null }))
      .mockResolvedValueOnce(record())
    const state = mountState(); await settle()
    await state.openDetail(row())
    expect(native.invoke.mock.calls.at(-1)).toEqual(['legacy_execution_history_record', {
      source: 'one.json', revision: null,
    }])
    expect(state.record.value?.source).toBe('one.json')
  })

  it('does not open unreadable or foreign rows', async () => {
    const unreadable = row('broken.json', '无法读取', false)
    native.invoke.mockResolvedValue(page([unreadable]))
    const state = mountState(); await settle()
    await state.openDetail(unreadable)
    await state.openDetail(row('foreign.json'))
    await state.openDetail({ ...unreadable, readable: true })
    expect(native.invoke).toHaveBeenCalledTimes(1)
    expect(state.selected.value).toBeNull()
    unmount()
    native.invoke.mockResolvedValue(page([unreadable]))
    mount(); await settle()
    expect(root!.textContent).toContain('无法读取')
    expect(button('查看无法读取旧版记录').disabled).toBe(true)
  })

  it('keeps the latest list response and loading ownership', async () => {
    const old = deferred<LegacyHistoryPage>()
    const fresh = deferred<LegacyHistoryPage>()
    native.invoke.mockReturnValueOnce(old.promise).mockReturnValueOnce(fresh.promise)
    const state = mountState()
    state.label.value = 'latest'
    const pending = state.applyFilters()
    old.resolve(page([row('old.json')]))
    await settle()
    expect(state.busy.value).toBe(true)
    expect(state.page.value).toBeNull()
    fresh.resolve(page([row('fresh.json')]))
    await pending
    expect(state.page.value?.rows[0]?.source).toBe('fresh.json')
    expect(state.busy.value).toBe(false)
  })

  it('keeps the latest detail response', async () => {
    const one = row('one.json', 'one')
    const two = row('two.json', 'two')
    const old = deferred<LegacyHistoryRecord>()
    const fresh = deferred<LegacyHistoryRecord>()
    native.invoke.mockResolvedValueOnce(page([one, two]))
      .mockReturnValueOnce(old.promise).mockReturnValueOnce(fresh.promise)
    const state = mountState(); await settle()
    const first = state.openDetail(one)
    const second = state.openDetail(two)
    fresh.resolve(record(two)); await second
    old.resolve(record(one)); await first
    expect(state.record.value?.source).toBe('two.json')
    expect(state.selected.value?.label).toBe('two')
    expect(state.detailBusy.value).toBe(false)
  })

  it('invalidates detail ownership when a new list starts', async () => {
    const detail = deferred<LegacyHistoryRecord>()
    const list = deferred<LegacyHistoryPage>()
    native.invoke.mockResolvedValueOnce(page([row()]))
      .mockReturnValueOnce(detail.promise).mockReturnValueOnce(list.promise)
    const state = mountState(); await settle()
    const opening = state.openDetail(row())
    const refreshing = state.refresh()
    detail.resolve(record()); await opening
    expect(state.record.value).toBeNull()
    expect(state.selected.value).toBeNull()
    list.resolve(page([row('new.json')]))
    await refreshing
    expect(state.page.value?.rows[0]?.source).toBe('new.json')
    expect(state.record.value).toBeNull()
  })

  it('ignores closed detail and unmounted request completions', async () => {
    const firstDetail = deferred<LegacyHistoryRecord>()
    const lateDetail = deferred<LegacyHistoryRecord>()
    const lateList = deferred<LegacyHistoryPage>()
    native.invoke.mockResolvedValueOnce(page([row()]))
      .mockReturnValueOnce(firstDetail.promise).mockReturnValueOnce(lateDetail.promise)
      .mockReturnValueOnce(lateList.promise)
    const state = mountState(); await settle()
    const first = state.openDetail(row())
    state.closeDetail()
    firstDetail.resolve(record()); await first
    expect(state.record.value).toBeNull()
    const opening = state.openDetail(row())
    const refreshing = state.refresh()
    unmount()
    lateDetail.resolve(record()); lateList.resolve(page([row('late.json')]))
    await Promise.all([opening, refreshing])
    expect(state.record.value).toBeNull()
    expect(state.page.value).toBeNull()
    expect(native.invoke).toHaveBeenCalledTimes(4)
  })

  it('clears stale rows and suppresses native diagnostic paths on list failure', async () => {
    native.invoke.mockResolvedValueOnce(page([row()]))
      .mockRejectedValueOnce('G:\\private\\history\\record.json: native secret error')
    mount(); await settle()
    button('刷新旧版执行历史').click(); await settle()
    expect(root!.querySelector('[role="alert"]')?.textContent).toBe('旧版记录读取失败，请刷新')
    expect(root!.textContent).not.toContain('Stra\u00dfe')
    expect(root!.textContent).not.toContain('G:\\private')
    expect(root!.textContent).not.toContain('native secret')
  })

  it('shows detail failures without retaining an earlier record', async () => {
    const one = row('one.json', 'one')
    const two = row('two.json', 'two')
    native.invoke.mockResolvedValueOnce(page([one, two]))
      .mockResolvedValueOnce(record(one, { result: { state: one.state, detail: 'earlier private result' } }))
      .mockRejectedValueOnce('G:\\private\\two.json: changed source revision')
    mount(); await settle()
    button('查看one旧版记录').click(); await settle()
    expect(root!.textContent).toContain('earlier private result')
    button('查看two旧版记录').click(); await settle()
    expect(root!.querySelector('[role="alert"]')?.textContent).toContain('记录读取失败')
    expect(root!.textContent).not.toContain('earlier private result')
    expect(root!.textContent).not.toContain('G:\\private')
  })

  it('never displays a changed file under the former role label even when its source key and settings revision still match',async()=>{
    const old=row('same.json','原角色')
    native.invoke.mockResolvedValueOnce(page([old])).mockResolvedValueOnce(record(row('same.json','新角色'),{
      logs:['其他角色的日志'],
    }))
    mount();await settle();button('查看原角色旧版记录').click();await settle()
    expect(root!.querySelector('[role="alert"]')?.textContent).toContain('记录已变化')
    expect(root!.querySelector('[data-testid="legacy-logs"]')).toBeNull()
    expect(root!.textContent).not.toContain('其他角色的日志')
  })
  it('an old button cannot open a successor import that reused the same filename',async()=>{
    const old=row('same.json','旧来源'), next=row('same.json','新来源')
    native.invoke.mockResolvedValueOnce(page([old])).mockResolvedValueOnce(page([next],{sourceRevision:'next-source'}))
      .mockResolvedValueOnce(record(next))
    mount();await settle();const stale=button('查看旧来源旧版记录')
    button('刷新旧版执行历史').click();await settle();stale.click();await settle()
    expect(native.invoke.mock.calls.filter(c=>c[0]==='legacy_execution_history_record')).toHaveLength(0)
    button('查看新来源旧版记录').click();await settle()
    expect(native.invoke.mock.calls.at(-1)).toEqual(['legacy_execution_history_record',{source:'same.json',revision:'next-source'}])
  })

  it('renders hostile HTML labels results and logs as text', async () => {
    const original = row('archive/original.json.gz', '<img src=x onerror=alert(1)>言言')
    original.state = '<script>hostile-result()</script>'
    native.invoke.mockResolvedValueOnce(page([original])).mockResolvedValueOnce(record(original, {
      result: { state: '<script>hostile-result()</script>' },
      logs: ['<svg onload=hostile-log()>'], extra: '<img src=x onerror=hostile-extra()>',
    }))
    mount(); await settle()
    button(`查看${original.label}旧版记录`).click(); await settle()
    expect(root!.textContent).toContain('<img src=x onerror=alert(1)>言言')
    expect(root!.querySelector('[data-testid="legacy-result"]')?.textContent).toContain('<script>hostile-result()</script>')
    expect(root!.querySelector('[data-testid="legacy-logs"]')?.textContent).toContain('<svg onload=hostile-log()>')
    expect(root!.querySelector('[data-testid="legacy-extra"]')?.textContent).toContain('hostile-extra')
    expect(root!.querySelector('script,img,[onerror],[onload]')).toBeNull()
  })

  it('bounds long detail text without splitting Unicode pairs', async () => {
    const source = 'a'.repeat(LEGACY_TEXT_LIMIT - 1) + '\ud83d\ude00' + 'tail'
    const bounded = boundedLegacyText(source)
    expect(bounded.truncated).toBe(true)
    expect(bounded.text.length).toBe(LEGACY_TEXT_LIMIT - 1)
    expect(/[\ud800-\udbff]$/.test(bounded.text)).toBe(false)
    const details = record(row(), {
      result: { state: row().state, long: '\ud83d\ude00'.repeat(LEGACY_TEXT_LIMIT) },
      logs: ['b'.repeat(LEGACY_TEXT_LIMIT * 2)],
    })
    native.invoke.mockResolvedValueOnce(page([row()])).mockResolvedValueOnce(details)
    mount(); await settle()
    button(`查看${row().label}旧版记录`).click(); await settle()
    expect(root!.textContent).toContain('显示已截断')
    expect(root!.querySelector('[data-testid="legacy-result"]')!.textContent!.length).toBeLessThanOrEqual(LEGACY_TEXT_LIMIT)
    expect(root!.querySelector('[data-testid="legacy-logs"]')!.textContent!.length).toBeLessThanOrEqual(LEGACY_TEXT_LIMIT)
    expect((details.details.result.long as string).length).toBe(LEGACY_TEXT_LIMIT * 2)
  })

  it('rejects malformed page and mismatched detail responses', async () => {
    for (const invalid of [
      { ...page(), rows: [{ ...row(), readable: 1 }] },
      { ...page(), nextOffset: 0, complete: false },
      { ...page(), nextOffset: 7, complete: true },
      { ...page(), rows: [row()], matched: 0 },
      { ...page(), sourceRevision: undefined },
      { ...page(), rows: [row('../escape.json')], matched: 1, scanned: 1 },
    ]) {
      native.invoke.mockResolvedValue(invalid)
      const state = mountState(); await settle()
      expect(state.error.value).toBe('旧版记录读取失败，请刷新')
      expect(state.canNext.value).toBe(false)
      unmount()
    }
    native.invoke.mockResolvedValueOnce(page([row()])).mockResolvedValueOnce(record(row('other.json')))
    const state = mountState(); await settle()
    await state.openDetail(row())
    expect(state.record.value).toBeNull()
    expect(state.detailError.value).toContain('记录读取失败')
  })
})

describe('legacy execution history copy', () => {
  const command = 'legacy_execution_history_copy'
  const clipboard = 'application_write_clipboard'
  const copy = () => button('复制旧版执行详情')

  it('copies the exact native report for the opened archive once', async () => {
    const original = row('archive/original.json.gz', '归档角色')
    const opened = record(original)
    const text = '归档角色 · 执行详情\n状态：待核实\n账号日志\n数量：9007199254740993'
    native.invoke.mockResolvedValueOnce(page([original])).mockResolvedValueOnce(opened)
      .mockResolvedValueOnce(text).mockResolvedValueOnce(undefined)
    mount(); await settle()
    button('查看归档角色旧版记录').click(); await settle()
    copy().click(); copy().click(); await settle()
    expect(native.invoke.mock.calls.slice(2)).toEqual([
      [command, {
        source: original.source, revision: 'original-source-revision', decodedSha256: opened.decodedSha256,
      }],
      [clipboard, { text }],
    ])
    expect(root!.querySelector('[role="dialog"] [role="status"]')?.textContent).toBe('已复制详情')
  })

  it.each(['switch', 'refresh', 'unmount'])('discards the pending report after %s', async change => {
    const one = row('one.json', '原角色'), two = row('two.json', '新角色')
    const pending = deferred<string>()
    native.invoke.mockResolvedValueOnce(page([one, two])).mockResolvedValueOnce(record(one))
      .mockReturnValueOnce(pending.promise)
      .mockResolvedValueOnce(change === 'switch' ? record(two) : page([one, two]))
    mount(); await settle()
    button('查看原角色旧版记录').click(); await settle()
    copy().click(); await settle()
    expect(copy().disabled).toBe(true)
    if (change === 'switch') button('查看新角色旧版记录').click()
    else if (change === 'refresh') button('刷新旧版执行历史').click()
    else unmount()
    await settle()
    pending.resolve('旧角色已脱敏详情'); await settle()
    expect(native.invoke.mock.calls.filter(call => call[0] === clipboard)).toHaveLength(0)
    expect(root?.textContent ?? '').not.toContain('已复制详情')
  })

  it.each(['record', 'clipboard'])('shows a current %s failure without exposing native paths', async failure => {
    const original = row('one.json', '原角色')
    native.invoke.mockResolvedValueOnce(page([original])).mockResolvedValueOnce(record(original))
    if (failure === 'clipboard') native.invoke.mockResolvedValueOnce('已脱敏详情')
    native.invoke.mockRejectedValueOnce('G:\\private\\one.json')
    mount(); await settle()
    button('查看原角色旧版记录').click(); await settle()
    copy().click(); await settle()
    expect(root!.querySelector('[role="dialog"] [role="alert"]')?.textContent).toBe('未能复制旧版详情')
    expect(root!.textContent).not.toContain('G:\\private')
    expect(native.invoke.mock.calls.filter(call => call[0] === clipboard))
      .toHaveLength(failure === 'clipboard' ? 1 : 0)
    expect(copy().disabled).toBe(false)
  })

  it('shows the size limit rather than copying a partial report', async () => {
    const original = row('one.json', '原角色')
    native.invoke.mockResolvedValueOnce(page([original])).mockResolvedValueOnce(record(original))
      .mockRejectedValueOnce('legacy-copy-limit')
    mount(); await settle()
    button('查看原角色旧版记录').click(); await settle()
    copy().click(); await settle()
    expect(root!.querySelector('[role="dialog"] [role="alert"]')?.textContent).toContain('256 KiB')
    expect(native.invoke.mock.calls.filter(call => call[0] === clipboard)).toHaveLength(0)
  })
})

describe('legacy history archive', () => {
  const command = 'legacy_execution_history_archive'
  const firstRevision = 'a'.repeat(64)
  const secondRevision = 'b'.repeat(64)
  const archivable = (rows: LegacySummary[] = [], patch: Partial<LegacyHistoryPage> = {}) =>
    page(rows, { archiveSupported: true, sourceRevision: firstRevision, ...patch })
  const requested = () => native.invoke.mock.calls.filter(call => call[0] === command)
  const action = (text: string) => [...root!.querySelectorAll<HTMLButtonElement>('[role="dialog"] button')]
    .find(element => element.textContent?.trim() === text)!

  it('requires confirmation and only enables for the loaded legacy source', async () => {
    native.invoke.mockResolvedValueOnce(archivable([], { available: false, sourceRevision: null }))
      .mockResolvedValueOnce(archivable([row()]))
      .mockResolvedValueOnce(1)
      .mockResolvedValueOnce(archivable([row('archive/one.json.gz')]))
    mount(); await settle()
    expect(button('归档30天前旧版记录').disabled).toBe(true)
    button('刷新旧版执行历史').click(); await settle()
    button('归档30天前旧版记录').click(); await settle()
    expect(root!.querySelector('[role="dialog"]')?.textContent).toContain('当前筛选不限制归档范围')
    expect(requested()).toHaveLength(0)
    action('取消').click(); await settle()
    expect(root!.querySelector('[role="dialog"]')).toBeNull()
    expect(requested()).toHaveLength(0)
    button('归档30天前旧版记录').click(); await settle()
    action('确认归档').click(); await settle()
    expect(requested()).toEqual([[command, { revision: firstRevision }]])
    expect(root!.querySelector('[role="dialog"]')).toBeNull()
    expect(root!.querySelector('[role="status"]')?.textContent).toBe('已压缩归档 1 条')
  })

  it('hides the archive entry when the platform or backend does not advertise support', async () => {
    native.invoke.mockResolvedValueOnce(page([row()], { archiveSupported: false, sourceRevision: firstRevision }))
      .mockResolvedValueOnce(page([row()], { sourceRevision: firstRevision }))
    mount(); await settle()
    expect(root!.querySelector('button[aria-label="归档30天前旧版记录"]')).toBeNull()
    button('刷新旧版执行历史').click(); await settle()
    expect(root!.querySelector('button[aria-label="归档30天前旧版记录"]')).toBeNull()
    expect(requested()).toHaveLength(0)
  })

  it('blocks archive during migration, cancels stale confirmation, and keeps original records readable', async () => {
    const original = row('one.json', '暂停前记录')
    const archiveBlockedReason = ref('')
    const refreshMigration = vi.fn()
    native.invoke.mockResolvedValueOnce(archivable([original]))
      .mockResolvedValueOnce(record(original)).mockResolvedValueOnce(archivable([original]))
    attach()
    app = createApp({
      render: () => h(LegacyExecutionHistory, { archiveBlockedReason: archiveBlockedReason.value, onRefreshMigration: refreshMigration }),
    })
    app.mount(root!)
    await settle()
    button('归档30天前旧版记录').click(); await settle()
    expect(action('确认归档')).toBeDefined()
    archiveBlockedReason.value = '本机处于迁移暂停，暂不能归档。'
    await settle()
    expect(action('确认归档')).toBeUndefined()
    expect(button('归档30天前旧版记录').disabled).toBe(true)
    expect(root!.querySelector('[role="status"]')?.textContent).toBe(archiveBlockedReason.value)
    button('归档30天前旧版记录').click(); await settle()
    expect(requested()).toHaveLength(0)
    button('查看暂停前记录旧版记录').click(); await settle()
    expect(root!.querySelector('[data-testid="legacy-logs"]')?.textContent).toContain('原始日志')
    button('刷新旧版执行历史').click(); await settle()
    expect(refreshMigration).toHaveBeenCalledOnce()
    archiveBlockedReason.value = ''
    await settle()
    expect(button('归档30天前旧版记录').disabled).toBe(false)
    expect(action('确认归档')).toBeUndefined()
    expect(requested()).toHaveLength(0)
  })

  it('never submits an earlier confirmation after its migration gate closes and reopens', async () => {
    const blocked = ref(false)
    native.invoke.mockResolvedValueOnce(archivable([row()]))
    const state = mountState(() => blocked.value); await settle()
    state.openArchive()
    blocked.value = true
    await state.archive()
    blocked.value = false
    await state.archive()
    expect(state.archiveDraft.value).toBeNull()
    expect(state.canArchive.value).toBe(true)
    expect(requested()).toHaveLength(0)
  })

  it('archives the confirmed source only once, then rewinds to the first page with its filters', async () => {
    const pending = deferred<number>()
    native.invoke
      .mockResolvedValueOnce(archivable([row()]))
      .mockResolvedValueOnce(archivable([row()], { scanned: 37, nextOffset: 37, complete: false }))
      .mockResolvedValueOnce(archivable([row('two.json')]))
      .mockReturnValueOnce(pending.promise)
      .mockResolvedValueOnce(archivable([row('archive/two.json.gz')]))
    const state = mountState(); await settle()
    state.label.value = '原始标签'
    await state.setIssuesOnly(true)
    await state.next()
    state.openArchive()
    const running = state.archive()
    await state.archive()
    await state.refresh()
    state.closeArchive()
    expect(state.archiveDraft.value?.revision).toBe(firstRevision)
    expect(state.archiving.value).toBe(true)
    expect(requested()).toEqual([[command, { revision: firstRevision }]])
    pending.resolve(2)
    await running
    expect(state.archiving.value).toBe(false)
    expect(state.archiveDraft.value).toBeNull()
    expect(state.archiveStatus.value).toBe('已压缩归档 2 条')
    expect(state.page.value?.rows[0]?.source).toBe('archive/two.json.gz')
    expect(native.invoke.mock.calls.at(-1)).toEqual(['legacy_execution_history', {
      query: { offset: 0, limit: 20, label: '原始标签', dateFrom: '', dateTo: '', issuesOnly: true },
    }])
  })

  it('invalidates older confirmation and does not expose or retry a failed archival request', async () => {
    native.invoke
      .mockResolvedValueOnce(archivable([row()]))
      .mockResolvedValueOnce(archivable([row()], { sourceRevision: secondRevision }))
      .mockRejectedValueOnce('G:\\private\\result_history: changed source')
      .mockResolvedValueOnce(archivable([row()], { sourceRevision: secondRevision }))
    const state = mountState(); await settle()
    state.openArchive()
    await state.refresh()
    await state.archive()
    expect(requested()).toHaveLength(0)
    state.openArchive()
    await state.archive()
    expect(requested()).toEqual([[command, { revision: secondRevision }]])
    expect(state.archiveError.value).toBe('旧版记录归档结果未确认，请核对记录列表')
    expect(state.archiveStatus.value).toBe('')
    expect(state.archiving.value).toBe(false)
    expect(listOffsets()).toEqual([0, 0, 0])
  })
})
