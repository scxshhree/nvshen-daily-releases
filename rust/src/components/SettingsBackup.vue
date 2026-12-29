<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NModal } from 'naive-ui'
import { Download, FolderOpen } from '@lucide/vue'
import { applySavedSettings, settingsBusy, settingsLoaded, settingsState, type SettingsSnapshot } from '../settings'

const props=defineProps<{blocked:boolean}>()
const emit=defineEmits<{busy:[value:boolean];record:[name:string,state:'success'|'error',detail:string]}>()
const native=isTauri(),working=ref(false),background=ref(document.visibilityState==='hidden')
const notice=ref(''),error=ref('')
type Revision=string|null
type Preview={revision:Revision;files:string[];token:string}
const preview=ref<Preview|null>(null)
const names=new Set(['task_params.json','unattended_settings.json','whitelist.json','desktop_settings.json'])
const unavailable=computed(()=>!native||props.blocked||settingsBusy.value||!settingsLoaded.value)
const ready=computed(()=>!unavailable.value&&!working.value&&!background.value)
let alive=true,generation=0,availabilityGeneration=0
function discard(token:unknown){
  if(native&&typeof token==='string'&&token.length)void invoke('settings_backup_discard',{token}).catch(()=>{})
}
function close(){const ticket=preview.value?.token;preview.value=null;discard(ticket)}
function invalidate(){++generation;close();notice.value='';error.value=''}
function visibility(){
  background.value=document.visibilityState==='hidden'
  // Android's native picker may background the WebView; only a previously displayed confirmation expires there.
  if(background.value&&preview.value)invalidate()
}
watch(()=>settingsState.value.revision,invalidate,{flush:'sync'})
watch(unavailable,()=>{++availabilityGeneration;invalidate()},{flush:'sync'})
watch(()=>working.value||!!preview.value,v=>emit('busy',v),{flush:'sync'})
onMounted(()=>document.addEventListener('visibilitychange',visibility))
onBeforeUnmount(()=>{alive=false;invalidate();document.removeEventListener('visibilitychange',visibility);emit('busy',false)})
function current(serial:number,revision:Revision){return alive&&generation===serial&&!unavailable.value&&settingsState.value.revision===revision}
function parseResult(raw:unknown,inspect:boolean){
  const val=raw as {cancelled?:unknown;files?:unknown;token?:unknown}|null
  if(!val||typeof val.cancelled!=='boolean'||!Array.isArray(val.files)||val.files.some(f=>typeof f!=='string'||!names.has(f))||new Set(val.files).size!==val.files.length)throw new Error()
  if(val.cancelled){if(val.files.length||val.token!=null)throw new Error();return null}
  if(!val.files.length||(inspect&&(typeof val.token!=='string'||!val.token)))throw new Error()
  return {files:val.files as string[],token:inspect?val.token as string:''}
}
async function pick(inspect:boolean){
  if(!ready.value||preview.value)return
  const serial=++generation,revision=settingsState.value.revision
  working.value=true;notice.value='';error.value=''
  try{
    const raw=await invoke<unknown>(inspect?'settings_backup_inspect':'settings_backup_export',{revision})
    const ticket=inspect&&raw&&typeof raw==='object'&&'token' in raw?raw.token:null
    if(!current(serial,revision)){discard(ticket);return}
    let selected
    try{selected=parseResult(raw,inspect)}catch(cause){discard(ticket);throw cause}
    if(!selected){notice.value='已取消文件选择。';return}
    if(inspect){preview.value={revision,...selected};return}
    notice.value=`已导出设置：${selected.files.join('、')}`;emit('record','导出设置备份','success',notice.value)
  }catch(cause){if(current(serial,revision))error.value=typeof cause==='string'?cause:'设置备份未完成，请重新选择。'}
  finally{if(alive)working.value=false}
}
async function restore(event:MouseEvent){
  const source=preview.value
  if(!ready.value||!source||source.revision!==settingsState.value.revision||Number((event.currentTarget as HTMLElement).dataset.review)!==generation)return
  const serial=++generation,availability=availabilityGeneration
  working.value=true;preview.value=null;error.value='';notice.value=''
  try{
    const saved=await invoke<SettingsSnapshot>('settings_backup_restore',{revision:source.revision,token:source.token})
    if(current(serial,source.revision))applySavedSettings(saved,source.revision)
    // The host may publish the committed revision through its refresh event first.
    else if(!alive||unavailable.value||availability!==availabilityGeneration||saved.revision===null
      ||saved.revision===source.revision||saved.revision!==settingsState.value.revision)return
    notice.value=`已恢复设置：${source.files.join('、')}`;emit('record','恢复设置备份','success',notice.value)
  }catch(cause){if(current(serial,source.revision))error.value=typeof cause==='string'?cause:'恢复结果未确认，请重新读取设置。'}
  finally{if(alive)working.value=false}
}
</script>
<template>
  <section v-if="native" class="settings-section" aria-label="设置备份">
    <h2>设置备份</h2>
    <div class="parameter-actions">
      <NButton :disabled="!ready||!!preview" @click="pick(false)"><template #icon><Download :size="15"/></template>导出设置备份</NButton>
      <NButton :disabled="!ready||!!preview" @click="pick(true)"><template #icon><FolderOpen :size="15"/></template>检查设置备份</NButton>
    </div>
    <p v-if="notice" role="status">{{notice}}</p><p v-if="error" role="alert" class="login-error">{{error}}</p>
    <NModal :show="!!preview&&!background" preset="card" title="恢复设置备份" style="width:min(480px,94vw)" @update:show="show=>{if(!show)close()}">
      <template v-if="preview"><p>将恢复以下设置文件，账号、角色绑定和交易记录不变。</p>
        <ul><li v-for="file in preview.files" :key="file"><code>{{file}}</code></li></ul>
        <div class="parameter-actions"><NButton @click="close">取消恢复</NButton><NButton type="primary" :key="generation" :data-review="generation" :disabled="!ready" @click="restore">确认恢复所列设置</NButton></div>
      </template>
    </NModal>
  </section>
</template>
