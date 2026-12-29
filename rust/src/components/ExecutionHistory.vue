<script setup lang="ts">
import { h, onBeforeUnmount, onMounted, ref } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NCheckbox, NDataTable, NDatePicker, NDrawer, NDrawerContent, NInput, NPagination, NRadioGroup, NRadioButton, NTag, NTooltip, type DataTableColumns } from 'naive-ui'
import { RefreshCw, Search, ChevronRight } from '@lucide/vue'
import catalog from '../../data/tasks.json'
import type { ExecutionRecord } from '../types'
import ExecutionRecordDetails from './ExecutionRecordDetails.vue'

const rows = ref<ExecutionRecord[]>([])
const total = ref(0)
const page = ref(1)
const role = ref('')
const searchBy = ref<'role'|'id'>('role')
const dateRange = ref<[string, string] | null>(null)
const issuesOnly = ref(false)
const busy = ref(false)
const error = ref('')
const selected = ref<ExecutionRecord | null>(null)
let alive = true
let generation = 0
let appliedRole = ''
const pageSize = 20
const issue = (row:ExecutionRecord) => row.stopReason !== null || row.remaining.length > 0 || !!row.verification?.length || row.results.some(value=>['failed','pending','deferred','skipped'].includes(value.kind) || (value.remainingRewards ?? 0)>0 || value.observations?.some(row=>row.state!=='info'))
function status(row:ExecutionRecord){
  if(row.verification?.some(v=>v.writeResultUnknown)) return '结果待核实'
  if(row.verification?.some(v=>v.mirrorFinalizationPending)) return '本地记录待核实'
  if(!row.stopReason && !row.remaining.length && row.results.length && row.results.every(v=>v.kind==='skipped' && !v.done && !v.observations?.some(o=>o.state==='failed'))) return '未执行'
  if(issue(row)) return '有未完成'
  if(row.results.length && row.results.every(v=>v.kind==='queried')) return '已查询'
  return '已结束'
}
function name(key: string) {
  if (key === 'holy_refine') return '戰體洗練'
  if (key === 'labyrinth_merchant') return '陨落迷宫神秘商店'
  return catalog.find(row => row.key === key)?.name || key
}
const confirmed = (row:ExecutionRecord) => row.results.reduce((sum,value)=>sum+value.done,0)
const time = (value:string) => new Date(value).toLocaleString('zh-CN',{hour12:false})
async function load(reset=false) {
  const filter=role.value.trim()
  if (reset || filter!==appliedRole) page.value=1
  appliedRole=filter
  const token=++generation
  const issues=issuesOnly.value
  const [from,to]=dateRange.value ?? []
  const dates={...(from ? {dateFrom:from} : {}), ...(to ? {dateTo:to} : {})}
  selected.value=null;rows.value=[];total.value=0
  if (!isTauri()) {rows.value=[];total.value=0;return}
  busy.value=true;error.value=''
  try {
    if (searchBy.value==='id') {
      if (!filter) return
      const record=await invoke<ExecutionRecord|null>('execution_history_record',{id:filter,...dates})
      if (!alive || token!==generation) return
      if (record?.id===filter && (!issues || issue(record))) { rows.value=[record];total.value=1 }
      return
    }
    let target=page.value
    while (true) {
      const result=await invoke<{rows:ExecutionRecord[];total:number}>('execution_history',{
        query:{offset:(target-1)*pageSize,limit:pageSize,role:filter,issuesOnly:issues,...dates},
      })
      if (!alive || token!==generation) return
      const last=Math.max(1,Math.ceil(result.total/pageSize))
      if (!result.rows.length && target>last) {
        page.value=last
        if (result.total) {target=last;continue}
      }
      rows.value=result.rows;total.value=result.total
      break
    }
  } catch(cause) {
    if (alive && token===generation) {
      error.value=typeof cause==='string'?cause:'执行历史读取失败'
      rows.value=[];total.value=0
    }
  } finally {if (alive && token===generation) busy.value=false}
}
function selectPage(value:number) {page.value=value;void load()}
function setDateRange(value:string | [string,string] | null) {
  dateRange.value=Array.isArray(value) ? value : null
  void load(true)
}
function setSearchBy(value:'role'|'id') {
  searchBy.value=value;role.value='';page.value=1;void load(true)
}
function openDetail(row:ExecutionRecord) {
  if (alive && !busy.value && rows.value.includes(row)) selected.value=row
}
const columns:DataTableColumns<ExecutionRecord> = [
  {title:'时间',key:'at',width:170,render:row=>time(row.at)},
  {title:'角色',key:'role',minWidth:140,render:row=>h('div',{class:'account-identity'},[
    h('span',row.role.name),h('small',`${row.role.serverId} · ${row.role.rid}`),
  ])},
  {title:'状态',key:'state',width:120,render:row=>h(NTag,{type:issue(row)?'warning':'success',bordered:false,size:'small'},
    {default:()=>status(row)})},
  {title:'已确认',key:'confirmed',width:80,render:row=>confirmed(row)},
  {title:'任务',key:'tasks',minWidth:220,render:row=>row.results.map(value=>name(value.task)).join('、') || (row.resourcesQueried?'資源面板':'无任务结果')},
  {title:'',key:'open',width:48,render:row=>h(NTooltip,null,{
    trigger:()=>h(NButton,{quaternary:true,circle:true,'aria-label':`查看${row.role.name}执行记录`,onClick:()=>openDetail(row)},
      {icon:()=>h(ChevronRight,{size:16})}),default:()=> '查看记录',
  })},
]
onMounted(()=>{void load()})
onBeforeUnmount(()=>{alive=false;generation++})
</script>

<template>
  <section class="execution-history">
    <form class="activity-toolbar" @submit.prevent="load(true)">
      <NRadioGroup :value="searchBy" aria-label="搜索方式" @update:value="setSearchBy">
        <NRadioButton value="role">角色名</NRadioButton><NRadioButton value="id">执行编号</NRadioButton>
      </NRadioGroup>
      <NInput v-model:value="role" clearable :placeholder="searchBy==='role'?'搜索角色':'输入执行编号'" class="task-search"><template #prefix><Search :size="15" /></template></NInput>
      <NDatePicker type="daterange" clearable value-format="yyyy-MM-dd" format="yyyy-MM-dd"
        :formatted-value="dateRange" class="history-dates" start-placeholder="开始日期"
        end-placeholder="结束日期" aria-label="执行历史日期范围" @update:formatted-value="setDateRange" />
      <NCheckbox :checked="issuesOnly" @update:checked="value=>{issuesOnly=value;load(true)}">只看未完成</NCheckbox>
      <NTooltip><template #trigger><NButton quaternary circle aria-label="刷新执行历史" :loading="busy" @click="load()"><template #icon><RefreshCw :size="16" /></template></NButton></template>刷新</NTooltip>
    </form>
    <p v-if="error" class="login-error" role="alert">{{ error }}</p>
    <NDataTable :columns="columns" :data="rows" :row-key="row=>row.id" :loading="busy" :bordered="false" :scroll-x="750"
      :row-props="row=>({onDblclick:()=>openDetail(row)})">
      <template #empty><div class="empty-block tall"><strong>{{ busy?'正在读取历史':'暂无匹配记录' }}</strong></div></template>
    </NDataTable>
    <div class="history-pagination"><span>{{ total }} 条</span><NPagination :page="page" :page-size="pageSize" :item-count="total" :disabled="busy" :page-slot="5" @update:page="selectPage" /></div>
    <NDrawer :show="selected!==null" width="min(500px,100vw)" @update:show="value=>{if(!value)selected=null}">
      <NDrawerContent :title="selected?.role.name" closable>
        <template v-if="selected">
          <dl class="details-list">
            <div><dt>时间</dt><dd>{{ time(selected.at) }}</dd></div>
            <div><dt>执行编号</dt><dd style="overflow-wrap:anywhere;user-select:all">{{ selected.id }}</dd></div>
            <div><dt>角色</dt><dd>{{ selected.role.serverId }} · {{ selected.role.rid }}</dd></div>
            <div v-if="selected.caretakerMaintenance"><dt>来源</dt><dd>托管维护</dd></div>
            <div><dt>已确认</dt><dd>{{ confirmed(selected) }} 项</dd></div>
            <div v-if="selected.resourcesQueried"><dt>资源查询</dt><dd>{{ selected.resourcesQueried }} 项</dd></div>
          </dl>
          <p v-if="selected.stopReason" class="login-error">{{ selected.stopReason }}</p>
          <ExecutionRecordDetails :record="selected" :task-name="name" />
        </template>
      </NDrawerContent>
    </NDrawer>
  </section>
</template>

<style scoped>
.history-dates { width: 256px; max-width: 100%; }
</style>
