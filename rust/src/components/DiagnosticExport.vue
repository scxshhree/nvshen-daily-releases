<script setup lang="ts">
import {computed,onBeforeUnmount,ref,watch} from 'vue'
import {invoke,isTauri} from '@tauri-apps/api/core'
import {NButton,NInput} from 'naive-ui'
import {Download} from '@lucide/vue'
import {accountStore} from '../accounts'
import {settingsState,settingsBusy} from '../settings'

const props=defineProps<{blocked:boolean}>()
const emit=defineEmits<{busy:[value:boolean];record:[name:string,state:'success'|'error',summary:string]}>()
const native=isTauri(),label=ref(''),dateFrom=ref(''),dateTo=ref(''),busy=ref(false),notice=ref(''),error=ref(''),skipped=ref<string[]>([])
let alive=true,serial=0
function validDate(value:string){
  if(!value)return true
  const ms=Date.parse(`${value}T00:00:00Z`)
  return /^\d{4}-\d{2}-\d{2}$/.test(value)&&Number.isFinite(ms)&&new Date(ms).toISOString().slice(0,10)===value
}
const dateError=computed(()=>!validDate(dateFrom.value)||!validDate(dateTo.value)?'请输入有效日期':dateFrom.value&&dateTo.value&&dateFrom.value>dateTo.value?'开始日期不能晚于结束日期':'')
const blocked=computed(()=>!native||props.blocked||settingsBusy.value)
const ready=computed(()=>!blocked.value&&!busy.value&&!dateError.value)
function invalidate(){++serial;notice.value='';error.value='';skipped.value=[]}
watch([()=>accountStore.value.revision,()=>settingsState.value.revision,blocked,label,dateFrom,dateTo],invalidate,{flush:'sync'})
function working(v:boolean){busy.value=v;emit('busy',v)}
onBeforeUnmount(()=>{alive=false;invalidate();emit('busy',false)})
const hasRevision=(r:unknown):r is {revision:string|null}=>!!r&&typeof r==='object'&&'revision' in r&&(r.revision===null||typeof r.revision==='string')
const count=(n:unknown)=>typeof n==='number'&&Number.isSafeInteger(n)&&n>=0
const inBackground=()=>document.visibilityState==='hidden'
async function exportPackage(){
  if(!alive||!ready.value||inBackground())return
  invalidate();const request=serial,queryFilters={label:label.value.trim(),dateFrom:dateFrom.value,dateTo:dateTo.value}
  const current=()=>alive&&serial===request&&!blocked.value
  working(true)
  try{
    const [settings,accounts]=await Promise.all([invoke<unknown>('workspace_settings'),invoke<unknown>('saved_accounts')])
    if(!current()||inBackground())return
    if(!hasRevision(settings)||!hasRevision(accounts))throw new Error()
    const result=await invoke<{cancelled:boolean;settings:number;history:number;logs:number;skipped:string[]}>('export_diagnostic_package',{query:{settingsRevision:settings.revision,accountRevision:accounts.revision,...queryFilters}})
    if(!current())return
    if(typeof result?.cancelled!=='boolean'||![result.settings,result.history,result.logs].every(count)||!Array.isArray(result.skipped)||!result.skipped.every(s=>typeof s==='string')||queryFilters.label&&result.logs!==0)throw new Error()
    if(result.cancelled){notice.value='已取消排错包导出。';return}
    skipped.value=result.skipped
    notice.value=`已导出：设置 ${result.settings} 项，运行历史 ${result.history} 条，共享日志 ${result.logs} 份。`
    emit('record','导出排错包','success',`${notice.value}跳过原因 ${result.skipped.length} 类。`)
  }catch{if(current()){error.value='排错包导出未确认，未记录为成功。';emit('record','导出排错包','error',error.value)}}
  finally{if(alive)working(false)}
}
</script>
<template><section v-if="native" class="settings-section" aria-label="排错包">
  <h2>排错包</h2>
  <label>历史标签<NInput v-model:value="label" clearable placeholder="全部标签" aria-label="排错包历史标签" :disabled="busy"/></label>
  <div class="parameter-actions">
    <label>开始日期<input v-model="dateFrom" type="date" aria-label="排错包开始日期" :disabled="busy"/></label>
    <label>结束日期<input v-model="dateTo" type="date" aria-label="排错包结束日期" :disabled="busy"/></label>
    <NButton :disabled="!ready" :loading="busy" @click="exportPackage"><template #icon><Download :size="15"/></template>导出排错包</NButton>
  </div>
  <p v-if="label.trim()">按标签导出不包含共享日志。</p>
  <p v-if="error||dateError" role="alert" class="login-error">{{error||dateError}}</p>
  <p v-if="notice" role="status">{{notice}}</p>
  <details v-if="skipped.length"><summary>跳过原因 {{skipped.length}} 类</summary><ul><li v-for="(reason,i) in skipped" :key="i">{{reason}}</li></ul></details>
</section></template>
