<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NSwitch, NSelect, NInput, NModal } from 'naive-ui'
import { Save, FolderInput, Play, RefreshCw, RotateCcw, Trash2, Undo2 } from '@lucide/vue'
import { accountStore, accountStoreError, applyAccountSnapshot } from '../accounts'
import { settingsState, settingsError, settingsLoaded, settingsBusy, loadSettings, applySavedSettings, saveWorkspace, setFullApproval, type SettingsSnapshot } from '../settings'
import type { AccountStoreSnapshot } from '../types'

const props=defineProps<{dailyPresetBlocked?:boolean;migrationBlocked?:boolean;android?:boolean;canRunPreset?:(key:string)=>boolean;presetRunError?:string;fullApprovalBusy?:boolean}>()
const emit = defineEmits<{ record: [name: string, state: 'success' | 'warning' | 'error' | 'info', detail: string]; openTransfer: []; runPreset: [key:string]; toggleFullApproval: [enabled: boolean] }>()
const dense = ref(settingsState.value.workspace.dense)
const autoReconnect = ref(settingsState.value.workspace.autoReconnect)
let workspaceBase = { ...settingsState.value.workspace }
const revision = ref(settingsState.value.revision)
const pending = ref(false)
const error = ref('')
const preset = ref<string | null>(null)
const dailyOptions=computed(()=>Object.entries(settingsState.value.presets).filter(([key])=>!key.startsWith('parameters:')).map(([value,row])=>({value,label:row.name})))
const chosenDaily=computed(()=>dailyOptions.value.find(row=>row.value===preset.value))
const presetName = ref('')
const removePreset = ref(false)
const removeRevision = ref<string | null>(null)
const removeKey=ref<string|null>(null)
const undo=computed(()=>settingsState.value.dailyPresetUndo)
const settingsWritesBlocked=computed(()=>!isTauri()||!settingsLoaded.value||settingsBusy.value||pending.value||props.migrationBlocked)
const dailyBlocked=computed(()=>settingsWritesBlocked.value||props.dailyPresetBlocked)
const canImportLegacyPresets = computed(() => !props.android && !!settingsState.value.taskSource)
const firstLegacyAttach = computed(() => isTauri() && !props.android && settingsLoaded.value
  && !settingsState.value.taskSource && (settingsState.value.firstLegacyAttach ?? settingsState.value.revision === null) && !accountStoreError.value
  && accountStore.value.revision === null && accountStore.value.accounts.length === 0)
const attachPending = ref(false)
const attachNotice = ref('')
const attachedLegacySource = computed(() => isTauri() && !props.android && settingsLoaded.value
  && settingsState.value.taskSource === 'legacy'
  && !!settingsState.value.revision && !accountStoreError.value && !!accountStore.value.revision)
const caretakerAvailable = ref(false)
const canImportCaretaker = computed(() => attachedLegacySource.value && caretakerAvailable.value)
const caretakerTarget = ref<{ settingsRevision: string; accountRevision: string } | null>(null)
const caretakerPending = ref(false)
const undoTarget=ref<{revision:string;name:string;changedTasks:number}|null>(null)
const resetTarget=ref<{revision:string|null}|null>(null)
const resetNotice=ref('')
let alive=true
watch([()=>settingsState.value.revision,()=>undo.value?.name,()=>undo.value?.changedTasks,dailyBlocked],()=>{undoTarget.value=null},{flush:'sync'})
watch([()=>settingsState.value.revision,dailyBlocked],()=>{resetTarget.value=null},{flush:'sync'})
watch([()=>settingsState.value.revision,()=>accountStore.value.revision,canImportCaretaker,settingsWritesBlocked],
  ()=>{caretakerTarget.value=null},{flush:'sync'})
watch([attachedLegacySource,()=>settingsState.value.revision,()=>accountStore.value.revision,()=>props.migrationBlocked],
  async ([attached, , , blocked], _, onCleanup) => {
    let current = true
    onCleanup(() => { current = false })
    caretakerAvailable.value = false
    if (!attached || blocked) return
    try {
      const available = await invoke<boolean>('legacy_caretaker_available')
      if (current && alive) caretakerAvailable.value = available === true
    } catch { /* The import action stays unavailable when its source cannot be resolved. */ }
  }, { immediate: true })
watch([()=>settingsState.value.revision,preset,settingsWritesBlocked],()=>{if(!pending.value)removePreset.value=false},{flush:'sync'})
function syncWorkspace(snapshot: SettingsSnapshot, preserveEdits = false) {
  if (!preserveEdits || dense.value === workspaceBase.dense) dense.value = snapshot.workspace.dense
  if (!preserveEdits || autoReconnect.value === workspaceBase.autoReconnect) autoReconnect.value = snapshot.workspace.autoReconnect
  workspaceBase = { ...snapshot.workspace }; revision.value = snapshot.revision
}
function acceptPreset(snapshot: SettingsSnapshot, sourceRevision: string | null) { applySavedSettings(snapshot, sourceRevision); syncWorkspace(snapshot, true) }
const fullApproval = computed(() => settingsState.value.workspace.fullApproval === true)
const fullApprovalSwitching = ref(false)
async function onToggleFullApproval(next: boolean) {
  if (!isTauri() || fullApprovalSwitching.value || props.fullApprovalBusy || settingsBusy.value) return
  error.value = ''
  fullApprovalSwitching.value = true
  try {
    await setFullApproval(next, settingsState.value.revision)
    if (!alive) return
    const msg = next ? '已开启完全审批模式：默认放行拦截，仍保留流水记账' : '已切回严格审批模式'
    emit('record', '完全审批模式', next ? 'warning' : 'info', msg)
  } catch (cause) {
    if (alive) error.value = typeof cause === 'string' ? cause : cause instanceof Error ? cause.message : '完全审批模式切换失败'
  } finally {
    fullApprovalSwitching.value = false
  }
}
async function refresh() { await loadSettings(); if (settingsLoaded.value) syncWorkspace(settingsState.value) }
async function save() {
  if (settingsWritesBlocked.value) return
  if (revision.value !== settingsState.value.revision) { error.value = '设置已变化，请重新读取'; return }
  const submitted = { dense: dense.value, autoReconnect: autoReconnect.value }
  error.value = ''
  try {
    await saveWorkspace(submitted, settingsState.value.selected)
    if (!alive) return
    workspaceBase = submitted
    syncWorkspace(settingsState.value, true)
    emit('record', '保存设置', 'success', '工作区设置已保存')
  } catch (cause) { if (alive) error.value = typeof cause === 'string' ? cause : '设置保存失败' }
}
async function attachLegacyWorkspace() {
  if (!firstLegacyAttach.value || settingsWritesBlocked.value) return
  const settingsRevision = settingsState.value.revision
  const accountRevision = accountStore.value.revision
  attachPending.value = true; settingsBusy.value = true; error.value = ''; attachNotice.value = ''
  try {
    const result = await invoke<{ accounts: AccountStoreSnapshot; settings: SettingsSnapshot } | null>('attach_legacy_workspace', { settingsRevision })
    if (result === null) {
      if (alive) attachNotice.value = '已取消接入。'
      return
    }
    const { accounts, settings } = result
    const currentSettings = settingsState.value.revision
    const currentAccounts = accountStore.value.revision
    if ((currentSettings !== settingsRevision && currentSettings !== settings.revision)
      || (currentAccounts !== accountRevision && currentAccounts !== accounts.revision)) {
      throw '账号或设置已更新，请重新读取当前资料'
    }
    applySavedSettings(settings, settingsRevision)
    applyAccountSnapshot(accounts)
    if (!alive) return
    syncWorkspace(settings)
    const issues = settings.issues.length
    attachNotice.value = `已接入 ${accounts.accounts.length} 个账号及旧版设置${issues ? `，${issues} 项参数待检查` : ''}。`
    emit('record', '接入旧版数据', issues ? 'warning' : 'success', attachNotice.value)
  } catch (cause) { if (alive) error.value = typeof cause === 'string' ? cause : '旧版数据接入未完成' }
  finally { settingsBusy.value = false; attachPending.value = false }
}
async function importSettings(presetsOnly: boolean) {
  if (props.android || settingsWritesBlocked.value || (presetsOnly && !canImportLegacyPresets.value)) return
  pending.value = true; settingsBusy.value = true; error.value = ''; attachNotice.value = ''
  const revision = settingsState.value.revision
  try {
    const snapshot = await invoke<SettingsSnapshot | null>(presetsOnly ? 'import_legacy_presets' : 'import_legacy_settings', { revision })
    if (!snapshot) {
      if (alive && presetsOnly) attachNotice.value = '已取消导入预设。'
      return
    }
    applySavedSettings(snapshot, revision)
    if (!alive) return
    syncWorkspace(snapshot, presetsOnly)
    const issues = snapshot.issues.length
    if (presetsOnly) {
      if (snapshot.revision === revision) {
        attachNotice.value = '没有新增预设，现有预设已保留。'
        return
      }
      attachNotice.value = `已导入旧版预设${issues ? `，${issues} 项参数待检查` : ''}。`
      emit('record', '只导入旧版预设', issues ? 'warning' : 'success', attachNotice.value)
    } else {
      emit('record', '导入旧设置', issues ? 'warning' : 'success', `导入完成，${issues} 项参数待检查，原文件未改动`)
    }
  } catch (cause) { if (alive) error.value = typeof cause === 'string' ? cause : '导入失败' }
  finally { settingsBusy.value = false; pending.value = false }
}
function confirmCaretakerImport() {
  const settingsRevision = settingsState.value.revision
  const accountRevision = accountStore.value.revision
  if (canImportCaretaker.value && !settingsWritesBlocked.value && settingsRevision && accountRevision) {
    caretakerTarget.value = { settingsRevision, accountRevision }
  }
}
async function importCaretaker() {
  const target = caretakerTarget.value
  if (!target || !canImportCaretaker.value || settingsWritesBlocked.value
      || target.settingsRevision !== settingsState.value.revision
      || target.accountRevision !== accountStore.value.revision) return
  caretakerPending.value = true; settingsBusy.value = true; error.value = ''; attachNotice.value = ''
  try {
    const enabled = await invoke<boolean>('import_legacy_caretaker', target)
    if (typeof enabled !== 'boolean') throw '未能确认旧托管记录已导入'
    if (!alive) return
    caretakerAvailable.value = false
    attachNotice.value = enabled ? '已补导入旧托管记录。已保留启用状态，当前未启动托管。'
      : '已补导入旧托管记录。托管仍处于停用状态。'
    emit('record', '补导入旧托管记录', 'success', attachNotice.value)
  } catch (cause) { if (alive) error.value = typeof cause === 'string' ? cause : '旧托管记录补导入未完成' }
  finally { settingsBusy.value = false; caretakerPending.value = false }
}
async function applyPreset() {
  if (dailyBlocked.value || !chosenDaily.value) return
  pending.value = true; error.value = ''
  const revision = settingsState.value.revision
  try {
    const snapshot = await invoke<SettingsSnapshot>('apply_task_preset', { revision, key: chosenDaily.value.value, parametersOnly: true })
    acceptPreset(snapshot, revision)
    if (alive) emit('record', '套用预设', 'success', '已保存参数，保留任务勾选，未执行任务')
  } catch (cause) { if (alive) error.value = typeof cause === 'string' ? cause : '预设保存失败' }
  finally { pending.value = false }
}
async function savePreset() {
  if (settingsWritesBlocked.value || !presetName.value.trim()) return
  pending.value = true; error.value = ''
  const revision = settingsState.value.revision
  try { const snapshot = await invoke<SettingsSnapshot>('save_task_preset', { revision, name: presetName.value.trim() }); acceptPreset(snapshot, revision); presetName.value = ''; emit('record', '保存预设', 'success', '已保存当前任务选择和参数') }
  catch (cause) { error.value = typeof cause === 'string' ? cause : '预设保存失败' }
  finally { pending.value = false }
}
function confirmUndo(){
  const source=settingsState.value.revision,entry=undo.value
  if(dailyBlocked.value||!source||!entry||!entry.name||!Number.isSafeInteger(entry.changedTasks)||entry.changedTasks<1)return
  undoTarget.value={revision:source,name:entry.name,changedTasks:entry.changedTasks}
}
async function revertPreset(){
  const target=undoTarget.value
  if(dailyBlocked.value||!target||target.revision!==settingsState.value.revision||target.name!==undo.value?.name||target.changedTasks!==undo.value?.changedTasks)return
  undoTarget.value=null;pending.value=true;error.value=''
  try{
    const snapshot=await invoke<SettingsSnapshot>('revert_daily_preset',{revision:target.revision})
    applySavedSettings(snapshot,target.revision)
    if(!alive)return
    syncWorkspace(snapshot,true)
    emit('record','撤销上次参数套用','success',`已恢复 ${target.changedTasks} 项任务的参数，保留当前任务勾选`)
  }catch(cause){if(alive)error.value=typeof cause==='string'?cause:'未能确认撤销结果，请重新读取设置'}
  finally{pending.value=false}
}
function confirmReset(){
  if(dailyBlocked.value)return
  error.value='';resetNotice.value=''
  resetTarget.value={revision:settingsState.value.revision}
}
async function resetParameters(){
  const target=resetTarget.value
  if(!target||dailyBlocked.value||target.revision!==settingsState.value.revision)return
  resetTarget.value=null;pending.value=true;settingsBusy.value=true
  try{
    const {settings,changedTasks}=await invoke<{settings:SettingsSnapshot;changedTasks:number}>('reset_task_parameter_defaults',{revision:target.revision})
    applySavedSettings(settings,target.revision)
    if(!alive)return
    syncWorkspace(settings,true)
    resetNotice.value=changedTasks ? `已恢复 ${changedTasks} 项任务的默认参数` : '任务参数已经是默认值'
    if(changedTasks)emit('record','恢复默认任务参数','success',resetNotice.value)
  }catch(cause){if(alive)error.value=typeof cause==='string'?cause:'未能确认恢复结果，请重新读取设置'}
  finally{settingsBusy.value=false;pending.value=false}
}
async function deletePreset() {
  const target=chosenDaily.value
  if (!removePreset.value || settingsWritesBlocked.value || !target || target.value!==removeKey.value
      || removeRevision.value!==settingsState.value.revision) return
  pending.value = true; error.value = ''
  const revision = removeRevision.value
  try { const snapshot = await invoke<SettingsSnapshot>('delete_task_preset', { revision, key: target.value }); acceptPreset(snapshot, revision); preset.value = null; removePreset.value = false; emit('record', '删除预设', 'success', '预设已删除') }
  catch (cause) { error.value = typeof cause === 'string' ? cause : '预设删除失败' }
  finally { pending.value = false }
}
onMounted(() => { void refresh() })
onBeforeUnmount(()=>{alive=false})
</script>

<template>
  <section class="settings-section"><div class="section-title"><h2>工作区</h2><NButton quaternary circle aria-label="重新读取设置" :disabled="pending || settingsBusy" @click="refresh"><template #icon><RefreshCw :size="16" /></template></NButton></div>
    <div class="setting-row"><div><strong>完全审批模式（自动放行）</strong><p>开启后默认放行消费确认、消费限额、活动预览令牌与免费任务只读默认，不再反复弹窗拦截（仍保留钻石流水记账与防顶号保护）。</p></div><NSwitch :value="fullApproval" aria-label="完全审批模式（自动放行）" :disabled="!isTauri() || fullApprovalSwitching || fullApprovalBusy || settingsBusy" @update:value="onToggleFullApproval" /></div>
    <div class="setting-row"><strong>紧凑列表</strong><NSwitch v-model:value="dense" aria-label="紧凑列表" /></div>
    <div class="setting-row"><strong>断线自动重连</strong><NSwitch v-model:value="autoReconnect" aria-label="断线自动重连" /></div>
    <div class="parameter-actions">
      <NButton type="primary" :loading="settingsBusy" :disabled="settingsWritesBlocked" @click="save"><template #icon><Save :size="15" /></template>保存</NButton>
    </div>
    <div v-if="settingsLoaded && settingsState.taskSource === 'local'" class="setting-row"><strong>资料来源</strong><span>本机工作区</span></div>
  </section>
  <section class="settings-section"><h2>日常预设</h2><div class="preset-controls"><NSelect v-model:value="preset" aria-label="选择日常预设" placeholder="选择预设" :options="dailyOptions" /><NButton :disabled="!chosenDaily || dailyBlocked" :loading="pending" @click="applyPreset">套用</NButton><NButton quaternary circle aria-label="删除所选预设" :disabled="!chosenDaily || settingsWritesBlocked" @click="removeKey = preset; removeRevision = settingsState.revision; removePreset = true"><template #icon><Trash2 :size="15" /></template></NButton></div><div class="preset-controls preset-create"><NInput v-model:value="presetName" placeholder="新预设名称" /><NButton :disabled="!presetName.trim() || settingsWritesBlocked" :loading="pending" @click="savePreset"><template #icon><Save :size="15" /></template>另存预设</NButton></div>
    <div v-if="canRunPreset" class="parameter-actions">
      <NButton :disabled="!chosenDaily || dailyBlocked || !canRunPreset(chosenDaily.value)" @click="chosenDaily && emit('runPreset', chosenDaily.value)">
        <template #icon><Play :size="15" /></template>套用并跑全流程
      </NButton>
    </div>
    <p v-if="presetRunError" role="alert">{{ presetRunError }}</p>
    <div v-if="undo" class="preset-controls preset-create"><NButton :disabled="dailyBlocked||!settingsState.revision" @click="confirmUndo"><template #icon><Undo2 :size="15"/></template>撤销上次参数套用</NButton></div>
  </section>
  <section class="settings-section"><h2>任务参数</h2>
    <NButton :disabled="dailyBlocked" @click="confirmReset"><template #icon><RotateCcw :size="15"/></template>全部恢复默认</NButton>
    <p v-if="resetNotice" role="status">{{ resetNotice }}</p>
  </section>
  <section class="settings-section">
    <h2>{{ android ? '迁移设置' : '旧版设置' }}</h2>
    <NButton v-if="android" :disabled="!isTauri()" @click="emit('openTransfer')"><template #icon><FolderInput :size="16" /></template>从其他设备迁入</NButton>
    <div v-else class="parameter-actions">
      <NButton v-if="firstLegacyAttach" type="primary" :disabled="settingsWritesBlocked" :loading="attachPending" @click="attachLegacyWorkspace"><template #icon><FolderInput :size="16" /></template>接入旧版数据</NButton>
      <NButton v-if="settingsState.taskSource === 'local'" :disabled="!isTauri()" @click="emit('openTransfer')"><template #icon><FolderInput :size="16" /></template>导入迁移包</NButton>
      <NButton v-else :disabled="settingsWritesBlocked" :loading="pending" @click="importSettings(false)"><template #icon><FolderInput :size="16" /></template>导入旧版设置</NButton>
      <NButton v-if="canImportLegacyPresets" :disabled="settingsWritesBlocked" :loading="pending" @click="importSettings(true)"><template #icon><FolderInput :size="16" /></template>只导入旧版预设</NButton>
      <NButton v-if="canImportCaretaker" :disabled="settingsWritesBlocked" :loading="caretakerPending" @click="confirmCaretakerImport"><template #icon><FolderInput :size="16" /></template>补导入旧托管记录</NButton>
    </div>
    <p v-if="attachNotice" role="status">{{ attachNotice }}</p>
  </section>
  <p v-if="error || settingsError" class="login-error" role="alert">{{ error || settingsError }}</p>
  <section v-if="settingsState.issues.length" class="settings-section"><h2>待检查参数</h2><p v-for="issue in settingsState.issues" :key="issue" class="settings-issue">{{ issue }}</p></section>
  <NModal v-if="caretakerTarget" :show="true" preset="dialog" title="补导入旧托管记录" positive-text="确认补导入" negative-text="取消"
    :mask-closable="false" @update:show="v=>{if(!v)caretakerTarget=null}" @positive-click="importCaretaker">
    <p>从已接入的旧目录读取托管进度和原启用状态。不会覆盖本机已有托管记录，也不会立即启动托管。</p>
  </NModal>
  <NModal v-model:show="removePreset" preset="dialog" title="删除预设" positive-text="删除" negative-text="取消" :loading="pending" @positive-click="deletePreset"><p>{{ preset && settingsState.presets[preset]?.name }}</p></NModal>
  <NModal v-if="undoTarget" :show="true" preset="dialog" title="撤销上次参数套用" positive-text="确认撤销" negative-text="取消"
    :mask-closable="false" @update:show="v=>{if(!v)undoTarget=null}" @positive-click="revertPreset">
    <p>恢复套用「{{undoTarget.name}}」之前的 {{undoTarget.changedTasks}} 项任务参数；保留当前任务勾选。</p>
    <p>其中任一项后来改过，整次撤销将取消。</p>
  </NModal>
  <NModal v-if="resetTarget" :show="true" preset="dialog" title="恢复默认任务参数" positive-text="确认恢复" negative-text="取消"
    :mask-closable="false" @update:show="v=>{if(!v)resetTarget=null}" @positive-click="resetParameters">
    <p>将所有已迁移的任务参数恢复为当前工作台默认值，保留任务勾选、预设和托管方案。不会执行任务。</p>
    <p>派遣默认最多 3 单，关闭自动刷新和钻刷不限额，遇到付费刷新即停止。</p>
  </NModal>
</template>
