<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NInput, NModal, NSelect } from 'naive-ui'
import { FolderInput, Save } from '@lucide/vue'
import { applySavedSettings, isDirectLocalPaidField, isRetiredParameter, parameterSpecs, settingsBusy, settingsLoaded, settingsState, type SettingsSnapshot } from '../settings'
import type { TaskSpec } from '../types'

type ScopeTask = Pick<TaskSpec, 'key' | 'name'>
type Action = 'apply' | 'save'
type PresetResult = { settings: SettingsSnapshot; changedTasks: number }
type Target = { action: Action; revision: string | null; key: string | null; name: string; keys: string[] }
const props = defineProps<{ tasks: ScopeTask[]; blocked: boolean }>()
const emit = defineEmits<{ record: [name: string, state: 'success', detail: string] }>()
const native = isTauri()
const key = ref<string | null>(null), name = ref(''), pending = ref(false)
const error = ref(''), notice = ref('')
const confirmation = ref<Target | null>(null)
const choices = computed(() => Object.entries(settingsState.value.presets)
  .filter(([key]) => key.startsWith('parameters:'))
  .map(([value, preset]) => ({ value, label: preset.name })))
const preset = computed(() => choices.value.some(option => option.value === key.value) ? settingsState.value.presets[key.value!] : null)
const scopeKeys = computed(() => props.tasks.map(task => task.key))
const scopeId = computed(() => JSON.stringify(scopeKeys.value))
const applyMatches = computed(() => props.tasks.filter(task => {
  const row = preset.value?.params[task.key]
  return row && parameterSpecs[task.key]?.fields.some(field =>
    !isDirectLocalPaidField(task.key, field.name) && !isRetiredParameter(task.key, field.name) && Object.hasOwn(row, field.name))
}))
const saveMatches = computed(() => props.tasks.filter(task =>
  parameterSpecs[task.key]?.fields.some(field => !isRetiredParameter(task.key, field.name))))
const blocked = computed(() => !native || !settingsLoaded.value || settingsBusy.value || props.blocked || pending.value)
let alive = true
onBeforeUnmount(() => { alive = false })
watch([scopeId, key, name, preset, () => settingsState.value.revision, blocked], () => { confirmation.value = null }, { flush: 'sync' })

function submit(action: Action) {
  const matches = action === 'apply' ? applyMatches.value : saveMatches.value
  const label = action === 'apply' ? preset.value?.name : name.value.trim()
  if (blocked.value || !label || !matches.length) return
  if (action === 'save' && (new TextEncoder().encode(`parameters:${label}`).length > 256 || /[\u0000-\u001f\u007f-\u009f]/.test(label))) {
    error.value = '参数预设名称无效'
    return
  }
  error.value = ''; notice.value = ''
  const target = {
    action, revision: settingsState.value.revision, key: key.value, name: label,
    keys: [...scopeKeys.value],
  }
  if (action === 'save' && Object.hasOwn(settingsState.value.presets, `parameters:${label}`)) {
    confirmation.value = target
  } else {
    void commit(target)
  }
}

async function commit(target: Target | null) {
  if (blocked.value || !target || target.revision !== settingsState.value.revision
      || JSON.stringify(target.keys) !== scopeId.value || target.key !== key.value) return
  const operation = target.action === 'apply' ? '套用筛选参数' : '保存筛选参数预设'
  confirmation.value = null; pending.value = true; settingsBusy.value = true
  try {
    const { settings, changedTasks } = target.action === 'apply'
      ? await invoke<PresetResult>('apply_bulk_parameter_preset', { revision: target.revision, key: target.key, keys: target.keys })
      : await invoke<PresetResult>('save_bulk_parameter_preset', { revision: target.revision, name: target.name, keys: target.keys })
    applySavedSettings(settings, target.revision)
    if (!alive) return
    if (target.action === 'save') key.value = `parameters:${target.name}`
    notice.value = changedTasks === 0 ? '参数一致，无需修改' : target.action === 'apply'
      ? `已套用「${target.name}」：${changedTasks} 项任务参数已更新`
      : `已保存「${target.name}」：${changedTasks} 项任务参数已更新`
    emit('record', operation, 'success', notice.value)
  } catch (cause) {
    if (alive) error.value = typeof cause === 'string' ? cause : `${operation}未完成，请重新读取设置`
  } finally {
    settingsBusy.value = false
    pending.value = false
  }
}
</script>

<template>
  <section v-if="native" class="bulk-presets" aria-label="批量参数预设">
    <div class="bulk-controls">
      <NSelect v-model:value="key" :options="choices" clearable aria-label="选择批量参数预设" placeholder="批量参数预设" :disabled="blocked" />
      <NButton :disabled="blocked || !applyMatches.length" @click="submit('apply')">
        <template #icon><FolderInput :size="15" /></template>套用到筛选
      </NButton>
    </div>
    <div class="bulk-controls">
      <NInput v-model:value="name" aria-label="批量参数预设名称" placeholder="预设名称" :disabled="blocked" />
      <NButton :disabled="blocked || !saveMatches.length || !name.trim()" @click="submit('save')">
        <template #icon><Save :size="15" /></template>保存筛选为预设
      </NButton>
    </div>
    <p v-if="preset" class="bulk-scope">「{{ preset.name }}」匹配当前筛选的 {{ applyMatches.length }} 项任务</p>
    <p v-if="error" class="login-error" role="alert">{{ error }}</p>
    <p v-else-if="notice" role="status">{{ notice }}</p>
    <NModal v-if="confirmation" :show="true" preset="dialog" title="更新同名参数预设" positive-text="确认保存" negative-text="取消"
      :mask-closable="false" @update:show="show=>{if(!show)confirmation=null}" @positive-click="commit(confirmation)">
      <p>将 {{ saveMatches.length }} 项已保存的任务参数存入「{{ confirmation.name }}」。同名预设中筛选范围外的任务保持不变。</p>
      <ul class="bulk-confirm-tasks">
        <li v-for="task in saveMatches" :key="task.key">{{ task.name }}</li>
      </ul>
    </NModal>
  </section>
</template>

<style scoped>
.bulk-presets { display: flex; flex-wrap: wrap; gap: 8px 20px; padding: 12px 0; }
.bulk-controls { display: flex; flex: 0 1 350px; flex-wrap: wrap; align-items: center; gap: 8px; min-width: 0; }
.bulk-controls :is(.n-select,.n-input) { flex: 1 1 9ch; min-width: 0; }
.bulk-presets > p { flex-basis: 100%; overflow-wrap: anywhere; }
.bulk-scope { margin: 0; }
.bulk-confirm-tasks { max-height: 30vh; overflow: auto; padding-inline-start: 22px; overflow-wrap: anywhere; }
</style>
