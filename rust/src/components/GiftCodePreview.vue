<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton } from 'naive-ui'
import { ScanText } from '@lucide/vue'
import { settingsLoaded, settingsState } from '../settings'

interface Preview { detail: string; evidence: { codes?: string[]; sources?: { name: string }[] }[] }
const pending = ref(false)
const error = ref('')
const codes = ref<string[]>([])
const loaded = ref(false)
let generation = 0
let alive = true
watch(() => settingsState.value.revision, () => { generation++; codes.value = []; loaded.value = false; error.value = '' })
onBeforeUnmount(() => { alive = false; generation++ })
async function preview() {
  if (!isTauri() || !settingsLoaded.value || pending.value) return
  const token = ++generation
  pending.value = true; error.value = ''
  try {
    const value = await invoke<Preview>('preview_gift_codes', { revision: settingsState.value.revision })
    if (!alive || token !== generation) return
    const row = value.evidence.find(row => Array.isArray(row.codes))
    codes.value = row?.codes || []; loaded.value = true
  } catch (cause) {
    if (alive && token === generation) { error.value = typeof cause === 'string' ? cause : '清单读取失败'; loaded.value = false }
  } finally { if (alive) pending.value = false }
}
</script>

<template>
  <section class="gift-code-preview" aria-label="礼包码清单">
    <div class="section-title">
      <h2>兑换清单<span v-if="loaded">（{{ codes.length }}）</span></h2>
      <NButton size="small" secondary :loading="pending" :disabled="!settingsLoaded || !isTauri() || pending" @click="preview"><template #icon><ScanText :size="14" /></template>预览清单</NButton>
    </div>
    <p v-if="error" class="login-error" role="alert">{{ error }}</p>
    <ol v-if="loaded" class="gift-code-list"><li v-for="code in codes" :key="code"><code>{{ code }}</code></li></ol>
  </section>
</template>

<style scoped>
.gift-code-preview { margin-top: 24px; border-top: 1px solid var(--border-color, #30343a); padding-top: 16px; }
.gift-code-list { margin: 14px 0 0; padding-left: 28px; max-height: 280px; overflow: auto; }
.gift-code-list li { padding: 5px 0 5px 4px; border-bottom: 1px solid #292e34; }
.gift-code-list code { overflow-wrap: anywhere; }
</style>
