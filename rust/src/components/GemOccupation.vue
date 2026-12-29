<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { NButton, NCheckbox, NEmpty, NInputNumber, NModal, NTag } from 'naive-ui'
import { Clock3, Play, Square } from '@lucide/vue'
import { accountStore, accountStoreError, channelLabel } from '../accounts'
import { accountBatchIssue, batchBusy, batchError, batchLabels, batchState, gemOccupationRunId, startGemOccupationBatch, stopBatch } from '../batch'
import { settingsBusy, settingsLoaded, settingsState } from '../settings'
import TaskOutcome from './TaskOutcome.vue'

const props = defineProps<{ blocked: boolean }>()
const excluded = ref(new Set<string>())
const accounts = computed(() => accountStore.value.accounts.filter(row => row.enabled && row.hasPassword && row.primaryRole))
const ids = computed(() => accounts.value.filter(row => !excluded.value.has(row.id)).map(row => row.id))
const dryRun = ref(false)
const vipGate = ref<number | null>(5)
const buy = ref(false)
const maxBuy = ref<number | null>(0)
const starting = ref(false)
const stopRequested = ref<string | null>(null)
const error = ref('')
type Request = Parameters<typeof startGemOccupationBatch>[0]
type RepeatView = { armed: boolean; nextAtMs: number | null; runId: string | null; error: string | null; selection?: Request | null }
const repeat = ref<RepeatView | null>(null)
const repeatBusy = ref(false)
let repeatReading = false
let repeatEpoch = 0
let repeatPoll: ReturnType<typeof setInterval> | undefined
const ownBatch = computed(() => {
  const { runId } = batchState.value
  return runId && (runId === repeat.value?.runId || runId === gemOccupationRunId.value) ? batchState.value : null
})
const rows = computed(() => {
  const selected = new Map(accounts.value.map(account => [account.id, account]))
  return new Map((ownBatch.value?.rows ?? []).flatMap(row => {
    const account = selected.get(row.id), role = account?.primaryRole
    return account?.account === row.account && account.channel === row.channel && role?.rid === row.role.rid
      && role.serverId === row.role.serverId && role.name === row.role.name ? [[row.id, row] as const] : []
  }))
})
const checkedAll = computed(() => accounts.value.length > 0 && ids.value.length === accounts.value.length)
const blocked = computed(() => props.blocked || !settingsLoaded.value || settingsBusy.value || starting.value
  || repeatBusy.value || batchBusy.value || batchState.value.active || batchState.value.stopping || batchState.value.holdsSessions)
const controlsLocked = computed(() => blocked.value || repeat.value?.armed === true)
const issue = computed(() => !accounts.value.length ? '没有已启用且绑定主角色的保存账号'
  : accountBatchIssue(accountStore.value.accounts, ids.value))
const acceptedBuy = computed(() => !dryRun.value && buy.value)
const validOptions = computed(() => integerIn(vipGate.value, 1, 15)
  && (!acceptedBuy.value || integerIn(maxBuy.value, 0, 4)))
const canStart = computed(() => !controlsLocked.value && !issue.value && validOptions.value)
const activeSelection = computed(() => {
  const selected = repeat.value?.armed ? repeat.value.selection : null
  return selected && selected.accountRevision === accountStore.value.revision
    && selected.settingsRevision === settingsState.value.revision
    && !accountBatchIssue(accountStore.value.accounts, selected.ids) ? selected : null
})
const shownIds = computed(() => repeat.value?.armed ? repeat.value.selection?.ids ?? [] : ids.value)
const shownDry = computed(() => repeat.value?.armed ? repeat.value.selection?.dryRun ?? false : dryRun.value)
const shownVip = computed(() => repeat.value?.armed ? repeat.value.selection?.vipGate ?? null : vipGate.value)
const shownBuy = computed(() => repeat.value?.armed ? repeat.value.selection?.buy ?? false : buy.value)
const shownMaxBuy = computed(() => repeat.value?.armed ? repeat.value.selection?.maxBuy ?? null : maxBuy.value)
const sameRequest = (a: Request, b: Request) => a.accountRevision === b.accountRevision
  && a.settingsRevision === b.settingsRevision && a.dryRun === b.dryRun && a.vipGate === b.vipGate
  && a.buy === b.buy && a.maxBuy === b.maxBuy && a.ids.join('\0') === b.ids.join('\0')
const draft = ref<Request | null>(null)
const armAfterConfirm = ref(false)
const currentDraft = computed(() => {
  const value = draft.value
  return value && !blocked.value && (repeat.value?.armed
    ? !armAfterConfirm.value && !!activeSelection.value && sameRequest(value, activeSelection.value)
    : canStart.value && value.accountRevision === accountStore.value.revision
      && value.settingsRevision === settingsState.value.revision && value.ids.join('\0') === ids.value.join('\0'))
    ? value : null
})
watch(currentDraft, value => { if (!value) draft.value = null })
watch(() => accountStore.value.accounts, list => {
  const validIds = new Set(list.map(row => row.id))
  excluded.value = new Set([...excluded.value].filter(id => validIds.has(id)))
})
function integerIn(value: number | null, min: number, max: number): value is number {
  return value !== null && Number.isInteger(value) && value >= min && value <= max
}
function setChecked(id: string, checked: boolean) {
  if (controlsLocked.value) return
  if (checked) excluded.value.delete(id)
  else excluded.value.add(id)
}
function toggleAll(checked: boolean) {
  if (controlsLocked.value) return
  excluded.value = checked ? new Set() : new Set(accounts.value.map(row => row.id))
}
async function prepare(arm: boolean) {
  let input: Request
  if (!arm && repeat.value?.armed) {
    if (blocked.value || !activeSelection.value) return
    input = activeSelection.value
  } else {
    if (!canStart.value || !integerIn(vipGate.value, 1, 15)) return
    input = {
      ids: [...ids.value], accountRevision: accountStore.value.revision, settingsRevision: settingsState.value.revision,
      dryRun: dryRun.value, vipGate: vipGate.value, buy: acceptedBuy.value, maxBuy: acceptedBuy.value ? maxBuy.value! : 0,
    }
  }
  if (!arm && input.dryRun) return run({ ...input, buy: false, maxBuy: 0 })
  armAfterConfirm.value = arm
  draft.value = input
}
async function confirm() {
  const input = currentDraft.value
  if (!input) return
  const arm = armAfterConfirm.value
  draft.value = null
  if (arm) {
    if (repeat.value) await updateRepeat('set_auto_gem_repeat', { input })
    return
  }
  await run(input)
}
async function run(input: Request) {
  starting.value = true
  error.value = ''
  try {
    const id = await startGemOccupationBatch(input)
    if (!id) error.value = batchError.value || '自动上宝石批次未确认'
  } finally {
    starting.value = false
    void refreshRepeat()
  }
}
async function stop() {
  const batch = ownBatch.value
  if (!batch?.active || !batch.runId || batch.stopping || stopRequested.value === batch.runId || batchBusy.value || repeatBusy.value) return
  stopRequested.value = batch.runId
  const stopped = repeat.value?.runId === batch.runId
    ? await updateRepeat('stop_auto_gem_repeat')
    : await stopBatch()
  if (!stopped) {
    stopRequested.value = null
    if (!error.value) error.value = batchError.value || '停止请求未确认'
  }
}
async function refreshRepeat() {
  if (repeatReading || repeatBusy.value) return
  repeatReading = true
  const epoch = repeatEpoch
  try {
    const view = await invoke<RepeatView>('auto_gem_repeat_snapshot')
    if (epoch === repeatEpoch) repeat.value = view
  } catch {
    // Keep the last native state. Older hosts simply have no repeat controls.
  } finally { repeatReading = false }
}
async function updateRepeat(command: 'set_auto_gem_repeat' | 'stop_auto_gem_repeat', args?: { input: Request | null }) {
  if (repeatBusy.value) return false
  repeatBusy.value = true
  const epoch = ++repeatEpoch
  error.value = ''
  try {
    const view = await invoke<RepeatView>(command, args)
    if (repeatEpoch === epoch) repeat.value = view
    return true
  } catch (cause) {
    if (repeatEpoch === epoch) error.value = typeof cause === 'string' ? cause : '定时请求未确认'
    return false
  } finally { repeatBusy.value = false }
}
onMounted(() => {
  void refreshRepeat()
  repeatPoll = setInterval(refreshRepeat, 1500)
})
onUnmounted(() => {
  ++repeatEpoch
  clearInterval(repeatPoll)
})
</script>

<template>
  <section class="account-batch" aria-label="自动上宝石">
    <div class="batch-controls">
      <NCheckbox :checked="repeat?.armed ? shownIds.length > 0 && shownIds.length === accounts.length : checkedAll" :indeterminate="shownIds.length > 0 && shownIds.length < accounts.length" :disabled="controlsLocked || !accounts.length" @update:checked="toggleAll">全选</NCheckbox>
      <NCheckbox :checked="shownDry" :disabled="controlsLocked" @update:checked="value => dryRun = value">仅查看</NCheckbox>
      <label class="batch-concurrency">VIP 分界<NInputNumber :value="shownVip" :min="1" :max="15" :precision="0" :disabled="controlsLocked" :input-props="{ 'aria-label': 'VIP 分界' }" @update:value="value => vipGate = value" /></label>
      <NCheckbox :checked="shownBuy" :disabled="controlsLocked || shownDry" @update:checked="value => buy = value">次数不足购买</NCheckbox>
      <label class="batch-concurrency">每号最多购买<NInputNumber :value="shownMaxBuy" :min="0" :max="4" :precision="0" :disabled="controlsLocked || !acceptedBuy" :input-props="{ 'aria-label': '每号最多购买' }" @update:value="value => maxBuy = value" /></label>
      <NButton v-if="ownBatch?.active" :disabled="batchBusy || repeatBusy || ownBatch.stopping || stopRequested === ownBatch.runId" @click="stop"><template #icon><Square :size="15" /></template>停止占领批次</NButton>
      <NButton v-else type="primary" :disabled="repeat?.armed ? blocked || !activeSelection : !canStart" :loading="starting" @click="prepare(false)"><template #icon><Play :size="15" /></template>{{ shownDry ? '查看坑位' : '运行所选' }} ({{ shownIds.length }})</NButton>
      <template v-if="repeat">
        <NButton v-if="repeat.armed" :disabled="repeatBusy" @click="updateRepeat('set_auto_gem_repeat', { input: null })"><template #icon><Clock3 :size="15" /></template>关闭定时</NButton>
        <NButton v-else :disabled="!canStart" @click="prepare(true)"><template #icon><Clock3 :size="15" /></template>开启定时</NButton>
      </template>
    </div>
    <p v-if="repeat?.armed" class="batch-plan">下次自动：{{ repeat.nextAtMs === null ? '等待当前批次收尾' : new Date(repeat.nextAtMs).toLocaleString() }}</p>
    <p v-if="accountStoreError || error || repeat?.error" class="login-error" role="alert">{{ accountStoreError || error || repeat?.error }}</p>
    <p v-else-if="issue" class="batch-hint">{{ issue }}</p>
    <div v-if="accounts.length" class="gem-occupation-table">
      <table>
        <thead><tr><th scope="col">选择</th><th scope="col">主角色</th><th scope="col">渠道</th><th scope="col">结果</th></tr></thead>
        <tbody>
          <tr v-for="account in accounts" :key="account.id" :data-gem-account="account.id">
            <td><NCheckbox :checked="shownIds.includes(account.id)" :disabled="controlsLocked" :aria-label="`勾选${account.primaryRole?.name}`" @update:checked="checked => setChecked(account.id, checked)" /></td>
            <td>{{ account.primaryRole?.name }} <small>{{ account.primaryRole?.serverId }}</small></td>
            <td>{{ channelLabel(account.channel) }}</td>
            <td v-if="rows.has(account.id)">
              <NTag :bordered="false" size="small">{{ batchLabels[rows.get(account.id)!.status] }}</NTag>
              <p>{{ rows.get(account.id)!.detail }}</p>
              <TaskOutcome v-for="outcome in rows.get(account.id)!.results" :key="outcome.task" :outcome="outcome" />
              <p v-if="rows.get(account.id)?.historyError" class="login-error">{{ rows.get(account.id)?.historyError }}</p>
            </td>
            <td v-else>未运行</td>
          </tr>
        </tbody>
      </table>
    </div>
    <NEmpty v-else description="暂无可运行的主角色" class="batch-empty" />
  </section>
  <NModal v-if="draft" :show="!!currentDraft" preset="card" :title="armAfterConfirm ? '确认定时上宝石' : '确认占领批次'" class="account-editor" @update:show="show => { if (!show) draft = null }">
    <ul class="account-remove-list">
      <li v-for="account in accounts.filter(row => draft?.ids.includes(row.id))" :key="account.id" class="account-remove-label">
        {{ account.primaryRole?.name }} · {{ account.primaryRole?.serverId }} · {{ channelLabel(account.channel) }}
      </li>
    </ul>
    <p v-if="armAfterConfirm" class="batch-plan">{{ draft.dryRun ? '仅查看' : '占领空闲守卫坑' }} · 间隔 8 小时 5 分钟</p>
    <p v-if="draft.buy && draft.maxBuy > 0" class="batch-plan">每个角色最多购买 {{ draft.maxBuy }} 次，可能消费钻石。</p>
    <div class="account-editor-footer">
      <NButton @click="draft = null">取消</NButton>
      <NButton type="primary" :disabled="!currentDraft" @click="confirm"><template #icon><Play :size="15" /></template>{{ armAfterConfirm ? '确认开启定时' : '开始占领' }}</NButton>
    </div>
  </NModal>
</template>

<style scoped>
.gem-occupation-table { overflow-x: auto; }
.gem-occupation-table table { width: 100%; min-width: 28rem; border-collapse: collapse; }
.gem-occupation-table :is(th, td) { padding: 8px; text-align: left; border-bottom: 1px solid var(--ui-divider); vertical-align: top; }
.gem-occupation-table small { display: block; color: var(--ui-muted); }
.gem-occupation-table td p { margin-block: 4px; overflow-wrap: anywhere; }
</style>
