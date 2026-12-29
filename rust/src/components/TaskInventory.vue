<script setup lang="ts">
import { computed, h, ref, watch } from 'vue'
import { NDataTable, NInput, NSelect, type DataTableColumns } from 'naive-ui'
import { Search } from '@lucide/vue'
import type { InventorySnapshot } from '../types'
const props=defineProps<{snapshot:InventorySnapshot}>()
const search=ref('')
const page=ref(0)
const pages=computed(()=>[{label:'全部',value:0},...props.snapshot.pages.map(row=>({label:row.label,value:row.page}))])
watch(pages,value=>{if(!value.some(row=>row.value===page.value))page.value=0})
const rows=computed(()=>{
  const keyword=search.value.trim().toLocaleLowerCase()
  const idKeyword=keyword.replace(/^#+/,'')
  return props.snapshot.items.filter(row=>(page.value===0 || row.page===page.value)
    && (`${row.name} ${row.baseId}`.toLocaleLowerCase().includes(keyword)
      || (keyword!==idKeyword && String(row.baseId).includes(idKeyword))))
})
const columns:DataTableColumns<InventorySnapshot['items'][number]>=[
  {title:'道具',key:'name',minWidth:160,render:row=>h('div',{class:'account-identity'},[
    h('span',{class:'inventory-name'},row.name),h('small',props.snapshot.pages.find(page=>page.page===row.page)?.label || ''),
  ])},
  {title:'数量',key:'quantity',width:110,align:'right',defaultSortOrder:'descend',sorter:(a,b)=>a.quantity-b.quantity,
    render:row=>row.quantity.toLocaleString('zh-CN')},
]
</script>
<template>
  <section class="task-inventory">
    <div class="section-title"><h2>背包</h2><span>{{ snapshot.pages.length }}/4 页 · {{ rows.length }} 条</span></div>
    <div class="inventory-toolbar">
      <NSelect v-model:value="page" :options="pages" aria-label="背包分类" />
      <NInput v-model:value="search" clearable placeholder="搜索名称或 #道具ID"><template #prefix><Search :size="15" /></template></NInput>
    </div>
    <NDataTable :columns="columns" :data="rows" :row-key="row=>`${row.page}:${row.baseId}`" :bordered="false"
      :pagination="{pageSize:20}" :scroll-x="270" />
  </section>
</template>
