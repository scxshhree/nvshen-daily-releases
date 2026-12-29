<script setup lang="ts">
import { computed, h, onBeforeUnmount, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
  NButton, NCheckbox, NDataTable, NDatePicker, NDrawer, NDrawerContent,
  NInput, NModal, NTag, NTooltip, type DataTableColumns,
} from 'naive-ui'
import { Archive, ChevronLeft, ChevronRight, Copy, RefreshCw, Search } from '@lucide/vue'
import { writeClipboardText } from '../clipboard'
import { boundedLegacyText, extraLegacyDetails, useLegacyHistory, type LegacySummary } from '../legacy-history'

const props = defineProps<{ archiveBlockedReason?: string }>()
const emit = defineEmits<{ refreshMigration: [] }>()
const {
  native, label, issuesOnly, dateRange, page, busy, error, hasLoaded, index,
  selected, record: fetched, detailBusy, detailError: fetchError, canPrevious, canNext,
  applyFilters, refresh, next, previous, setIssuesOnly, setDateRange, openDetail: readDetail, closeDetail,
  archiveDraft, archiving, archiveStatus, archiveError, archiveSupported, canArchive, openArchive, closeArchive, archive,
} = useLegacyHistory(() => !!props.archiveBlockedReason)
function refreshHistory() {
  emit('refreshMigration')
  void refresh()
}
// A legacy file may be replaced without changing its filename or the imported settings revision.
const record = computed(() => {
  const entry=fetched.value, row=selected.value
  if (!entry || !row) return null
  const { at, label, kind, result }=entry.details
  const state=typeof result.state==='string'?result.state:''
  return entry.source===row.source && at===row.at && label===row.label && kind===row.kind && state===row.state ? entry : null
})
const detailError = computed(() => fetchError.value || (fetched.value && !record.value ? '记录已变化，请刷新列表后重试' : ''))
const copying = ref(false)
const copyState = ref<'copied' | 'failed' | 'too-large' | null>(null)
const copyBlocked = computed(() => !!props.archiveBlockedReason)
let copyRevision = 0
watch([record, () => page.value?.sourceRevision, copyBlocked], () => {
  copyRevision++
  copying.value = false
  copyState.value = null
}, { flush: 'sync' })
onBeforeUnmount(() => { copyRevision++ })

async function copyDetails() {
  const entry = record.value
  const revision = page.value?.sourceRevision
  if (!native || !entry || revision === undefined || copying.value || copyBlocked.value) return
  const request = ++copyRevision
  const current = () => request === copyRevision && record.value === entry
    && page.value?.sourceRevision === revision && !copyBlocked.value
  copying.value = true
  copyState.value = null
  try {
    const text = await invoke<unknown>('legacy_execution_history_copy', {
      source: entry.source, revision, decodedSha256: entry.decodedSha256,
    })
    if (!current()) return
    if (typeof text !== 'string' || !text) throw new Error('invalid legacy copy')
    await writeClipboardText(text)
    if (current()) copyState.value = 'copied'
  } catch (error) {
    if (current()) copyState.value = error === 'legacy-copy-limit' ? 'too-large' : 'failed'
  } finally {
    if (current()) copying.value = false
  }
}

const rows = computed(() => page.value?.rows ?? [])
function openDetail(row:LegacySummary) {
  if (rows.value.includes(row)) void readDetail(row)
}
const resultText = computed(() => boundedLegacyText(record.value?.details.result))
const logText = computed(() => boundedLegacyText(record.value?.details.logs))
const extras = computed(() => extraLegacyDetails(record.value))
const extraText = computed(() => boundedLegacyText(extras.value))
const hasExtras = computed(() => Object.keys(extras.value).length > 0)
const emptyText = computed(() => {
  if (busy.value) return '正在读取旧版记录'
  if (error.value) return '记录未加载'
  if (!native) return '未连接桌面内核'
  if (hasLoaded.value && page.value?.available === false) return '未找到旧版历史'
  if (page.value && !page.value.complete) return '当前批次无匹配记录'
  return '暂无匹配记录'
})
function time(value: string) {
  if (!value) return '未记录'
  const stamp = new Date(value)
  return Number.isNaN(stamp.getTime()) ? value : stamp.toLocaleString('zh-CN', { hour12: false })
}
function rangeChanged(value: string | [string, string] | null) {
  void setDateRange(Array.isArray(value) ? [value[0], value[1]] : null)
}
const columns: DataTableColumns<LegacySummary> = [
  { title: '时间', key: 'at', width: 166, render: row => h('span', { title: row.at }, time(row.at)) },
  { title: '标签', key: 'label', minWidth: 160, render: row => h('span', { class: 'legacy-cell', title: row.label }, row.label) },
  { title: '类型', key: 'kind', width: 94, render: row => h('span', { class: 'legacy-cell' }, row.kind || '未记录') },
  {
    title: '原状态', key: 'state', minWidth: 220,
    render: row => h('div', { class: 'legacy-state' }, [
      h('span', { class: 'legacy-cell', title: row.state }, row.state || '未记录'),
      row.readable ? null : h(NTag, { size: 'small', bordered: false, type: 'warning' }, { default: () => '无法读取' }),
    ]),
  },
  {
    title: '', key: 'open', width: 44,
    render: row => h(NTooltip, null, {
      trigger: () => h(NButton, {
        quaternary: true, circle: true, size: 'small', disabled: !row.readable || busy.value || archiving.value,
        'aria-label': `查看${row.label}旧版记录`, onClick: () => { void openDetail(row) },
      }, { icon: () => h(ChevronRight, { size: 16 }) }),
      default: () => row.readable ? '查看记录' : '记录无法读取',
    }),
  },
]
</script>

<template>
  <section class="legacy-history" aria-label="旧版执行历史">
    <form class="legacy-toolbar" @submit.prevent="applyFilters">
      <NInput v-model:value="label" clearable placeholder="搜索标签" aria-label="搜索旧版记录标签" :maxlength="512" :disabled="archiving" class="legacy-search">
        <template #suffix>
          <NTooltip>
            <template #trigger><NButton quaternary circle size="tiny" attr-type="submit" aria-label="搜索旧版记录" :disabled="!native || archiving"><template #icon><Search :size="14" /></template></NButton></template>
            搜索
          </NTooltip>
        </template>
      </NInput>
      <NDatePicker type="daterange" clearable value-format="yyyy-MM-dd" format="yyyy-MM-dd"
        :formatted-value="dateRange" :disabled="!native || archiving" class="legacy-dates"
        start-placeholder="开始日期" end-placeholder="结束日期" aria-label="旧版记录日期范围"
        @update:formatted-value="rangeChanged" />
      <NCheckbox :checked="issuesOnly" :disabled="!native || archiving" @update:checked="setIssuesOnly">只看未完成</NCheckbox>
      <div class="legacy-toolbar-actions">
        <NTooltip v-if="archiveSupported">
          <template #trigger><NButton quaternary circle aria-label="归档30天前旧版记录" :disabled="!canArchive" :loading="archiving" @click="openArchive"><template #icon><Archive :size="16" /></template></NButton></template>
          归档30天前旧版记录
        </NTooltip>
        <NTooltip>
          <template #trigger><NButton quaternary circle aria-label="刷新旧版执行历史" :disabled="!native || archiving" :loading="busy" @click="refreshHistory"><template #icon><RefreshCw :size="16" /></template></NButton></template>
          刷新
        </NTooltip>
      </div>
    </form>
    <p v-if="error" class="legacy-error" role="alert">{{ error }}</p>
    <p v-if="archiveSupported && archiveBlockedReason" class="legacy-archive-status" role="status">{{ archiveBlockedReason }}</p>
    <p v-if="archiveError" class="legacy-error" role="alert">{{ archiveError }}</p>
    <p v-else-if="archiveStatus" class="legacy-archive-status" role="status">{{ archiveStatus }}</p>
    <NModal :show="archiveDraft !== null" preset="card" title="归档30天前旧版记录" class="legacy-archive-modal"
      :closable="!archiving" :mask-closable="!archiving" :close-on-esc="!archiving"
      @update:show="value => { if (!value) closeArchive() }">
      <p>将旧版历史压缩归档，归档后仍可查看原结果和日志。当前筛选不限制归档范围。</p>
      <div class="legacy-archive-actions">
        <NButton :disabled="archiving" @click="closeArchive">取消</NButton>
        <NButton type="primary" :loading="archiving" :disabled="!canArchive" @click="archive">确认归档</NButton>
      </div>
    </NModal>
    <NDataTable :columns="columns" :data="rows" :row-key="row => row.source"
      :loading="busy" :bordered="false" :scroll-x="720" size="small"
      :row-props="row => ({ onDblclick: () => openDetail(row) })">
      <template #empty><div class="legacy-empty" role="status">{{ emptyText }}</div></template>
    </NDataTable>
    <div class="legacy-pagination">
      <span v-if="page?.available">{{ page.scanned }} 条已扫描 · {{ page.matched }} 条匹配</span>
      <span v-else></span>
      <nav class="legacy-navigation" aria-label="旧版记录翻页">
        <NTooltip><template #trigger><NButton quaternary circle aria-label="上一批旧版记录" :disabled="!canPrevious || archiving" @click="previous"><template #icon><ChevronLeft :size="16" /></template></NButton></template>上一批</NTooltip>
        <span class="legacy-page-number">{{ index + 1 }}</span>
        <NTooltip><template #trigger><NButton quaternary circle aria-label="下一批旧版记录" :disabled="!canNext || archiving" @click="next"><template #icon><ChevronRight :size="16" /></template></NButton></template>下一批</NTooltip>
      </nav>
    </div>
    <NDrawer :show="selected !== null" width="min(560px,100vw)" @update:show="value => { if (!value) closeDetail() }">
      <NDrawerContent :title="selected?.label" closable>
        <template #header><span class="legacy-drawer-title">{{ selected?.label }}</span></template>
        <div class="legacy-detail">
          <dl v-if="selected" class="legacy-metadata">
            <div><dt>时间</dt><dd>{{ time(record?.details.at ?? selected.at) }}</dd></div>
            <div><dt>类型</dt><dd>{{ record?.details.kind ?? selected.kind }}</dd></div>
          </dl>
          <p v-if="detailBusy" role="status" class="legacy-detail-status">正在读取记录</p>
          <p v-else-if="detailError" role="alert" class="legacy-error">{{ detailError }}</p>
          <template v-else-if="record">
            <div class="legacy-copy">
              <NButton size="small" aria-label="复制旧版执行详情" :disabled="copying || copyBlocked" @click="copyDetails">
                <template #icon><Copy :size="15" /></template>复制详情
              </NButton>
              <span v-if="copyState === 'copied'" class="legacy-detail-status" role="status">已复制详情</span>
              <span v-if="copyState === 'too-large'" class="legacy-copy-error" role="alert">详情超过剪贴板上限（256 KiB），未复制</span>
              <span v-if="copyState === 'failed'" class="legacy-copy-error" role="alert">未能复制旧版详情</span>
            </div>
            <section class="legacy-text-section">
              <header><h3>结果</h3><NTag v-if="resultText.truncated" size="small" :bordered="false">显示已截断</NTag></header>
              <pre data-testid="legacy-result">{{ resultText.text }}</pre>
            </section>
            <section class="legacy-text-section">
              <header><h3>日志</h3><NTag v-if="logText.truncated" size="small" :bordered="false">显示已截断</NTag></header>
              <pre data-testid="legacy-logs">{{ logText.text }}</pre>
            </section>
            <details v-if="hasExtras" class="legacy-extra">
              <summary>其它信息</summary>
              <NTag v-if="extraText.truncated" size="small" :bordered="false">显示已截断</NTag>
              <pre data-testid="legacy-extra">{{ extraText.text }}</pre>
            </details>
          </template>
        </div>
      </NDrawerContent>
    </NDrawer>
  </section>
</template>

<style scoped>
.legacy-history { min-width: 0; border-top: 1px solid #30343a; padding-top: 18px; letter-spacing: 0; }
.legacy-toolbar { display: grid; grid-template-columns: minmax(170px, 1fr) minmax(240px, 300px) auto 76px; gap: 12px; align-items: center; margin-bottom: 16px; }
.legacy-search, .legacy-dates { width: 100%; min-width: 0; }
.legacy-toolbar-actions { display: flex; justify-content: flex-end; gap: 8px; align-items: center; }
.legacy-archive-status { color: inherit; font-size: 12px; margin: 0 0 12px; }
.legacy-archive-modal { width: min(440px, 94vw); }
.legacy-archive-modal p { margin: 0 0 18px; line-height: 1.7; }
.legacy-archive-actions { display: flex; justify-content: flex-end; gap: 8px; flex-wrap: wrap; }
.legacy-history :deep(.legacy-cell) { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; overflow: hidden; overflow-wrap: anywhere; white-space: normal; }
.legacy-history :deep(.legacy-state) { display: flex; align-items: flex-start; gap: 8px; min-width: 0; }
.legacy-history :deep(.legacy-state > .legacy-cell) { flex: 1; min-width: 0; }
.legacy-empty { min-height: 220px; display: grid; place-items: center; padding: 24px; color: #8c99a5; }
.legacy-error { color: #e37979; font-size: 12px; line-height: 1.7; margin: 0 0 12px; overflow-wrap: anywhere; }
.legacy-pagination { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-top: 14px; color: #8c99a5; font-size: 12px; }
.legacy-navigation { display: flex; flex-direction: row; gap: 6px; align-items: center; flex-shrink: 0; }
.legacy-page-number { display: inline-block; width: 32px; text-align: center; font-variant-numeric: tabular-nums; }
.legacy-detail { min-width: 0; max-width: 100%; letter-spacing: 0; }
.legacy-drawer-title { display: block; max-width: calc(100vw - 84px); max-height: 88px; overflow: auto; overflow-wrap: anywhere; white-space: normal; font-size: 14px; line-height: 1.5; letter-spacing: 0; }
.legacy-metadata { margin: 0 0 20px; font-size: 12px; }
.legacy-metadata > div { display: grid; grid-template-columns: 48px minmax(0, 1fr); gap: 14px; padding: 9px 0; border-bottom: 1px solid #30343a; }
.legacy-metadata dt, .legacy-detail-status { color: #8c99a5; }
.legacy-metadata dd { margin: 0; text-align: right; overflow-wrap: anywhere; }
.legacy-copy { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; margin: 0 0 16px; font-size: 12px; }
.legacy-copy-error { color: #e37979; }
.legacy-text-section { margin: 0 0 22px; min-width: 0; }
.legacy-text-section header { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 10px; }
.legacy-text-section h3 { margin: 0; font-size: 13px; font-weight: 500; }
.legacy-detail pre { margin: 0; max-width: 100%; max-height: 360px; overflow: auto; white-space: pre-wrap; overflow-wrap: anywhere; word-break: break-word; font: 12px/1.8 "Microsoft YaHei UI", "Segoe UI", sans-serif; }
.legacy-extra summary { margin-bottom: 12px; cursor: pointer; font-size: 12px; }
@media (max-width: 820px) {
  .legacy-toolbar { grid-template-columns: minmax(0, 1fr) 76px; gap: 12px 8px; }
  .legacy-search { grid-column: 1; grid-row: 1; }
  .legacy-toolbar-actions { grid-column: 2; grid-row: 1; }
  .legacy-dates { grid-column: 1 / -1; grid-row: 2; }
  .legacy-toolbar > .n-checkbox { grid-column: 1 / -1; grid-row: 3; }
  .legacy-pagination { flex-wrap: wrap; }
  .legacy-navigation { margin-left: auto; }
}
</style>
