<script setup lang="ts">
import { computed, h } from 'vue'
import { NButton, NDataTable, NDrawer, NDrawerContent, NPagination, NSelect, type DataTableColumns } from 'naive-ui'
import { diamondCategories, historyLimit, ledgerDate, unverifiedLedgerState, useDiamondLedger, type RoleLedger, type LedgerEntry } from '../diamond-ledger'
const { native, page, rows, selected, busy, error, refresh,history,historyBusy,historyError,historyIndex,filters,openHistory,closeHistory,readHistory,filterHistory,goHistory } = useDiamondLedger()
const stateNames = { confirmed: '已确认', accounted: '待核实记账', pending: '待核实', cancelled: '已取消' }
const stateOptions=[{value:unverifiedLedgerState,label:'全部待核实'},...Object.entries(stateNames).map(([value,label])=>({value,label}))],categoryOptions=Object.entries(diamondCategories).map(([value,label])=>({value,label}))
const stamp=new Intl.DateTimeFormat('zh-CN',{timeZone:'Asia/Shanghai',year:'numeric',month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',second:'2-digit',hour12:false})
function timestamp(value:number){const d=new Date(value*1000);return Number.isNaN(d.getTime())?String(value):stamp.format(d)}
const historyEmpty=computed(()=>historyError.value?'历史未加载':historyBusy.value?'正在读取历史':history.value&&!history.value.available?'原目录中尚无钻石账本':history.value&&!history.value.initialized?'原账本尚无消费记录表':history.value?'没有匹配记录':'尚未读取历史')
const empty = computed(() => busy.value ? '正在读取钻石账本' : error.value ? '账本未加载'
  : !native ? '未连接应用内核' : !page.value?.sourceAvailable ? '工作区未就绪'
  : !page.value.available ? '当前目录尚无钻石账本' : !page.value.initialized ? '账本尚无消费记录表' : '暂无已绑定角色')
const columns: DataTableColumns<RoleLedger> = [
  { title: '角色 / 账号', key: 'name', minWidth: 180, render: row => h('div', [h('strong', row.name), h('small', { class: 'ledger-account' }, `${row.serverId} · RID ${row.rid}`), ...row.aliases.map(alias => h('small', { class: 'ledger-account' }, `${alias.account} (${alias.channel})`))]) },
  { title: '记账支出', key: 'spent', width: 100, render: row => row.totals.spent },
  { title: '其中待核实记账', key: 'accounted', width: 132, render: row => row.totals.accounted },
  { title: '关联操作奖励', key: 'income', width: 116, render: row => row.totals.income },
  { title: '待核实额度', key: 'pending', width: 116, render: row => `${row.totals.pending} (${row.totals.pendingCount}笔)` },
  { title: '分项支出', key: 'categories', minWidth: 180, render: row => Object.entries(row.categories).filter(([, totals]) => totals.spent > 0).map(([key, totals]) => `${diamondCategories[key]} ${totals.spent}`).join('、') || '无' },
  { title: '', key: 'details', width: 140, render: row => h('div',{class:'ledger-actions'},[
    h(NButton, { size: 'small', text: true, onClick: () => openHistory(row), 'aria-label': `查看${row.name}钻石明细` }, { default: () => '明细' }),
    h(NButton, { size: 'small', text: true, onClick: () => openHistory(row,unverifiedLedgerState), 'aria-label': `查看${row.name}待核实明细` }, { default: () => '待核实明细' }),
  ]) },
]
const detailColumns: DataTableColumns<LedgerEntry> = [
  { title: '日期 (UTC+8)', key: 'day', width: 128, render: row => ledgerDate(row.day) },
  { title: '项目', key: 'category', width: 140, render: row => diamondCategories[row.category] },
  { title: '原账号别名', key: 'alias', minWidth: 175, render: ({alias}) => alias
    ? h('div',[h('span',`${alias.account} (${alias.channel})`),h('small',{class:'ledger-account'},alias.id)])
    : '原账号别名未保存' },
  { title: '原状态', key: 'state', width: 120, render: row => stateNames[row.state] },
  { title: '预留', key: 'reserved', width: 70 },
  { title: '记账支出', key: 'spent', width: 100, render: row => row.spent ?? '—' },
  { title: '关联奖励', key: 'income', width: 100 },
  { title:'创建时间 (UTC+8)',key:'created',width:180,render:row=>timestamp(row.created) },
  { title:'更新时间 (UTC+8)',key:'updated',width:180,render:row=>timestamp(row.updated) },
  { title:'原交易编号',key:'id',minWidth:220,render:row=>h('span',{style:'overflow-wrap:anywhere;user-select:all'},row.id) },
]
</script>
<template>
  <section class="diamond-ledger" aria-label="今日钻石账本">
    <div class="ledger-toolbar"><div><strong>今日钻石账本</strong><span v-if="page">{{ ledgerDate(page.day) }} · 本机 UTC+8 日期</span></div><NButton :disabled="!native" :loading="busy" @click="refresh">刷新账本</NButton></div>
    <p class="ledger-note">记账支出包含待核实记账；关联奖励只累计已确认记录。待核实额度保留所有日期的未决记录。</p>
    <p v-if="error" class="ledger-error" role="alert">{{ error }}</p>
    <NDataTable :columns="columns" :data="rows" :row-key="row => `${row.rid}/${row.serverId}`" :loading="busy" :bordered="false" :scroll-x="1090" size="small"><template #empty><div class="ledger-empty" role="status">{{ empty }}</div></template></NDataTable>
    <NDrawer :show="selected !== null" width="min(960px,100vw)" @update:show="show => { if (!show) closeHistory() }"><NDrawerContent :title="`${selected?.name ?? ''} · 钻石明细`" closable>
      <p v-if="selected">{{selected.serverId}} · RID {{selected.rid}}</p>
      <div class="ledger-filters">
        <label>开始日期 (UTC+8)<input type="date" aria-label="账本开始日期" :value="filters.from" @input="filterHistory({from:($event.target as HTMLInputElement).value})"/></label>
        <label>结束日期 (UTC+8)<input type="date" aria-label="账本结束日期" :value="filters.to" @input="filterHistory({to:($event.target as HTMLInputElement).value})"/></label>
        <NButton size="small" :disabled="!filters.from&&!filters.to" @click="filterHistory({from:'',to:''})">全部日期</NButton>
        <NSelect clearable :value="filters.state" :options="stateOptions" placeholder="全部状态" aria-label="账本状态" @update:value="v=>filterHistory({state:v})"/>
        <NSelect clearable :value="filters.category" :options="categoryOptions" placeholder="全部分类" aria-label="账本分类" @update:value="v=>filterHistory({category:v})"/>
        <NButton size="small" :loading="historyBusy" @click="readHistory">刷新明细</NButton>
      </div>
      <p v-if="historyError" class="ledger-error" role="alert">{{historyError}}</p>
      <NDataTable :columns="detailColumns" :data="history?.entries ?? []" :row-key="row => row.id" :loading="historyBusy" :bordered="false" :scroll-x="1460" size="small"><template #empty><p role="status">{{historyEmpty}}</p></template></NDataTable>
      <div v-if="history?.available && history.initialized" class="history-pagination"><span>共 {{history.total}} 条</span><NPagination :page="historyIndex" :item-count="history.total" :page-size="historyLimit" :page-slot="5" :disabled="historyBusy || !history.total" @update:page="goHistory"/></div>
    </NDrawerContent></NDrawer>
  </section>
</template>
<style scoped>
.diamond-ledger{padding-top:18px;border-top:1px solid #30343a;letter-spacing:0;min-width:0}.ledger-toolbar{display:flex;align-items:center;justify-content:space-between;gap:12px}.ledger-toolbar span{display:block;margin-top:6px;color:#8c99a5;font-size:12px}.ledger-note{color:#8c99a5;font-size:12px;line-height:1.8}.ledger-error{color:#e37979;font-size:12px;overflow-wrap:anywhere}.ledger-empty{min-height:180px;display:grid;place-items:center;color:#8c99a5}.diamond-ledger :deep(.ledger-account){display:block;color:#8c99a5;overflow-wrap:anywhere;white-space:normal;margin-top:4px}
.diamond-ledger :deep(.ledger-actions){display:flex;flex-wrap:wrap;gap:4px 8px}
</style>
<style scoped>
.ledger-filters{display:flex;flex-wrap:wrap;align-items:end;gap:8px;margin:10px 0 14px}.ledger-filters label{display:grid;gap:4px;font-size:12px}.ledger-filters input{font:inherit;color:inherit;background:transparent;border:1px solid currentColor;border-radius:3px;padding:5px}.ledger-filters :deep(.n-select){width:140px}.ledger-account{display:block;overflow-wrap:anywhere}
</style>
