<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NAlert,NButton,NCard,NCheckbox,NCheckboxGroup,NForm,NFormItem,NInput,NInputNumber,NModal,NSelect,NSpace,NSwitch,NTag } from 'naive-ui'
import type { ExecutionRecord } from '../types'
import { accountStore, accountStoreError, refreshAccountStore } from '../accounts'
import { canonicalTaskSelection, changeTaskSelection, isRetiredTask, selectableTasks, withoutRetiredTasks } from '../workspace'
import ExecutionRecordDetails from './ExecutionRecordDetails.vue'
interface Target{accountId:string;rid:number;serverId:string}
interface LastRun extends Target{status:string;historyId:string|null;resourcesQueried:number}
interface Profile{id:string;name:string;enabled:boolean;mode:string;time:string;intervalMin:number;days:number[];tasks:string[];accountIds:string[];legacyAccounts:string[];followsForeground?:boolean;timezoneOffsetSeconds:number;catchUp:boolean;lastRun:number;lastDate:string;runCount:number;dispatchState:string;nextAt:number|null;due:boolean;error:string|null;targets:Target[];lastResult:string;lastDetail:string;lastRuns?:LastRun[];lastTrigger?:'manual'|'due'|null}
interface Edit{id:string|null;name:string;enabled:boolean;mode:string;time:string;intervalMin:number;days:number[];tasks:string[];accountIds:string[];timezoneOffsetSeconds:number;catchUp:boolean}
interface Plans{revision:string|null;rows:Profile[];imported:boolean}
interface Batch{runId:string|null;active:boolean;stopping:boolean;rows:{role:{name:string};status:string;detail:string}[]}
interface Snapshot{profiles:Plans;active:boolean;paused:boolean;currentAccountIds:string[];manualTargets?:Record<string,Target[]>;runs:{scheduleId:string;batch:Batch}[];error:string|null}
const props=defineProps<{migrationBlocked?:boolean}>()
const emit=defineEmits<{refreshMigration:[]}>()
const native=isTauri(), state=ref<Snapshot|null>(null), busy=ref(false), error=ref(''), open=ref(false), tasks=ref<{key:string;name:string}[]>([]), current=ref<string[]>([]), currentDirty=ref(false)
const accounts=computed(()=>accountStore.value.accounts)
const fresh=ref(false),pollError=ref('')
const controlsReady=computed(()=>native && fresh.value && !busy.value && !!state.value)
const changesReady=computed(()=>controlsReady.value&&!state.value?.paused&&!props.migrationBlocked)
let disposed=false, timer:ReturnType<typeof setInterval>|undefined, serial=0
const options=computed(()=>accounts.value.filter(row=>row.enabled&&row.hasPassword&&row.primaryRole).map(row=>({label:`${row.primaryRole!.name} · ${row.channel}`,value:row.id})))
const taskOptions=computed(()=>selectableTasks(tasks.value).filter(row=>!isRetiredTask(row.key)).map(row=>({label:row.name,value:row.key})))
const modes=[{label:'每天指定时刻',value:'daily'},{label:'按分钟间隔',value:'interval'}]
const weekdays=['周一','周二','周三','周四','周五','周六','周日']
const draft=ref<Edit>(blank())
const draftTaskKeys=computed(()=>[...canonicalTaskSelection(draft.value.tasks)])
const editRevision=ref<string|null>(null), adopting=ref(false), editError=ref('')
const removal=ref<{id:string;name:string;revision:string|null}|null>(null)
const originalAccounts=ref<string[]>([]), followCurrent=ref(false), foregroundPlan=ref(false)
function blank():Edit{return{id:null,name:'新定时任务',enabled:false,mode:'daily',time:'08:00',intervalMin:120,days:[0,1,2,3,4,5,6],tasks:[],accountIds:[],timezoneOffsetSeconds:-new Date().getTimezoneOffset()*60,catchUp:true}}
function message(cause:unknown){return typeof cause==='string'?cause:cause instanceof Error?cause.message:'定时操作未完成'}
async function refresh(){
 if(!native||disposed||busy.value)return
 const request=++serial
 try{const value=await invoke<Snapshot>('scheduler_snapshot');if(disposed||request!==serial)return;state.value=value;if(!currentDirty.value)current.value=[...value.currentAccountIds];fresh.value=true;pollError.value='';if(historyTarget.value&&!ownsHistory(historyTarget.value,value))closeHistory()}
 catch(cause){if(!disposed&&request===serial){fresh.value=false;pollError.value=message(cause);closeHistory()}}
}
function refreshPage(){
 if(!native||disposed||busy.value)return
 emit('refreshMigration')
 void refreshAccountStore()
 return refresh()
}
async function perform(command:string,args:Record<string,unknown>){
 if(disposed||!(command==='scheduler_stop'?controlsReady.value:changesReady.value))return false
 busy.value=true;fresh.value=false;error.value='';++serial
 try{await invoke(command,args);return true}catch(cause){if(!disposed)error.value=message(cause);return false}
 finally{if(!disposed){busy.value=false;await refresh()}}
}
function edit(row?:Profile){if(!state.value||!changesReady.value||row&&pending(row))return;editRevision.value=state.value.profiles.revision;editError.value='';originalAccounts.value=[...(row?.legacyAccounts??[])];followCurrent.value=false;foregroundPlan.value=row?.followsForeground===true;draft.value=row?{id:row.id,name:row.name,enabled:row.enabled,mode:row.mode,time:row.time,intervalMin:row.intervalMin,days:[...row.days],tasks:[...row.tasks],accountIds:[...row.accountIds],timezoneOffsetSeconds:row.timezoneOffsetSeconds,catchUp:row.catchUp}:blank();open.value=true}
async function save(){
 if(!state.value||!open.value||!changesReady.value)return
 if(editRevision.value!==state.value.profiles.revision){editError.value='定时计划在编辑期间已变化，草稿未保存。请重新打开计划后核对。';return}
 if(draft.value.id&&!state.value.profiles.rows.some(row=>row.id===draft.value.id&&!pending(row))){editError.value='原定时计划不能编辑，已保留草稿。';return}
 const original=draft.value
 const saved=await perform('scheduler_save',{input:{revision:editRevision.value,profile:{...original},useCurrentAccounts:followCurrent.value&&original.accountIds.length===0}})
 if(!disposed&&draft.value===original){if(saved)open.value=false;else if(error.value)editError.value=error.value}
}
async function toggle(row:Profile,revision:string|null,enabled:boolean){if(!revision||state.value?.profiles.revision!==revision||enabled&&pending(row))return;await perform('scheduler_enable',{revision,id:row.id,enabled})}
async function bind(){if(!changesReady.value)return;const saved=await perform('scheduler_bind_current',{ids:[...current.value]});if(saved&&fresh.value){currentDirty.value=false;current.value=[...state.value!.currentAccountIds]}}
async function useCurrent(){
 if(adopting.value||!changesReady.value||!open.value||!state.value)return
 const original=draft.value,originalEdit=JSON.stringify([original,followCurrent.value]),ids=[...state.value.currentAccountIds]
 adopting.value=true
 try{const saved=await invoke<{selected:string[]}>('workspace_settings')
  if(disposed||!changesReady.value||!open.value||draft.value!==original)return
  if(editRevision.value!==state.value?.profiles.revision){editError.value='定时计划在编辑期间已变化，草稿未保存。请重新打开计划后核对。';return}
  if(originalEdit!==JSON.stringify([original,followCurrent.value])){editError.value='计划草稿在读取期间已变化，请重新采用。';return}
  if(!foregroundPlan.value){
   if(JSON.stringify(ids)!==JSON.stringify(state.value?.currentAccountIds)){editError.value='当前账号在读取期间已变化，请重新采用。';return}
   draft.value.accountIds=ids;followCurrent.value=ids.length===0
  }
  draft.value.tasks=withoutRetiredTasks(canonicalTaskSelection(saved.selected));await save()
 }catch(cause){if(!disposed&&open.value&&draft.value===original)editError.value=message(cause)}
 finally{if(!disposed)adopting.value=false}
}
function setTasks(values:string[]){
 const previous=new Set(draftTaskKeys.value), nextValues=new Set(values)
 if(previous.size===nextValues.size&&values.every(key=>previous.has(key)))return
 let next=new Set([...previous].filter(key=>nextValues.has(key)))
 for(const key of values)if(!previous.has(key))next=changeTaskSelection(next,key,true)
 draft.value.tasks=[...next]
}
function setDays(values:Array<string|number>){draft.value.days=values.filter((value):value is number=>typeof value==='number')}
function when(at:number|null,offset:number){if(at===null)return '—';const date=new Date((at+offset)*1000);if(!Number.isFinite(date.getTime()))return '原时间超出显示范围';return `${date.toISOString().slice(0,16).replace('T',' ')} UTC${offset>=0?'+':''}${offset/3600}`}
const unfinished=(row:Profile)=>row.dispatchState==='started'&&row.lastResult==='running'
const pending=(row:Profile)=>row.lastResult==='pending'||['reserved','unknown'].includes(row.dispatchState)||unfinished(row)
const lastLabels:Record<string,string>={running:'运行中',incomplete:'有待办',pending:'结果待核实',completed:'已完成',cancelled:'已取消',failed:'失败',not_started:'未启动'}
function status(row:Profile){
 if(row.lastResult==='pending')return '上次执行结果待核实'
 if(unfinished(row))return state.value?.runs.some(run=>run.scheduleId===row.id)?'运行中':'上次运行中断，结果待核实'
 return pending(row)?'启动结果待核实':row.enabled?'已启用':'已停用'
}
function canRemove(row:Profile){
 return changesReady.value&&!pending(row)&&!state.value?.runs.some(run=>run.scheduleId===row.id)
   &&(row.dispatchState!=='started'||['completed','incomplete','cancelled','failed'].includes(row.lastResult))
}
function askRemove(row:Profile){
 if(canRemove(row)&&state.value)removal.value={id:row.id,name:row.name,revision:state.value.profiles.revision}
}
async function removePlan(){
 const target=removal.value
 if(!target||!changesReady.value)return
 removal.value=null
 if(!state.value||target.revision!==state.value.profiles.revision||!state.value.profiles.rows.some(row=>row.id===target.id&&canRemove(row))){error.value='定时计划已变化，请重新核对要移除的计划。';return}
 await perform('scheduler_remove',{revision:target.revision,id:target.id})
}
const planRows=computed(()=>state.value?.profiles.rows.map(row=>({row,revision:state.value!.profiles.revision,batch:state.value!.runs.find(run=>run.scheduleId===row.id)?.batch,targets:state.value!.manualTargets?.[row.id]??[],taskKeys:[...canonicalTaskSelection(row.tasks)]}))??[])
const targetKey=(targets:Target[])=>JSON.stringify(targets.map(t=>[t.accountId,t.rid,t.serverId]))
function targetLabel(target:Target){return `${accounts.value.find(a=>a.id===target.accountId)?.account||target.accountId} · ${lastRole(target)}`}
interface HistoryTarget {plan:string;revision:string|null;lastRun:number;runCount:number;batch:string|null;receipt:LastRun}
const historyTarget=ref<HistoryTarget|null>(null),historyRecord=ref<ExecutionRecord|null>(null),historyError=ref(''),historyLoading=ref(false)
let historyRequest=0
function closeHistory(){historyRequest++;historyTarget.value=null;historyRecord.value=null;historyError.value='';historyLoading.value=false}
function ownsHistory(t:HistoryTarget,s:Snapshot|null){
 const p=s?.profiles.rows.find(row=>row.id===t.plan),r=t.receipt
 return !!s&&s.profiles.revision===t.revision&&p?.lastRun===t.lastRun&&p.runCount===t.runCount
  && (s.runs.find(run=>run.scheduleId===t.plan)?.batch.runId??null)===t.batch
  && !!p.lastRuns?.some(v=>v.accountId===r.accountId&&v.rid===r.rid&&v.serverId===r.serverId&&v.historyId===r.historyId&&v.status===r.status&&v.resourcesQueried===r.resourcesQueried)
}
function lastRole(run:Target){
 const known=accounts.value.find(row=>row.id===run.accountId)?.primaryRole
 return known?.rid===run.rid&&known.serverId===run.serverId?`${known.name} · ${run.serverId} · RID ${run.rid}`:`${run.serverId} · RID ${run.rid}`
}
const taskName=(key:string)=>tasks.value.find(task=>task.key===key)?.name||key
async function readHistory(plan:Profile,revision:string|null,batch:string|null,receipt:LastRun){
 const target:HistoryTarget={plan:plan.id,revision,lastRun:plan.lastRun,runCount:plan.runCount,batch,receipt:{...receipt}}
 if(disposed||!controlsReady.value||!receipt.historyId||!ownsHistory(target,state.value))return
 const token=++historyRequest
 historyTarget.value=target;historyRecord.value=null;historyError.value='';historyLoading.value=true
 try{
  const record=await invoke<ExecutionRecord|null>('execution_history_record',{id:receipt.historyId})
  if(disposed||historyRequest!==token||!ownsHistory(target,state.value))return
  if(!record){historyError.value='未找到这条执行记录';return}
  if(record.id!==receipt.historyId||record.role.rid!==receipt.rid||record.role.serverId!==receipt.serverId){historyError.value='执行记录与原编号或角色不符';return}
  historyRecord.value=record
 }catch(cause){if(!disposed&&historyRequest===token&&ownsHistory(target,state.value))historyError.value=message(cause)}
 finally{if(!disposed&&historyRequest===token)historyLoading.value=false}
}
function runOnce(row:Profile,revision:string|null,targets:Target[]){
 if(!changesReady.value||!revision||state.value?.profiles.revision!==revision||pending(row)||row.error||state.value.runs.some(run=>run.scheduleId===row.id)
   ||!targets.length||targetKey(targets)!==targetKey(state.value.manualTargets?.[row.id]??[]))return
 return perform('scheduler_run_once',{id:row.id,revision,targets:targets.map(({accountId,rid,serverId})=>({accountId,rid,serverId}))})
}
function stop(id:string,runId:string|null|undefined){
 if(!controlsReady.value||!runId||!state.value?.runs.some(run=>run.scheduleId===id&&run.batch.runId===runId&&run.batch.active&&!run.batch.stopping))return
 return perform('scheduler_stop',{id,runId})
}
onMounted(async()=>{
 if(!native)return
 void refreshAccountStore()
 void invoke<{key:string;name:string}[]>('task_catalog').then(catalog=>{if(!disposed)tasks.value=catalog})
  .catch(cause=>{if(!disposed)error.value=message(cause)})
 await refresh();if(!disposed)timer=setInterval(()=>void refresh(),2000)
})
onBeforeUnmount(()=>{disposed=true;++serial;closeHistory();if(timer)clearInterval(timer)})
</script>
<template>
 <NCard title="定时任务">
  <NSpace vertical>
   <NAlert v-if="!native" type="info">请在原生客户端管理定时任务。</NAlert>
   <NAlert v-if="pollError || error || state?.error || accountStoreError" type="error">{{pollError || error || state?.error || accountStoreError}}</NAlert>
   <NAlert v-if="state?.paused || migrationBlocked" type="warning">当前不可修改或启动定时计划。已有记录和待核实状态保留。</NAlert>
   <NSpace>
    <NButton :disabled="!changesReady" @click="edit()">新增计划</NButton>
    <NButton :disabled="!native||busy" @click="refreshPage">刷新</NButton>
    <NButton :disabled="!changesReady||state?.profiles.imported" @click="perform('scheduler_import_legacy',{revision:state?.profiles.revision??null})">导入原定时计划</NButton>
   </NSpace>
   <NSpace align="center"><span>本机计划默认账号</span><NSelect v-model:value="current" @update:value="currentDirty=true" multiple :options="options" style="min-width:260px" :disabled="!changesReady"/><NButton :disabled="!changesReady" @click="bind">采用此选择</NButton></NSpace>
   <NCard v-for="{row,revision,batch,targets,taskKeys} in planRows" :key="`${row.id}:${revision}`" size="small" :title="row.name">
    <NSpace align="center"><NSwitch :value="row.enabled" :disabled="!changesReady||(!row.enabled&&pending(row))" @update:value="value=>toggle(row,revision,value)"/><NTag :type="pending(row)?'warning':'default'">{{status(row)}}</NTag><span>{{row.mode==='daily'?`${row.time} ${row.days.map(day=>weekdays[day]).join('、')}`:`每 ${row.intervalMin} 分钟`}}</span></NSpace>
    <p>下次：{{when(row.nextAt,row.timezoneOffsetSeconds)}} · 已派发 {{row.runCount}} 次</p>
    <p style="overflow-wrap:anywhere">计划任务：{{taskKeys.length?taskKeys.map(taskName).join('、'):'跟随当前已保存选择'}}</p>
    <p v-if="row.lastTrigger || row.runCount || row.lastRun || row.lastResult">上次触发：{{row.lastTrigger==='manual'?'手动运行':row.lastTrigger==='due'?'到点触发':'未记录'}}</p>
    <p v-if="row.lastResult">上次：{{lastLabels[row.lastResult]??row.lastResult}} {{row.lastDetail}}</p><NAlert v-if="row.error" type="warning">{{row.error}}</NAlert>
    <section v-if="row.lastRuns?.length" aria-label="上次派发的角色结果">
     <div v-for="entry in row.lastRuns" :key="`${entry.accountId}:${entry.serverId}:${entry.rid}:${entry.historyId}`">
      <strong>{{lastRole(entry)}}</strong> · {{lastLabels[entry.status]??entry.status}}
      <span v-if="entry.resourcesQueried"> · 资源查询 {{entry.resourcesQueried}} 项</span>
      <div v-if="entry.historyId">执行编号：<span style="overflow-wrap:anywhere;user-select:all">{{entry.historyId}}</span>
       <NButton text :disabled="!controlsReady" :aria-label="`查看 ${entry.serverId} ${entry.rid} 执行记录`" @click="readHistory(row,revision,batch?.runId??null,entry)">查看执行记录</NButton>
      </div><span v-else> · 无执行编号</span>
     </div>
    </section>
    <section v-if="historyTarget?.plan===row.id" aria-label="定时执行记录">
     <strong>{{lastRole(historyTarget.receipt)}}</strong><NButton text @click="closeHistory">收起记录</NButton>
     <p v-if="historyLoading">正在读取执行记录</p><p v-else-if="historyError" role="alert">{{historyError}}</p>
     <template v-else-if="historyRecord">
      <p>{{historyRecord.role.name}} · {{historyRecord.at}} · {{historyRecord.id}}</p>
      <p v-if="historyRecord.stopReason">{{historyRecord.stopReason}}</p>
      <p v-if="historyRecord.resourcesQueried">资源查询 {{historyRecord.resourcesQueried}} 项</p>
      <ExecutionRecordDetails :record="historyRecord" :task-name="taskName" />
     </template>
    </section>
    <p v-if="row.followsForeground">当前连接：{{targets.map(targetLabel).join('；')||'等待符合计划的已连接角色'}}</p>
    <p v-else>运行目标：{{targets.map(targetLabel).join('；')||'未确认账号与角色'}}</p>
    <NSpace><NButton :disabled="!changesReady||pending(row)" @click="edit(row)">编辑</NButton><NButton :key="`run:${revision}:${targetKey(targets)}`" :disabled="!changesReady||!revision||!targets.length||pending(row)||!!row.error||!!batch" @click="runOnce(row,revision,targets)">运行一次</NButton><NButton :key="`stop:${batch?.runId}`" :disabled="!controlsReady||!batch?.runId||!batch.active||batch.stopping" @click="stop(row.id,batch?.runId)">停止本次</NButton></NSpace>
    <NButton text type="error" :disabled="!canRemove(row)" @click="askRemove(row)">移除计划</NButton>
    <div v-if="batch"><p v-for="account in batch.rows" :key="account.role.name">{{account.role.name}}：{{account.status}} {{account.detail}}</p></div>
   </NCard>
  </NSpace>
 </NCard>
 <NModal :show="!!removal" preset="card" title="移除定时计划" style="width:min(400px,94vw)" @update:show="show=>{if(!show)removal=null}">
  <p>移除「{{removal?.name}}」后将不再派发，既有运行和交易记录保留。</p>
  <NSpace><NButton @click="removal=null">保留计划</NButton><NButton type="error" :disabled="!changesReady" @click="removePlan">确认移除</NButton></NSpace>
 </NModal>
 <NModal v-model:show="open" preset="card" title="编辑定时任务" style="width:min(680px,94vw)">
  <NAlert v-if="editError" type="error" role="alert">{{editError}}</NAlert>
  <NForm label-placement="left" label-width="110">
   <NFormItem label="名称"><NInput v-model:value="draft.name"/></NFormItem>
   <NFormItem label="启用"><NSwitch v-model:value="draft.enabled"/></NFormItem>
   <NFormItem label="触发方式"><NSelect v-model:value="draft.mode" :options="modes"/></NFormItem>
   <NFormItem v-if="draft.mode==='daily'" label="时间 HH:MM"><NInput v-model:value="draft.time" placeholder="08:00"/></NFormItem>
   <NFormItem v-if="draft.mode==='interval'" label="间隔分钟"><NInputNumber :value="draft.intervalMin" @update:value="value=>{if(value!==null)draft.intervalMin=value}" :min="1" :max="525600"/></NFormItem>
   <NFormItem v-if="draft.mode==='daily'" label="星期"><NCheckboxGroup :value="draft.days" @update:value="setDays"><NSpace><NCheckbox v-for="(day,index) in weekdays" :key="day" :value="index">{{day}}</NCheckbox></NSpace></NCheckboxGroup></NFormItem>
   <NFormItem v-if="draft.mode==='daily'" label="3 小时内补跑"><NSwitch v-model:value="draft.catchUp"/></NFormItem>
   <NFormItem label="UTC 偏移秒"><NInputNumber :value="draft.timezoneOffsetSeconds" @update:value="value=>{if(value!==null)draft.timezoneOffsetSeconds=value}" :min="-86399" :max="86399" :step="1800"/></NFormItem>
   <NFormItem label="保存账号"><NSelect v-model:value="draft.accountIds" multiple :options="options" :placeholder="foregroundPlan?'空选保留旧版当前连接':originalAccounts.length&&!followCurrent?'沿用旧版账号名单':'空选沿用默认账号'"/></NFormItem>
   <NFormItem v-if="originalAccounts.length&&!draft.accountIds.length" label="旧版账号"><div>{{originalAccounts.join('、')}}<template v-if="!foregroundPlan"><br/><NCheckbox v-model:checked="followCurrent">改为跟随当前账号</NCheckbox></template></div></NFormItem>
   <NFormItem label="任务"><NSelect :value="draftTaskKeys" @update:value="setTasks" aria-label="计划任务" multiple filterable :options="taskOptions" placeholder="空选沿用当前已保存选择"/></NFormItem>
   <NSpace><NButton type="primary" :disabled="!changesReady||adopting" @click="save">保存计划</NButton><NButton :disabled="!changesReady||adopting" @click="useCurrent">采用当前已保存任务和参数</NButton><NButton :disabled="busy" @click="open=false">取消</NButton></NSpace>
  </NForm>
 </NModal>
</template>
