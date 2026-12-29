<script setup lang="ts">
import { computed, h, ref, watch } from 'vue'
import { NButton, NCheckbox, NDataTable, NDrawer, NDrawerContent, NInput, NSelect, NTag, NTooltip, type DataTableColumns } from 'naive-ui'
import { CheckCheck, History, ListOrdered, RefreshCw, Search, Square } from '@lucide/vue'
import type { ActivityCadence, ActivityDetailSnapshot, ActivityEntry, ActivitySnapshot } from '../types'
import { activityCadenceLabels, activityClaimScope, activityScope, activityTierClaimAims, hasActivityClaim, type ActivityClaimTarget } from '../activity-details'
import ActivityDetail from './ActivityDetail.vue'

const props = withDefaults(defineProps<{ snapshot: ActivitySnapshot | null; busy: boolean; connected: boolean; error: string; details?:Record<number,ActivityDetailSnapshot>;detailErrors?:Record<number,string>;detailBusyBid?:number|null;countBusy?:boolean;stopId?:string|null;claimSupported?:boolean;claimEnabled?:boolean;autoDiscovery?:boolean;discoveryDisabled?:boolean;discoveryError?:string }>(),{details:()=>({}),detailErrors:()=>({}),detailBusyBid:null,countBusy:false,stopId:null})
const emit = defineEmits<{ refresh: [countDetails:boolean]; stop: [id:string];detail:[bid:number,force:boolean];count:[bids:number[]];claim:[target:ActivityClaimTarget,identity:string];discovery:[enabled:boolean] }>()
const search = ref('')
const countOnRefresh = ref(false)
const historyOpen = ref(false)
const discoveryHistory = computed(() => [...(props.snapshot?.discovery?.history ?? [])].reverse())
watch(() => props.snapshot && [props.snapshot.generation, props.snapshot.role.rid, props.snapshot.role.serverId].join(':'),
  () => { historyOpen.value = false })
const expanded = ref<number[]>([])
const expandedSource = ref<string|null>(null)
function expand(keys:(string|number)[]){
  const bid=keys.length?Number(keys[keys.length-1]):null
  const row=rows.value.find(row=>row.bid===bid)
  expandedSource.value=row?rowIdentity(row):null
  expanded.value=bid===null || !expandedSource.value?[]:[bid]
  if(row && supported(row) && props.connected && !reading.value)emit('detail',row.bid,false)
}
const claimableOnly = ref(false)
const cadenceLabels = activityCadenceLabels
const cadenceKeys = Object.keys(cadenceLabels) as ActivityCadence[]
const cadenceOptions = [{value:'all',label:'全部周期'},...cadenceKeys.map(key=>({value:key,label:cadenceLabels[key]}))]
const sortOptions = [{value:'remaining',label:'剩余时间'},{value:'title',label:'名称'},{value:'id',label:'活动 ID'},{value:'claim',label:'可领优先'},{value:'cadence',label:'按周期'}]
const cycle = ref<ActivityCadence|'all'>('all')
const order = ref('remaining')
const cadenceFor = (row:ActivityEntry) => props.snapshot?.cadenceByBid?.[row.bid]
const cadenceRank = (row:ActivityEntry) => cadenceKeys.indexOf(cadenceFor(row) ?? 'other')
function remainingSeconds(row:ActivityEntry) {
  const clock=props.snapshot?.serverTime
  const absolute=row.endsAt!==null && clock!==undefined ? Math.max(0,row.endsAt-clock) : null
  return row.remainingSeconds>0 ? Math.min(row.remainingSeconds,absolute??row.remainingSeconds) : absolute
}
function remainingText(row:ActivityEntry) {
  const seconds=remainingSeconds(row)
  if (seconds===null) return cadenceFor(row)==='permanent' ? '常驻' : '未提供'
  if (seconds===0) return '已结束'
  const days=Math.floor(seconds/86400), hours=Math.floor(seconds/3600)%24, minutes=Math.floor(seconds/60)%60
  if (days) return `${days}天${hours}时`
  if (hours) return `${hours}时${minutes}分`
  return minutes ? `${minutes}分` : '不足1分'
}
const rows = computed(() => {
  const keyword=search.value.trim().toLocaleLowerCase()
  const found=(props.snapshot?.activities || []).filter(row =>
    (!claimableOnly.value || row.claimable>0) && (cycle.value==='all' || cadenceFor(row)===cycle.value)
    && [row.title,row.subtitle,row.rule,String(row.bid)].some(text=>text.toLocaleLowerCase().includes(keyword)))
  const remaining=(a:ActivityEntry,b:ActivityEntry)=>(remainingSeconds(b)??0)-(remainingSeconds(a)??0)
  return found.sort((a,b)=>{
    switch(order.value){
      case 'title': return a.title.localeCompare(b.title,'zh-CN')
      case 'id': return a.bid-b.bid
      case 'claim': return b.claimable-a.claimable || remaining(a,b)
      case 'cadence': return cadenceRank(a)-cadenceRank(b) || remaining(a,b)
      default: return remaining(a,b)
    }
  })
})
const supported=(row:ActivityEntry)=>!!row.detailRoute && row.detailRoute!=='unavailable'
const visibleBids=computed(()=>[...new Set(rows.value.filter(supported).map(row=>row.bid))])
const reading=computed(()=>props.busy || props.countBusy || props.detailBusyBid!==null)
const canCount=computed(()=>props.connected && !props.error && !reading.value && visibleBids.value.length>0)
const canClaim=computed(()=>props.claimSupported && props.claimEnabled && props.connected && !props.error && !reading.value)
const cadenceClaim=computed(()=>cycle.value==='all'?null:activityClaimScope({kind:'cadence',cadence:cycle.value},props.snapshot))
function rowIdentity(row:ActivityEntry){const catalog=props.snapshot;return catalog&&props.connected?`${catalog.generation}:${row.detailRoute}:${activityScope(row,catalog)}`:null}
const expandedIdentity=computed(()=>{const row=rows.value.find(r=>expanded.value.includes(r.bid));return row?rowIdentity(row):null})
watch(expandedIdentity,current=>{if(current!==expandedSource.value){expanded.value=[];expandedSource.value=null}})
function stop(event:MouseEvent){const id=(event.currentTarget as HTMLElement).dataset.requestId;if(id)emit('stop',id)}
function readCounts(){if(canCount.value)emit('count',[...visibleBids.value])}
function claimCadence(event:MouseEvent){
  const identity=(event.currentTarget as HTMLElement).dataset.scope
  if(canClaim.value && cycle.value!=='all' && identity && identity===cadenceClaim.value?.identity)emit('claim',{kind:'cadence',cadence:cycle.value},identity)
}
function detailFor(row:ActivityEntry){
  const detail=props.details[row.bid],catalog=props.snapshot
  if(!detail || !catalog || !props.connected || !supported(row) || detail.route!==row.detailRoute || detail.generation!==catalog.generation
    || detail.epoch!==catalog.epoch || detail.role.rid!==catalog.role.rid || detail.role.serverId!==catalog.role.serverId
    || activityScope(row,catalog)!==activityScope(detail.event,catalog))return null
  return detail
}
function countText(row:ActivityEntry){
  if(!supported(row))return '不支持'
  if(props.detailBusyBid===row.bid)return '读取中'
  if(props.detailErrors[row.bid])return '读取失败'
  const detail=detailFor(row)
  return detail ? (detail.route==='general'?`${detail.taskCount??detail.rows.length} 项任务`:`${detail.rows.length} 行`) : '未读取'
}
const time = (value: number) => new Intl.DateTimeFormat('zh-CN', { timeZone: 'Asia/Shanghai', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hour12: false }).format(value * 1000)
const columns: DataTableColumns<ActivityEntry> = [
  { type: 'expand', renderExpand: row => {
    const source=rowIdentity(row),detail=detailFor(row),target={kind:'single',bid:row.bid} as const
    const claimIdentity=activityClaimScope(target,props.snapshot)?.identity
    const tierClaimAims=props.claimSupported && !props.detailErrors[row.bid]?activityTierClaimAims(detail):[]
    return h('div', { class: 'activity-rule' }, [
    h('p', row.rule || '服务端未提供规则'), row.timeLabel ? h('p', row.timeLabel) : null,
    h(ActivityDetail,{key:claimIdentity,snapshot:detail,busy:props.detailBusyBid===row.bid,error:props.detailErrors[row.bid] || '',supported:supported(row),connected:props.connected&&!reading.value,
    claimAvailable:props.claimSupported&&hasActivityClaim(detail)&&!props.detailErrors[row.bid],claimEnabled:canClaim.value,onClaim:()=>{
      const current=rows.value.find(r=>r.bid===row.bid)
      if(canClaim.value && claimIdentity && source && current && rowIdentity(current)===source && expanded.value.includes(row.bid)
        && hasActivityClaim(detailFor(current)) && !props.detailErrors[row.bid])emit('claim',target,claimIdentity)
    },tierClaimAims,onClaimTier:aim=>{
      const current=rows.value.find(r=>r.bid===row.bid)
      if(!canClaim.value || !source || !current || rowIdentity(current)!==source || !expanded.value.includes(row.bid)
        || !tierClaimAims.includes(aim) || props.detailErrors[row.bid] || !activityTierClaimAims(detailFor(current)).includes(aim))return
      const tier={kind:'tier',bid:row.bid,aim} as const
      const identity=activityClaimScope(tier,props.snapshot)?.identity
      if(identity)emit('claim',tier,identity)
    },onRefresh:()=>{
      const current=rows.value.find(r=>r.bid===row.bid)
      if(source && current && rowIdentity(current)===source && expanded.value.includes(row.bid) && !reading.value)emit('detail',row.bid,true)
    }}),
  ])} },
  { title: '活动', key: 'title', minWidth: 180, render: row => h('div', { class: 'account-identity' }, [h('span', row.title), h('small', row.subtitle ? `${row.bid} · ${row.subtitle}` : String(row.bid))]) },
  { title: '周期', key: 'cadence', width: 80, render: row => {const key=cadenceFor(row);return key ? cadenceLabels[key] : '未确认'} },
  { title: '可领', key: 'claimable', width: 80, render: row => row.claimable ? h(NTag, { type: 'success', size: 'small', bordered: false }, { default: () => row.claimable }) : '0' },
  { title: '详情条数', key: 'detailCount', width: 108, render: countText },
  { title: '剩余时间', key: 'endsAt', width: 160, render: row => h('div', { class: 'account-identity' }, [
    h('span', remainingText(row)), row.endsAt===null ? null : h('small', time(row.endsAt)),
  ]) },
]
</script>

<template>
  <section class="activity-overview">
    <div class="activity-toolbar">
      <div class="segmented"><button :class="{ selected: !claimableOnly }" @click="claimableOnly = false">全部 <span>{{ snapshot?.activities.length ?? 0 }}</span></button><button :class="{ selected: claimableOnly }" @click="claimableOnly = true">可领取 <span>{{ snapshot?.activities.filter(row => row.claimable > 0).length ?? 0 }}</span></button></div>
      <NInput v-model:value="search" clearable placeholder="搜索活动" class="task-search"><template #prefix><Search :size="15" /></template></NInput>
      <NSelect v-model:value="cycle" :options="cadenceOptions" :virtual-scroll="false" aria-label="活动周期" style="width: 122px"/>
      <NSelect v-model:value="order" :options="sortOptions" :virtual-scroll="false" aria-label="活动排序" style="width: 122px"/>
      <NCheckbox :checked="autoDiscovery" :disabled="discoveryDisabled" @update:checked="emit('discovery', $event)">自动发现活动</NCheckbox>
      <NCheckbox v-model:checked="countOnRefresh" :disabled="reading" aria-label="刷新时统计任务数">刷新时统计任务数</NCheckbox>
      <NTooltip v-if="snapshot?.discovery"><template #trigger><NButton quaternary circle aria-label="活动变更记录" @click="historyOpen = true"><template #icon><History :size="16" /></template></NButton></template>活动变更记录</NTooltip>
      <NButton v-if="claimSupported && cycle!=='all'" :key="cadenceClaim?.identity" :data-scope="cadenceClaim?.identity" size="small" :disabled="!canClaim || !cadenceClaim" @click="claimCadence"><template #icon><CheckCheck :size="15" /></template>领取{{ cadenceLabels[cycle] }}活动奖励</NButton>
      <NTooltip v-if="!countBusy"><template #trigger><NButton quaternary circle aria-label="读取筛选活动条数" :disabled="!canCount" @click="readCounts"><template #icon><ListOrdered :size="16" /></template></NButton></template>读取筛选活动条数</NTooltip>
      <NTooltip><template #trigger><NButton v-if="stopId" :key="stopId" :data-request-id="stopId" quaternary circle aria-label="停止活动查询" @click="stop"><template #icon><Square :size="16" /></template></NButton><NButton v-else quaternary circle aria-label="刷新活动" :disabled="!connected || reading" @click="emit('refresh', countOnRefresh)"><template #icon><RefreshCw :size="16" /></template></NButton></template>{{ stopId ? '停止查询' : '刷新活动' }}</NTooltip>
    </div>
    <p v-if="discoveryError" class="login-error" role="alert">{{ discoveryError }}</p>
    <p v-if="snapshot?.discoveryError" class="login-error" role="alert">{{ snapshot.discoveryError }}</p>
    <p v-if="error" class="login-error" role="alert">{{ error }}</p>
    <div v-if="snapshot" class="activity-observed"><span>{{ snapshot.role.name }}</span><span>{{ new Date(snapshot.observedAt).toLocaleTimeString('zh-CN', { hour12: false }) }}</span></div>
    <NDataTable :columns="columns" :data="rows" :row-key="row => row.bid" :expanded-row-keys="expanded" :loading="busy" :bordered="false" :scroll-x="660" @update:expanded-row-keys="expand"><template #empty><div class="empty-block tall"><strong>{{ busy ? '正在读取活动' : !connected ? '未连接游戏会话' : snapshot ? '暂无匹配活动' : '暂无活动快照' }}</strong></div></template></NDataTable>
  </section>
  <NDrawer v-if="snapshot?.discovery" v-model:show="historyOpen" width="min(440px, 100vw)">
    <NDrawerContent :title="`活动变更 · ${snapshot.role.name}`" closable>
      <p v-if="!discoveryHistory.length">暂无活动变更</p>
      <ol v-else class="discovery-history">
        <li v-for="(change, index) in discoveryHistory" :key="`${change.capturedAt}:${index}`">
          <strong>{{ time(change.capturedAt) }}{{ change.first ? ' · 初次扫描' : '' }}</strong>
          <div v-if="change.added.length">新增：{{ change.added.join('、') }}</div>
          <div v-if="change.removed.length">移除：{{ change.removed.join('、') }}</div>
          <div v-if="change.changed.length">变更：{{ change.changed.join('、') }}</div>
        </li>
      </ol>
    </NDrawerContent>
  </NDrawer>
</template>

<style scoped>
.discovery-history { display: grid; gap: 12px; margin: 0; padding-left: 22px; overflow-wrap: anywhere; }
</style>
