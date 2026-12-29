<script setup lang="ts">
import { onBeforeUnmount,onMounted,ref } from 'vue'
import { invoke,isTauri } from '@tauri-apps/api/core'
import { NButton } from 'naive-ui'
interface View{supported:boolean;directory:string|null}
const native=isTauri(),view=ref<View|null>(null),busy=ref(false),error=ref(''),status=ref('')
let disposed=false
function message(cause:unknown){return typeof cause==='string'?cause:cause instanceof Error?cause.message:'数据目录操作未完成'}
async function refresh(){
 if(!native||disposed||busy.value)return
 busy.value=true;error.value=''
 try{const value=await invoke<View>('application_tools_snapshot');if(!disposed)view.value=value}
 catch(cause){if(!disposed)error.value=message(cause)}finally{if(!disposed)busy.value=false}
}
async function open(){
 if(!native||disposed||busy.value||!view.value?.supported)return
 busy.value=true;error.value='';status.value=''
 try{await invoke('application_open_data_directory');if(!disposed)status.value='已请求打开数据目录'}
 catch(cause){if(!disposed)error.value=message(cause)}finally{if(!disposed)busy.value=false}
}
onMounted(()=>void refresh());onBeforeUnmount(()=>{disposed=true})
</script>
<template>
 <section class="settings-section" aria-label="应用数据">
  <div class="section-title"><h2>应用数据</h2><NButton :disabled="!native||busy" @click="refresh">重新读取数据目录</NButton></div>
  <p v-if="!native">请在原生客户端查看数据目录。</p>
  <template v-else-if="view?.supported"><p>{{view.directory}}</p><NButton :disabled="busy" @click="open">打开数据目录</NButton></template>
  <p v-else-if="view">手机数据保存在应用私有目录，可通过下方数据迁移导出。</p>
  <p v-if="error" class="login-error" role="alert">{{error}}</p><p v-if="status" role="status">{{status}}</p>
 </section>
</template>
