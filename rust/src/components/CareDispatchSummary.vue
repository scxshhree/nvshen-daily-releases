<script setup lang="ts">
import {onBeforeUnmount, ref, watch} from 'vue'
import {invoke, isTauri} from '@tauri-apps/api/core'
import {NButton} from 'naive-ui'

const props=defineProps<{accountId:string; rid:number; serverId:string; accountRevision:string|null; settingsRevision:string|null}>()
const fields=['todayReward','reward','orders','expected','assigned','uncertain','spent','accounted','pending'] as const
type Summary=Record<typeof fields[number],number>
type Page={accountId:string;accountRevision:string|null;settingsRevision:string|null;rid:number;serverId:string;day:number;summary:Summary|null}
const native=isTauri(),busy=ref(false),loaded=ref(false),error=ref(''),summary=ref<Summary|null>(null)
let epoch=0
function clear(){++epoch;busy.value=false;loaded.value=false;error.value='';summary.value=null}
watch(()=>[props.accountId,props.rid,props.serverId,props.accountRevision,props.settingsRevision],clear,{flush:'sync'})
onBeforeUnmount(clear)
async function refresh(){
  if(busy.value||!native)return
  clear();const token=epoch;busy.value=true
  try{
    const {accountId,accountRevision,settingsRevision,rid,serverId}=props
    const page=await invoke<Page>('care_dispatch_summary',{query:{accountId,accountRevision,settingsRevision}})
    if(token!==epoch)return
    if(!page||page.accountId!==accountId||page.rid!==rid||page.serverId!==serverId||page.accountRevision!==accountRevision||page.settingsRevision!==settingsRevision)throw '账号绑定或设置已变化，请重新读取'
    const s=page.summary
    if(s!==null&&(!s||!fields.every(k=>Number.isSafeInteger(s[k])&&s[k]>=0)||s.todayReward>s.reward||s.reward>s.expected||!Number.isSafeInteger(s.expected-s.spent-s.accounted)))throw '派遣统计数据无效'
    summary.value=s;loaded.value=true
  }catch(cause){if(token===epoch)error.value=typeof cause==='string'?cause:'派遣统计读取失败'}
  finally{if(token===epoch)busy.value=false}
}
</script>
<template>
  <div aria-label="角色派遣统计">
    <NButton :loading="busy" :disabled="!native||busy" @click="refresh">{{loaded?'刷新派遣统计':'读取派遣统计'}}</NButton>
    <template v-if="summary">
      <p>已确认领取 {{summary.orders}} 单，配置奖励累计 {{summary.reward}} 钻，今日 {{summary.todayReward}} 钻。</p>
      <p>预计奖励 {{summary.expected}} 钻（含进行中 {{summary.assigned}} 单）；已确认刷单支出 {{summary.spent}} 钻，保守记账 {{summary.accounted}} 钻，预计净收益 {{summary.expected-summary.spent-summary.accounted}} 钻。</p>
      <p>待核实奖励 {{summary.uncertain}} 笔，待核实扣款 {{summary.pending}} 笔。</p>
    </template>
    <p v-else-if="loaded" role="status">尚无原派遣账本。</p>
    <p v-if="error" role="alert">{{error}}</p>
  </div>
</template>
