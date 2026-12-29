<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { NButton, NSwitch } from 'naive-ui'
import { loadSettings, settingsError } from '../settings'
const props=defineProps<{migrationBlocked?:boolean}>()
interface Options { closeToTray: boolean; preventSleep: boolean }
interface Preferences { revision: string | null; options: Options }
interface View { supported: boolean; trayAvailable: boolean; powerNotifications: boolean; phase: string; sleepHeld: boolean; error: string | null }
const native=isTauri(), supported=ref(false), ready=ref(false), busy=ref(false), exiting=ref(false)
const options=ref<Options>({closeToTray:true,preventSleep:false}), revision=ref<string|null>(null)
const baseline=ref<Options>({...options.value})
const status=ref<View|null>(null), error=ref(''), listenerError=ref('')
const canSave=computed(()=>native&&supported.value&&ready.value&&!busy.value&&!exiting.value&&!props.migrationBlocked&&status.value?.phase==='running')
let disposed=false, unlisten:UnlistenFn|undefined, refreshQueued=false, hasBaseline=false
function message(cause:unknown,fallback:string){return typeof cause==='string'?cause:cause instanceof Error?cause.message:fallback}
function acceptPreferences(result:Preferences,preserveDraft:boolean){
  const draft=options.value, previous=baseline.value
  options.value=preserveDraft&&hasBaseline?{
    closeToTray:draft.closeToTray!==previous.closeToTray?draft.closeToTray:result.options.closeToTray,
    preventSleep:draft.preventSleep!==previous.preventSleep?draft.preventSleep:result.options.preventSleep,
  }:{...result.options}
  baseline.value={...result.options};revision.value=result.revision;ready.value=true;hasBaseline=true
}
function finish(){
  if(disposed)return
  busy.value=false
  if(refreshQueued){refreshQueued=false;void refresh(true)}
}
async function refresh(preserveDraft=false){
  if(!native||disposed)return
  if(busy.value){refreshQueued=true;return}
  busy.value=true;if(!preserveDraft)error.value=''
  try{
    const view=await invoke<View>('desktop_lifecycle_snapshot')
    if(disposed)return
    status.value=view;supported.value=view.supported
    if(!view.supported)return
    const result=await invoke<Preferences>('desktop_preferences')
    if(disposed)return
    acceptPreferences(result,preserveDraft)
  }catch(cause){if(!disposed){ready.value=false;error.value=message(cause,'桌面设置读取未完成')}}
  finally{finish()}
}
async function save(){
  if(disposed||!canSave.value)return
  busy.value=true;error.value=''
  try{
    const result=await invoke<Preferences>('save_desktop_preferences',{revision:revision.value,options:{...options.value}})
    if(disposed)return
    // A committed save is already authoritative even if the next display read
    // fails. Keep its revision so retry never resubmits the old revision.
    acceptPreferences(result,false)
    await loadSettings(()=>!disposed)
    if(disposed)return
    if(settingsError.value)error.value=`桌面设置已保存；${settingsError.value}`
    const view=await invoke<View>('desktop_lifecycle_snapshot')
    if(!disposed)status.value=view
  }catch(cause){
    if(!disposed){
      error.value=message(cause,'桌面设置保存未完成')
      // Reread only; a stale/conflicted save is never sent again automatically.
      try{const current=await invoke<Preferences>('desktop_preferences');if(!disposed)acceptPreferences(current,true)}catch{}
    }
  }finally{finish()}
}
async function exit(){
  if(disposed||exiting.value)return
  exiting.value=true;error.value=''
  try{await invoke('desktop_explicit_exit')}
  catch(cause){if(!disposed){exiting.value=false;error.value=message(cause,'退出收尾未启动')}}
}
onMounted(()=>{
  void refresh()
  if(native)void listen('desktop-lifecycle-changed',()=>{void refresh(true)}).then(stop=>{if(disposed)stop();else unlisten=stop})
    .catch(cause=>{if(!disposed)listenerError.value=`桌面状态监听未启动：${message(cause,'请重新读取桌面设置')}`})
})
onBeforeUnmount(()=>{disposed=true;refreshQueued=false;unlisten?.()})
</script>
<template>
  <section v-if="native && (supported || error || listenerError)" class="settings-section" aria-label="桌面常驻设置">
    <div class="section-title"><h2>桌面常驻</h2><NButton :disabled="busy || exiting" @click="refresh()">重新读取</NButton></div>
    <div class="setting-row"><strong>关闭到托盘</strong><NSwitch v-model:value="options.closeToTray" aria-label="关闭到托盘" :disabled="busy || !ready || exiting || status?.phase === 'exiting'" /></div>
    <div class="setting-row"><strong>托管时防止休眠</strong><NSwitch v-model:value="options.preventSleep" aria-label="托管时防止休眠" :disabled="busy || !ready || exiting || status?.phase === 'exiting'" /></div>
    <p v-if="status && !status.trayAvailable">托盘当前不可用，关闭主窗口将退出程序。</p>
    <p v-if="status && !status.powerNotifications">系统电源通知未就绪。</p>
    <p v-if="status?.phase === 'suspended' || status?.phase === 'resuming'" role="status">系统电源暂停，正在等待原连接收尾后恢复托管检查。</p>
    <p v-if="listenerError" class="login-error" role="alert">{{ listenerError }}</p>
    <p v-if="error || status?.error" class="login-error" role="alert">{{ error || status?.error }}</p>
    <div class="parameter-actions"><NButton :disabled="!canSave" :loading="busy" @click="save">保存桌面设置</NButton><NButton :disabled="busy || exiting" @click="exit">退出程序</NButton></div>
  </section>
</template>
