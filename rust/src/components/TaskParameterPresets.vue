<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NInput, NModal, NSelect } from 'naive-ui'
import { FolderInput, Save, Trash2 } from '@lucide/vue'
import { applySavedSettings, cloneSettings, settingsState, settingsLoaded, settingsBusy, type SettingsSnapshot, type TaskField } from '../settings'

const props = defineProps<{ task: string; fields: TaskField[]; draft: Record<string,unknown>; revision:string|null; source:number; disabled:boolean }>()
const emit = defineEmits<{ draft: [patch: Record<string,unknown>]; revision: [value: string | null]; busy: [value:boolean] }>()
const native = isTauri(), pending = ref(false), key = ref<string|null>(null), name = ref(''), error = ref(''), notice = ref('')
const confirmation = ref<{ key:string;name:string;revision:string|null }|null>(null)
const presets = computed(() => Object.entries(settingsState.value.presets).filter(([key]) => key.startsWith('parameters:')))
const choices = computed(() => presets.value.map(([value,preset]) => ({value,label:preset.name})))
const current = computed(() => presets.value.find(([value]) => value===key.value)?.[1])
const blocked = computed(() => !native || !settingsLoaded.value || settingsBusy.value || props.disabled || pending.value || props.revision!==settingsState.value.revision)
let alive = true
watch([()=>props.task,()=>props.source],()=>{key.value=null;name.value='';confirmation.value=null;error.value='';notice.value=''},{flush:'sync'})
watch([key,()=>props.revision,()=>settingsState.value.revision,blocked],()=>{confirmation.value=null},{flush:'sync'})
onBeforeUnmount(()=>{alive=false;emit('busy',false)})
function fieldsOf(row:unknown) {
  if (!row || typeof row!=='object'||Array.isArray(row)) return {}
  return Object.fromEntries(props.fields.filter(f=>Object.hasOwn(row,f.name)).map(f=>[f.name,(row as Record<string,unknown>)[f.name]]))
}
function valid(field:TaskField,value:unknown) {
  if (field.kind==='bool') return typeof value==='boolean'
  if (field.kind==='int') return typeof value==='number'&&Number.isSafeInteger(value)&&value>=(field.min??-2147483648)&&value<=(field.max??2147483647)
  if (field.kind==='choice') return field.options?.some(option=>option.value===value)===true
  return (field.kind==='text'||field.kind==='str')&&typeof value==='string'&&!value.includes('\0')&&new TextEncoder().encode(value).length<=65536
}
const picked = computed(()=>fieldsOf(current.value?.params?.[props.task]))
const canApply = computed(()=>Object.keys(picked.value).length>0)
function load() {
  if(blocked.value||!canApply.value)return
  const patch=picked.value
  if(!props.fields.every(f=>!Object.hasOwn(patch,f.name)||valid(f,patch[f.name]))){error.value='预设含有不适用的参数，未修改草稿。';return}
  error.value='';notice.value='已载入当前任务草稿';emit('draft',cloneSettings(patch))
}
function choose(value:string|null) {
  key.value=value;name.value=presets.value.find(([k])=>k===value)?.[1].name??'';error.value='';notice.value=''
}
async function mutate(command:'save_parameter_preset'|'delete_task_preset',args:Record<string,unknown>) {
  if(blocked.value)return
  const revision=props.revision,source=props.source,task=props.task
  pending.value=true;emit('busy',true);error.value='';notice.value=''
  try {
    const snapshot=await invoke<SettingsSnapshot>(command,{revision,...args})
    if(!alive||props.source!==source||props.task!==task||props.revision!==revision)return
    applySavedSettings(snapshot,revision);emit('revision',snapshot.revision)
    if(command==='save_parameter_preset'){key.value=`parameters:${args.name}`;notice.value='参数预设已保存'}
    else {choose(null);notice.value='参数预设已删除'}
  } catch {if(alive&&props.source===source&&props.task===task)error.value='参数预设修改失败，当前任务草稿未保存。'}
  finally {if(alive){pending.value=false;emit('busy',false)}}
}
function save() {
  const label=name.value.trim()
  if(blocked.value||!label)return
  const patch=fieldsOf(props.draft)
  if(!Object.keys(patch).length||!props.fields.every(f=>!Object.hasOwn(patch,f.name)||valid(f,patch[f.name]))){error.value='请先修正任务参数，再保存预设。';return}
  void mutate('save_parameter_preset',{name:label,task:props.task,patch:cloneSettings(patch)})
}
function confirmDeletion() {
  if(blocked.value||!key.value||!current.value)return
  confirmation.value={key:key.value,name:current.value.name,revision:props.revision}
}
function remove() {
  const target=confirmation.value
  if(!target||blocked.value||target.key!==key.value||target.revision!==props.revision)return
  confirmation.value=null
  void mutate('delete_task_preset',{key:target.key})
}
</script>
<template>
  <section v-if="native && fields.length" class="task-parameter-presets" aria-label="单项参数预设">
    <h3>单项参数预设</h3>
    <div class="preset-controls">
      <NSelect :value="key" :options="choices" clearable aria-label="选择单项参数预设" :disabled="blocked" placeholder="选择预设" @update:value="choose" />
      <NButton :disabled="blocked||!canApply" @click="load"><template #icon><FolderInput :size="14"/></template>载入草稿</NButton>
      <NButton quaternary circle aria-label="删除单项参数预设" title="删除单项参数预设" :disabled="blocked||!current" @click="confirmDeletion"><template #icon><Trash2 :size="15"/></template></NButton>
    </div>
    <div class="preset-controls">
      <NInput v-model:value="name" aria-label="单项参数预设名称" placeholder="预设名称" :disabled="blocked"/>
      <NButton :disabled="blocked||!name.trim()" @click="save"><template #icon><Save :size="14"/></template>保存为参数预设</NButton>
    </div>
    <p v-if="notice" role="status">{{notice}}</p><p v-if="error" class="login-error" role="alert">{{error}}</p>
    <NModal v-if="confirmation" :show="true" preset="dialog" title="删除单项参数预设" positive-text="确认删除" negative-text="取消"
      :mask-closable="false" @update:show="v=>{if(!v)confirmation=null}" @positive-click="remove">
      <p v-if="confirmation">删除「{{confirmation.name}}」及其中所有任务的参数？</p>
    </NModal>
  </section>
</template>
<style scoped>
.task-parameter-presets h3{font-size:14px}
.preset-controls{display:flex;flex-wrap:wrap;margin-block:8px}
.preset-controls :is(.n-select,.n-input){flex:1 1 10rem;min-width:0}
</style>
