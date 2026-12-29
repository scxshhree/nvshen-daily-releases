<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import { NButton, NModal } from 'naive-ui'
import { RefreshCw, ShoppingCart, Square } from '@lucide/vue'
import { activityLane } from '../activity-details'
import { useForegroundRequest } from '../foreground-request'
import type { LoginSnapshot, TaskOutcome as Outcome } from '../types'
import TaskOutcome from './TaskOutcome.vue'

interface Row {
  id: number; itemId: number; name: string; amount: number
  currency: string; price: number; sold: boolean; buyable: boolean
}
interface Shelf { offerId: string; rows: Row[] }
interface Purchase { outcome: Outcome; historyId?: string | null }
const props = defineProps<{ session?: LoginSnapshot | null; revision: string | null; editorOwner?: string; disabled?: boolean }>()
const emit = defineEmits<{ busy: [value: boolean] }>()
const native = isTauri(), foreground = useForegroundRequest(), { stopId } = foreground
const shelf = shallowRef<Shelf | null>(null), selected = ref<number | null>(null)
const confirmation = shallowRef<{ id: number; row: Row } | null>(null)
const work = ref<'read' | 'buy' | null>(null), stopping = ref(false), error = ref(''), result = shallowRef<Purchase | null>(null)
let alive = true, epoch = 0, confirmationSerial = 0, runningId: string | null = null

const u32 = (value: unknown, min = 0): value is number => typeof value === 'number' && Number.isInteger(value) && value >= min && value <= 0xffffffff
const text = (value: unknown, limit: number): value is string => typeof value === 'string' && !!value.trim() && value.length <= limit
const scope = computed(() => {
  const session = props.session, role = session?.selected
  if (!session?.connected || !role || !Number.isSafeInteger(session.generation) || session.generation <= 0
    || !u32(role.rid, 1) || !text(role.serverId, 128) || !text(role.name, 256) || !props.revision) return null
  const input = { generation: session.generation, rid: role.rid, serverId: role.serverId, revision: props.revision }
  return { input, name: role.name, key: JSON.stringify([input, role.name, session.account, session.channel, props.editorOwner]) }
})
const busy = computed(() => !!work.value || !!confirmation.value)
watch(busy, value => emit('busy', value), { flush: 'sync' })
const canStart = computed(() => native && !props.disabled && !!scope.value && !work.value &&
  (props.session?.phase === 'idle' || !props.session?.phase))
const currentRow = computed(() => shelf.value?.rows.find(row => row.id === selected.value && row.buyable))

function validShelf(value: Shelf) {
  return value && text(value.offerId, 128) && Array.isArray(value.rows) &&
    value.rows.every(row => row && u32(row.id, 1) && u32(row.itemId, 1) && text(row.name, 256)
      && u32(row.amount, 1) && text(row.currency, 256) && u32(row.price)
      && typeof row.sold === 'boolean' && typeof row.buyable === 'boolean'
      && (!row.buyable || (!row.sold && row.id <= 255))) &&
    new Set(value.rows.map(row => row.id)).size === value.rows.length
}
function clearOffer() { shelf.value = null; selected.value = null; confirmation.value = null }
function invalidate() {
  if (runningId) void foreground.stop(runningId, true).catch(() => {})
  ++epoch
  clearOffer()
  result.value = null
  error.value = ''
}
watch([() => scope.value?.key, () => props.disabled], invalidate, { flush: 'sync' })
onBeforeUnmount(() => { invalidate(); alive = false; emit('busy', false) })
const quantity = (value: number) => value.toLocaleString('zh-CN')
const message = (cause: unknown, fallback: string) => typeof cause === 'string' && cause.trim() ? cause : fallback

function run<T>(command: 'labyrinth_merchant_snapshot' | 'labyrinth_merchant_buy', input: Record<string, unknown>, current: () => boolean, onDispatch?: () => void) {
  return activityLane.foreground(async () => {
    if (!current() || stopping.value) throw '原商店操作已停止'
    if (props.session?.phase && props.session.phase !== 'idle') throw '当前连接正在处理其他操作'
    onDispatch?.()
    const pending = foreground.run<T>(command, input, current)
    runningId = stopId.value
    try { return await pending }
    finally { runningId = null }
  })
}

async function read() {
  const target = scope.value
  if (!canStart.value || !target || confirmation.value) return
  const ticket = ++epoch
  const current = () => alive && epoch === ticket && scope.value?.key === target.key && !props.disabled && !stopping.value
  clearOffer()
  result.value = null; error.value = ''; work.value = 'read'
  try {
    const value = await run<Shelf>('labyrinth_merchant_snapshot', target.input, current)
    if (current()) {
      if (!validShelf(value)) throw '未取得完整的迷宫商店货架'
      shelf.value = value
    }
  } catch (cause) {
    if (current()) error.value = message(cause, '迷宫商店读取失败')
  } finally {
    if (alive) { work.value = null; stopping.value = false }
  }
}
function pick(row: Row) {
  if (canStart.value && !confirmation.value && shelf.value?.rows.includes(row) && row.buyable) selected.value = row.id
}
function openConfirmation() {
  if (canStart.value && currentRow.value && !confirmation.value)
    confirmation.value = { id: ++confirmationSerial, row: currentRow.value }
}
async function buy(event: MouseEvent) {
  const pending = confirmation.value, row = pending?.row
  const target = scope.value, offer = shelf.value
  if (!canStart.value || !target || !offer || !row || !pending || currentRow.value !== row ||
    (event.currentTarget as HTMLElement | null)?.dataset.merchantConfirmation !== String(pending.id)) return
  const ticket = ++epoch
  const current = () => alive && epoch === ticket && scope.value?.key === target.key && !props.disabled
  const input = { ...target.input, offerId: offer.offerId, rowId: row.id }
  let invoked = false
  work.value = 'buy'; error.value = ''; result.value = null
  clearOffer()
  try {
    const value = await run<Purchase>('labyrinth_merchant_buy', input, current, () => { invoked = true })
    if (current()) {
      if (!value?.outcome || typeof value.outcome.detail !== 'string' || !value.outcome.task) throw '购买结果未确认'
      result.value = value
      error.value = ''
    }
  } catch (cause) {
    if (current() && (invoked || !stopping.value)) error.value = message(cause, '购买结果未确认，请查看原执行记录。')
  } finally {
    if (alive) { work.value = null; stopping.value = false }
  }
}
async function stop() {
  if (!work.value || stopping.value) return
  const id = stopId.value, ticket = epoch
  const stopRequest = id ? foreground.stop(id) : Promise.resolve(true)
  const buying = work.value === 'buy'
  stopping.value = true; clearOffer()
  error.value = buying ? id ? '正在停止购买并核查原结果，不会重复发送。' : '已取消排队，未开始购买。' : '已停止迷宫商店查询。'
  try {
    if (!await stopRequest && alive && ticket === epoch && work.value)
      error.value = buying ? '停止未确认，正在等待原购买结果。' : '停止未确认，正在等待原查询结束。'
  } catch {
    if (alive && ticket === epoch && work.value) error.value = '停止未确认，正在等待原操作结束。'
  }
}
</script>

<template>
  <section class="labyrinth-merchant" aria-label="陨落迷宫神秘商店">
    <div class="section-title"><h2>神秘商店</h2></div>
    <div class="parameter-actions merchant-actions">
      <NButton v-if="work" :disabled="stopping" @click="stop"><template #icon><Square :size="15" /></template>{{ stopping ? '正在收尾' : '停止商店操作' }}</NButton>
      <NButton v-else :disabled="!canStart || !!confirmation" @click="read"><template #icon><RefreshCw :size="15" /></template>查看神秘商店</NButton>
      <NButton :disabled="!canStart || !currentRow || !!confirmation" @click="openConfirmation"><template #icon><ShoppingCart :size="15" /></template>购买选中商品</NButton>
    </div>
    <p v-if="work && !stopping" role="status">{{ work === 'read' ? '正在读取迷宫货架' : '正在核查购买与到账' }}</p>
    <p v-if="error" class="login-error" role="alert">{{ error }}</p>
    <p v-if="shelf && !shelf.rows.length" role="status">暂无已遇到的商品</p>
    <ul v-else-if="shelf" class="merchant-shelf">
      <li v-for="row in shelf.rows" :key="row.id">
        <NButton text :aria-pressed="selected === row.id" :aria-label="`选择 ${row.name}（货架 ${row.id}）`"
          :disabled="!canStart || !!confirmation || !row.buyable" @click="pick(row)">{{ row.name }} × {{ quantity(row.amount) }}</NButton>
        <span>{{ row.currency }} {{ quantity(row.price) }}<template v-if="row.sold"> · 已售完</template><template v-else-if="!row.buyable"> · 不可购买</template></span>
      </li>
    </ul>
    <TaskOutcome v-if="result" :outcome="result.outcome" />
    <p v-if="result?.historyId" class="merchant-receipt">执行编号：<code>{{ result.historyId }}</code></p>
    <NModal v-if="confirmation && scope" :key="confirmation.id" :show="true" preset="card" title="确认购买迷宫商品"
      :mask-closable="false" class="merchant-confirm" @update:show="show => { if (!show) confirmation = null }">
      <p>{{ scope.name }} · {{ scope.input.serverId }} · RID {{ scope.input.rid }}</p>
      <p>获得 {{ confirmation.row.name }} × {{ quantity(confirmation.row.amount) }}（货架 {{ confirmation.row.id }}）</p>
      <p>消耗 {{ confirmation.row.currency }} {{ quantity(confirmation.row.price) }}</p>
      <template #footer>
        <div class="merchant-actions">
          <NButton @click="confirmation = null">取消购买</NButton>
          <NButton type="primary" :disabled="!canStart" :data-merchant-confirmation="confirmation.id" @click="buy"><template #icon><ShoppingCart :size="15" /></template>确认购买</NButton>
        </div>
      </template>
    </NModal>
  </section>
</template>

<style scoped>
.labyrinth-merchant { margin: 16px 0; }
.merchant-actions { display: flex; flex-wrap: wrap; gap: 8px; }
.merchant-shelf { list-style: none; margin: 12px 0; padding: 0; }
.merchant-shelf li { display: flex; align-items: baseline; gap: 4px 14px; flex-wrap: wrap; margin: 6px 0; }
.merchant-shelf button { white-space: normal; max-width: 100%; overflow-wrap: anywhere; }
.merchant-shelf button[aria-pressed='true'] { color: var(--n-color-target, #63b6f2); text-decoration: underline; }
.merchant-receipt code { overflow-wrap: anywhere; user-select: all; }
.merchant-confirm { width: min(440px, calc(100vw - 24px)); overflow-wrap: anywhere; }
</style>
