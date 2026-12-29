<script setup lang="ts">
import {computed,nextTick,onBeforeUnmount,onMounted,ref,watch} from 'vue'
import {invoke,isTauri} from '@tauri-apps/api/core'
import {NButton,NCheckbox,NInput,NSelect} from 'naive-ui'
import {Copy} from '@lucide/vue'
import {writeClipboardText} from '../clipboard'
import type {LoginSnapshot} from '../types'
import {useForegroundRequest} from '../foreground-request'
import type {ProfileCurrent,ProfileTarget,PublicCatalog,PublicProfile,PublicDetail,PublicSearch,PublicCandidate} from '../public-profile-types'
const props=defineProps<{session:LoginSnapshot|null;blocked?:boolean;inspection?:{current:ProfileCurrent;target:ProfileTarget}}>()
const foreground=useForegroundRequest(),{busy,stopId}=foreground
const native=isTauri(),catalogBusy=ref(false),error=ref(''),status=ref(''),catalog=ref<PublicCatalog|null>(null)
const rid=ref(''),server=ref(''),nickname=ref(''),fuzzy=ref(true),onlyServer=ref(false),profile=ref<PublicProfile|null>(null),detail=ref<PublicDetail|null>(null),search=ref<PublicSearch|null>(null),partnerId=ref<number|null>(null)
let alive=true,epoch=0,catalogEpoch=0
const connected=computed(()=>{
 const session=props.session,source=props.inspection?.current
 return native&&session?.connected===true&&!!session.selected&&!props.blocked
  &&(!source||same(source,{generation:session.generation,rid:session.selected.rid,serverId:session.selected.serverId}))
})
const ready=computed(()=>connected.value&&!busy.value&&!catalogBusy.value)
const servers=computed(()=>(catalog.value?.servers||[]).map(s=>({value:s.id,label:`${s.name} [${s.id}]`})))
const partners=computed(()=>(profile.value?.partners||[]).map(p=>({value:p.id,label:`${p.name} · ${p.star}星 · 等级${p.level} · #${p.id}`})))
function current():ProfileCurrent{const s=props.session;if(!connected.value||!s?.selected)throw '请先连接原保存账号的绑定角色';return{generation:s.generation,rid:s.selected.rid,serverId:s.selected.serverId}}
function same(a:ProfileCurrent,b:ProfileCurrent){return a.generation===b.generation&&a.rid===b.rid&&a.serverId===b.serverId}
function valid(token:number,source:ProfileCurrent){if(!alive||token!==epoch)return false;try{return same(current(),source)}catch{return false}}
function invalidate(){epoch++;foreground.forget();profile.value=null;detail.value=null;search.value=null;partnerId.value=null;error.value='';status.value=''}
watch(()=>[props.session?.generation,props.session?.selected?.rid,props.session?.selected?.serverId,props.session?.connected],()=>{
 invalidate();catalog.value=null;catalogEpoch++
 const target=props.inspection?.target
 rid.value=target?String(target.rid):props.session?.selected?String(props.session.selected.rid):''
 server.value=target?.server??props.session?.selected?.serverId??''
 if(!target&&connected.value)void loadCatalog()
},{immediate:true})
watch(()=>[rid.value,server.value],()=>{epoch++;profile.value=null;detail.value=null;partnerId.value=null;error.value='';status.value=''})
watch(()=>[nickname.value,fuzzy.value,onlyServer.value],()=>{epoch++;search.value=null;error.value=''})
function target():ProfileTarget{if(!/^\d{1,10}$/.test(rid.value)||!Number.isSafeInteger(Number(rid.value))||Number(rid.value)<1||Number(rid.value)>4294967295)throw '玩家ID必须为1至4294967295';if(!/^[A-Za-z][A-Za-z0-9_-]{0,63}$/.test(server.value))throw '请选择区服或填写完整区服标识';return{rid:Number(rid.value),server:server.value}}
async function loadCatalog(){if(!connected.value||catalogBusy.value)return;const source=current(),token=++catalogEpoch;catalogBusy.value=true
 try{const result=await invoke<PublicCatalog>('public_profile_catalog',{current:source});if(alive&&token===catalogEpoch&&same(result.current,source))catalog.value=result}catch(cause){if(alive&&token===catalogEpoch)error.value=typeof cause==='string'?cause:'当前渠道区服目录读取未完成'}finally{if(alive){catalogBusy.value=false;if(connected.value&&token!==catalogEpoch)void loadCatalog()}}}
async function queryProfile(){if(!ready.value)return;let selected:ProfileTarget;try{selected=target()}catch(cause){error.value=String(cause);return}const source=current(),token=++epoch;error.value='';status.value='';profile.value=null;detail.value=null;partnerId.value=null
 try{const result=await foreground.run<PublicProfile>('public_profile_query',{query:{current:source,target:selected}},()=>valid(token,source));if(!valid(token,source))return;if(!same(result.current,source)||result.target.rid!==selected.rid||result.target.server!==selected.server||typeof result.power!=='string')throw '公开资料回包不属于所选玩家'
  profile.value=result;detail.value=result.detail;partnerId.value=result.detail?.partnerId||result.partners[0]?.id||null;status.value=result.partners.length?'已读取公开资料及伙伴详情':'此玩家未公开展示伙伴'
 }catch(cause){if(valid(token,source))error.value=typeof cause==='string'?cause:'公开资料读取未完成'}}
async function findNickname(){if(!ready.value)return;const source=current(),token=++epoch;error.value='';status.value='';search.value=null
 try{const result=await foreground.run<PublicSearch>('public_nickname_search',{query:{current:source,nickname:nickname.value,serverFilter:onlyServer.value?server.value:null,fuzzy:fuzzy.value}},()=>valid(token,source));if(!valid(token,source))return;if(!same(result.current,source))throw '昵称搜索回包不属于原查询连接';search.value=result;status.value=`找到${result.candidates.length}位匹配玩家，按RID和区服区分`
 }catch(cause){if(valid(token,source))error.value=typeof cause==='string'?cause:'昵称搜索未完成'}}
async function openCandidate(candidate:PublicCandidate){if(!ready.value)return;rid.value=String(candidate.target.rid);server.value=candidate.target.server;await nextTick();await queryProfile()}
async function selectPartner(value:number|null){if(!ready.value||!profile.value||value===null)return;const shown=profile.value.partners.find(p=>p.id===value);if(!shown)return;const source=current(),selected={...profile.value.target},token=++epoch;partnerId.value=value;detail.value=null;error.value=''
 try{const result=await foreground.run<PublicDetail>('public_partner_query',{query:{query:{current:source,target:selected},partnerId:value}},()=>valid(token,source));if(!valid(token,source))return;if(result.target.rid!==selected.rid||result.target.server!==selected.server||result.partnerId!==value||result.bid!==shown.bid)throw '伙伴详情目标身份不符';detail.value=result;status.value=`已读取伙伴详情 · 战力${power(result.power)}`
 }catch(cause){if(valid(token,source))error.value=typeof cause==='string'?cause:'伙伴详情未完成'}}
async function stop(event:MouseEvent){const id=(event.currentTarget as HTMLElement).dataset.requestId??null;try{if(await foreground.stop(id)){epoch++;status.value='已请求停止公开查询'}}catch{error.value='停止请求未完成，请等待原连接收尾'}}
async function copyProfileId(){
 const shown=profile.value
 if(!shown||!connected.value)return
 const token=epoch,source=current(),id=shown.target.rid
 if(!same(shown.current,source))return
 try{
  await writeClipboardText(String(id))
  if(valid(token,source)&&shown===profile.value)status.value=`已复制 RID ${id}`
 }catch{
  if(valid(token,source)&&shown===profile.value)error.value='复制未完成，可直接选中显示的玩家 ID'
 }
}
function power(value:string){return value.replace(/\B(?=(\d{3})+(?!\d))/g,',')}
onMounted(()=>{if(props.inspection)void queryProfile()})
onBeforeUnmount(()=>{alive=false;epoch++;catalogEpoch++;foreground.forget()})
</script>
<template>
 <section :class="inspection?undefined:'settings-section'" aria-label="玩家公开资料">
  <template v-if="!inspection">
  <h2>玩家公开资料</h2><p v-if="catalog">当前渠道：{{catalog.channel}}</p>
  <label>渠道区服目录<NSelect :value="server" :options="servers" filterable :disabled="!ready" aria-label="公开资料区服目录" @update:value="value=>server=String(value)"/></label>
  <label>完整区服标识<NInput v-model:value="server" :disabled="!ready" aria-label="公开资料区服"/></label>
  <label>玩家ID<NInput v-model:value="rid" :maxlength="10" :disabled="!ready" aria-label="公开资料玩家ID"/></label>
  <div class="parameter-actions"><NButton :disabled="!ready" @click="queryProfile">查询玩家</NButton><NButton :disabled="!connected||busy||catalogBusy" @click="loadCatalog">刷新区服目录</NButton></div>
  <label>昵称或片段<NInput v-model:value="nickname" :maxlength="64" :disabled="!ready" aria-label="公开资料昵称"/></label>
  <NCheckbox v-model:checked="fuzzy" :disabled="!ready">模糊匹配</NCheckbox><NCheckbox v-model:checked="onlyServer" :disabled="!ready">仅所选区服</NCheckbox><NButton :disabled="!ready||!nickname.trim()" @click="findNickname">找人</NButton>
  </template>
  <p v-else-if="!profile">{{inspection.target.server}} / {{inspection.target.rid}}</p>
  <NButton v-if="inspection&&ready&&!profile" @click="queryProfile">重新查询</NButton>
  <NButton v-if="stopId" :key="stopId" :data-request-id="stopId" @click="stop">停止公开查询</NButton>
  <p v-if="!connected" role="status">连接原保存账号的绑定角色后，可只读查询公开资料。</p>
  <template v-if="search">
   <p>昵称搜索返回{{search.nativeReturnedCount}}位；各来源共匹配{{search.returnedCount}}位，区服筛除{{search.filteredOut}}位。</p>
   <table><thead><tr><th>昵称</th><th>区服/RID</th><th>等级</th><th>战力</th><th>来源</th><th></th></tr></thead><tbody><tr v-for="c in search.candidates" :key="`${c.target.server}:${c.target.rid}`"><td>{{c.name}}</td><td>{{c.target.server}} / {{c.target.rid}}</td><td>{{c.level}}</td><td>{{power(c.power)}}</td><td>{{c.sources.join('、')}}</td><td><NButton :disabled="!ready" @click="openCandidate(c)">查看玩家</NButton></td></tr></tbody></table>
   <details><summary>本次查询来源</summary><p v-for="source in search.sources" :key="source.name">{{source.name}}：{{source.ok?`返回${source.returned}条`:'未返回完整资料'}}<span v-if="source.error"> · {{source.error}}</span></p></details>
  </template>
  <template v-if="profile">
   <h3>{{profile.name}} · {{profile.target.server}} / {{profile.target.rid}}
    <NButton text :disabled="!connected" title="复制玩家 RID" aria-label="复制玩家 RID" @click="copyProfileId"><Copy :size="14" aria-hidden="true"/></NButton>
   </h3><p>等级{{profile.level}} · 战力{{power(profile.power)}} · 公会{{profile.guild||'无'}} · VIP{{profile.vip===null?'未公开':profile.vip}}</p>
   <label>公开展示伙伴<NSelect :value="partnerId" :options="partners" :disabled="!ready" aria-label="公开展示伙伴" @update:value="selectPartner"/></label>
   <template v-if="detail"><h3>伙伴属性 · {{detail.star}}星 · 等级{{detail.level}} · 战力{{power(detail.power)}}</h3>
    <table aria-label="公开伙伴详细属性"><thead><tr><th>属性</th><th>数值</th><th>原始值</th></tr></thead><tbody><tr v-for="a in detail.attributes" :key="a.key"><td>{{a.name}}</td><td>{{a.text}}</td><td>{{a.raw}}</td></tr></tbody></table>
    <h3>装备与星神</h3><table><thead><tr><th>类别</th><th>位置</th><th>名称</th><th>编号</th></tr></thead><tbody><tr v-for="(e,index) in detail.equipment" :key="`${e.category}:${e.id}:${index}`"><td>{{e.category}}</td><td>{{e.position??'未提供'}}</td><td>{{e.name}}</td><td>{{e.bid}} / 实例{{e.id}}</td></tr><tr v-for="(s,index) in detail.stars||[]" :key="`star:${index}`"><td>{{s.extended?'链接星神':'星神'}}</td><td>{{s.slot}}</td><td>{{s.name}} {{s.star}}星</td><td>{{s.fish}}</td></tr></tbody></table><p v-if="detail.starError" role="status">{{detail.starError}}</p>
   </template>
   <h3>图腾</h3><p>{{profile.totemStatus}}<span v-if="profile.totemLevel!==null"> · {{profile.totemLevel}}阶</span></p><table v-if="profile.totems!==null"><thead><tr><th>图腾</th><th>星级</th><th>部署位置</th></tr></thead><tbody><tr v-for="t in profile.totems" :key="t.id"><td>{{t.name}}</td><td>{{t.star}}</td><td>{{t.position??'未部署'}}</td></tr></tbody></table>
  </template>
  <p v-if="busy||catalogBusy" role="status">正在原连接上只读查询…</p><p v-if="status" role="status">{{status}}</p><p v-if="error" role="alert">{{error}}</p>
 </section>
</template>
