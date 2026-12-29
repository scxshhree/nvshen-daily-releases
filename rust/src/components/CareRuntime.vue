<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NSelect } from 'naive-ui'
import { SearchCheck, Square } from '@lucide/vue'
import { batchBusy, batchError, batchLabels, batchState, disconnectBatch, refreshBatch, startCareReadRecovery, stopBatch } from '../batch'
import { careLegacyKinds, careRuntime, type CareLegacyKind, type CareReadRecoveryOptions, type CareReadRecoveryRole, type CareRole } from '../care-runtime'
import { careSections, readCare } from '../care-fields'
import { dailyStepLabels } from '../daily-progress'
import type { AccountBatchStatus } from '../types'
import CareDispatchSummary from './CareDispatchSummary.vue'
import catalog from '../../data/tasks.json'

const props = defineProps<{ editing?: boolean; migrationBlocked?: boolean }>()
const emit = defineEmits<{ record: [name: string, state: 'success' | 'warning' | 'error', detail: string]; history: [reservation: string] }>()
const { view, loaded, busy, loading, loadError, actionError, canStart } = careRuntime
const recoveryError = ref(''), recoveryLoadError = ref('')
const queryBusy = ref(false)
const recoveryOptions = ref<CareReadRecoveryOptions | null>(null)
const optionsRequest = ref(0)
const recovery = computed(() => batchState.value.mode === 'readRecovery' ? batchState.value : null)
const isLegacyKind = (key: string): key is CareLegacyKind => Object.hasOwn(careLegacyKinds, key)
type StatusKind = Exclude<CareLegacyKind, 'daily'>
const isStatusKind = (key: string): key is StatusKind => key !== 'daily' && isLegacyKind(key)
const statusOptions = Object.keys(careLegacyKinds).filter(isStatusKind).map(value => ({ value, label: careLegacyKinds[value] }))
const statusSelections = ref(new Map<string, StatusKind>())
const statusKind = computed(() => {
  const key = recovery.value?.keys[0]
  const kind = key?.startsWith('status:') ? key.slice('status:'.length) : ''
  return isStatusKind(kind) ? kind : null
})
const legacyKind = computed(() => {
  const key = recovery.value?.keys[0]
  return key && isLegacyKind(key) ? key : null
})
const dispatchMaintenance = computed(() => {
  const { mode, runId, rows } = batchState.value
  return loaded.value && mode === 'maintenance' && runId && runId === view.value?.owner?.lastRunId ? { runId, rows } : null
})
const roleDetails = computed(() => {
  const rows = new Map(dispatchMaintenance.value?.rows.map(row => [row.id, row]))
  return (view.value?.roles || []).map(role => {
    const { account } = role
    const row = rows.get(account.id)
    const binding = account.primaryRole
    const progress = row && binding && row.account === account.account && row.channel === account.channel
      && row.role.rid === binding.rid && row.role.serverId === binding.serverId && row.role.name === binding.name ? row : null
    return { role, progress }
  })
})
const recoveryNeedsCleanup = computed(() => !recovery.value?.active
  && (!!recovery.value?.holdsSessions || !!recovery.value?.caretakerError))
const dailyUnmigratedKeys = computed(() => view.value?.dailyDeferredKeys.filter(key => key !== 'goldtouch') || [])
const statusRevisions = computed(() => {
  const snapshot = view.value
  if (!isTauri() || !loaded.value || !snapshot?.storeReadable || !snapshot.accountRevision || !snapshot.settingsRevision) return null
  return { accountRevision: snapshot.accountRevision, settingsRevision: snapshot.settingsRevision }
})
const storedRevisions = computed(() => {
  const snapshot = view.value
  if (!statusRevisions.value || snapshot?.pendingId || !snapshot?.runtimeRevision) return null
  return { ...statusRevisions.value, runtimeRevision: snapshot.runtimeRevision }
})
const recoveryRevisions = computed(() => view.value?.runtimeEnabled ? storedRevisions.value : null)
const legacyRevisions = computed(() => view.value?.legacyReconciliationAvailable ? storedRevisions.value : null)
const recoveryScope = computed(() => JSON.stringify([recoveryRevisions.value, legacyRevisions.value]))
watch([recoveryScope, optionsRequest], async ([scope], _, onCleanup) => {
  recoveryOptions.value = null
  recoveryLoadError.value = ''
  if (!recoveryRevisions.value && !legacyRevisions.value) return
  let cancelled = false
  onCleanup(() => { cancelled = true })
  try {
    const result = await invoke<CareReadRecoveryOptions>('care_read_recovery_options')
    if (!cancelled && scope === recoveryScope.value) {
      if (!Array.isArray(result?.options)
        || (result.legacyOptions !== undefined && !Array.isArray(result.legacyOptions))) throw new Error('invalid recovery options')
      recoveryOptions.value = result
    }
  } catch (cause) {
    if (!cancelled && scope === recoveryScope.value) recoveryLoadError.value = typeof cause === 'string' ? cause : '末态核查事项读取失败'
  }
}, { immediate: true })
const currentRecoveryOptions = computed(() => {
  const options = recoveryOptions.value
  const revisions = view.value
  if (!options || !revisions || options.accountRevision !== revisions.accountRevision
    || options.settingsRevision !== revisions.settingsRevision || options.runtimeRevision !== revisions.runtimeRevision) return null
  return options
})
function currentRecoveryRole(candidate: CareReadRecoveryRole) {
  return view.value?.roles.some(({ account }) =>
    account.id === candidate.accountId && account.account === candidate.account && account.channel === candidate.channel
    && account.enabled && account.hasPassword && account.primaryRole
    && account.primaryRole.rid === candidate.role?.rid && account.primaryRole.serverId === candidate.role.serverId
    && account.primaryRole.name === candidate.role.name,
  )
}
const recoveryRows = computed(() => (recovery.value?.rows || []).filter(row => !statusKind.value
  || currentRecoveryRole({ accountId: row.id, account: row.account, channel: row.channel, role: row.role })))
const readChecks = computed(() => {
  if (!recoveryRevisions.value) return new Map<string, string>()
  const options = currentRecoveryOptions.value?.options || []
  return new Map(options.filter(candidate => typeof candidate?.originalBatch === 'string'
    && !!candidate.originalBatch && currentRecoveryRole(candidate)).map(candidate => [candidate.accountId, candidate.originalBatch]))
})
const legacyChecks = computed(() => {
  if (!legacyRevisions.value) return new Map<string, CareLegacyKind[]>()
  const options = currentRecoveryOptions.value?.legacyOptions || []
  return new Map(options.filter(candidate => Array.isArray(candidate?.kinds) && currentRecoveryRole(candidate))
    .map(candidate => [candidate.accountId, (Object.keys(careLegacyKinds) as CareLegacyKind[]).filter(kind => candidate.kinds.includes(kind))]))
})
const canStartNew = computed(() => !props.migrationBlocked && !props.editing && canStart.value
  && !queryBusy.value && !batchBusy.value && !recovery.value?.active && !recoveryNeedsCleanup.value)
const canInspect = computed(() => isTauri() && !props.migrationBlocked && !props.editing && loaded.value
  && !busy.value && !loading.value && !queryBusy.value && !batchBusy.value && !batchState.value.active && !batchState.value.holdsSessions
  && !recoveryNeedsCleanup.value && !view.value?.owner?.stopping)
const canRecover = computed(() => canInspect.value && !!recoveryRevisions.value)
const canReconcileLegacy = computed(() => canInspect.value && !!legacyRevisions.value)
const canQueryStatus = computed(() => canInspect.value && !!statusRevisions.value)
const queryable = (account: CareRole['account']) => account.enabled && account.hasPassword && !!account.primaryRole
let detach: (() => void) | undefined
onMounted(() => { detach = careRuntime.attach() })
onBeforeUnmount(() => { detach?.() })
const phases: Record<string, string> = { suspended:'系统电源暂停', starting: '正在保存启动', waiting: '等待到期任务', waitingForOwner: '等待原连接或批次收尾', observingTime: '正在读取原生服务器时间', running: '正在执行原批次', cleanupRequired: '原连接或结算需要收尾', stopRequired: '停止未完成，可按原ID重试' }
const maintenanceTasks = [
  { key: 'gem', label: '宝石秘境', switches: ['gem.enabled'] },
  { key: 'goldtouch', label: '点金', switches: ['goldtouch.enabled'] },
  { key: 'interstellar', label: '星际开拓', switches: ['exploration.enabled', 'exploration.interstellar'] },
  { key: 'labyrinth', label: '陨落迷宫', switches: ['exploration.enabled', 'exploration.labyrinth'] },
] as const
function taskName(key: string) { return catalog.find(row => row.key === key)?.name || key }
function taskNames(keys: unknown) {
  return Array.isArray(keys) ? keys.map(key => taskName(String(key))).join('、') || '无' : '尚无记录'
}
function shown(value: unknown): string {
  if (typeof value === 'boolean') return value ? '开启' : '关闭'
  if (Array.isArray(value)) return value.map(shown).join('、') || '空列表'
  if (value === null || value === undefined) return '尚无记录'
  if (typeof value === 'object') return Object.entries(value).map(([key, item]) => `${catalog.find(row => row.key === key)?.name || key}：${shown(item)}`).join('；')
  return String(value)
}
function time(value: unknown, fallback = '等待服务器时间与下一轮计划') {
  const date = typeof value === 'number' && value > 0 ? new Date(value * 1000) : undefined
  return date && Number.isFinite(date.getTime()) ? date.toLocaleString('zh-CN', { timeZone: 'Asia/Shanghai' }) : fallback
}
function state(value: unknown) { return ({ reserved: '原预约尚未结束', blocked: '待核实，保留原记录', done: '本轮记录已结束' } as Record<string, string>)[String(value)] || '尚无本轮记录' }
function count(value: unknown) {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : null
}
function observation(value: unknown) {
  return value && typeof value === 'object' ? value as Record<string, unknown> : undefined
}
function gemDetails(runtime: CareRole['runtime']) {
  const snapshot = observation(runtime?.gem_snapshot)
  const page = count(snapshot?.occupy_page_id)
  const hole = count(snapshot?.occupy_hole_id)
  const empty = page === 0 && hole === 0
  const occupied = page !== null && page >= 1 && page <= 5 && hole !== null && hole >= 1 && hole <= 16
  const normal = count(snapshot?.rob_cnt), free = count(snapshot?.rob_free_cnt)
  const total = normal !== null && free !== null ? count(normal + free) : null
  return [
    { label: '最近占领等级', value: occupied ? hole === 1 ? '高级' : hole <= 4 ? '中级' : '低级' : empty ? '未占领' : '尚无记录' },
    { label: '占领到期', value: occupied ? time(snapshot?.end_time, '尚无记录') : empty ? '无' : '尚无记录' },
    { label: '剩余次数', value: total ?? '尚无记录' },
    { label: '上次成功', value: time(runtime?.gem_success_at, '尚无记录') },
    { label: '末次状态查询', value: time(runtime?.gem_observed_at, '尚无记录') },
  ]
}
function dispatchDetails({ runtime, effectiveProfile }: Pick<CareRole, 'runtime' | 'effectiveProfile'>, progress?: AccountBatchStatus) {
  const status = runtime?.maintenance_state
  const held = status === 'reserved' || status === 'blocked'
  const live = status !== 'blocked' && batchState.value.active
    && (progress === 'queued' || progress === 'connecting' || progress === 'connected' || progress === 'running')
  const { owner, runtimeEnabled } = view.value || {}
  const next = live ? '等待本轮收尾'
    : held ? '已暂停自动执行'
    : !effectiveProfile ? '有效方案未读取'
    : readCare(effectiveProfile, 'dispatch.enabled') !== true && readCare(effectiveProfile, 'dispatch.idle_enabled') !== true ? '方案未启用'
    : !runtimeEnabled || !owner || owner.stopping || ['suspended', 'stopRequired', 'cleanupRequired'].includes(owner.phase)
      ? '托管当前未调度' : time(runtime?.next_at)
  const snapshot = observation(runtime?.maintenance_snapshot)
  const energy = count(snapshot?.energy) ?? count(runtime?.energy)
  const capacity = count(snapshot?.capacity)
  const spent = count(runtime?.spent)
  const spendDay = runtime?.spend_day
  const reason = runtime?.maintenance_reason
  const dailyReason = runtime?.daily_reason
  const detail = typeof reason === 'string' && reason.trim() ? reason
    : held && typeof dailyReason === 'string' && dailyReason.trim() ? `关联日常：${dailyReason}` : ''
  return [
    { label: '维护状态', value: live ? batchLabels[progress] : `${state(status)}${detail ? `；${detail}` : ''}` },
    { label: '上次成功', value: time(runtime?.maintenance_success_at, '尚无记录') },
    { label: '下次检查', value: next },
    { label: '情报', value: energy === null ? '尚无记录' : capacity === null ? energy : `${energy} / ${capacity}` },
    { label: '待领情报', value: count(snapshot?.pending_energy) ?? '尚无记录' },
    { label: '最早订单完成', value: time(snapshot?.next_order_at, '尚无记录') },
    { label: '已记录钻刷', value: spent === null ? '尚无记录' : `${spent} 钻${typeof spendDay === 'string' && spendDay.trim() ? `（${spendDay}）` : ''}` },
    { label: '末次状态查询', value: time(runtime?.maintenance_observed_at, '尚无记录') },
  ]
}
function maintenanceState(role: Pick<CareRole, 'runtime' | 'effectiveProfile'>, { key, switches }: typeof maintenanceTasks[number]) {
  const { runtime, effectiveProfile } = role
  const status = runtime?.[`${key}_state`]
  const owner = view.value?.owner
  const next = status === 'reserved' || status === 'blocked' ? '已暂停自动执行'
    : effectiveProfile === null ? '有效方案未读取'
    : !switches.every(path => readCare(effectiveProfile, path) === true) ? '方案未启用'
    : !owner || owner.stopping || ['suspended', 'stopRequired', 'cleanupRequired'].includes(owner.phase)
      ? '托管当前未调度' : time(runtime?.[`${key}_next_at`])
  const reason = runtime?.[`${key}_reason`]
  const lastReason = typeof reason === 'string' && reason.trim()
  return `${state(status)}；下次检查 ${next}${lastReason ? `；最近记录：${lastReason}` : ''}`
}
function outcome(runtime: Record<string, unknown> | null) {
  const daily = runtime?.daily
  return daily && typeof daily === 'object' ? (daily as Record<string, unknown>).outcome : undefined
}
function dailyDetails(runtime: CareRole['runtime']) {
  const attempts = count(runtime?.daily_attempts)
  const attemptDay = runtime?.daily_attempt_day
  return [
    { label: '状态', value: state(runtime?.daily_state) },
    { label: '日常日期', value: shown(runtime?.daily_day) || '尚无记录' },
    { label: '本轮结果', value: shown(outcome(runtime)) },
    { label: '等待分项补做', value: taskNames(runtime?.daily_retry) },
    { label: '日常受阻项', value: shown(runtime?.daily_blocked) || '无' },
    { label: '执行次数', value: attempts === null ? '尚无记录' : `${attempts} 次${typeof attemptDay === 'string' && attemptDay.trim() ? `（${attemptDay}）` : ''}` },
    { label: '上次成功', value: time(runtime?.daily_success_at, '尚无记录') },
    { label: '末次状态查询', value: time(runtime?.daily_observed_at, '尚无记录') },
  ]
}
async function start() { if (canStartNew.value && await careRuntime.start()) emit('record', '开启托管', 'success', '已按全部启用账号的已保存有效方案启动原生调度') }
async function stop() { if (await careRuntime.stop()) emit('record', '停止托管', 'success', '原拥有者已完成停止保存与连接收尾；未决记录继续保留') }
async function refresh() {
  const original = recoveryScope.value
  const refreshed = await careRuntime.refresh()
  if (refreshed && original === recoveryScope.value) optionsRequest.value++
}
async function recover(accountId: string, originalBatch: string) {
  const revisions = recoveryRevisions.value
  if (!canRecover.value || !revisions || !originalBatch || readChecks.value.get(accountId) !== originalBatch) return
  recoveryError.value = ''
  if (await startCareReadRecovery({ accountId, originalBatch, ...revisions })) {
    emit('record', '维护末态核查', 'success', '已提交原绑定角色的只读核查')
  } else recoveryError.value = batchError.value
  await refresh()
}
async function reconcileLegacy(accountId: string, kind: CareLegacyKind) {
  const revisions = legacyRevisions.value
  if (!canReconcileLegacy.value || !revisions || !legacyChecks.value.get(accountId)?.includes(kind)) return
  recoveryError.value = ''
  queryBusy.value = true
  try {
    await invoke<string>('start_care_legacy_reconciliation', { input: { accountId, kind, ...revisions } })
    await refreshBatch()
  } catch (cause) {
    recoveryError.value = typeof cause === 'string' ? cause : '旧版记录核查启动未完成'
  } finally {
    await refresh()
    queryBusy.value = false
  }
}
function chooseStatus(accountId: string, kind: string) {
  if (canQueryStatus.value && isStatusKind(kind)) statusSelections.value.set(accountId, kind)
}
async function queryStatus(accountId: string) {
  const revisions = statusRevisions.value
  if (!canQueryStatus.value || !revisions
    || !view.value?.roles.some(({ account }) => account.id === accountId && queryable(account))) return
  const kind = statusSelections.value.get(accountId) ?? 'maintenance'
  queryBusy.value = true
  recoveryError.value = ''
  try {
    await invoke<string>('start_care_status_query', { input: { accountId, kind, ...revisions } })
    await refreshBatch()
  } catch (cause) {
    recoveryError.value = typeof cause === 'string' ? cause : '状态查询未启动'
  } finally { queryBusy.value = false }
}
async function stopRecovery() {
  if (!recovery.value?.active || recovery.value.stopping || batchBusy.value) return
  recoveryError.value = ''
  if (!await stopBatch()) recoveryError.value = batchError.value
  await refresh()
}
async function closeRecovery() {
  if (!recoveryNeedsCleanup.value || batchBusy.value) return
  recoveryError.value = ''
  if (!await disconnectBatch()) recoveryError.value = batchError.value
  await refresh()
}
</script>

<template>
  <section aria-label="托管运行状态">
    <p>托管按全部启用账号的已保存方案运行；上方范围只决定编辑和保存哪个方案。</p>
    <p v-if="!isTauri()">浏览器预览未连接原生托管。</p>
    <p v-else-if="!loaded && !view">{{ loading ? '正在读取有效方案和运行记录' : '尚未读到托管运行状态' }}</p>
    <template v-if="view">
      <p v-if="view.owner" role="status">{{ phases[view.owner.phase] || view.owner.phase }}{{ view.owner.stopping ? '，已请求停止' : '' }}；已收尾批次 {{ view.owner.completedRounds }}；下次检查 {{ time(view.owner.nextAt) }}</p>
      <p v-else-if="view.storeReadable" role="status">{{ view.runtimeEnabled ? '已保存启用意图，当前进程未启动托管' : '托管未启动' }}</p>
      <p v-else role="status">当前资料不可读，已保存托管意图与未决记录状态未知。</p>
      <p v-if="view.owner?.error" role="alert">{{ view.owner.error }}</p>
      <p v-if="view.pendingId">原预约 {{ view.pendingId }} 尚待核实，保留记录并禁止自动重放。
        <NButton text size="small" @click="emit('history', view.pendingId)">查看原预约</NButton>
      </p>
      <p>当前日常可执行：{{ taskNames(view.dailyNativeKeys) }}。<template v-if="view.dailyDeferredKeys.includes('goldtouch')">免费点金由独立计划调度。</template><template v-if="dailyUnmigratedKeys.length">尚未接入托管：{{ taskNames(dailyUnmigratedKeys) }}。</template></p>
      <p v-if="!view.dailyFinalizationAvailable">日常提交、活跃宝箱与奖励尾链尚未接入；已收尾批次数不表示整日日常完成。</p>
      <ul v-if="view.blockers.length"><li v-for="(item, index) in view.blockers" :key="index">{{ item }}</li></ul>
      <p v-if="view.storeReadable">本次运行范围：{{ view.roles.length }} 个启用账号。</p>
      <details v-for="{ role, progress } in roleDetails" :key="role.account.id">
        <summary>{{ role.account.primaryRole?.name || role.account.account }} · {{ role.account.primaryRole?.serverId || '未绑定服务器' }} · {{ role.profileScope === 'role' ? '单角色完整方案' : '全局方案' }}</summary>
        <section v-if="loaded && role.account.primaryRole" aria-label="托管日常状态">
          <p v-if="role.runtime?.daily_finalization_blocked === true" role="status">日常收尾待核实，未重复提交</p>
          <p v-if="typeof role.runtime?.daily_reason === 'string' && role.runtime.daily_reason.trim()">{{ role.runtime.daily_reason }}</p>
          <dl class="details-list">
            <div v-for="item in dailyDetails(role.runtime)" :key="item.label">
              <dt>{{ item.label }}</dt>
              <dd>{{ item.value }}</dd>
            </div>
          </dl>
        </section>
        <dl v-if="loaded && role.account.primaryRole" class="details-list" aria-label="挂机与派遣状态">
          <div v-for="item in dispatchDetails(role, progress?.status)" :key="item.label">
            <dt>{{ item.label }}</dt>
            <dd>{{ item.value }}</dd>
          </div>
        </dl>
        <div v-if="statusRevisions && queryable(role.account)" class="care-legacy-checks">
          <NSelect class="care-status-kind" :value="statusSelections.get(role.account.id) ?? 'maintenance'" :options="statusOptions"
            :disabled="!canQueryStatus" aria-label="托管状态查询项目" @update:value="chooseStatus(role.account.id, $event)" />
          <NButton size="small" :disabled="!canQueryStatus" @click="queryStatus(role.account.id)">
            <template #icon><SearchCheck :size="15" /></template>查询当前状态
          </NButton>
        </div>
        <p v-if="readChecks.has(role.account.id)">
          原维护操作已确认，末态待核查。
          <NButton text size="small" @click="emit('history', readChecks.get(role.account.id)!)">查看原维护记录</NButton>
          <NButton size="small" :disabled="!canRecover" @click="recover(role.account.id, readChecks.get(role.account.id)!)"><template #icon><SearchCheck :size="15" /></template>只读核查末态</NButton>
        </p>
        <div v-if="legacyChecks.get(role.account.id)?.length" class="care-legacy-checks" role="group" aria-label="旧版待核实事项">
          <NButton v-for="kind in legacyChecks.get(role.account.id)" :key="kind" size="small" :disabled="!canReconcileLegacy" @click="reconcileLegacy(role.account.id, kind)">
            <template #icon><SearchCheck :size="15" /></template>只读核查{{ careLegacyKinds[kind] }}
          </NButton>
        </div>
        <p v-if="loaded && typeof role.runtime?.reconcile_reason === 'string' && role.runtime.reconcile_reason.trim()">上次核查：{{ role.runtime.reconcile_reason }}</p>
        <dl v-if="role.account.primaryRole" class="details-list" aria-label="角色维护任务">
          <div v-for="task in maintenanceTasks" :key="task.key">
            <dt>{{ task.label }}</dt>
            <dd>{{ maintenanceState(role, task) }}</dd>
          </div>
        </dl>
        <dl v-if="loaded && role.account.primaryRole" class="details-list" aria-label="宝石秘境观测">
          <div v-for="item in gemDetails(role.runtime)" :key="item.label">
            <dt>{{ item.label }}</dt>
            <dd>{{ item.value }}</dd>
          </div>
        </dl>
        <div v-if="progress" :key="dispatchMaintenance?.runId" aria-label="本轮托管派遣" class="care-dispatch-progress">
          <p>托管派遣：{{ batchLabels[progress.status] }}；{{ progress.detail }}</p>
          <details v-if="progress.steps?.length">
            <summary>执行步骤（{{ progress.steps.length }}）</summary>
            <ol>
              <li v-for="(step, index) in progress.steps" :key="index">
                <strong>{{ taskName(step.task) }} · {{ dailyStepLabels[step.phase] }}</strong>
                <p>{{ step.detail }}</p>
              </li>
            </ol>
          </details>
          <p v-if="progress.historyError" role="alert">{{ progress.historyError }}</p>
        </div>
        <CareDispatchSummary v-if="view.storeReadable && role.account.primaryRole" :account-id="role.account.id" :rid="role.account.primaryRole.rid" :server-id="role.account.primaryRole.serverId" :account-revision="view.accountRevision" :settings-revision="view.settingsRevision" />
        <template v-if="role.effectiveProfile">
          <p>并发账号：{{ shown(role.effectiveProfile.concurrency) }}</p>
          <details v-for="section in careSections" :key="section.key"><summary>{{ section.title }}</summary><dl class="details-list"><div v-for="field in section.fields" :key="field.path"><dt>{{ field.label }}</dt><dd>{{ shown(readCare(role.effectiveProfile, field.path)) }}</dd></div></dl></details>
        </template>
      </details>
    </template>
    <div v-if="recovery?.runId" :aria-label="statusKind ? '托管状态查询结果' : legacyKind ? '旧版待核实事项核查结果' : '维护末态核查结果'">
      <p role="status" v-if="statusKind">{{ careLegacyKinds[statusKind] }}：{{ recovery.active ? (recovery.stopping ? '查询正在收尾' : '正在查询') : '查询已结束' }}</p>
      <p role="status" v-else-if="legacyKind">{{ careLegacyKinds[legacyKind] }}：{{ recovery.active ? (recovery.stopping ? '核查正在收尾' : '正在只读核查') : '核查已结束' }}</p>
      <p role="status" v-else>{{ recovery.active ? (recovery.stopping ? '末态核查正在收尾' : '正在核查维护末态') : '最近一次维护末态核查' }}</p>
      <ul v-if="recoveryRows.length"><li v-for="row in recoveryRows" :key="row.id">{{ row.role.name }} · {{ row.role.serverId }}：{{ batchLabels[row.status] }}；{{ row.detail }}<p v-if="row.historyError" role="alert">{{ row.historyError }}</p></li></ul>
      <p v-if="recovery.caretakerError || recovery.cleanupError" role="alert">{{ recovery.caretakerError || recovery.cleanupError }}</p>
      <NButton v-if="recovery.active" size="small" :disabled="recovery.stopping || batchBusy" @click="stopRecovery"><template #icon><Square :size="15" /></template>{{ statusKind ? '停止本次查询' : legacyKind ? '停止本次核查' : '停止核查并停用托管' }}</NButton>
      <NButton v-else-if="recoveryNeedsCleanup" size="small" :disabled="batchBusy" @click="closeRecovery">{{ statusKind ? '重试查询收尾' : '重试核查收尾' }}</NButton>
    </div>
    <p v-if="loadError" role="alert">{{ loadError }}</p>
    <p v-if="actionError" role="alert">{{ actionError }}</p>
    <p v-if="recoveryLoadError" role="alert">{{ recoveryLoadError }}</p>
    <p v-if="recoveryError" role="alert">{{ recoveryError }}</p>
    <NButton :disabled="!isTauri() || busy || loading" :loading="loading" @click="refresh">读取有效方案与状态</NButton>
    <NButton :disabled="!canStartNew" :loading="busy" @click="start">开启托管</NButton>
    <NButton :disabled="!isTauri() || busy || queryBusy || batchBusy || recovery?.active || recoveryNeedsCleanup || !view || (!view.owner && !view.runtimeEnabled)" :loading="busy" @click="stop">{{ view?.owner ? '停止托管或重试收尾' : '停用已保存启用意图' }}</NButton>
  </section>
</template>

<style scoped>
.care-legacy-checks { display: flex; flex-wrap: wrap; gap: 6px; }
.care-status-kind { flex: 0 1 16rem; max-width: 100%; min-width: 0; }
.care-dispatch-progress { overflow-wrap: anywhere; }
.care-dispatch-progress ol { padding-inline-start: 24px; }
.care-dispatch-progress li p { margin: 4px 0 12px; }
</style>
