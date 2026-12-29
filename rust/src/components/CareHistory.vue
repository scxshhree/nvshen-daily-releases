<script setup lang="ts">
import { h, onBeforeUnmount, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { NButton, NCheckbox, NDataTable, NDatePicker, NInput, NPagination, NTag, NTooltip, type DataTableColumns } from 'naive-ui'
import { RefreshCw, Search } from '@lucide/vue'

interface Row {
  reservationId: string
  kind: string
  at: number
  account: string
  role: { rid: number; name: string; serverId: string }
  state: 'confirmed' | 'pending' | 'notStarted' | 'incomplete'
  reason: string
}
const props = defineProps<{ initialSearch: string }>()
const rows = ref<Row[]>([])
const total = ref(0)
const page = ref(1)
const pageSize = 20
const maxOffset = 10_000
const search = ref(props.initialSearch)
const applied = ref(props.initialSearch)
const dates = ref<[string, string] | null>(null)
const issues = ref(false)
const busy = ref(false)
const error = ref('')
let request = 0
const kinds: Record<string, string> = { daily: '日常', maintenance: '挂机与派遣', gem: '宝石秘境', goldtouch: '免费点金', interstellar: '星际开拓', labyrinth: '陨落迷宫' }
const states: Record<Row['state'], string> = { confirmed: '已确认', pending: '原预约未结清', notStarted: '未开始', incomplete: '未完整确认' }
const clock = new Intl.DateTimeFormat('zh-CN', { dateStyle: 'short', timeStyle: 'short', timeZone: 'Asia/Shanghai', hour12: false })
const rowKey = (row: Row) => `${row.reservationId}:${row.role.serverId}:${row.role.rid}`

async function load(target = 1) {
  const current = ++request
  const [dateFrom, dateTo] = dates.value ?? []
  page.value = target
  busy.value = true
  error.value = ''
  rows.value = []
  try {
    const result = await invoke<{rows: Row[]; total: number}>('care_history', {query: {
      offset: (target - 1) * pageSize, limit: pageSize, search: applied.value, issuesOnly: issues.value,
      dateFrom: dateFrom ?? null, dateTo: dateTo ?? null,
    }})
    if (request !== current) return
    const last = Math.max(1, Math.ceil(result.total / pageSize))
    if (target > last) {
      await load(last)
      return
    }
    rows.value = result.rows
    total.value = result.total
  } catch (cause) {
    if (request === current) {
      total.value = 0
      error.value = typeof cause === 'string' ? cause : '托管历史读取失败'
    }
  } finally {
    if (request === current) busy.value = false
  }
}
function applySearch() { applied.value = search.value.trim(); void load() }
function applyDates(value: string | [string, string] | null) {
  dates.value = Array.isArray(value) ? value : null
  void load()
}
const columns: DataTableColumns<Row> = [
  { title: '服务器时间', key: 'at', width: 146, render: row => clock.format(row.at * 1000) },
  { title: '角色', key: 'role', width: 158, render: row => h('div', {class: 'account-identity'}, [
    h('span', row.role.name), h('small', `${row.account} · ${row.role.serverId} · ${row.role.rid}`),
  ]) },
  { title: '项目', key: 'kind', width: 100, render: row => kinds[row.kind] ?? row.kind },
  { title: '状态', key: 'state', width: 125, render: row => h(NTag, {type: row.state === 'confirmed' ? 'success' : 'warning', size: 'small'}, {default: () => states[row.state]}) },
  { title: '详情', key: 'detail', minWidth: 200, render: row => h('details', [
    h('summary', row.reason || (row.state === 'pending' ? '待核实' : '原记录')),
    h('small', {style: {overflowWrap: 'anywhere', userSelect: 'all'}}, `预约编号：${row.reservationId}`),
  ]) },
]
onMounted(() => { void load() })
onBeforeUnmount(() => { request++ })
</script>

<template>
  <section aria-label="托管执行历史">
    <form class="activity-toolbar" @submit.prevent="applySearch">
      <NInput v-model:value="search" clearable maxlength="160" placeholder="账号、角色或预约编号" aria-label="搜索托管历史" class="task-search" />
      <NButton attr-type="submit" aria-label="搜索托管历史"><template #icon><Search :size="16" /></template></NButton>
      <NDatePicker type="daterange" clearable value-format="yyyy-MM-dd" format="yyyy-MM-dd" :formatted-value="dates"
        class="care-history-dates" start-placeholder="开始日期" end-placeholder="结束日期" aria-label="托管历史日期范围" @update:formatted-value="applyDates" />
      <NCheckbox :checked="issues" @update:checked="value=>{issues=value;load()}">仅异常</NCheckbox>
      <NTooltip><template #trigger><NButton quaternary circle aria-label="刷新托管历史" :loading="busy" @click="load(page)"><template #icon><RefreshCw :size="16" /></template></NButton></template>刷新</NTooltip>
    </form>
    <p v-if="error" role="alert">{{ error }}</p>
    <NDataTable :columns="columns" :data="rows" :row-key="rowKey" :loading="busy" :bordered="false" :scroll-x="730">
      <template #empty><div class="empty-block"><strong>{{ busy ? '正在读取历史' : '暂无匹配记录' }}</strong></div></template>
    </NDataTable>
    <div class="history-pagination">
      <span>{{ total }} 条<span v-if="total > maxOffset + pageSize">，更多历史可按日期筛选</span></span>
      <NPagination :page="page" :page-size="pageSize" :item-count="Math.min(total,maxOffset+pageSize)" :disabled="busy" :page-slot="5" @update:page="load" />
    </div>
  </section>
</template>

<style scoped>
.care-history-dates { width: 256px; max-width: 100%; }
</style>
