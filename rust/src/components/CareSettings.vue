<script setup lang="ts">
import { computed, defineAsyncComponent, onBeforeUnmount, onMounted, ref } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NDrawer, NDrawerContent, NInput, NInputNumber, NSelect, NSwitch, NTabs, NTabPane } from 'naive-ui'
import { History, Save, RefreshCw, RotateCcw } from '@lucide/vue'
import CareRuntime from './CareRuntime.vue'
import { careRuntime } from '../care-runtime'
import { settingsState, settingsError, settingsLoaded, applySavedSettings, cloneSettings, type SettingsSnapshot } from '../settings'
import { accountStore, accountLabel } from '../accounts'
import { careSections, readCare, writeCare } from '../care-fields'

const props = defineProps<{ legacyArchiveBlockedReason?: string; migrationBlocked?: boolean }>()
const emit = defineEmits<{ record: [name: string, state: 'success' | 'warning' | 'error', detail: string]; refreshMigration: [] }>()
const CareHistory = defineAsyncComponent(() => import('./CareHistory.vue'))
const LegacyExecutionHistory = defineAsyncComponent(() => import('./LegacyExecutionHistory.vue'))
const scope = ref<string>('global')
const draft = ref<Record<string, unknown>>(cloneSettings(settingsState.value.care))
const revision = ref(settingsState.value.revision)
const profileKey = ref<string | null>(null)
const ready = ref(false)
const pending = ref(false)
const planWritable = computed(() => isTauri() && ready.value && settingsLoaded.value && !pending.value && !props.migrationBlocked)
const error = ref('')
const historySearch = ref<string | null>(null)
const historyView = ref<'native' | 'legacy'>('native')
const listText = ref<Record<string, string>>({})
let request = 0
function openHistory(search = '') {
  historyView.value = 'native'
  historySearch.value = search
}
const options = computed(() => [{ label: '全局默认方案', value: 'global' }, ...accountStore.value.accounts.filter(row => row.primaryRole).map(row => ({ label: `${accountLabel(row)} · ${row.primaryRole!.serverId}`, value: row.id }))])
function syncLists() {
  listText.value = {}
  for (const section of careSections) for (const field of section.fields) if (field.kind === 'names' || field.kind === 'ids') {
    const value = readCare(draft.value, field.path); listText.value[field.path] = Array.isArray(value) ? value.join('\n') : ''
  }
}
async function load(value = scope.value) {
  const token = ++request; scope.value = value; pending.value = true; error.value = ''
  ready.value = false
  try {
    const profile = isTauri()
      ? await invoke<{ revision: string | null; profileKey: string | null; value: Record<string, unknown> }>('care_profile', { accountId: value === 'global' ? null : value })
      : { revision: settingsState.value.revision, profileKey: null, value: cloneSettings(settingsState.value.care) }
    if (token !== request) return
    draft.value = profile.value; revision.value = profile.revision; profileKey.value = profile.profileKey; ready.value = true; syncLists()
  } catch (cause) { if (token === request) error.value = typeof cause === 'string' ? cause : '方案读取失败' }
  finally { if (token === request) pending.value = false }
}
async function save() {
  if (!planWritable.value) return
  const token = request
  const sharedRevision = settingsState.value.revision
  const value = cloneSettings(draft.value)
  for (const section of careSections) for (const field of section.fields) if (field.kind === 'names' || field.kind === 'ids') {
    const lines = (listText.value[field.path] || '').split(/\r?\n/).filter(line => line.trim())
    writeCare(value, field.path, field.kind === 'ids' ? lines.map(line => /^[1-9]\d*$/.test(line) ? Number(line) : line) : lines)
  }
  pending.value = true; error.value = ''
  try {
    const snapshot = await invoke<SettingsSnapshot>('save_care_profile', { revision: revision.value, accountId: scope.value === 'global' ? null : scope.value, profileKey: profileKey.value, value })
    applySavedSettings(snapshot, sharedRevision)
    if (token !== request) return
    revision.value = snapshot.revision; draft.value = value
    emit('record', '保存托管方案', 'success', '设置已保存，托管未启动')
    await careRuntime.refresh()
  } catch (cause) { if (token === request) error.value = typeof cause === 'string' ? cause : '方案保存失败' }
  finally { if (token === request) pending.value = false }
}
async function inherit() {
  if (!planWritable.value || scope.value === 'global') return
  const token = request
  const sharedRevision = settingsState.value.revision
  pending.value = true; error.value = ''
  try {
    const snapshot = await invoke<SettingsSnapshot>('clear_care_profile', { revision: revision.value, accountId: scope.value, profileKey: profileKey.value })
    applySavedSettings(snapshot, sharedRevision)
    if (token !== request) return
    revision.value = snapshot.revision; draft.value = cloneSettings(snapshot.care); syncLists()
    emit('record', '恢复全局方案', 'success', '该账号已使用全局方案')
    await careRuntime.refresh()
  } catch (cause) { if (token === request) error.value = typeof cause === 'string' ? cause : '方案保存失败' }
  finally { if (token === request) pending.value = false }
}
onMounted(() => { void load() })
onBeforeUnmount(() => { request++ })
</script>

<template>
  <section class="care-preferences">
    <div class="care-toolbar"><NSelect :value="scope" :options="options" :disabled="pending" aria-label="托管方案范围" @update:value="load" /><NButton quaternary circle aria-label="重新读取托管方案" :disabled="pending" @click="load()"><template #icon><RefreshCw :size="16" /></template></NButton><NButton v-if="scope !== 'global'" :disabled="!planWritable" @click="inherit"><template #icon><RotateCcw :size="15" /></template>使用全局</NButton><NButton :disabled="!isTauri()" @click="openHistory()"><template #icon><History :size="15" /></template>托管执行历史</NButton></div>
    <div class="setting-row"><strong>并发账号</strong><NInputNumber :value="draft.concurrency as number" :min="1" :max="12" :precision="0" :disabled="pending" class="concurrency" @update:value="value => draft.concurrency = value" /></div>
    <NTabs type="line" animated :tabs-padding="0">
      <NTabPane v-for="section in careSections" :key="section.key" :name="section.key" :tab="section.title">
        <div class="care-fields">
          <div v-for="field in section.fields" :key="field.path" class="care-field" :class="{ binary: field.kind === 'bool' }">
            <label>{{ field.label }}</label>
            <NSwitch v-if="field.kind === 'bool'" :value="readCare(draft, field.path) === true" :disabled="pending" :aria-label="field.label" @update:value="value => writeCare(draft, field.path, value)" />
            <NInputNumber v-else-if="field.kind === 'int' || field.kind === 'number'" :value="readCare(draft, field.path) as number" :min="field.min" :max="field.max" :precision="field.kind === 'int' ? 0 : undefined" :disabled="pending" :aria-label="field.label" @update:value="value => writeCare(draft, field.path, value)" />
            <NSelect v-else-if="field.kind === 'choice'" :value="readCare(draft, field.path) as string" :options="field.options" :disabled="pending" :aria-label="field.label" @update:value="value => writeCare(draft, field.path, value)" />
            <NSelect v-else-if="field.kind === 'tiers'" multiple :value="readCare(draft, field.path) as number[]" :options="[{ value: 3, label: '高级' }, { value: 2, label: '中级' }, { value: 1, label: '初级' }]" :disabled="pending" :aria-label="field.label" @update:value="value => writeCare(draft, field.path, value)" />
            <NInput v-else-if="field.kind === 'names' || field.kind === 'ids'" v-model:value="listText[field.path]" type="textarea" :autosize="{ minRows: 2, maxRows: 5 }" :placeholder="field.label" :disabled="pending" :aria-label="field.label" />
            <NInput v-else :value="readCare(draft, field.path) as string" :placeholder="field.kind === 'clock' ? 'HH:MM' : field.label" :disabled="pending" :aria-label="field.label" @update:value="value => writeCare(draft, field.path, value)" />
          </div>
        </div>
      </NTabPane>
    </NTabs>
    <p v-if="error || settingsError" class="login-error" role="alert">{{ error || settingsError }}</p>
    <CareRuntime :editing="pending" :migration-blocked="migrationBlocked" @record="(name, state, detail) => emit('record', name, state, detail)" @history="openHistory" />
    <div class="care-footer"><span>编辑已保存方案</span><div><NButton :disabled="pending" @click="load()">取消更改</NButton><NButton type="primary" :disabled="!planWritable" :loading="pending" @click="save"><template #icon><Save :size="15" /></template>保存方案</NButton></div></div>
    <NDrawer :show="historySearch !== null" width="min(900px,100vw)" @update:show="value=>{if(!value) historySearch=null}">
      <NDrawerContent title="托管执行历史" closable>
        <template v-if="historySearch !== null">
          <div class="segmented history-view-switch" role="group" aria-label="托管记录来源">
            <button type="button" :class="{selected:historyView==='native'}" :aria-pressed="historyView==='native'" @click="historyView='native'">本版记录</button>
            <button type="button" :class="{selected:historyView==='legacy'}" :aria-pressed="historyView==='legacy'" @click="historyView='legacy'">旧版记录</button>
          </div>
          <CareHistory v-if="historyView === 'native'" :key="historySearch" :initial-search="historySearch" />
          <LegacyExecutionHistory v-else :archive-blocked-reason="props.legacyArchiveBlockedReason" @refresh-migration="emit('refreshMigration')" />
        </template>
      </NDrawerContent>
    </NDrawer>
  </section>
</template>
