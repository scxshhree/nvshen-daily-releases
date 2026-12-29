<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton } from 'naive-ui'
import { RefreshCw } from '@lucide/vue'

const native = isTauri()
const enabled = ref<boolean | null>(null)
const busy = ref(false)
let disposed = false
const status = computed(() => !native ? '仅原生客户端可查看授权状态'
  : busy.value ? '正在读取授权状态'
    : enabled.value === null ? '尚未查看授权状态'
      : enabled.value ? '授权校验已启用' : '授权状态暂不可用')

async function readStatus() {
  if (!native || disposed || busy.value) return
  busy.value = true
  try {
    const state = await invoke<unknown>('license_status')
    if (!disposed) enabled.value = typeof state === 'object' && state !== null
      && 'status' in state && state.status === 'enabled'
  } catch {
    if (!disposed) enabled.value = false
  } finally {
    if (!disposed) busy.value = false
  }
}

onBeforeUnmount(() => { disposed = true })
</script>

<template>
  <section class="settings-section" aria-label="授权状态">
    <div class="section-title">
      <h2>授权状态</h2>
      <NButton v-if="native" :loading="busy" :disabled="busy" @click="readStatus">
        <template #icon><RefreshCw :size="16" /></template>
        {{ enabled === null ? '查看授权状态' : '重新读取授权状态' }}
      </NButton>
    </div>
    <p role="status">{{ status }}</p>
  </section>
</template>
