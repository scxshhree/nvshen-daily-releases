<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { NButton, NRadioButton, NRadioGroup } from 'naive-ui'
import { Copy } from '@lucide/vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { writeClipboardText } from '../clipboard'
import { dailyStepLabels } from '../daily-progress'
import { observationLabel, outcomeLabel, remainingRewardLabel } from '../task-outcome-text'
import type { ExecutionRecord, TaskOutcome as Outcome } from '../types'
import TaskOutcome from './TaskOutcome.vue'

const props = defineProps<{ record: ExecutionRecord; taskName: (key: string) => string }>()
const view = ref('all')
const copying = ref(false)
const copyState = ref<'copied' | 'record-failed' | 'clipboard-failed' | null>(null)
let copyRevision = 0
const isManualDaily = (record: ExecutionRecord) => !!record.steps?.length
  && !record.caretakerMaintenance && record.stepSource !== 'selectedTasks'
function verifiedResults(record: ExecutionRecord): Outcome[] {
  const unresolved = new Set(record.verification?.filter(row => row.writeResultUnknown).map(row => row.task))
  if (!unresolved.size) return record.results
  const unconfirmed = (outcome: Outcome) => unresolved.has(outcome.task) && ['pending', 'failed'].includes(outcome.kind)
  const counts = new Map<string, number>()
  for (const outcome of record.results) {
    if (unconfirmed(outcome)) counts.set(outcome.task, (counts.get(outcome.task) ?? 0) + 1)
  }
  return record.results.map(outcome =>
    unconfirmed(outcome) && counts.get(outcome.task) === 1 ? { ...outcome, writeResultUnknown: true } : outcome)
}
const results = computed(() => verifiedResults(props.record))
const manualDaily = computed(() => isManualDaily(props.record))
const steps = computed(() => props.record.steps ?? [])
const issueSteps = computed(() => steps.value.filter(step => ['deferred', 'pending', 'skipped', 'failed'].includes(step.phase)))
const issueResults = computed(() => {
  const verification = new Set(props.record.verification?.map(row => row.task))
  return results.value.filter(row => ['deferred', 'pending', 'skipped', 'failed'].includes(row.kind)
    || (row.remainingRewards ?? 0) > 0 || row.observations?.some(observation => observation.state !== 'info')
    || verification.has(row.task))
})
const visibleSteps = computed(() => view.value === 'issues' ? issueSteps.value : steps.value)
const visibleResults = computed(() => view.value === 'issues' ? issueResults.value : results.value)
const verificationLines = (record: ExecutionRecord) => (record.verification ?? []).flatMap(row => [
  ...(row.writeResultUnknown ? [`${props.taskName(row.task)}：原操作结果待核实`] : []),
  ...(row.mirrorFinalizationPending ? [`${props.taskName(row.task)}：本地记录待核实`] : []),
])
const remainingLine = (record: ExecutionRecord) => record.remaining.length
  ? `${isManualDaily(record) || record.caretakerMaintenance ? '未结清' : '未执行'}：${record.remaining.map(props.taskName).join('、')}`
  : null
const verificationNotes = computed(() => verificationLines(props.record))
const remainingNote = computed(() => remainingLine(props.record))
watch(() => props.record, () => {
  view.value = 'all'
  copyRevision++
  copying.value = false
  copyState.value = null
}, { flush: 'sync' })
onBeforeUnmount(() => { copyRevision++ })

function report(record: ExecutionRecord) {
  const { taskName } = props
  const manual = isManualDaily(record)
  const remaining = remainingLine(record)
  const originalSteps = record.steps ?? []
  return [
    `${record.role.name} · 执行详情`,
    `角色：${record.role.serverId} / ${record.role.rid}`,
    `执行编号：${record.id}`,
    `时间：${record.at}`,
    `资源查询：${record.resourcesQueried} 项`,
    ...(record.stopReason ? [`停止原因：${record.stopReason}`] : []),
    ...verificationLines(record),
    ...(remaining ? [remaining] : []),
    ...(originalSteps.length ? ['', '执行步骤', ...originalSteps.flatMap(step =>
      [`${taskName(step.task)} · ${dailyStepLabels[step.phase]}`, step.detail])] : []),
    ...(record.results.length ? ['', '执行结果', ...verifiedResults(record).flatMap(outcome => [
      `${taskName(outcome.task)} · ${outcomeLabel(outcome, manual)}`,
      ...(outcome.done ? [`已确认 ${outcome.done} 项`] : []),
      ...(outcome.remainingRewards ? [`${remainingRewardLabel(outcome, manual)} ${outcome.remainingRewards} 项`] : []),
      outcome.detail,
      ...(outcome.observations ?? []).map(row => `${row.label} · ${observationLabel(row, outcome, manual)}：${row.detail}`),
    ])] : []),
  ].join('\n')
}

async function copyDetails() {
  if (copying.value || !isTauri()) return
  const { id, generation, role } = props.record
  const revision = ++copyRevision
  copying.value = true
  copyState.value = null
  let stage: 'record-failed' | 'clipboard-failed' = 'record-failed'
  try {
    const safe = await invoke<ExecutionRecord>('execution_history_copy', { id, generation, rid: role.rid, serverId: role.serverId })
    if (copyRevision !== revision) return
    if (safe.id !== id || safe.generation !== generation || safe.role.rid !== role.rid || safe.role.serverId !== role.serverId) {
      throw new Error('执行记录已变化')
    }
    const text = report(safe)
    stage = 'clipboard-failed'
    await writeClipboardText(text)
    if (copyRevision === revision) copyState.value = 'copied'
  } catch {
    if (copyRevision === revision) copyState.value = stage
  } finally {
    if (copyRevision === revision) copying.value = false
  }
}
</script>

<template>
  <div class="history-filter">
    <NRadioGroup v-if="steps.length || record.results.length" v-model:value="view" size="small" aria-label="执行明细筛选">
      <NRadioButton value="all">全部步骤</NRadioButton>
      <NRadioButton value="issues">异常与待办</NRadioButton>
    </NRadioGroup>
    <NButton size="small" :disabled="copying" @click="copyDetails"><template #icon><Copy :size="15" /></template>复制详情</NButton>
  </div>
  <p v-if="copyState === 'copied'" class="muted-label" role="status">已复制详情</p>
  <p v-if="copyState === 'record-failed'" class="login-error" role="alert">无法安全复制这条记录</p>
  <p v-if="copyState === 'clipboard-failed'" class="login-error" role="alert">未能写入剪贴板，请回到此窗口重试</p>
  <p v-for="(note, index) in verificationNotes" :key="index" class="history-remaining">{{ note }}</p>
  <p v-if="remainingNote" class="history-remaining">{{ remainingNote }}</p>
  <p v-if="view === 'issues' && !visibleSteps.length && !visibleResults.length && !remainingNote
    && !verificationNotes.length && !record.stopReason" class="quiet-empty" role="status">暂无异常或待办</p>
  <details v-if="visibleSteps.length" :key="record.id" class="history-steps">
    <summary>执行步骤（{{ visibleSteps.length }}）</summary>
    <ol>
      <li v-for="(step, index) in visibleSteps" :key="index">
        <strong>{{ taskName(step.task) }} · {{ dailyStepLabels[step.phase] }}</strong>
        <p>{{ step.detail }}</p>
      </li>
    </ol>
  </details>
  <div v-for="(outcome, index) in visibleResults" :key="`${outcome.task}-${index}`" class="history-outcome">
    <h2>{{ taskName(outcome.task) }}</h2><TaskOutcome :outcome="outcome" :manual-daily="manualDaily" />
  </div>
</template>

<style scoped>
.history-filter { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; margin-top: 12px; }
.history-steps { overflow-wrap: anywhere; padding-top: 16px; }
.history-steps summary { cursor: pointer; font-weight: 600; }
.history-steps ol { margin: 12px 0 0; padding-inline-start: 24px; }
.history-steps li + li { margin-top: 12px; }
.history-steps p { margin: 4px 0 0; }
</style>
