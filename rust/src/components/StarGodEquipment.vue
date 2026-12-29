<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { NButton, NCheckbox, NFormItem, NInput, NInputNumber, NModal, NSelect, NSpace, NTable, useDialog } from 'naive-ui'
import { settingsState, settingsLoaded } from '../settings'

interface Partner { partnerId:number; star:number; power:number }
interface Fish { fishId:number; name:string; careerType:number; star:number; capacity:number }
interface Equipment { partnerId:number; ordinary:[number,number][]; extension:[number,number][] }
interface SavedReceipt { id:string; status:string; partner:number; combination:[number,number][] }
interface Catalog { partners:Partner[]; fish:Fish[]; equipment:Equipment[]; receipts:SavedReceipt[] }
interface Preview { previewId:string; partner:number; layout:[number,number][]; displaced:[number,number][]; temporary:[number,number][] }
const props=defineProps<{ connected:boolean; disabled:boolean; sessionScope:string }>()
const dialog=useDialog()
const show=ref(false), busy=ref(false), password=ref(''), unlocked=ref(false), error=ref(''), message=ref('')
const handle=ref(''), catalog=ref<Catalog|null>(null), preview=ref<Preview|null>(null), partner=ref<number|null>(null), release=ref(false)
const rows=ref<[number,number][]>([[38,8],[0,0],[0,0],[0,0]])
let generation=0,alive=true
let confirmation:ReturnType<typeof dialog.warning>|undefined
let confirmationGeneration=0
let listenReady:Promise<boolean>|undefined,unlisten:UnlistenFn|undefined,openEpoch:number|null=null,revokedEpoch=0
function watchNativePause():Promise<boolean>{
  if(listenReady)return listenReady
  listenReady=listen<number>('android-foreground-revoked',({payload})=>{
    if(!alive||!Number.isSafeInteger(payload)||payload<=revokedEpoch)return
    revokedEpoch=payload
    if(openEpoch!==null&&openEpoch<revokedEpoch)void close()
  },{target:'main'}).then(stop=>{if(!alive){stop();return false}unlisten=stop;return true},()=>{listenReady=undefined;return false})
  return listenReady
}
function dismissConfirmation(){confirmationGeneration++;confirmation?.destroy();confirmation=undefined}
const total=computed(()=>rows.value.reduce((sum,row)=>sum+(row[1]||0),0))
const partnerOptions=computed(()=>[...(catalog.value?.partners||[])].sort((a,b)=>b.power-a.power).map(row=>({label:`伙伴 ${row.partnerId} · ${row.star} 星 · 战力 ${row.power}`,value:row.partnerId})))
const activeRows=computed(()=>rows.value.filter(row=>row[1]>0))
const canPreview=computed(()=>!busy.value&&unlocked.value&&partner.value!==null&&total.value>=1&&total.value<=8&&rows.value.every(row=>row[1]===0||row[0]>0)&&new Set(activeRows.value.map(row=>row[0])).size===activeRows.value.length)
function fishName(id:number){return catalog.value?.fish.find(row=>row.fishId===id)?.name||String(id)}
function options(index:number){return [{label:'不使用',value:0},...(catalog.value?.fish||[]).filter(fish=>!rows.value.some((row,i)=>i!==index&&row[1]>0&&row[0]===fish.fishId)).map(fish=>({label:`${fish.name} · ${fish.star} 星`,value:fish.fishId}))]}
function status(value:string){return ({pending:'待恢复',applied:'已穿戴',restoring:'恢复未完成',restored:'已恢复'} as Record<string,string>)[value]||value}
watch([rows,partner,release],()=>{preview.value=null;dismissConfirmation()}, {deep:true})
watch(()=>props.sessionScope,()=>void close())
watch(()=>props.connected,value=>{if(!value)void close()})
watch(()=>settingsState.value.revision,()=>{preview.value=null; if(show.value)void close()})
async function open(){
  if(!isTauri()||!props.connected||props.disabled||!settingsLoaded.value||busy.value)return
  const scope=props.sessionScope,revision=settingsState.value.revision
  const closing=close(),token=generation;busy.value=true;error.value='';message.value=''
  try{await closing
    const observingPause=await watchNativePause()
    if(!alive||token!==generation||scope!==props.sessionScope||revision!==settingsState.value.revision||!props.connected||props.disabled||!settingsLoaded.value)return
    const value=await invoke<{handle:string;foregroundEpoch?:number}>('stargod_open',{revision})
    if(!alive||token!==generation){await invoke('stargod_close',{handle:value.handle}).catch(()=>{});return}
    if(value.foregroundEpoch!==undefined&&(!observingPause||!Number.isSafeInteger(value.foregroundEpoch)||value.foregroundEpoch<revokedEpoch)){
      await invoke('stargod_close',{handle:value.handle}).catch(()=>{})
      throw '前台授权已变化，请重新打开星神穿戴'
    }
    openEpoch=value.foregroundEpoch??null
    handle.value=value.handle;show.value=true;password.value='';unlocked.value=false;catalog.value=null
  }catch(cause){if(alive&&token===generation)error.value=typeof cause==='string'?cause:'星神穿戴打开失败'}
  finally{if(alive&&token===generation)busy.value=false}
}
async function close(){
  dismissConfirmation();generation++;openEpoch=null;const previous=handle.value;handle.value='';show.value=false;password.value='';unlocked.value=false;preview.value=null;catalog.value=null;busy.value=false
  if(previous&&isTauri())await invoke('stargod_close',{handle:previous}).catch(()=>{})
}
async function work(action:()=>Promise<void>){
  if(busy.value||!handle.value)return;const token=generation;busy.value=true;error.value='';message.value=''
  try{await action()}catch(cause){if(alive&&token===generation)error.value=typeof cause==='string'?cause:'星神穿戴操作未完成，原记录保留'}
  finally{if(alive&&token===generation)busy.value=false}
}
async function refresh(){
  const token=generation,id=handle.value;const value=await invoke<Catalog>('stargod_query',{handle:id})
  if(!alive||token!==generation||id!==handle.value)return
  catalog.value=value;preview.value=null
  if(!value.partners.some(row=>row.partnerId===partner.value))partner.value=value.partners[0]?.partnerId??null
}
async function unlock(){
  const attempt=password.value;password.value='';const token=generation,id=handle.value
  await work(async()=>{await invoke('stargod_unlock',{handle:id,password:attempt})
    if(!alive||token!==generation||id!==handle.value)return;unlocked.value=true;await refresh()
    if(!alive||token!==generation||id!==handle.value)return
    const target=catalog.value?.fish.find(fish=>fish.fishId===38)||catalog.value?.fish[0]
    rows.value=[[target?.fishId||0,8],[0,0],[0,0],[0,0]]
  })
}
async function makePreview(){
  await work(async()=>{const token=generation,id=handle.value;preview.value=null
    const value=await invoke<Preview>('stargod_preview',{handle:id,input:{partner:partner.value,rows:rows.value.map(row=>[row[0]||0,row[1]||0]),release:release.value}})
    if(alive&&token===generation&&id===handle.value)preview.value=value
  })
}
function confirmApply(){
  const selected=preview.value;if(!selected||busy.value)return
  const token=generation,id=handle.value;dismissConfirmation();const dialogId=confirmationGeneration
  confirmation=dialog.warning({title:'确认执行星神穿戴',content:'按当前预览调整普通槽位，并保存原方案供恢复。',positiveText:'执行穿戴',negativeText:'取消',onNegativeClick:()=>{if(dialogId===confirmationGeneration){confirmation=undefined;confirmationGeneration++}},onPositiveClick:()=>{
    if(!alive||token!==generation||id!==handle.value||dialogId!==confirmationGeneration||preview.value?.previewId!==selected.previewId)return
    confirmation=undefined;confirmationGeneration++
    return work(async()=>{
      preview.value=null
      const result=await invoke<{receiptId:string}>('stargod_apply',{handle:id,previewId:selected.previewId})
      if(alive&&token===generation&&id===handle.value){message.value=`穿戴已独立确认；恢复记录 ${result.receiptId}`;await refresh()}
    })
  }})
}
function confirmRestore(receipt:SavedReceipt){
  if(busy.value||receipt.status==='restored')return
  const token=generation,id=handle.value;dismissConfirmation();const dialogId=confirmationGeneration
  confirmation=dialog.warning({title:'恢复原穿戴方案',content:`使用伙伴 ${receipt.partner} 的记录恢复此次操作涉及的槽位。手动改变过穿戴时会拒绝覆盖。`,positiveText:'恢复原方案',negativeText:'取消',onNegativeClick:()=>{if(dialogId===confirmationGeneration){confirmation=undefined;confirmationGeneration++}},onPositiveClick:()=>{
    if(!alive||token!==generation||id!==handle.value||dialogId!==confirmationGeneration||!catalog.value?.receipts.some(row=>row.id===receipt.id&&row.status!=='restored'))return
    confirmation=undefined;confirmationGeneration++
    return work(async()=>{
      preview.value=null
      await invoke('stargod_restore',{handle:id,receiptId:receipt.id})
      if(alive&&token===generation&&id===handle.value){message.value='原穿戴方案已完整确认恢复';await refresh()}
    })
  }})
}
onBeforeUnmount(()=>{alive=false;unlisten?.();void close()})
</script>

<template>
  <NButton secondary :disabled="!isTauri()||!connected||disabled||!settingsLoaded||busy" @click="open">星神穿戴</NButton>
  <p v-if="error&&!show" class="login-error" role="alert">{{ error }}</p>
  <NModal :show="show" preset="card" title="星神穿戴" :mask-closable="false" @update:show="value=>{if(!value)void close()}">
    <NSpace vertical>
      <p v-if="error" class="login-error" role="alert">{{ error }}</p><p v-if="message" role="status">{{ message }}</p>
      <template v-if="!unlocked">
        <NFormItem label="星神穿戴密码"><NInput v-model:value="password" type="password" show-password-on="click" autocomplete="off" :disabled="busy" @keyup.enter="unlock" /></NFormItem>
        <NButton type="primary" :loading="busy" :disabled="busy||!password" @click="unlock">在线验证本次打开</NButton>
      </template>
      <template v-else>
        <NFormItem label="伙伴"><NSelect v-model:value="partner" :options="partnerOptions" :disabled="busy" /></NFormItem>
        <NSpace v-for="(row,index) in rows" :key="index" align="center">
          <NFormItem :label="`组合 ${index+1}`"><NSelect v-model:value="row[0]" :options="options(index)" :disabled="busy" /></NFormItem>
          <NFormItem label="份数"><NInputNumber v-model:value="row[1]" :min="0" :max="8" :precision="0" :disabled="busy" /></NFormItem>
        </NSpace>
        <p>共 {{ total }} / 8 份；份数为零的组合不使用。</p>
        <NCheckbox v-model:checked="release" :disabled="busy">允许从其他伙伴腾出必要的普通穿戴人数额度</NCheckbox>
        <NSpace><NButton :loading="busy" :disabled="busy" @click="work(refresh)">刷新穿戴和记录</NButton><NButton :disabled="!canPreview" @click="makePreview">预览组合</NButton><NButton type="primary" :disabled="busy||!preview" @click="confirmApply">执行已预览组合</NButton></NSpace>
        <template v-if="preview">
          <NTable :single-line="false"><thead><tr><th>普通槽位</th><th>计划星神</th></tr></thead><tbody><tr v-for="row in preview.layout" :key="row[0]"><td>{{ row[0] }}</td><td>{{ fishName(row[1]) }}</td></tr></tbody></NTable>
          <p v-for="row in preview.displaced" :key="`${row[0]}-${row[1]}`">伙伴 {{ row[0] }} 第 {{ row[1] }} 格：{{ preview.temporary.some(other=>other[0]===row[0]&&other[1]===row[1])?'临时卸下，完成后回穿':'卸下以腾出人数额度' }}</p>
        </template>
        <NTable v-if="catalog?.receipts.length" :single-line="false"><thead><tr><th>恢复记录</th><th>状态</th><th>操作</th></tr></thead><tbody><tr v-for="receipt in catalog.receipts" :key="receipt.id"><td>{{ receipt.id }} · 伙伴 {{ receipt.partner }}</td><td>{{ status(receipt.status) }}</td><td><NButton size="small" :disabled="busy||receipt.status==='restored'" @click="confirmRestore(receipt)">恢复原方案</NButton></td></tr></tbody></NTable>
      </template>
      <NButton :disabled="!show" @click="close">{{ busy?'停止并关闭':'关闭' }}</NButton>
    </NSpace>
  </NModal>
</template>
