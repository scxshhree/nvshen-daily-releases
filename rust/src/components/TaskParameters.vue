<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NInput, NInputNumber, NSelect, NSwitch } from 'naive-ui'
import { FolderInput, Save, RotateCcw } from '@lucide/vue'
import { parameterSpecs, isDirectLocalPaidField, isRetiredParameter, settingsState, settingsLoaded, settingsBusy, applySettings, cloneSettings, type SettingsSnapshot } from '../settings'
import { guildsecretBossOptions } from '../guildsecret-bosses'
import DispatchOrderPicker from './DispatchOrderPicker.vue'
import HotelDateEditor from './HotelDateEditor.vue'
import LabyrinthMerchant from './LabyrinthMerchant.vue'
import ShopPlanEditor from './ShopPlanEditor.vue'
import TaskParameterPresets from './TaskParameterPresets.vue'
import type { LoginSnapshot } from '../types'

const props = defineProps<{ taskKey: string;session?:LoginSnapshot|null;editorOwner?:string;queryBlocked?:boolean;migrationBlocked?:boolean }>()
const emit = defineEmits<{ record: [name: string, state: 'success' | 'warning' | 'error', detail: string]; shopPending:[value:boolean] }>()
defineSlots<{ 'save-action'?: (scope: { save: () => Promise<string | null | undefined>; writable: boolean }) => unknown }>()
const spec = computed(() => {
  const original = parameterSpecs[props.taskKey]
  if (!original || props.taskKey === 'guildrace') return undefined
  return { ...original, fields: original.fields.filter(field => !isRetiredParameter(props.taskKey, field.name)) }
})
const shopKey=computed(()=>props.taskKey==='blackshop'||props.taskKey==='exchange'?props.taskKey:null)
const fields = computed(() => (spec.value?.fields || []).filter(field =>
  !isDirectLocalPaidField(props.taskKey, field.name) || settingsState.value.taskSource === 'local',
).map(field => {
  if (props.taskKey === 'donate' && field.name === 'do_donate') return { ...field, label: '金币捐献（20000 金币）' }
  if (props.taskKey === 'date' && (field.name === 'times' || field.name === 'plot')) return { ...field, label: `单档${field.label}` }
  if (props.taskKey === 'battlepass' && field.name === 'unlock_profitable' && settingsState.value.taskSource !== 'legacy') return { ...field, default: false }
  if (props.taskKey === 'giftcode' && field.name === 'codes') return { ...field, label: '额外礼包码' }
  if (props.taskKey === 'guildsecret' && field.name === 'boss_id') return { ...field, label: '领主' }
  return field
}))
const presetFields = computed(() => fields.value.filter(field =>
  !isDirectLocalPaidField(props.taskKey, field.name)
  && !(props.taskKey === 'tower' && settingsState.value.taskSource === 'local' && field.name === 'max_buy'),
))
const draft = ref<Record<string, unknown>>({})
const revision = ref<string | null>(null)
const pending = ref(false)
const loading = ref(false)
const donationLoaded = ref(false)
const dispatchOriginal = ref<Record<string,unknown> | null>(null)
const shopOriginal = ref<Record<string,unknown>>({})
const parameterOriginal=ref<Record<string,unknown>>({})
const shopBusy=ref(false)
const dateBusy=ref(false)
const merchantBusy=ref(false)
const giftFileBusy = ref(false)
const presetBusy=ref(false)
const presetDraftDirty=ref(false)
const editorEpoch = ref(0)
const coinTypeEnabled = ref(true)
const blocked = computed(() => pending.value || loading.value || dateBusy.value || merchantBusy.value || giftFileBusy.value)
const shopDirty=computed(()=>!!shopKey.value&&spec.value?.fields.some(field=>draft.value[field.name]!==shopOriginal.value[field.name]))
const dateDirty=computed(()=>props.taskKey==='date'&&fields.value.some(field=>draft.value[field.name]!==parameterOriginal.value[field.name]))
const guildsecretDirty=computed(()=>props.taskKey==='guildsecret'&&fields.value.some(field=>draft.value[field.name]!==parameterOriginal.value[field.name]))
watch(()=>dateBusy.value||merchantBusy.value||giftFileBusy.value||presetDraftDirty.value||presetBusy.value||!!shopKey.value&&(shopDirty.value||shopBusy.value||pending.value)
  ||props.taskKey==='guildsecret'&&(guildsecretDirty.value||pending.value),v=>emit('shopPending',v),{flush:'sync'})
const canSave = computed(() => props.taskKey === 'dispatch' ? dispatchOriginal.value !== null : props.taskKey !== 'donate' || donationLoaded.value)
const canWrite = computed(() => !!spec.value && isTauri() && settingsLoaded.value && !settingsBusy.value && !props.migrationBlocked
  && !blocked.value && !shopBusy.value && !presetBusy.value && canSave.value)
const canPickGiftFile = computed(() => props.taskKey === 'giftcode' && canWrite.value && !props.queryBlocked
  && (!props.session || props.session.phase === 'idle' && !props.session.connected && !props.session.account))
const error = ref('')
let alive = true
let generation = 0
let giftScope = 0
let presetRevision: string | null | undefined
interface DonationParameterState {
  revision: string | null
  doDonate: boolean
  coinTypeEnabled: boolean
  claim: boolean
  dryRun: boolean
}
async function resetFromSaved() {
  const token = ++generation, key = props.taskKey
  ++editorEpoch.value; dispatchOriginal.value=null
  presetDraftDirty.value=false
  draft.value = cloneSettings(settingsState.value.params[key] || {})
  parameterOriginal.value=cloneSettings(draft.value)
  shopOriginal.value=shopKey.value?cloneSettings(draft.value):{}
  revision.value = settingsState.value.revision; error.value = ''
  donationLoaded.value = false; coinTypeEnabled.value = true; loading.value = false
  if (!['donate','dispatch'].includes(key) || !isTauri() || !settingsLoaded.value) return
  const sourceRevision = revision.value
  loading.value = true
  try {
    if(key==='dispatch'){
      const state=await invoke<{revision:string|null;fields:Record<string,unknown>}>('dispatch_editor_state',{revision:sourceRevision})
      if(!alive||token!==generation||settingsState.value.revision!==sourceRevision)return
      if(state?.revision!==sourceRevision||!state.fields||typeof state.fields!=='object'||Array.isArray(state.fields)||
        !spec.value?.fields.every(f=>Object.hasOwn(state.fields,f.name)))throw '派遣参数与当前保存版本不一致'
      draft.value=cloneSettings(state.fields); dispatchOriginal.value=cloneSettings(state.fields)
      return
    }
    const state = await invoke<DonationParameterState>('donation_parameter_state', { revision: sourceRevision })
    if (!alive || token !== generation || settingsState.value.revision !== sourceRevision) return
    if (state.revision !== sourceRevision || ![state.doDonate, state.coinTypeEnabled, state.claim, state.dryRun].every(value => typeof value === 'boolean')) {
      throw '捐献参数与当前保存版本不一致'
    }
    draft.value = { do_donate: state.doDonate, claim: state.claim, dry_run: state.dryRun }
    parameterOriginal.value=cloneSettings(draft.value)
    coinTypeEnabled.value = state.coinTypeEnabled
    donationLoaded.value = true
  } catch (cause) {
    if (alive && token === generation) error.value = typeof cause === 'string' ? cause : '原始任务参数读取失败'
  } finally { if (alive && token === generation) loading.value = false }
}
watch([
  () => props.taskKey,
  () => settingsState.value.revision,
  () => settingsLoaded.value,
  () => shopKey.value ? JSON.stringify([props.session?.generation,props.session?.selected?.rid,props.session?.selected?.serverId,props.session?.account,props.session?.channel,props.session?.connected]) : null,
], (next,previous) => {
  const localPreset=presetRevision!==undefined&&next[1]===presetRevision
  presetRevision=undefined
  if(previous?.length&&localPreset&&next[1]!==previous[1]&&next[0]===previous[0]&&next[2]===previous[2]&&next[3]===previous[3])return
  if(pending.value&&next[0]===previous?.[0]&&!shopKey.value&&props.taskKey!=='dispatch'&&props.taskKey!=='donate')return
  void resetFromSaved()
}, { immediate: true })
watch([() => props.editorOwner, () => props.session?.generation, () => props.session?.account, () => props.session?.connected],
  () => { ++giftScope }, { flush: 'sync' })
function acceptPresetRevision(value:string|null){
  presetRevision=value
  revision.value=value
}
function presetLoaded(patch:Record<string,unknown>){
  if(blocked.value||presetBusy.value||shopBusy.value||!canSave.value)return
  if(Object.entries(patch).some(([key,value])=>draft.value[key]!==value)){
    draft.value={...draft.value,...patch}
    presetDraftDirty.value=true
  }
}
function defaults() {
  if(blocked.value||!canSave.value||shopBusy.value||presetBusy.value)return
  ++editorEpoch.value
  draft.value = {...(props.taskKey==='dispatch'?draft.value:{}),...cloneSettings(Object.fromEntries(fields.value.map(field => [field.name, field.default])))}
  error.value = ''
}
function changeDraft(patch:Record<string,unknown>){
  if(!spec.value||(props.taskKey!=='dispatch'&&!shopKey.value)||!canSave.value||blocked.value||presetBusy.value)return
  const editable=new Set(spec.value.fields.map(field=>field.name))
  if(Object.keys(patch).some(k=>!editable.has(k)))return
  draft.value={...draft.value,...patch}
}
async function pickGiftFile() {
  const source = revision.value
  if (!canPickGiftFile.value || source !== settingsState.value.revision) return
  const original = generation, scope = giftScope
  const oldCodes = draft.value.codes, oldPath = draft.value.codes_file
  const current = () => alive && original === generation && scope === giftScope && props.taskKey === 'giftcode'
    && settingsLoaded.value && source === revision.value && source === settingsState.value.revision
    && draft.value.codes === oldCodes && draft.value.codes_file === oldPath
  const codes = typeof oldCodes === 'string' ? oldCodes : ''
  giftFileBusy.value = true
  error.value = ''
  try {
    const selected = await invoke<string | null>('pick_gift_codes', { revision: source, codes })
    if (!current() || selected === null) return
    if (typeof selected !== 'string' || !selected.length) throw '未读到有效礼包码'
    draft.value = { ...draft.value, codes: selected, codes_file: '' }
  } catch (cause) {
    if (current()) error.value = typeof cause === 'string' ? cause : '礼包码文件读取失败'
  } finally {
    giftFileBusy.value = false
  }
}
async function save(): Promise<string | null | undefined> {
  if (!spec.value || !canWrite.value || revision.value !== settingsState.value.revision) return
  pending.value = true; error.value = ''
  const token = generation, key = props.taskKey, title = spec.value.title
  const sourceRevision = settingsState.value.revision
  try {
    const original=key==='dispatch'?dispatchOriginal.value:shopKey.value?shopOriginal.value:presetDraftDirty.value?parameterOriginal.value:null
    const patch=original?Object.fromEntries(spec.value.fields
      .filter(f=>draft.value[f.name]!==original[f.name]).map(f=>[f.name,draft.value[f.name]])):cloneSettings(draft.value)
    if(key==='guildboss')delete patch.race_sweep
    if(key==='battlepass' && settingsState.value.taskSource==='local' && patch.unlock_profitable===true) {
      patch.max_unlock_cost=draft.value.max_unlock_cost
    }
    if (settingsState.value.taskSource !== 'local' && isDirectLocalPaidField(key, 'allow_local_paid')) {
      delete patch.allow_local_paid
    }
    if(original&&!Object.keys(patch).length){presetDraftDirty.value=false;return sourceRevision}
    const saved = await invoke<SettingsSnapshot>('save_task_parameters', { revision: revision.value, key, patch })
    if (settingsState.value.revision !== sourceRevision) {
      if (alive && token === generation) {
        void resetFromSaved()
        error.value = '设置已更新，请重新读取当前参数'
      }
      return
    }
    if (!alive || token !== generation) return
    applySettings(saved)
    presetDraftDirty.value=false
    parameterOriginal.value=cloneSettings(draft.value)
    emit('record', '保存任务参数', 'success', title)
    revision.value = saved.revision
    return saved.revision
  } catch (cause) {
    if (alive && token === generation) {
      if(settingsState.value.revision!==sourceRevision)void resetFromSaved()
      error.value = typeof cause === 'string' ? cause : '参数保存失败'
    }
  }
  finally { pending.value = false }
}
onBeforeUnmount(() => { alive = false;emit('shopPending',false) })
function disabledField(name:string){
  if(blocked.value||!canSave.value||shopBusy.value||presetBusy.value)return true
  if(shopKey.value!=='blackshop')return false
  if(name==='allow_paid'||name==='max_refresh')return draft.value.auto_refresh!==true
  return name==='diamond_budget'&&draft.value.allow_diamonds!==true&&!(draft.value.allow_paid===true&&draft.value.auto_refresh===true)
}
function setField(name:string,value:unknown){if(!disabledField(name))draft.value[name]=value}
function cancelChanges(){if(!blocked.value&&!shopBusy.value&&!presetBusy.value)void resetFromSaved()}
</script>

<template>
  <section v-if="spec" class="parameter-editor">
    <div class="section-title"><h2>任务参数</h2><NButton text size="small" :disabled="blocked || !canSave || shopBusy || presetBusy" @click="defaults"><template #icon><RotateCcw :size="14" /></template>恢复默认</NButton></div>
    <TaskParameterPresets :task="taskKey" :fields="presetFields" :draft="draft" :revision="revision" :source="generation" :disabled="blocked || !canSave || shopBusy || !!migrationBlocked" @draft="presetLoaded" @revision="acceptPresetRevision" @busy="presetBusy=$event" />
    <DispatchOrderPicker v-if="taskKey==='dispatch'" :key="editorEpoch" :draft="draft" :revision="revision" :disabled="blocked || !canSave || presetBusy" @patch="changeDraft" />
    <HotelDateEditor v-if="taskKey==='date'" :revision="revision" :disabled="pending || loading || dateDirty || presetBusy || !!queryBlocked || !!migrationBlocked" @busy="dateBusy=$event" @saved="emit('record','保存约会档位','success',spec.title)" />
    <LabyrinthMerchant v-if="taskKey==='labyrinth'" :session="session" :revision="revision" :editor-owner="editorOwner"
      :disabled="pending || loading || !settingsLoaded || settingsBusy || presetBusy || queryBlocked || migrationBlocked" @busy="merchantBusy=$event" />
    <ShopPlanEditor v-if="shopKey" :task-key="shopKey" :draft="draft" :revision="revision" :session="session" :query-blocked="queryBlocked || migrationBlocked" :disabled="blocked || !settingsLoaded || presetBusy" @patch="changeDraft" @busy="shopBusy=$event" />
    <p v-if="shopKey==='exchange' && draft.auto===true && typeof draft.items==='string' && !draft.items.trim()" role="status">清单为空；执行时将按已保存的自动兑换规则选商品。</p>
    <form @submit.prevent="save">
      <p v-if="taskKey === 'donate' && loading" role="status">读取已保存参数...</p>
      <p v-if="taskKey === 'donate' && donationLoaded && !coinTypeEnabled" role="status">金币捐献类型未启用</p>
      <div v-for="field in fields" :key="field.name" class="parameter-field" :class="{ binary: field.kind === 'bool' }">
        <label :for="`param-${taskKey}-${field.name}`">{{ field.label }}</label>
        <NSwitch v-if="field.kind === 'bool'" :value="draft[field.name] === true" :disabled="disabledField(field.name)" :aria-label="field.label" @update:value="value => setField(field.name,value)" />
        <NSelect v-else-if="taskKey === 'guildsecret' && field.name === 'boss_id'" :id="`param-${taskKey}-${field.name}`"
          :value="typeof draft[field.name] === 'number' ? draft[field.name] as number : null" :options="guildsecretBossOptions"
          filterable placeholder="选择领主" :disabled="disabledField(field.name)" :aria-label="field.label" @update:value="value => setField(field.name, Number(value))" />
        <NInputNumber v-else-if="field.kind === 'int'" :id="`param-${taskKey}-${field.name}`" :value="typeof draft[field.name] === 'number' ? draft[field.name] as number : null" :min="field.min" :max="field.max" :precision="0" :disabled="disabledField(field.name)" @update:value="value => setField(field.name,value)" />
        <NSelect v-else-if="field.kind === 'choice'" :id="`param-${taskKey}-${field.name}`" :value="draft[field.name] as string | number | null" :options="field.options" :disabled="disabledField(field.name)" @update:value="value => setField(field.name,value)" />
        <NInput v-else :id="`param-${taskKey}-${field.name}`" :type="taskKey === 'giftcode' && field.name === 'codes' ? 'textarea' : 'text'"
          :value="typeof draft[field.name] === 'string' ? draft[field.name] as string : ''" :placeholder="field.label" :disabled="disabledField(field.name)" @update:value="value => setField(field.name,value)" />
        <NButton v-if="taskKey === 'giftcode' && field.name === 'codes_file'" size="small" secondary
          attr-type="button" :disabled="!canPickGiftFile" :loading="giftFileBusy" @click="pickGiftFile">
          <template #icon><FolderInput :size="14" /></template>{{ draft.codes_file ? '用 TXT 替换原码表引用' : '导入 TXT 码表' }}
        </NButton>
      </div>
      <p v-if="error" class="login-error" role="alert">{{ error }}</p>
      <div class="parameter-actions">
        <NButton :disabled="blocked || shopBusy || presetBusy" @click="cancelChanges">取消更改</NButton>
        <NButton type="primary" attr-type="submit" :loading="pending" :disabled="!canWrite"><template #icon><Save :size="15" /></template>保存参数</NButton>
        <slot name="save-action" :save="save" :writable="canWrite" />
      </div>
    </form>
  </section>
</template>

<style scoped>
.parameter-actions { flex-wrap: wrap; }
</style>
