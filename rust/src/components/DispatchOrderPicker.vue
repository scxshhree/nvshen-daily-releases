<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NInput, NModal, NSelect } from 'naive-ui'
import { ListChecks, RefreshCw, CircleStop } from '@lucide/vue'

type Draft = Record<string, unknown>
interface Item { id: number; amount: number; name: string }
interface Order { id: number; name: string; quality: number; qualityName: string; durationSeconds: number; rewards: Item[]; costs: Item[] }
const props = defineProps<{ draft: Draft; disabled: boolean; revision: string | null }>()
const emit = defineEmits<{ patch: [changes: Draft] }>()
const native = isTauri()
const opened = ref(false), loading = ref(false), failed = ref(false), notice = ref('')
const rows = ref<Order[]>([]), search = ref(''), mode = ref('default'), floor = ref<number | null>(null)
const white = ref(new Set<number>()), black = ref(new Set<number>())
const modes = [
  { value: 'default', label: '默认奖励规则' }, { value: 'all', label: '不限订单 ID（仍按奖励规则）' },
  { value: 'white', label: '只接勾选的（白名单）' }, { value: 'black', label: '勾选的不接（黑名单）' },
]
let request = 0, initialFloor: number | null = null
const initialMode = ref('default')
const modeOptions = computed(() => {
  const choices = modes.map(x => x.value === 'all' && hasLegacy.value ? { ...x, label: '全部（沿用旧版订单 ID）' } : x)
  return choices.some(x => x.value === initialMode.value) ? choices :
    [...choices, { value: initialMode.value, label: initialMode.value === 'auto' ? '原自动规则' : '保留原筛选模式' }]
})
const qualities = ['普通', '精良', '稀有', '史诗', '传说', '不朽'].map((label, value) =>
  ({ value, label: value === 0 ? '不限品质' : `${label}及以上` }))
const visible = computed(() => {
  const term = search.value.trim().toLowerCase()
  return rows.value.filter(row => !term || [String(row.id), row.name, row.qualityName].some(text => text.toLowerCase().includes(term)))
})
const uint = (v: unknown, min: number, max = 0xffffffff): v is number =>
  typeof v === 'number' && Number.isInteger(v) && v >= min && v <= max
function catalog(input: unknown): Order[] {
  const item = (v: Item) => v && uint(v.id, 1) && uint(v.amount, 0) && typeof v.name === 'string' && !!v.name
  if (!Array.isArray(input) || !input.length || input.length > 10000
      || !input.every(v => v && uint(v.id, 1) && typeof v.name === 'string' && v.name && uint(v.quality, 0, 5)
        && typeof v.qualityName === 'string' && v.qualityName && uint(v.durationSeconds, 0)
        && [v.rewards, v.costs].every(a => Array.isArray(a) && a.every(item)))
      || new Set(input.map(v => v.id)).size !== input.length) throw Error()
  return input
}
function tokens(raw: unknown): string[] | null {
  if (raw == null) return []
  if (typeof raw === 'string') return raw.split(/[,， ]+/u).map(x => x.trim()).filter(Boolean)
  if (Array.isArray(raw) && raw.every(x => uint(x, 1) || (typeof x === 'string' && x.trim() && !/[,，\s]/u.test(x)))) return raw.map(String)
  return null
}
function asId(token: string) {
  const value = Number(token)
  return /^\+?\d+$/.test(token) && uint(value, 1) ? value : 0
}
function selection(list: string[] | null) { return new Set((list || []).map(asId).filter(Boolean)) }
const hasLegacy = computed(() => (tokens(props.draft.task_ids)?.length ?? 1) > 0)
function changed(a: Set<number>, b: Set<number>) { return a.size !== b.size || [...a].some(id => !b.has(id)) }
function csv(original: string[], kept: Set<number>) {
  const parts = original.filter(t => !asId(t) || kept.has(asId(t))), old = selection(original)
  return parts.concat([...kept].filter(id => !old.has(id)).map(String)).join(',')
}
const whiteTokens = shallowRef<string[] | null>([]), blackTokens = shallowRef<string[] | null>([])
const confirmed = ref(false)
type ListKey = 'want_ids' | 'block_ids'
const clearFields = computed<ListKey[]>(() => {
  if (mode.value === initialMode.value) return []
  if (mode.value === 'white') return ['block_ids']
  if (mode.value === 'black') return ['want_ids']
  return mode.value === 'all' ? ['want_ids', 'block_ids'] : []
})
const hasRaw = (raw: unknown) => raw != null && raw !== '' && (!Array.isArray(raw) || raw.length > 0)
const clearPlan = computed(() => clearFields.value.flatMap(key => {
  const raw = props.draft[key], original = tokens(raw)
  const source = key === 'want_ids' ? whiteTokens.value : blackTokens.value
  const selected = key === 'want_ids' ? white.value : black.value
  const edited = !!source && changed(selected, selection(source))
  if (!hasRaw(raw) && !edited) return []
  return [{ key, label: key === 'want_ids' ? '白名单' : '黑名单', saved: hasRaw(raw),
    original: original?.join('、') || '无订单 ID', readable: original !== null,
    pending: edited && source ? csv(source, selected).split(',').filter(Boolean).join('、') || '已清空' : null }]
}))
const overlap = computed(() => mode.value === 'white' && !clearFields.value.includes('block_ids')
  ? [...white.value].filter(id => black.value.has(id)) : [])
watch(mode, () => { confirmed.value = false }, { flush: 'sync' })
const active = computed(() => mode.value === 'white' ? white.value : mode.value === 'black' ? black.value : null)
const editable = computed(() => active.value !== null && (mode.value === 'white' ? whiteTokens.value : blackTokens.value) !== null)
const unlisted = computed(() => {
  const source = mode.value === 'white' ? whiteTokens.value : blackTokens.value
  const known = new Set(rows.value.map(x => x.id))
  return active.value ? source?.filter(t => !known.has(asId(t))).length || 0 : 0
})
function close() { request++; opened.value = false; loading.value = false; failed.value = false; confirmed.value = false; rows.value = [] }
function obsolete() {
  if (opened.value) { close(); notice.value = '参数已变更，请重新选择订单。' }
}
watch([() => props.disabled, () => props.revision, () => props.draft], obsolete, { deep: true, flush: 'sync' })
onBeforeUnmount(close)
async function open() {
  if (!native || props.disabled || opened.value) return
  const n = ++request
  notice.value = ''; failed.value = false; loading.value = true; opened.value = true; search.value = ''
  mode.value = initialMode.value = typeof props.draft.pick_mode === 'string' ? props.draft.pick_mode : 'default'
  floor.value = initialFloor = uint(props.draft.quality_min, 0, 5) ? props.draft.quality_min : null
  const want = props.draft.want_ids
  whiteTokens.value = tokens(want == null || want === '' || Array.isArray(want) && !want.length ? props.draft.task_ids : want)
  blackTokens.value = tokens(props.draft.block_ids)
  white.value = selection(whiteTokens.value); black.value = selection(blackTokens.value)
  try {
    const data = await invoke<unknown>('dispatch_order_catalog')
    if (n === request) rows.value = catalog(data)
  } catch { if (n === request) failed.value = true }
  finally { if (n === request) loading.value = false }
}
type Bulk = 'all' | 'none' | 'invert' | 'highest'
const actions: { cmd: Bulk; label: string }[] = [
  { cmd: 'all', label: '全选' }, { cmd: 'none', label: '全不选' },
  { cmd: 'invert', label: '反选' }, { cmd: 'highest', label: '只选最高品质' },
]
const ready = computed(() => opened.value && !loading.value && !failed.value && !props.disabled && rows.value.length > 0)
const fallbackConflict = computed(() => !clearFields.value.includes('want_ids') && hasLegacy.value && whiteTokens.value !== null && changed(white.value, selection(whiteTokens.value)) && !csv(whiteTokens.value, white.value))
const emptyWhite = computed(() => mode.value === 'white' && whiteTokens.value !== null && !csv(whiteTokens.value, white.value) && !hasLegacy.value)
const canApply = computed(() => ready.value && !fallbackConflict.value && !emptyWhite.value && clearPlan.value.every(x => x.readable)
  && (!clearPlan.value.length || confirmed.value))
function toggle(id: number, selected: boolean) {
  if (ready.value && editable.value && active.value) {
    if (selected) active.value.add(id)
    else active.value.delete(id)
  }
}
function bulk(action: Bulk) {
  const top = visible.value.reduce((max, item) => Math.max(max, item.quality), -1)
  for (const row of visible.value)
    toggle(row.id, action === 'all' || action === 'invert' && !active.value?.has(row.id) || action === 'highest' && row.quality === top)
}
function publish(patch: Draft) {
  const onlyChanges = Object.fromEntries(Object.entries(patch).filter(([key, value]) => props.draft[key] !== value))
  if (Object.keys(onlyChanges).length) emit('patch', onlyChanges)
}
function apply() {
  if (!canApply.value) return
  const patch: Draft = {}
  if (mode.value !== initialMode.value) patch.pick_mode = mode.value
  if (floor.value !== initialFloor) patch.quality_min = floor.value
  if (!clearFields.value.includes('want_ids') && whiteTokens.value && changed(white.value, selection(whiteTokens.value))) patch.want_ids = csv(whiteTokens.value, white.value)
  if (!clearFields.value.includes('block_ids') && blackTokens.value && changed(black.value, selection(blackTokens.value))) patch.block_ids = csv(blackTokens.value, black.value)
  for (const entry of clearPlan.value) if (entry.saved) patch[entry.key] = ''
  close(); publish(patch)
}
function refresh(on: boolean) {
  if (!native || props.disabled || opened.value) return
  notice.value = ''
  const patch: Draft = { auto_refresh: on, refresh_first: false }
  if (on) {
    const max = props.draft.refresh_max
    if (max != null && !uint(max, 0, 1000)) { notice.value = '请先检查最多刷新次数。'; return }
    patch.stop_on_coin = true
    if (max == null || max < 8) patch.refresh_max = 8
  }
  publish(patch)
}
const items = (list: Item[]) => list.map(x => `${x.name} × ${x.amount}`).join('、') || '无'
const duration = (s: number) => s % 3600 === 0 ? `${s / 3600} 小时` : s % 60 === 0 ? `${s / 60} 分钟` : `${s} 秒`
</script>
<template>
  <div v-if="native" class="dispatch-tools" aria-label="派遣订单">
    <div class="dispatch-actions">
      <NButton :disabled="disabled || opened" @click="open"><template #icon><ListChecks :size="15"/></template>选择派遣订单</NButton>
      <NButton :disabled="disabled || opened" @click="refresh(true)"><template #icon><RefreshCw :size="15"/></template>开启免费刷新</NButton>
      <NButton :disabled="disabled || opened" @click="refresh(false)"><template #icon><CircleStop :size="15"/></template>停止自动刷新</NButton>
    </div>
    <p v-if="notice" role="status">{{ notice }}</p>
    <NModal :show="opened" preset="card" title="选择派遣订单" aria-label="选择派遣订单" :mask-closable="false"
      :style="{ width: 'min(52rem, calc(100% - 1rem))' }" :content-style="{ overflow: 'auto', maxHeight: '70dvh' }" @update:show="v => { if (!v) close() }">
      <p v-if="loading" role="status">正在读取订单目录...</p>
      <p v-else-if="failed" role="alert">订单目录读取失败，请关闭后重试。</p>
      <template v-else-if="ready">
        <div class="dispatch-filters">
          <label>筛选模式<NSelect v-model:value="mode" aria-label="订单筛选模式" :options="modeOptions"/></label>
          <label>最低品质<NSelect v-model:value="floor" aria-label="订单最低品质" placeholder="沿用原设置" :options="qualities"/></label>
        </div>
        <NInput v-model:value="search" clearable aria-label="搜索订单" placeholder="搜索订单名称、品质或 ID"/>
        <div class="dispatch-actions">
          <NButton v-for="a in actions" :key="a.cmd" size="small" :disabled="!editable || !visible.length" @click="bulk(a.cmd)">{{ a.label }}</NButton>
        </div>
        <p role="status">当前 {{ visible.length }} 项<span v-if="active">；名单已选 {{ active.size }} 项</span><span v-if="unlisted">；保留目录外条目 {{ unlisted }} 项</span></p>
        <p v-if="fallbackConflict" role="alert">清空后会重新使用旧版订单 ID；请保留要接的订单。</p>
        <p v-else-if="emptyWhite" role="status">白名单为空，至少选一个要接的订单。</p>
        <p v-else-if="hasLegacy && (mode === 'all' || mode === 'black')">此配置仍按旧版订单 ID 限定可接订单。</p>
        <p v-if="overlap.length" role="status">这些白名单订单也在黑名单中，不会被派遣：{{ overlap.join('、') }}</p>
        <p v-else-if="mode !== 'black' && !clearFields.includes('block_ids') && black.size">已有黑名单中的订单仍会被排除。</p>
        <p v-if="active && !editable" role="alert">此名单包含无法编辑的旧格式，已保留原值。</p>
        <div v-if="clearPlan.length" class="dispatch-clear">
          <div v-for="entry in clearPlan" :key="entry.key">
            <p v-if="!entry.readable" role="alert">{{ entry.label }}包含无法列出的旧格式，不能在此清空。</p>
            <template v-else>
              <p v-if="entry.saved">切换后将清空{{ entry.label }}：{{ entry.original }}</p>
              <p v-if="entry.pending">将放弃本次对{{ entry.label }}的勾选：{{ entry.pending }}</p>
            </template>
          </div>
          <label v-if="clearPlan.every(x => x.readable)"><input v-model="confirmed" type="checkbox" aria-label="确认清空未使用的名单"> 确认清空上述名单</label>
        </div>
        <div class="dispatch-table"><table aria-label="派遣订单目录">
          <thead><tr><th scope="col">选择</th><th scope="col">订单</th><th scope="col">品质</th><th scope="col">时长</th><th scope="col">奖励</th><th scope="col">消耗</th></tr></thead>
          <tbody><tr v-for="row in visible" :key="row.id">
            <td><input :key="mode" type="checkbox" :aria-label="`${row.name} ${row.id}`" :checked="active?.has(row.id) || false" :disabled="!editable" @change="toggle(row.id, ($event.target as HTMLInputElement).checked)"></td>
            <td>{{ row.name }}<br><small>{{ row.id }}</small></td><td>{{ row.qualityName }}</td><td>{{ duration(row.durationSeconds) }}</td><td>{{ items(row.rewards) }}</td><td>{{ items(row.costs) }}</td>
          </tr></tbody>
        </table></div>
        <p v-if="!visible.length">没有匹配的订单</p>
      </template>
      <template #footer><div class="dispatch-actions dispatch-footer">
        <NButton @click="close">取消</NButton><NButton type="primary" :disabled="!canApply" @click="apply">应用到草稿</NButton>
      </div></template>
    </NModal>
  </div>
</template>
<style scoped>
.dispatch-tools,.dispatch-filters{margin-block:12px}
.dispatch-actions,.dispatch-filters{display:flex;flex-wrap:wrap;align-items:center;gap:8px}
.dispatch-filters label{flex:1 1 180px;min-width:0}
.dispatch-actions{margin-block:8px}
.dispatch-footer{justify-content:flex-end;margin:0}
.dispatch-table{max-height:38dvh;overflow:auto}
.dispatch-table table{width:100%;border-collapse:collapse}
.dispatch-table th,.dispatch-table td{text-align:start;padding:5px 8px;border-bottom:1px solid var(--ui-divider);white-space:nowrap}
.dispatch-clear{margin-block:8px;overflow-wrap:anywhere}
</style>
