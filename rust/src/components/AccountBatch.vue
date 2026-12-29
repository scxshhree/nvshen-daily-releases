<script lang="ts">
import type { App } from 'vue'

const concurrencyByApp = new WeakMap<App, number>()
</script>

<script setup lang="ts">
import { computed, getCurrentInstance, h, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NCheckbox, NDataTable, NDrawer, NDrawerContent, NEmpty, NInputNumber, NModal, NTag, type DataTableColumns } from 'naive-ui'
import { LogIn, LogOut, Play, Square, ChevronRight, ListChecks } from '@lucide/vue'
import type { AccountBatchMode, AccountBatchRow, ExecutionRecord, SavedAccount } from '../types'
import { accountStore, channelLabel } from '../accounts'
import { settingsBusy, settingsLoaded, settingsState } from '../settings'
import { accountBatchIssue, batchState, batchError, batchBusy, batchLabels, batchPhases, startBatch, startManualDailyBatch, manualDailyAccounts, stopBatch, disconnectBatch } from '../batch'
import { dailyStepLabels } from '../daily-progress'
import TaskOutcome from './TaskOutcome.vue'
import ExecutionRecordDetails from './ExecutionRecordDetails.vue'
import ManualSpendingConfirm from './ManualSpendingConfirm.vue'
import { hasManualSpendCandidate, previewManualSpending, type ManualBatchSpendInput, type ManualTaskSpendPreview } from '../manual-task-spending'
import catalog from '../../data/tasks.json'

const props = defineProps<{selected:string[];tasks:string[];enabledTasks:string[];manualDaily?:boolean;startBlocked?:boolean;dailyRefresh?:boolean;fullApproval?:boolean}>()
const emit = defineEmits<{ dailyRefresh: [enabled: boolean]; selection: [ids: string[]] }>()
const mode = ref<AccountBatchMode>('loginOnly')
const app = getCurrentInstance()!.appContext.app
const overrideConcurrency = ref<number|null|undefined>(concurrencyByApp.get(app))
const concurrency = computed<number|null>({
  get: () => overrideConcurrency.value === undefined ? settingsState.value.batchConcurrency ?? 12 : overrideConcurrency.value,
  set: value => {
    overrideConcurrency.value = value
    if (value !== null && Number.isInteger(value) && value >= 1 && value <= 12) concurrencyByApp.set(app, value)
    else concurrencyByApp.delete(app)
  },
})
const expanded = ref<{runId:string;rowId:string}|null>(null)
const detail = computed(()=>expanded.value?.runId===batchState.value.runId
  ? batchState.value.rows.find(row=>row.id===expanded.value?.rowId) : undefined)
const showRemaining = computed(()=>detail.value && detail.value.remaining.length > 0
  && (batchState.value.mode !== 'tasks' || !['queued','connecting','running'].includes(detail.value.status)))
const historyRecord = shallowRef<ExecutionRecord|null>(null)
const historyPending = ref(false)
const historyError = ref('')
let historyRequest = 0
const historyScope = computed(() => {
  const row = detail.value
  return row?.historyId ? JSON.stringify([batchState.value.runId, row.id, row.historyId, row.role.serverId, row.role.rid]) : null
})
function clearHistory() {
  ++historyRequest
  historyRecord.value = null
  historyPending.value = false
  historyError.value = ''
}
watch(historyScope, clearHistory, { flush: 'sync' })
watch(()=>batchState.value.runId,()=>{expanded.value=null})
function openDetail(row:AccountBatchRow) {
  const { runId, rows } = batchState.value
  if (runId && rows.includes(row)) expanded.value = {runId,rowId:row.id}
}
const statusQuery = computed(() => batchState.value.mode === 'readRecovery' && batchState.value.keys[0]?.startsWith('status:'))
const taskName = (key:string)=>key.startsWith('status:') ? '托管状态查询' : catalog.find(task=>task.key===key)?.name || key
async function loadHistory() {
  const scope = historyScope.value, row = detail.value
  if (!isTauri() || !scope || !row?.historyId || historyPending.value) return
  const { historyId: id, role: { rid, serverId } } = row
  const request = ++historyRequest
  const current = () => request === historyRequest && scope === historyScope.value
  historyPending.value = true
  historyError.value = ''
  try {
    const record = await invoke<ExecutionRecord|null>('execution_history_record', { id })
    if (!current()) return
    if (!record) { historyError.value = '未找到原执行记录'; return }
    if (record.id !== id || record.role.rid !== rid || record.role.serverId !== serverId) {
      historyError.value = '执行记录与原编号或角色不符'
      return
    }
    historyRecord.value = record
  } catch (cause) {
    if (current()) historyError.value = typeof cause === 'string' ? cause : '原执行记录读取失败'
  } finally {
    if (current()) historyPending.value = false
  }
}
const accountIssue = computed(()=>accountBatchIssue(accountStore.value.accounts,props.selected))
const taskIssue = computed(()=>mode.value==='tasks' && (!props.tasks.length?'未选择任务':props.tasks.some(key=>!props.enabledTasks.includes(key))?'所选含待迁移任务':''))
const retained = computed(()=>batchState.value.holdsSessions)
const dailyRoster = computed(() => manualDailyAccounts(accountStore.value.accounts))
const canAdoptRoster = computed(() => isTauri() && !props.startBlocked && settingsLoaded.value && !settingsBusy.value
  && !batchBusy.value && !batchState.value.active && !batchState.value.stopping && !retained.value
  && dailyRoster.value.length > 0)
const canStart = computed(()=>isTauri() && !props.startBlocked && settingsLoaded.value && !settingsBusy.value && Number.isInteger(concurrency.value) && Number(concurrency.value)>=1 && Number(concurrency.value)<=12 && !batchBusy.value && !batchState.value.active && !batchState.value.stopping && !retained.value && !accountIssue.value && !taskIssue.value)
type SpendingDraft = { input: ManualBatchSpendInput; previousRun: string | null; preview: ManualTaskSpendPreview | null }
const spendingDraft = shallowRef<SpendingDraft | null>(null)
const currentSpendInput = (): ManualBatchSpendInput => ({
  kind: 'batch', ids: [...props.selected], keys: [...props.tasks], accountRevision: accountStore.value.revision,
  settingsRevision: settingsState.value.revision, concurrency: concurrency.value!,
})
const isSpendCurrent = (draft: SpendingDraft) => mode.value === 'tasks' && canStart.value
  && draft.previousRun === batchState.value.runId
  && JSON.stringify(draft.input) === JSON.stringify(currentSpendInput())
watch(() => spendingDraft.value ? isSpendCurrent(spendingDraft.value) : true,
  current => { if (!current) spendingDraft.value = null }, { flush: 'sync' })
onBeforeUnmount(() => { spendingDraft.value = null; clearHistory() })
const dailyIssue = computed(() => accountBatchIssue(accountStore.value.accounts, dailyRoster.value.map(row => row.id)).replace(/^未选择账号$/, '没有已启用账号'))
const dailyDraft = ref<{
  rows: Pick<SavedAccount, 'id' | 'account' | 'channel' | 'primaryRole'>[]
  accountRevision: string | null; settingsRevision: string | null; dispatchRefreshDiamonds: boolean; concurrency: number
} | null>(null)
const validConcurrency = computed(() => Number.isInteger(concurrency.value)
  && Number(concurrency.value) >= 1 && Number(concurrency.value) <= 12)
const canPrepareDaily = computed(() => props.manualDaily && !props.startBlocked && isTauri()
  && settingsLoaded.value && validConcurrency.value && !settingsBusy.value && !batchBusy.value && !batchState.value.active && !batchState.value.stopping && !retained.value)
const currentDailyDraft = computed(() => {
  const draft = dailyDraft.value
  return !!draft && canPrepareDaily.value && draft.accountRevision === accountStore.value.revision
    && draft.settingsRevision === settingsState.value.revision && draft.concurrency === concurrency.value
})
watch(currentDailyDraft, current => { if (!current) dailyDraft.value = null })
function adoptEnabledAccounts() {
  if (!canAdoptRoster.value || spendingDraft.value || dailyDraft.value) return
  emit('selection', dailyRoster.value.map(row => row.id))
}
function rowDetail(row: AccountBatchRow) {
  const latest = row.steps?.at(-1)
  if (row.status === 'running' && latest?.phase === 'started') {
    return `正在执行：${taskName(latest.task)}`
  }
  if (latest?.phase === 'failed' && latest.detail === row.detail && row.detail.endsWith('（NotSent）')) {
    return `${taskName(latest.task)}：${row.detail}`
  }
  return ['connecting', 'running'].includes(row.status) ? batchPhases[row.phase] ?? row.detail : row.detail
}
const columns:DataTableColumns<AccountBatchRow> = [
  {title:'角色',key:'role',minWidth:160,render:row=>h('div',{class:'account-identity'},[h('span',row.role.name),h('small',`${row.role.serverId} · ${row.account}`)])},
  {title:'结果',key:'status',width:90,render:row=>h(NTag,{size:'small',bordered:false,type:row.status==='failed'?'error':['incomplete','pending','cancelled','disconnected'].includes(row.status)?'warning':['connected','completed'].includes(row.status)?'success':'default'},{default:()=>batchLabels[row.status]})},
  {title:'当前情况',key:'detail',minWidth:200,render:row=>h('span',{class:'batch-detail'},rowDetail(row))},
  {title:'',key:'actions',width:40,render:row=>h(NButton,{quaternary:true,circle:true,size:'small','aria-label':`查看${row.role.name}执行结果`,onClick:()=>openDetail(row)},{icon:()=>h(ChevronRight,{size:16})})},
]
async function start() {
  if (!canStart.value || spendingDraft.value) return
  const input = currentSpendInput()
  if (mode.value === 'loginOnly' || props.fullApproval === true || !hasManualSpendCandidate(input.keys)) {
    await startBatch(input.ids,input.accountRevision,input.settingsRevision,mode.value,input.concurrency,input.keys)
    return
  }
  const draft: SpendingDraft = { input, previousRun: batchState.value.runId, preview: null }
  if (!isSpendCurrent(draft)) return
  spendingDraft.value = draft
  batchError.value = ''
  try {
    const preview = await previewManualSpending(input)
    if (spendingDraft.value !== draft || !isSpendCurrent(draft)) return
    if (preview.token) spendingDraft.value = { ...draft, preview }
    else {
      spendingDraft.value = null
      await startBatch(input.ids,input.accountRevision,input.settingsRevision,'tasks',input.concurrency,input.keys)
    }
  } catch (cause) {
    if (spendingDraft.value !== draft) return
    spendingDraft.value = null
    batchError.value = typeof cause === 'string' ? cause : '消费检查未完成；未执行任务'
  }
}
function confirmSpending() {
  const draft = spendingDraft.value
  if (!draft?.preview?.token || !isSpendCurrent(draft)) return
  spendingDraft.value = null
  const { ids, accountRevision, settingsRevision, concurrency, keys } = draft.input
  void startBatch(ids,accountRevision,settingsRevision,'tasks',concurrency,keys,draft.preview.token)
}
function prepareDaily() {
  if (!canPrepareDaily.value) return
  dailyDraft.value = {
    rows: dailyRoster.value.map(row => ({ id: row.id, account: row.account, channel: row.channel, primaryRole: row.primaryRole ? { ...row.primaryRole } : null })),
    accountRevision: accountStore.value.revision, settingsRevision: settingsState.value.revision,
    dispatchRefreshDiamonds: props.dailyRefresh === true, concurrency: concurrency.value!,
  }
}
async function confirmDaily() {
  const draft = dailyDraft.value
  if (!draft || !currentDailyDraft.value || dailyIssue.value) return
  dailyDraft.value = null
  emit('dailyRefresh', draft.dispatchRefreshDiamonds)
  const { accountRevision, settingsRevision, dispatchRefreshDiamonds, concurrency } = draft
  await startManualDailyBatch({ accountRevision, settingsRevision, dispatchRefreshDiamonds, concurrency })
}
</script>

<template>
  <section class="account-batch">
    <div class="section-title"><h2>多账号执行</h2><span>{{ selected.length }} 个已选中</span></div>
    <div class="batch-controls">
      <div class="segmented" role="group" aria-label="多账号模式"><button :class="{selected:mode==='loginOnly'}" :disabled="batchState.active || batchBusy" @click="mode='loginOnly'">仅登录</button><button :class="{selected:mode==='tasks'}" :disabled="batchState.active || batchBusy" @click="mode='tasks'">执行所选任务</button></div>
      <label class="batch-concurrency">并发<NInputNumber v-model:value="concurrency" :min="1" :max="12" :precision="0" :disabled="batchState.active || batchBusy" aria-label="多账号并发数" /></label>
      <NButton v-if="!batchState.active" :disabled="!canAdoptRoster || !!spendingDraft || !!dailyDraft" @click="adoptEnabledAccounts"><template #icon><ListChecks :size="15" /></template>选用已启用账号</NButton>
      <NButton v-if="batchState.active" :disabled="batchBusy || batchState.stopping" @click="stopBatch"><template #icon><Square :size="15" /></template>{{ batchState.stopping ? '正在收尾' : statusQuery ? '停止本次查询' : batchState.mode === 'readRecovery' ? (batchState.keys[0] === 'dispatch' ? '停止核查并停用托管' : '停止本次核查') : '停止批次' }}</NButton>
      <template v-else><NButton v-if="batchState.runId" :disabled="batchBusy" @click="disconnectBatch"><template #icon><LogOut :size="15" /></template>断开多开连接</NButton><NButton type="primary" :disabled="!canStart || !!spendingDraft" :loading="batchBusy" @click="start"><template #icon><LogIn v-if="mode==='loginOnly'" :size="15" /><Play v-else :size="15" /></template>{{ mode==='loginOnly'?'登录所选账号':'执行所选账号' }}</NButton>
        <NButton v-if="manualDaily" :disabled="!canPrepareDaily" @click="prepareDaily"><template #icon><Play :size="15" /></template>批量日常</NButton>
      </template>
    </div>
    <p v-if="mode==='tasks'" class="batch-plan">{{ tasks.length }} 项：{{ tasks.map(taskName).join('、') || '未选择' }}</p>
    <p v-if="batchError" class="login-error" role="alert">{{ batchError }}</p>
    <p v-else-if="accountIssue || taskIssue" class="batch-hint">{{ accountIssue || taskIssue }}</p>
    <slot />
    <div v-if="batchState.runId" class="batch-summary"><span v-if="batchState.mode === 'manualDaily'">批量日常</span><span v-else-if="batchState.mode === 'maintenance'">托管维护</span><span v-else-if="batchState.mode === 'readRecovery'">{{ statusQuery ? '托管状态查询' : batchState.keys[0] === 'dispatch' ? '维护末态核查' : '旧版记录核查' }}</span><span>{{ batchState.active?(batchState.stopping?'正在收尾':'正在执行'):'批次已结束' }}</span><span>已连接 {{ batchState.rows.filter(row=>row.connected).length }} / {{ batchState.rows.length }}</span><span>异常或待办 {{ batchState.rows.filter(row=>['failed','incomplete','pending','cancelled'].includes(row.status)).length }}</span></div>
    <NDataTable v-if="batchState.rows.length" :columns="columns" :data="batchState.rows" :row-key="row=>row.id" :bordered="false" size="small" :scroll-x="520" :row-props="row=>({onDblclick:()=>openDetail(row)})" />
    <NEmpty v-else description="暂无批次" class="batch-empty" />
  </section>
  <ManualSpendingConfirm v-if="spendingDraft?.preview" :items="spendingDraft.preview.items"
    :scope="`${spendingDraft.input.ids.length} 个选中账号 · 并发 ${spendingDraft.input.concurrency} 路`"
    @confirm="confirmSpending" @cancel="spendingDraft = null" />
  <NModal v-if="dailyDraft" :show="currentDailyDraft" preset="card" :title="`批量日常 · ${dailyDraft.rows.length} 个启用账号`" class="account-editor" @update:show="show => { if (!show) dailyDraft = null }">
    <ul v-if="dailyDraft.rows.length" class="account-remove-list">
      <li v-for="row in dailyDraft.rows" :key="row.id" class="account-remove-label">
        {{ row.account }} · {{ channelLabel(row.channel) }}
        <small v-if="row.primaryRole">{{ row.primaryRole.name }} · {{ row.primaryRole.serverId }}</small>
        <small v-else>未绑定角色</small>
      </li>
    </ul>
    <p v-if="dailyIssue" class="login-error" role="alert">{{ dailyIssue }}</p>
    <p v-else class="batch-plan">并发 {{ dailyDraft.concurrency }} 路，部分步骤可能消费钻石。</p>
    <NCheckbox v-model:checked="dailyDraft.dispatchRefreshDiamonds">派遣钻刷</NCheckbox>
    <div class="account-editor-footer"><NButton @click="dailyDraft = null">取消</NButton><NButton type="primary" :disabled="!currentDailyDraft || !!dailyIssue" @click="confirmDaily"><template #icon><Play :size="15" /></template>开始批量日常</NButton></div>
  </NModal>
  <NDrawer :show="!!detail" width="min(480px,100vw)" @update:show="show=>{if(!show)expanded=null}">
    <NDrawerContent :title="detail?.role.name" closable>
      <template v-if="detail">
        <p class="batch-plan">{{ detail.role.serverId }} · {{ detail.role.rid }}</p>
        <NTag :bordered="false" size="small">{{ batchLabels[detail.status] }}</NTag>
        <p class="task-description">{{ detail.detail }}</p>
        <p v-if="detail.resourcesQueried" class="batch-plan">已查询 {{ detail.resourcesQueried }} 项资源</p>
        <section v-if="detail.historyId" aria-label="原执行记录">
          <NButton v-if="historyRecord" text @click="clearHistory">返回批次结果</NButton>
          <NButton v-else text :loading="historyPending" @click="loadHistory">查看原执行记录</NButton>
          <p v-if="historyError" role="alert">{{ historyError }}</p>
          <template v-if="historyRecord">
            <p style="overflow-wrap:anywhere;user-select:all">执行编号：{{ historyRecord.id }}</p>
            <ExecutionRecordDetails :record="historyRecord" :task-name="taskName" />
          </template>
        </section>
        <template v-if="!historyRecord">
          <section v-if="detail.steps?.length" :key="detail.id" class="batch-steps">
            <h2>执行步骤（{{ detail.steps.length }}）</h2>
            <ol>
              <li v-for="(step,index) in detail.steps" :key="index">
                <strong>{{ taskName(step.task) }} · {{ dailyStepLabels[step.phase] }}</strong>
                <p>{{ step.detail }}</p>
              </li>
            </ol>
          </section>
          <section v-for="(row,index) in detail.results" :key="`${row.task}-${index}`" class="history-outcome"><h2>{{ taskName(row.task) }}</h2><TaskOutcome :outcome="row" :manual-daily="batchState.mode === 'manualDaily'" /></section>
          <p v-if="showRemaining" class="history-remaining">{{ batchState.mode === 'manualDaily' || batchState.mode === 'maintenance' ? '未结清' : '未执行' }}：{{ detail.remaining.map(taskName).join('、') }}</p>
          <p v-if="detail.historyError" class="login-error">{{ detail.historyError }}</p>
        </template>
      </template>
    </NDrawerContent>
  </NDrawer>
</template>

<style scoped>
.batch-steps { margin-top: 16px; overflow-wrap: anywhere; }
.batch-steps h2 { font-size: 14px; margin: 0; }
.batch-steps ol { margin: 12px 0 0; padding-inline-start: 24px; }
.batch-steps li + li { margin-top: 12px; }
.batch-steps p { margin: 4px 0 0; }
</style>
