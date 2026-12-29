import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'

export interface LegacySummary {
  source: string
  at: string
  label: string
  kind: string
  state: string
  hasIssue: boolean
  readable: boolean
}

export interface LegacyHistoryPage {
  available: boolean
  archiveSupported?: boolean
  sourceRevision: string | null
  rows: LegacySummary[]
  scanned: number
  matched: number
  nextOffset: number | null
  complete: boolean
}

export interface LegacyEnvelope extends Record<string, unknown> {
  schema: 1
  at: string
  label: string
  kind: string
  result: Record<string, unknown>
  logs: unknown[]
}

export interface LegacyHistoryRecord {
  source: string
  decodedSha256: string
  details: LegacyEnvelope
}

interface Filters {
  label: string
  dateFrom: string
  dateTo: string
  issuesOnly: boolean
}

const object = (value: unknown): value is Record<string, unknown> =>
  value !== null && typeof value === 'object' && !Array.isArray(value)
const integer = (value: unknown, maximum: number): value is number =>
  typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 && value <= maximum

function sourceKey(value: unknown): value is string {
  if (typeof value !== 'string' || !value || value.length > 512 || /[\\:\0]/.test(value)) return false
  const parts = value.split('/')
  if (parts.some(part => !part || part === '.' || part === '..')) return false
  const name = parts.at(-1)!
  return parts.length === 1
    ? name.endsWith('.json') && name.length > '.json'.length
    : parts.length === 2 && parts[0] === 'archive'
      && name.endsWith('.json.gz') && name.length > '.json.gz'.length
}

function summary(value: unknown): value is LegacySummary {
  return object(value) && sourceKey(value.source)
    && ['at', 'label', 'kind', 'state'].every(key => typeof value[key] === 'string')
    && typeof value.hasIssue === 'boolean' && typeof value.readable === 'boolean'
}

function historyPage(value: unknown, offset: number): LegacyHistoryPage {
  if (!object(value) || typeof value.available !== 'boolean'
    || !(value.archiveSupported === undefined || typeof value.archiveSupported === 'boolean')
    || !(value.sourceRevision === null || typeof value.sourceRevision === 'string')
    || !Array.isArray(value.rows) || value.rows.length > 20 || !value.rows.every(summary)
    || !integer(value.scanned, 5000) || !integer(value.matched, 20)
    || value.matched !== value.rows.length || value.scanned < value.matched
    || typeof value.complete !== 'boolean'
    || !(value.nextOffset === null || integer(value.nextOffset, 100_000) && value.nextOffset > offset)
    || value.complete !== (value.nextOffset === null)
    || new Set(value.rows.map(row => row.source)).size !== value.rows.length
    || !value.available && (value.rows.length !== 0 || value.scanned !== 0 || !value.complete)
  ) throw new Error('invalid legacy page')
  return value as unknown as LegacyHistoryPage
}

function historyRecord(value: unknown, source: string): LegacyHistoryRecord {
  if (!object(value)) throw new Error('invalid legacy record')
  const details = value.details
  if (value.source !== source
    || typeof value.decodedSha256 !== 'string' || !/^[a-fA-F0-9]{64}$/.test(value.decodedSha256)
    || !object(details) || details.schema !== 1
    || !['at', 'label', 'kind'].every(key => typeof details[key] === 'string')
    || !object(details.result) || !Array.isArray(details.logs)
  ) throw new Error('invalid legacy record')
  return value as unknown as LegacyHistoryRecord
}

export const LEGACY_TEXT_LIMIT = 65_536

export function boundedLegacyText(value: unknown): { text: string; truncated: boolean } {
  let text: string
  try {
    text = typeof value === 'string' ? value : JSON.stringify(value, null, 2) ?? ''
  } catch {
    return { text: '内容无法显示', truncated: false }
  }
  if (text.length <= LEGACY_TEXT_LIMIT) return { text, truncated: false }
  let end = LEGACY_TEXT_LIMIT
  if (/[\ud800-\udbff]/.test(text[end - 1]!)) end--
  return { text: text.slice(0, end), truncated: true }
}

export function extraLegacyDetails(record: LegacyHistoryRecord | null): Record<string, unknown> {
  return Object.fromEntries(Object.entries(record?.details ?? {}).filter(([key]) =>
    !['schema', 'at', 'label', 'kind', 'result', 'logs'].includes(key)))
}

export function useLegacyHistory(archiveBlocked: () => boolean = () => false) {
  const native = isTauri()
  const label = ref('')
  const issuesOnly = ref(false)
  const dateRange = ref<[string, string] | null>(null)
  const page = ref<LegacyHistoryPage | null>(null)
  const busy = ref(false)
  const error = ref('')
  const hasLoaded = ref(false)
  const offsets = ref([0])
  const index = ref(0)
  const selected = ref<LegacySummary | null>(null)
  const record = ref<LegacyHistoryRecord | null>(null)
  const detailBusy = ref(false)
  const detailError = ref('')
  const archiveDraft = ref<{ revision: string; owner: number } | null>(null)
  const archiving = ref(false)
  const archiveStatus = ref('')
  const archiveError = ref('')
  let alive = true
  let listGeneration = 0
  let detailGeneration = 0
  let activeFilters: Filters | null = null
  let chainRevision: string | null | undefined

  const filters = (): Filters => ({
    label: label.value, dateFrom: dateRange.value?.[0] ?? '',
    dateTo: dateRange.value?.[1] ?? '', issuesOnly: issuesOnly.value,
  })
  const changed = () => JSON.stringify(filters()) !== JSON.stringify(activeFilters)
  const canPrevious = computed(() => native && !busy.value && !error.value && !!page.value?.available && index.value > 0)
  const canNext = computed(() => native && !busy.value && !error.value && !!page.value?.available && page.value.nextOffset !== null)
  const archiveSupported = computed(() => native && page.value?.archiveSupported === true)
  const canArchive = computed(() => archiveSupported.value && !archiveBlocked() && !busy.value && !archiving.value &&
    !!page.value?.available && /^[a-fA-F0-9]{64}$/.test(page.value.sourceRevision ?? ''))
  watch(archiveBlocked, blocked => { if (blocked) closeArchive() }, { flush: 'sync' })

  function closeDetail() {
    detailGeneration++
    selected.value = null
    record.value = null
    detailBusy.value = false
    detailError.value = ''
  }

  async function load(
    target: number,
    chain: number[],
    queryFilters: Filters,
    expectedRevision: string | null | undefined,
  ): Promise<void> {
    if (!alive) return
    const token = ++listGeneration
    closeDetail()
    closeArchive()
    page.value = null
    error.value = ''
    index.value = target
    offsets.value = chain
    activeFilters = { ...queryFilters }
    if (!native) {
      busy.value = false
      hasLoaded.value = true
      return
    }
    busy.value = true
    try {
      const offset = chain[target]!
      const result = historyPage(await invoke<unknown>('legacy_execution_history', {
        query: { offset, limit: 20, ...queryFilters },
      }), offset)
      if (!alive || token !== listGeneration) return
      if (expectedRevision !== undefined && result.sourceRevision !== expectedRevision) {
        if (offset !== 0) {
          await load(0, [0], queryFilters, undefined)
          return
        }
        offsets.value = [0]
        index.value = 0
      }
      if (!result.available) {
        offsets.value = [0]
        index.value = 0
      }
      chainRevision = result.sourceRevision
      page.value = result
      hasLoaded.value = true
    } catch {
      if (alive && token === listGeneration) {
        error.value = '旧版记录读取失败，请刷新'
        page.value = null
        hasLoaded.value = true
      }
    } finally {
      if (alive && token === listGeneration) busy.value = false
    }
  }

  function applyFilters(): Promise<void> {
    if (archiving.value) return Promise.resolve()
    chainRevision = undefined
    return load(0, [0], filters(), undefined)
  }

  function refresh(): Promise<void> {
    if (archiving.value) return Promise.resolve()
    return changed()
      ? applyFilters()
      : load(index.value, offsets.value.slice(0, index.value + 1), filters(), chainRevision)
  }

  function next(): Promise<void> {
    if (archiving.value) return Promise.resolve()
    if (changed()) return applyFilters()
    if (!canNext.value) return Promise.resolve()
    const chain = [...offsets.value.slice(0, index.value + 1), page.value!.nextOffset!]
    return load(index.value + 1, chain, filters(), chainRevision)
  }

  function previous(): Promise<void> {
    if (archiving.value) return Promise.resolve()
    if (changed()) return applyFilters()
    if (!canPrevious.value) return Promise.resolve()
    return load(index.value - 1, offsets.value.slice(0, index.value), filters(), chainRevision)
  }

  function setIssuesOnly(value: boolean): Promise<void> {
    issuesOnly.value = value
    return applyFilters()
  }

  function setDateRange(value: [string, string] | null): Promise<void> {
    dateRange.value = value
    return applyFilters()
  }

  async function openDetail(row: LegacySummary): Promise<void> {
    const owned = page.value?.rows.find(candidate => candidate.source === row.source)
    if (!alive || !native || busy.value || archiving.value || !page.value?.available || !owned?.readable) return
    const owner = listGeneration
    const revision = page.value.sourceRevision
    const token = ++detailGeneration
    selected.value = owned
    record.value = null
    detailBusy.value = true
    detailError.value = ''
    const current = () => alive && token === detailGeneration && owner === listGeneration
      && page.value?.sourceRevision === revision && selected.value?.source === owned.source
    try {
      const result = historyRecord(await invoke<unknown>('legacy_execution_history_record', {
        source: owned.source, revision,
      }), owned.source)
      if (current()) record.value = result
    } catch {
      if (current()) detailError.value = '记录读取失败，请刷新列表后重试'
    } finally {
      if (current()) detailBusy.value = false
    }
  }

  function openArchive() {
    const revision = page.value?.sourceRevision
    if (!alive || !canArchive.value || !revision) return
    archiveDraft.value = { revision, owner: listGeneration }
    archiveStatus.value = ''
    archiveError.value = ''
  }

  function closeArchive() {
    if (!archiving.value) archiveDraft.value = null
  }

  async function archive(): Promise<void> {
    const draft = archiveDraft.value
    if (!alive || !draft || !canArchive.value || draft.owner !== listGeneration
      || draft.revision !== page.value?.sourceRevision) return
    archiving.value = true
    closeDetail()
    try {
      const count = await invoke<unknown>('legacy_execution_history_archive', { revision: draft.revision })
      if (!alive) return
      if (!integer(count, Number.MAX_SAFE_INTEGER)) throw new Error('invalid legacy archive result')
      archiveStatus.value = count ? `已压缩归档 ${count} 条` : '本次没有归档记录'
    } catch {
      if (alive) archiveError.value = '旧版记录归档结果未确认，请核对记录列表'
    } finally {
      if (alive) {
        archiving.value = false
        closeArchive()
        await applyFilters()
      }
    }
  }

  onMounted(() => { void applyFilters() })
  onBeforeUnmount(() => {
    alive = false
    listGeneration++
    detailGeneration++
  })
  return {
    native, label, issuesOnly, dateRange, page, busy, error, hasLoaded, index,
    selected, record, detailBusy, detailError, canPrevious, canNext,
    applyFilters, refresh, next, previous, setIssuesOnly, setDateRange, openDetail, closeDetail,
    archiveDraft, archiving, archiveStatus, archiveError, archiveSupported, canArchive, openArchive, closeArchive, archive,
  }
}
