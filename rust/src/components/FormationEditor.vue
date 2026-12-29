<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NInputNumber, NSelect } from 'naive-ui'
import { ClipboardCopy, Eraser, RefreshCw } from '@lucide/vue'
import { writeClipboardText } from '../clipboard'
import type { LoginSnapshot } from '../types'
import { useForegroundRequest } from '../foreground-request'
import { settingsState, settingsLoaded, settingsBusy, loadSettings, cloneSettings } from '../settings'
import { formationModes, type FormationEditor as Editor, type FormationState, type FormationTeam, type FormationPosition } from '../formation-types'
const props = defineProps<{ session: LoginSnapshot | null; blocked?: boolean }>()
const emit = defineEmits<{ record: [name:string,state:'success'|'warning'|'error',detail:string] }>()
const mode=ref('arena'), editor=ref<Editor|null>(null), draft=ref<FormationTeam[]>([]), teamIndex=ref(0), preview=ref<FormationState|null>(null)
const foreground=useForegroundRequest(),{busy,stopId}=foreground
const error=ref(''), status=ref(''), acknowledged=ref(false)
const globalPlan=ref(0), globalRevision=ref<string|null>(null), globalReady=ref(false), globalBusy=ref(false)
let alive=true,epoch=0
const native=isTauri(), editable=computed(()=>formationModes.find(row=>row.value===mode.value)?.editable===true)
const connected=computed(()=>native&&props.session?.connected===true&&!!props.session.selected&&settingsLoaded.value&&!props.blocked)
const globalCurrent=computed(()=>globalReady.value&&settingsLoaded.value&&globalRevision.value===settingsState.value.revision)
const globalWritable=computed(()=>native&&globalCurrent.value&&!props.blocked&&!settingsBusy.value&&!globalBusy.value&&!busy.value)
const currentTeam=computed(()=>draft.value[teamIndex.value])
const pending=computed(()=>editor.value?.receipts.some(r=>r.mode===mode.value&&r.state==='attempted')===true)
const ready=computed(()=>connected.value&&!busy.value&&!!editor.value&&editor.value.state.mode===mode.value)
const formOptions=computed(()=>(editor.value?.forms||[]).map(f=>({value:f.id,label:`${f.name}（${f.positions.length}人，等级${f.level}）`,disabled:f.level>(editor.value?.level||0)})))
const hallowOptions=computed(()=>{
 const options=[{value:0,label:'不带星舰'},...(editor.value?.hallows||[]).map(h=>({value:h.id,label:`${h.name}（阶${h.step}）` }))]
 const selected=currentTeam.value?.hallows
 if(selected&&!options.some(option=>option.value===selected))return [...options,{value:selected,label:`星舰 ${selected}（当前草稿，不在激活列表）`,disabled:true}]
 return options
})
const heroOptions=computed(()=>(editor.value?.heroes||[]).map(h=>({value:`${h.flag}:${h.id}`,label:`${h.name} · ${h.star}星 · 战力${h.power}${h.flag===1?' · 租借':''} · #${h.id}`})))
const slots=computed(()=>editor.value?.forms.find(f=>f.id===currentTeam.value?.formation)?.positions||[])
function invalidate(){epoch++;foreground.forget();editor.value=null;draft.value=[];preview.value=null;acknowledged.value=false;error.value='';status.value=''}
watch(()=>[props.session?.generation,props.session?.selected?.rid,props.session?.selected?.serverId,props.session?.connected,settingsState.value.revision,mode.value],invalidate)
watch(draft,()=>{preview.value=null;acknowledged.value=false},{deep:true})
function input(){if(!connected.value||!props.session?.selected)throw '请先连接原保存账号的绑定角色';return{generation:props.session.generation,rid:props.session.selected.rid,serverId:props.session.selected.serverId,revision:settingsState.value.revision,mode:mode.value}}
function still(token:number,source:ReturnType<typeof input>){const role=props.session?.selected;return alive&&token===epoch&&connected.value&&props.session?.generation===source.generation&&role?.rid===source.rid&&role.serverId===source.serverId&&mode.value===source.mode&&settingsState.value.revision===source.revision}
async function query(){if(!connected.value||busy.value)return;const token=++epoch,request=input(),current=()=>still(token,request);error.value='';status.value='';preview.value=null;acknowledged.value=false
 try{const result=await foreground.run<Editor>('formation_query',{input:request},current);if(!current())return
  if(result.generation!==request.generation||result.role.rid!==request.rid||result.role.serverId!==request.serverId||result.revision!==request.revision||result.state.mode!==request.mode)throw '布阵回包不属于当前角色或设置版本'
  editor.value=result;draft.value=cloneSettings(result.state.teams);teamIndex.value=0;status.value=editable.value?'已读取当前阵容，可编辑草稿后预览':'迷宫队伍已查询。设置队伍会开启冒险，请在隕落迷宮任务入口操作。'
 }catch(cause){if(current()){editor.value=null;error.value=typeof cause==='string'?cause:'布阵查询未完成'}}}
async function refreshHallows(){
 const loaded=editor.value
 if(!loaded||!ready.value||!editable.value)return
 const token=++epoch,source=input(),current=()=>still(token,source)&&editor.value===loaded
 error.value='';status.value='';preview.value=null;acknowledged.value=false
 try{
  const result=await foreground.run<{input:typeof source;hallows:Editor['hallows']}>('formation_query_hallows',{input:source},current)
  if(!current())return
  if(result.input.generation!==source.generation||result.input.rid!==source.rid||result.input.serverId!==source.serverId||
    result.input.revision!==source.revision||result.input.mode!==source.mode)throw '星舰回包不属于当前角色或设置版本'
  loaded.hallows=result.hallows
  status.value='已刷新激活星舰，阵容草稿未改动'
 }catch(cause){if(current())error.value=typeof cause==='string'?cause:'星舰刷新未完成'}
}
function position(pos:number){return currentTeam.value?.positions.find(p=>p.pos===pos)}
function assign(pos:number,value:string|null){if(!ready.value||!currentTeam.value)return;const rows=currentTeam.value.positions.filter(p=>p.pos!==pos)
 if(value){const parts=value.split(':').map(Number);if(parts.length!==2||!parts.every(Number.isSafeInteger))return;const p:FormationPosition={pos,id:parts[1]!};if(mode.value==='planes')p.flag=parts[0]!;rows.push(p)}
 currentTeam.value.positions=rows.sort((a,b)=>a.pos-b.pos)}
function order(pos:number,offset:number){if(!ready.value||!currentTeam.value)return;const list=slots.value,index=list.indexOf(pos),other=list[index+offset];if(other===undefined)return
 const left=position(pos),right=position(other);if(left)left.pos=other;if(right)right.pos=pos;currentTeam.value.positions.sort((a,b)=>a.pos-b.pos)}
function auto(){if(!ready.value||!currentTeam.value||!editor.value)return;const used=new Set(draft.value.flatMap((t,i)=>i===teamIndex.value?[]:t.positions.map(p=>`${p.flag||0}:${p.id}`))),bids=new Set<number>();const chosen=[]
 for(const hero of editor.value.heroes){if(used.has(`${hero.flag}:${hero.id}`)||bids.has(hero.bid))continue;bids.add(hero.bid);const pos=slots.value[chosen.length];if(pos===undefined)break;const p:FormationPosition={pos,id:hero.id};if(mode.value==='planes')p.flag=hero.flag;chosen.push(p)}
 currentTeam.value.positions=chosen}
function clearTeam(){
 const team=currentTeam.value
 if(!ready.value||!editable.value||!team?.positions.length)return
 team.positions=[];preview.value=null;acknowledged.value=false;error.value=''
 status.value='已清空当前队草稿，游戏阵容未改动'
}
async function copyTeam(){
 const team=currentTeam.value
 if(!ready.value||!editable.value||!team)return
 const token=epoch, source=input()
 const json=JSON.stringify(team.positions.map(({pos,id})=>({pos:String(pos),id:String(id)})))
 error.value=''
 try{
  await writeClipboardText(json)
  if(still(token,source)&&currentTeam.value===team)status.value='已复制当前队草稿 JSON'
 }catch{
  if(still(token,source)&&currentTeam.value===team)error.value='未能复制阵容 JSON'
 }
}
function changeForm(id:number){
 const team=currentTeam.value
 if(!ready.value||!editable.value||!team||!editor.value||team.formation===id)return
 const form=editor.value.forms.find(f=>f.id===id)
 if(!form){error.value='当前客户端没有这个阵法，草稿未改变';return}
 if(form.level>editor.value.level){error.value='当前等级未解锁所选阵法';return}
 team.positions=[...team.positions].sort((a,b)=>a.pos-b.pos).slice(0,form.positions.length)
  .map((partner,index)=>({...partner,pos:form.positions[index]!}))
 team.formation=form.id;error.value=''
}
function useGlobal(){if(!ready.value||!globalCurrent.value||!currentTeam.value)return;if(globalPlan.value===0){status.value='全局方案为0，保留游戏当前阵容';return}changeForm(globalPlan.value)}
function request(){if(!editor.value)throw '请重新查询阵容';return{input:input(),base:cloneSettings(editor.value.state),target:cloneSettings(draft.value)}}
async function makePreview(){if(!ready.value||!editable.value||pending.value)return;const token=epoch,data=request(),current=()=>still(token,data.input);error.value='';preview.value=null;acknowledged.value=false
 try{const result=await foreground.run<FormationState>('formation_preview',{request:data},current);if(current())preview.value=result}catch(cause){if(current())error.value=typeof cause==='string'?cause:'布阵预览未完成'}}
async function apply(){if(!ready.value||!preview.value||!acknowledged.value||pending.value)return;const token=epoch,data=request(),current=()=>still(token,data.input);error.value='';acknowledged.value=false;preview.value=null
 try{const result=await foreground.run<{state:FormationState;changed:boolean;receipt:string|null;detail:string}>('formation_apply',{request:data},current);if(!current())return
  status.value=result.detail;emit('record','保存布阵',result.changed?'success':'warning',result.detail);editor.value=null;draft.value=[]
 }catch(cause){if(current()){error.value=typeof cause==='string'?cause:'布阵保存未完成；请重新查询原记录，未自动重试';editor.value=null;draft.value=[];emit('record','保存布阵','error',error.value)}}}
async function stop(event:MouseEvent){const id=(event.currentTarget as HTMLElement).dataset.requestId??null;try{if(await foreground.stop(id)){preview.value=null;acknowledged.value=false;status.value='已请求停止，正在等待原布阵结果'}}catch{error.value='停止请求未完成，请等待原连接收尾'}}
type GlobalPlan={revision:string|null;plan:number}
const validPlan=(value:number)=>Number.isInteger(value)&&value>=0&&value<=30
async function loadGlobal(){
 if(!native||globalBusy.value||busy.value)return
 globalBusy.value=true;error.value=''
 try{
  const result=await invoke<GlobalPlan>('formation_global_plan')
  if(!alive)return
  if(!validPlan(result.plan))throw '全局阵容方案读取未完成'
  if(!settingsBusy.value&&(!settingsLoaded.value||result.revision!==settingsState.value.revision))await loadSettings()
  if(!alive)return
  if(result.revision!==settingsState.value.revision)throw '设置已变化，请重新读取全局方案'
  globalPlan.value=result.plan;globalRevision.value=result.revision;globalReady.value=true
 }catch(cause){if(alive){globalReady.value=false;error.value=typeof cause==='string'?cause:'全局阵容方案读取未完成'}}
 finally{if(alive)globalBusy.value=false}
}
async function saveGlobal(){
 if(!globalWritable.value||!validPlan(globalPlan.value))return
 const revision=globalRevision.value,plan=globalPlan.value
 globalBusy.value=true;settingsBusy.value=true;error.value='';status.value=''
 try{
  const result=await invoke<GlobalPlan>('formation_save_global_plan',{revision,plan})
  if(typeof result.revision!=='string'||result.plan!==plan)throw '全局方案保存未确认'
  const current=settingsState.value.revision
  if(current!==revision&&current!==result.revision)throw '设置已变化，请重新读取全局方案'
  if(!settingsLoaded.value||current!==result.revision)await loadSettings()
  if(!alive)return
  if(!settingsLoaded.value||settingsState.value.revision!==result.revision)throw '设置已变化，请重新读取全局方案'
  globalRevision.value=result.revision;globalPlan.value=result.plan
  status.value='全局阵容方案已保存';emit('record','保存全局阵容方案','success',`方案${plan}（0为游戏当前阵容）`)
 }catch(cause){if(alive)error.value=typeof cause==='string'?cause:'全局方案保存未完成'}
 finally{settingsBusy.value=false;if(alive)globalBusy.value=false}
}
function describe(teams:FormationTeam[]){return teams.map(t=>`第${t.order}队 · 阵法${t.formation} · 星舰${t.hallows} · `+t.positions.map(p=>`${p.pos}: ${p.flag===1?'租借':''}#${p.id}`).join('，')).join('\n')}
onMounted(()=>{void loadGlobal()});onBeforeUnmount(()=>{alive=false;epoch++;foreground.forget()})
</script>
<template>
 <section class="settings-section" aria-label="布阵与全局阵容配置">
  <h2>布阵与全局阵容配置</h2>
  <label>全局阵容方案（0至30，0使用游戏当前阵容）<NInputNumber v-model:value="globalPlan" :min="0" :max="30" :precision="0" :disabled="!globalWritable" aria-label="全局阵容方案"/></label>
  <div class="parameter-actions"><NButton :disabled="!native||globalBusy||busy" @click="loadGlobal">读取全局方案</NButton><NButton :disabled="!globalWritable||!validPlan(globalPlan)" @click="saveGlobal">保存全局方案</NButton></div>
  <p>保留旧版全局编号。任务是否采用此编号沿用原任务规则；实际改队请查询、预览并明确保存。</p>
  <label>玩法<NSelect v-model:value="mode" :options="formationModes" :disabled="busy" aria-label="布阵玩法"/></label>
  <div class="parameter-actions"><NButton :disabled="!connected||busy" @click="query">查询当前阵容</NButton><NButton v-if="stopId" :key="stopId" :data-request-id="stopId" @click="stop">停止本次布阵操作</NButton></div>
  <p v-if="!connected" role="status">请连接原保存账号的绑定角色后查询。</p>
  <template v-if="editor">
   <p>当前角色：{{editor.role.name}} · {{editor.role.serverId}} / {{editor.role.rid}}</p>
   <template v-if="editable">
    <div class="parameter-actions"><NButton v-for="(team,index) in draft" :key="team.order" :disabled="busy" :type="teamIndex===index?'primary':'default'" @click="teamIndex=index">第{{team.order}}队</NButton></div>
    <template v-if="currentTeam">
     <label>阵法<NSelect :value="currentTeam.formation" :options="formOptions" :disabled="!ready" aria-label="阵法" @update:value="changeForm"/></label>
     <label>星舰<NSelect v-model:value="currentTeam.hallows" :options="hallowOptions" :disabled="!ready" aria-label="星舰"/></label>
     <NButton size="small" :disabled="!ready" @click="refreshHallows"><template #icon><RefreshCw :size="15"/></template>刷新星舰</NButton>
     <div v-for="pos in slots" :key="pos" class="parameter-field">
      <label>阵位{{pos}}<NSelect :value="position(pos)?`${position(pos)!.flag||0}:${position(pos)!.id}`:null" :options="heroOptions" :disabled="!ready" clearable :aria-label="`阵位${pos}`" @update:value="value=>assign(pos,value)"/></label>
      <NButton :disabled="!ready||pos===slots[0]" @click="order(pos,-1)">前移</NButton><NButton :disabled="!ready||pos===slots[slots.length-1]" @click="order(pos,1)">后移</NButton>
     </div>
     <div class="parameter-actions"><NButton :disabled="!ready" @click="auto">按星级战力选人</NButton><NButton :disabled="!ready||!globalCurrent" @click="useGlobal">使用全局方案到草稿</NButton></div>
     <div class="parameter-actions">
      <NButton :disabled="!ready" @click="copyTeam"><template #icon><ClipboardCopy :size="16"/></template>复制 JSON</NButton>
      <NButton :disabled="!ready||!currentTeam.positions.length" @click="clearTeam"><template #icon><Eraser :size="16"/></template>清空草稿</NButton>
     </div>
    </template>
    <p>游戏当前阵容</p><pre>{{describe(editor.state.teams)}}</pre><p>编辑草稿</p><pre>{{describe(draft)}}</pre>
    <p v-if="pending" role="alert">此玩法有未确认的布阵请求，原记录继续保留，未重发。</p>
    <div class="parameter-actions"><NButton :disabled="!ready||pending" @click="makePreview">核对并预览</NButton></div>
    <template v-if="preview"><p>已核对当前队伍、可用伙伴、星舰和等级。保存会实际修改游戏阵容。</p><label><input v-model="acknowledged" type="checkbox" :disabled="busy" aria-label="确认修改游戏阵容"/>确认保存以上阵容</label><NButton :disabled="!ready||!acknowledged||pending" @click="apply">明确保存到游戏</NButton></template>
   </template>
   <template v-else><p>设置迷宫队伍会开启冒险，原布阵页仅查询。使用任务中心的隕落迷宮入口继续组队和冒险。</p><p v-for="hero in editor.state.party" :key="hero.id">伙伴 #{{hero.id}} · 种类{{hero.bid}} · 当前生命{{hero.hp}}</p></template>
   <details v-if="editor.receipts.length"><summary>原布阵交易记录（{{editor.receipts.length}}）</summary><article v-for="r in editor.receipts" :key="r.id"><p>{{r.mode}} · {{r.state}} · {{r.id}}</p><pre>{{describe(r.before.teams)}} → {{describe(r.target.teams)}}</pre></article></details>
  </template>
  <p v-if="busy" role="status">正在原连接上核对布阵，请等待或停止。</p><p v-if="status" role="status">{{status}}</p><p v-if="error" role="alert">{{error}}</p>
 </section>
</template>
