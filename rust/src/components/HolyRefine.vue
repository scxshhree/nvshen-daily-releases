<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NSelect, NInputNumber, NCheckbox, NModal } from 'naive-ui'
import type { LoginSnapshot } from '../types'
import { settingsState, settingsLoaded, loadSettings } from '../settings'
type Input={desired:number[];limit:number;diamonds:number;unlimited:boolean}
type RawItem={id:number;base_id:number;holy_eqm_attr:{pos:number;attr_id:number;attr_val:number}[];extra:{extra_k:number;extra_v:number}[];[key:string]:unknown}
type Saved={revision:string|null;options:Input}
type Catalog={partners:{partnerId:number;star:number;power:number}[];rules:{items:Record<string,{name:string;slots:number;group:number;cost:[number,number][]}>;maximums:Record<string,Record<string,number>>;names:Record<string,string>;lock_gold:Record<string,number>};saved:Saved}
type Result={detail:string;rolls:number;saves:number;spent:number;item:RawItem;receipts:string[];stopped:boolean;pending:boolean;success:boolean;historyId:string|null;historyError:string|null}
const props=defineProps<{session:LoginSnapshot|null}>()
const emit=defineEmits<{record:[name:string,state:'success'|'warning'|'error',detail:string]}>()
const native=isTauri(),catalog=ref<Catalog|null>(null),saved=ref<Saved|null>(null),items=ref<RawItem[]>([])
const partner=ref<number|null>(null),ident=ref<number|null>(null),target1=ref<number|null>(null),target2=ref<number|null>(null)
const limit=ref<number|null>(36),diamonds=ref<number|null>(0),unlimited=ref(false),busy=ref(false),operation=ref(''),error=ref(''),result=ref<Result|null>(null),confirm=ref(false)
let alive=true,epoch=0,confirmationStamp='',queuedPartner:number|null=null
const scope=computed(()=>JSON.stringify([props.session?.generation,props.session?.selected?.rid,props.session?.selected?.serverId,props.session?.selected?.name,props.session?.account,props.session?.channel,props.session?.connected]))
const connected=computed(()=>native&&props.session?.connected&&props.session.selected&&settingsLoaded.value)
const partnerOptions=computed(()=>catalog.value?.partners.map(row=>({label:`伙伴 ${row.partnerId} · ${row.star} 星 · 战力 ${row.power.toLocaleString()}`,value:row.partnerId}))||[])
const item=computed(()=>items.value.find(row=>row.id===ident.value)||null)
const info=computed(()=>item.value&&catalog.value?.rules.items[String(item.value.base_id)])
const itemOptions=computed(()=>items.value.map(row=>({label:`${catalog.value?.rules.items[String(row.base_id)]?.name||row.base_id} #${row.id}`,value:row.id})))
const attributeOptions=computed(()=>Object.entries(catalog.value?.rules.maximums[String(info.value?.group)]||{}).map(([key,max])=>({label:`${catalog.value?.rules.names[key]||key} · 满值 ${max}`,value:Number(key)})))
const input=computed<Input>(()=>({desired:[target1.value,...(info.value?.slots===2?[target2.value]:[])].filter((id):id is number=>id!==null),limit:limit.value||0,diamonds:diamonds.value??0,unlimited:unlimited.value}))
const valid=computed(()=>!!target1.value&&input.value.desired.length<=Number(info.value?.slots||0)&&input.value.desired.every(id=>attributeOptions.value.some(row=>row.value===id))&&Number.isInteger(input.value.limit)&&input.value.limit>=1&&input.value.limit<=500&&Number.isInteger(input.value.diamonds)&&input.value.diamonds>=0&&input.value.diamonds<=1_000_000)
const exactSaved=computed(()=>saved.value?.revision===settingsState.value.revision&&JSON.stringify(saved.value?.options)===JSON.stringify(input.value))
const ready=computed(()=>connected.value&&!busy.value&&props.session?.phase==='idle')
const canExecute=computed(()=>ready.value&&valid.value&&exactSaved.value&&!!item.value&&!!partner.value&&!result.value?.pending)
const count=computed(()=>item.value?.extra.find(row=>row.extra_k===10)?.extra_v||0)
const cost=computed(()=>info.value?.cost.map(([id,number])=>`${number.toLocaleString()} ${id===1?'金幣':id===10030?'原力石':`道具 ${id}`}`).join('、')||'')
function attrs(pending:boolean){return item.value?.holy_eqm_attr.filter(row=>pending?row.pos>=100:row.pos<100).map(row=>`${catalog.value?.rules.names[String(row.attr_id)]||row.attr_id} ${row.attr_val}`).join('、')||'无'}
function message(cause:unknown){return typeof cause==='string'?cause:'戰體洗練操作未完成'}
function current(token:number,revision:string|null){return alive&&token===epoch&&revision===settingsState.value.revision}
function stamp(){return JSON.stringify([scope.value,settingsState.value.revision,partner.value,ident.value,item.value,input.value])}
function invalidate(){confirm.value=false;confirmationStamp=''}
function selectItem(){invalidate();result.value=null;const ids=attributeOptions.value.map(row=>row.value);if(!ids.includes(target1.value||0))target1.value=ids[0]??null;if(info.value?.slots!==2||!ids.includes(target2.value||0))target2.value=null}
watch(scope,()=>{epoch++;queuedPartner=null;invalidate();catalog.value=null;items.value=[];partner.value=null;ident.value=null;result.value=null;if(busy.value)void invoke('holy_refine_stop').catch(()=>{})})
watch([input,()=>settingsState.value.revision,partner,ident],invalidate,{deep:true})
watch(ident,selectItem)
watch([()=>props.session?.phase,connected],()=>{void readQueuedItems()})
async function readQueuedItems(){if(queuedPartner===null||queuedPartner!==partner.value||!ready.value)return;queuedPartner=null;await readItems()}
async function read(){
 if(!ready.value)return
 busy.value=true;operation.value='read';error.value='';invalidate();const original=epoch,revision=settingsState.value.revision
 catalog.value=null;saved.value=null;items.value=[];partner.value=null;ident.value=null;result.value=null
 try{const value=await invoke<Catalog>('holy_refine_partners',{generation:props.session!.generation,revision});if(!current(original,revision))return;if(value.saved.revision!==revision)throw '洗練设置回包已变化，请重新读取';catalog.value=value;saved.value=value.saved;limit.value=value.saved.options.limit;diamonds.value=value.saved.options.diamonds;unlimited.value=value.saved.options.unlimited;target1.value=value.saved.options.desired[0]??null;target2.value=value.saved.options.desired[1]??null;partner.value=value.partners[0]?.partnerId??null}
 catch(cause){if(current(original,revision))error.value=message(cause)}finally{if(alive){busy.value=false;operation.value=''}}
 if(current(original,revision)&&partner.value){queuedPartner=partner.value;await readQueuedItems()}
}
async function readItems(){
 if(!ready.value||!partner.value)return
 queuedPartner=null
 busy.value=true;operation.value='read';error.value='';invalidate();const original=epoch,selected=partner.value,revision=settingsState.value.revision
 items.value=[];ident.value=null;result.value=null
 try{const value=await invoke<{partner:number;items:RawItem[]}>('holy_refine_equipment',{generation:props.session!.generation,revision,partner:selected});if(!current(original,revision)||partner.value!==selected)return;if(value.partner!==selected)throw '戰體回包不属于当前伙伴，请重新读取';items.value=value.items;ident.value=value.items[0]?.id??null;selectItem()}
 catch(cause){if(current(original,revision))error.value=message(cause)}finally{if(alive){busy.value=false;operation.value=''}}
}
async function save(){
 if(!ready.value||!valid.value)return
 busy.value=true;operation.value='save';error.value='';invalidate();const original=epoch,selected=JSON.parse(JSON.stringify(input.value)) as Input
 try{const value=await invoke<Saved>('holy_refine_save_options',{revision:settingsState.value.revision,input:selected});await loadSettings();if(original!==epoch)return;saved.value=value;emit('record','保存洗練条件','success','目标属性、次数和钻石限额已保存')}
 catch(cause){if(original===epoch)error.value=message(cause)}finally{busy.value=false;operation.value=''}
}
function ask(){if(!canExecute.value)return;confirmationStamp=stamp();confirm.value=true}
async function execute(){
 if(!canExecute.value||confirmationStamp!==stamp()){invalidate();return false}
 const selected=JSON.parse(JSON.stringify(item.value)) as RawItem,selectedPartner=partner.value!,generation=props.session!.generation,revision=settingsState.value.revision,original=epoch
 invalidate();busy.value=true;operation.value='execute';error.value=''
 try{const value=await invoke<Result>('holy_refine_execute',{generation,revision,partner:selectedPartner,ident:selected.id,original:selected});if(original!==epoch)return;result.value=value;if(value.item?.id===selected.id)items.value=items.value.map(row=>row.id===selected.id?value.item:row);emit('record','戰體洗練',value.pending?'warning':value.success?'success':'error',value.detail)}
 catch(cause){if(original===epoch)error.value=message(cause)}finally{busy.value=false;operation.value=''}
 return false
}
async function stop(){if(!busy.value)return;try{await invoke('holy_refine_stop')}catch(cause){error.value=message(cause)}}
onBeforeUnmount(()=>{alive=false;epoch++;invalidate();if(busy.value)void invoke('holy_refine_stop').catch(()=>{})})
</script>
<template>
 <section class="settings-section" aria-label="戰體洗練">
  <div class="section-title"><h2>戰體洗練</h2><NButton :disabled="!ready" :loading="busy&&operation==='read'" @click="read">读取伙伴与戰體</NButton></div>
  <p v-if="!connected">请连接当前已保存并绑定的角色。</p>
  <p v-if="error" class="login-error" role="alert">{{ error }}</p>
  <template v-if="catalog">
   <label>伙伴<NSelect v-model:value="partner" :options="partnerOptions" :disabled="busy" aria-label="洗練伙伴" @update:value="readItems" /></label>
   <label>戰體<NSelect v-model:value="ident" :options="itemOptions" :disabled="busy" aria-label="洗練戰體" /></label>
   <template v-if="item&&info">
    <p>已洗練 {{ count }} 次；已保存：{{ attrs(false) }}；待保存：{{ attrs(true) }}。</p>
    <p>每次：{{ cost }}。单锁 50 鑽石，双锁 200 鑽石。</p>
    <div class="parameter-grid">
     <label>目标属性 1<NSelect v-model:value="target1" :options="attributeOptions" :disabled="busy" /></label>
     <label v-if="info.slots===2">目标属性 2<NSelect v-model:value="target2" :options="attributeOptions" clearable placeholder="不选择" :disabled="busy" /></label>
     <label>本次洗練上限<NInputNumber v-model:value="limit" :min="1" :max="500" :precision="0" :disabled="busy" /></label>
     <label>本次鑽石上限<NInputNumber v-model:value="diamonds" :min="0" :max="1000000" :precision="0" :disabled="busy||unlimited" /></label>
    </div>
    <NCheckbox v-model:checked="unlimited" :disabled="busy">鑽石消耗无上限（仍受本次洗練次数限制）</NCheckbox>
    <p v-if="!unlimited">锁定消耗同时受已保存的每日“其他付费操作”预算限制。</p>
    <div class="parameter-actions"><NButton :disabled="!ready||!valid" :loading="busy&&operation==='save'" @click="save">保存洗練条件</NButton><NButton type="primary" :disabled="!canExecute" :loading="busy&&operation==='execute'" @click="ask">开始洗練</NButton><NButton :disabled="!busy||operation==='save'" @click="stop">停止</NButton></div>
    <p v-if="!exactSaved">执行前请保存当前洗練条件。</p>
   </template>
   <p v-else-if="!busy">该伙伴没有可洗練的戰體。</p>
  </template>
  <div v-if="result" role="status"><p>{{ result.detail }}</p><p>本次确认洗練 {{ result.rolls }} 次、保存 {{ result.saves }} 次，消耗鑽石 {{ result.spent }}。</p><p v-if="result.pending">已保留待核实记录，请先核查原操作，未重发。</p><p v-if="result.historyError" role="alert">{{ result.historyError }}</p><details v-if="result.receipts.length"><summary>本次收据</summary><p v-for="id in result.receipts" :key="id">{{ id }}</p></details></div>
  <NModal v-model:show="confirm" preset="dialog" title="确认戰體洗練" positive-text="按已保存条件执行" negative-text="取消" @positive-click="execute" @negative-click="invalidate"><p>{{ props.session?.selected?.name }} · {{ info?.name }} #{{ ident }}</p><p>目标：{{ input.desired.map(id=>catalog?.rules.names[String(id)]||id).join('、') }}；最多洗練 {{ limit }} 次。</p><p>{{ unlimited?'鑽石消耗无上限，不受每日鑽石预算限制':`最多消耗 ${diamonds} 鑽石，并受每日其他付费操作预算限制` }}。每次同时消耗 {{ cost }}。</p></NModal>
 </section>
</template>
