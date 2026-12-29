<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NCheckbox, NInput, NSelect } from 'naive-ui'
import { FolderInput, Save } from '@lucide/vue'
import SettingsBackup from './SettingsBackup.vue'
import DiagnosticExport from './DiagnosticExport.vue'
import { applySavedSettings, settingsBusy, settingsLoaded, settingsState, type SettingsSnapshot } from '../settings'
import type { MigrationStatus } from '../types'

interface TransferSummary { accounts: number; files: number; generationChanged: boolean; originalDeviceMustRemainStopped: boolean; restartRequired: boolean }
const props = defineProps<{
  busyOperations?: boolean
  migrationStatus: MigrationStatus | null
  statusReady: boolean
  statusError: string
  refreshStatus: () => Promise<void>
}>()
const emit = defineEmits<{ record: [name: string, state: 'success' | 'error', detail: string]; invalidateStatus: [] }>()
const native = isTauri()
const transferSection = ref<HTMLElement | null>(null)
const mode = ref<'export' | 'import'>('export')
const password = ref(''), confirmation = ref(''), sourceStopped = ref(false)
const busy = ref(false), importCommitted = ref(false), error = ref(''), status = ref('')
const destinationStopped = ref(false)
const ready = computed(() => props.statusReady && props.migrationStatus !== null)
const hostBusy = computed(() => props.migrationStatus?.busy ?? false)
const paused = computed(() => props.migrationStatus?.paused ?? false)
const restartRequired = computed(() => importCommitted.value || !!props.migrationStatus?.restartRequired)
const holdError = computed(() => props.migrationStatus?.error ?? '')
const backupBusy=ref(false),diagnosticsBusy=ref(false)
const giftKey = ref<string | null>(null), giftBusy = ref(false), giftError = ref(''), giftNotice = ref('')
const giftDraft = ref<{ key: string; revision: string | null; codes: string } | null>(null)
const giftChoices = computed(() => Object.entries(settingsState.value.presets).flatMap(([value, preset]) => {
  const path = preset.params.giftcode?.codes_file
  return typeof path === 'string' && path.trim() ? [{ value, label: `${preset.name}（${value.startsWith('parameters:') ? '参数预设' : '日常方案'}）`, path }] : []
}))
const giftTarget = computed(() => giftChoices.value.find(row => row.value === giftKey.value))
const fileWorkBlocked=computed(()=>!!props.busyOperations || !ready.value || busy.value || hostBusy.value || paused.value || restartRequired.value || !!holdError.value)
const giftBlocked = computed(() => fileWorkBlocked.value || backupBusy.value || diagnosticsBusy.value || giftBusy.value || !settingsLoaded.value || settingsBusy.value)
let disposed = false
const passwordBytes = computed(() => new TextEncoder().encode(password.value).length)
const canSubmit = computed(() => native && ready.value && !hostBusy.value && !holdError.value && (!paused.value || mode.value === 'import') && !busy.value && !backupBusy.value && !diagnosticsBusy.value && !props.busyOperations && !restartRequired.value
  && !giftBusy.value && !giftDraft.value && sourceStopped.value && passwordBytes.value >= 12 && passwordBytes.value <= 1024 && !password.value.includes('\0')
  && (mode.value === 'import' || confirmation.value === password.value))
function clearSecrets() { password.value = ''; confirmation.value = '' }
watch(paused, () => {
  if (!busy.value) {
    clearSecrets(); sourceStopped.value = false; destinationStopped.value = false
  }
}, { flush: 'sync' })
function select(value: 'export' | 'import') {
  if (busy.value || giftBusy.value || hostBusy.value || restartRequired.value || holdError.value || (value === 'export' && paused.value)) return
  mode.value = value; clearSecrets(); sourceStopped.value = false; destinationStopped.value = false; error.value = ''; status.value = ''
}
function focusImport() {
  if (mode.value !== 'import') select('import')
  transferSection.value?.focus()
}
defineExpose({ focusImport })
watch([giftKey, () => settingsState.value.revision, mode, paused, restartRequired], () => {
  giftDraft.value = null; giftError.value = ''; giftNotice.value = ''
}, { flush: 'sync' })

async function pickPresetGiftFile() {
  const target = giftTarget.value
  if (disposed || !target || giftBlocked.value || mode.value !== 'export') return
  const key = target.value, revision = settingsState.value.revision
  const current = () => !disposed && mode.value === 'export' && !paused.value && !restartRequired.value
    && settingsLoaded.value && settingsState.value.revision === revision && giftKey.value === key
  giftBusy.value = true; giftError.value = ''; giftNotice.value = ''
  try {
    const codes = await invoke<string | null>('pick_gift_codes', { revision, codes: '' })
    if (!current() || codes === null) return
    if (typeof codes !== 'string' || !codes) throw '未读到有效礼包码'
    giftDraft.value = { key, revision, codes }
  } catch (cause) {
    if (current()) giftError.value = typeof cause === 'string' ? cause : '预设码表未能读取'
  } finally { giftBusy.value = false }
}

async function savePresetGiftFile() {
  const draft = giftDraft.value
  const target = giftTarget.value
  if (disposed || !draft || !target || giftBlocked.value || mode.value !== 'export' || draft.key !== target.value
    || draft.revision !== settingsState.value.revision) return
  giftBusy.value = true; settingsBusy.value = true; giftError.value = ''; giftNotice.value = ''
  try {
    const snapshot = await invoke<SettingsSnapshot>('save_gift_preset_codes', draft)
    applySavedSettings(snapshot, draft.revision)
    if (!disposed) {
      giftKey.value = null
      giftNotice.value = '预设码表已保存为文本'
    }
  } catch (cause) {
    if (!disposed && giftDraft.value === draft) giftError.value = typeof cause === 'string' ? cause : '预设码表未能保存'
  } finally { giftBusy.value = false; settingsBusy.value = false }
}

async function transfer() {
  if (disposed || !canSubmit.value) return
  const exporting = mode.value === 'export'
  busy.value = true; error.value = ''; status.value = ''; destinationStopped.value = false
  emit('invalidateStatus')
  try {
    const request = invoke<TransferSummary | null>(exporting ? 'export_migration_package' : 'import_migration_package',
      { input: { password: password.value, sourceStopped: true } })
    clearSecrets()
    const result = await request
    if (disposed) return
    sourceStopped.value = false
    if (result === null) { status.value = '已取消文件选择，未迁移数据。'; return }
    importCommitted.value ||= result.restartRequired
    status.value = `${exporting ? '加密迁移包已导出' : '迁移包已导入'}：${result.accounts} 个账号、${result.files} 个文件。交易记录随原数据保留。`
    emit('record', exporting ? '导出迁移包' : '导入迁移包', 'success', status.value)
  } catch (cause) {
    if (disposed) return
    sourceStopped.value = false
    // Host errors are already public messages; avoid copying provider/debug
    // objects, request arguments, passwords or native exception dumps.
    error.value = typeof cause === 'string' ? cause : '迁移未完成，请重新读取状态后操作。'
    emit('record', exporting ? '导出迁移包' : '导入迁移包', 'error', error.value)
  } finally {
    clearSecrets()
    await props.refreshStatus()
    if (!disposed) busy.value = false
  }
}
async function resume() {
  if (disposed || busy.value || giftBusy.value || backupBusy.value || diagnosticsBusy.value || hostBusy.value || !ready.value || !paused.value || restartRequired.value || !destinationStopped.value) return
  busy.value = true; error.value = ''; destinationStopped.value = false; sourceStopped.value = false; clearSecrets()
  emit('invalidateStatus')
  try { await invoke('migration_resume_device') }
  catch (cause) { if (!disposed) error.value = typeof cause === 'string' ? cause : '恢复本机未完成，本机继续暂停。' }
  finally { await props.refreshStatus(); if (!disposed) busy.value = false }
}
onBeforeUnmount(() => { disposed = true; clearSecrets() })
</script>

<template>
  <section v-if="native" ref="transferSection" tabindex="-1" class="settings-section" aria-label="跨设备迁移">
    <div class="section-title"><h2>跨设备迁移</h2><NButton :disabled="busy" @click="refreshStatus">重新读取迁移状态</NButton></div>
    <p>迁移账号、角色绑定、设置和完整交易记录。导入后，待核实交易继续保留。</p>
    <div class="parameter-actions">
      <NButton :disabled="busy || giftBusy || hostBusy || paused || restartRequired" :type="mode === 'export' ? 'primary' : 'default'" @click="select('export')">导出迁移包</NButton>
      <NButton :disabled="busy || giftBusy || hostBusy || restartRequired || !!holdError" :type="mode === 'import' ? 'primary' : 'default'" @click="select('import')">导入迁移包</NButton>
    </div>
    <p v-if="busyOperations" role="status">请先停止托管和批量任务，并断开游戏连接。</p>
    <template v-if="mode === 'export' && !paused && !restartRequired && settingsLoaded">
      <template v-if="giftChoices.length">
        <label>预设外置码表<NSelect v-model:value="giftKey" :options="giftChoices" :disabled="giftBlocked" clearable aria-label="预设外置码表" placeholder="选择预设" /></label>
        <dl v-if="giftTarget" class="details-list"><div><dt>原文件</dt><dd class="gift-file-path">{{ giftTarget.path }}</dd></div></dl>
        <div class="parameter-actions">
          <NButton :disabled="giftBlocked || !giftTarget" @click="pickPresetGiftFile"><template #icon><FolderInput :size="15" /></template>选择预设码表 TXT</NButton>
          <NButton v-if="giftDraft" :disabled="giftBlocked" @click="savePresetGiftFile"><template #icon><Save :size="15" /></template>保存到预设</NButton>
          <NButton v-if="giftDraft" :disabled="giftBusy" @click="giftDraft=null; giftError=''">取消预设草稿</NButton>
        </div>
        <NInput v-if="giftDraft" :value="giftDraft.codes" type="textarea" :rows="3" readonly aria-label="所选文件礼包码" />
      </template>
      <p v-if="giftNotice" role="status">{{ giftNotice }}</p>
      <p v-if="giftError" class="login-error" role="alert">{{ giftError }}</p>
    </template>
    <template v-if="!restartRequired && (!paused || mode === 'import')">
      <label>迁移密码<NInput v-model:value="password" type="password" autocomplete="new-password" :maxlength="1024" :disabled="busy || busyOperations" aria-label="迁移密码" placeholder="12 至 1024 字节" /></label>
      <label v-if="mode === 'export'">确认密码<NInput v-model:value="confirmation" type="password" autocomplete="new-password" :maxlength="1024" :disabled="busy || busyOperations" aria-label="确认迁移密码" /></label>
      <NCheckbox v-model:checked="sourceStopped" :disabled="busy || busyOperations">已停止原设备的角色任务，迁移完成前不再启用</NCheckbox>
      <div class="parameter-actions"><NButton :disabled="!canSubmit" :loading="busy" @click="transfer">{{ mode === 'export' ? '选择位置并加密导出' : '选择迁移包并导入' }}</NButton></div>
    </template>
    <template v-if="paused && !restartRequired">
      <p role="status">本机处于迁移暂停。导出后继续使用接收设备时，保持本机暂停。</p>
      <p v-if="mode === 'import' && !holdError" role="status">回迁仅接受与本机上次导出匹配的数据。导入并重启后，本机仍保持暂停。</p>
      <NCheckbox v-model:checked="destinationStopped" :disabled="busy || hostBusy">已停止接收设备的角色任务，准备改回本机运行</NCheckbox>
      <div class="parameter-actions"><NButton :disabled="busy || backupBusy || diagnosticsBusy || hostBusy || !ready || !destinationStopped" @click="resume">恢复本机运行</NButton></div>
    </template>
    <p v-if="restartRequired" role="status">导入完成。关闭并重新打开应用后核对本机状态；发送迁移包的设备继续保持停用。</p>
    <p v-if="status" role="status">{{ status }}</p>
    <p v-if="error || statusError || holdError" class="login-error" role="alert">{{ error || statusError || holdError }}</p>
  </section>
  <SettingsBackup v-if="native" :blocked="fileWorkBlocked || giftBusy || diagnosticsBusy" @busy="v=>backupBusy=v" @record="(name,state,detail)=>emit('record',name,state,detail)"/>
  <DiagnosticExport v-if="native" :blocked="fileWorkBlocked || giftBusy || backupBusy" @busy="v=>diagnosticsBusy=v" @record="(name,state,detail)=>emit('record',name,state,detail)"/>
</template>

<style scoped>
.gift-file-path { overflow-wrap: anywhere; }
</style>
