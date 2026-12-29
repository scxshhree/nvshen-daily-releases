<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { NButton, NInput } from 'naive-ui'
import { Copy, Search } from '@lucide/vue'
import { writeClipboardText } from '../clipboard'
import type { ResourceSnapshot } from '../types'

const props = defineProps<{ snapshot: ResourceSnapshot }>()
const search = ref('')
const copying = ref(false)
const notice = ref('')
const error = ref('')
let copyRevision = 0
const format = (value: number) => value.toLocaleString('zh-CN')
const rows = computed(() => {
  const key = search.value.trim().toLowerCase()
  return props.snapshot.fields.filter(field => !key || [field.key, field.label, String(field.value), format(field.value)]
    .some(value => value.toLowerCase().includes(key)))
})
watch(() => props.snapshot, () => {
  copyRevision++
  copying.value = false
  notice.value = ''
  error.value = ''
}, { flush: 'sync' })
watch([() => props.snapshot.generation, () => props.snapshot.role.rid, () => props.snapshot.role.serverId], () => {
  search.value = ''
}, { flush: 'sync' })
onBeforeUnmount(() => { copyRevision++ })

async function copyAll() {
  const fields = props.snapshot.fields
  if (copying.value || !fields.length) return
  const revision = ++copyRevision
  copying.value = true
  notice.value = ''
  error.value = ''
  try {
    await writeClipboardText(fields.map(field => `${field.label} = ${field.value}`).join('\n'))
    if (revision === copyRevision) notice.value = `已复制 ${fields.length} 项资源`
  } catch {
    if (revision === copyRevision) error.value = '未能复制资源'
  } finally {
    if (revision === copyRevision) copying.value = false
  }
}
</script>

<template>
  <section class="task-resources">
    <div class="section-title"><h2>{{ snapshot.role.name }}</h2><span>{{ new Date(snapshot.observedAt).toLocaleTimeString('zh-CN', { hour12: false }) }}</span></div>
    <div class="resource-tools">
      <NInput v-model:value="search" clearable aria-label="搜索资源" placeholder="搜索字段名、资源名或数值"><template #prefix><Search :size="15" /></template></NInput>
      <NButton :disabled="copying || !snapshot.fields.length" @click="copyAll"><template #icon><Copy :size="15" /></template>复制全部</NButton>
    </div>
    <p v-if="error" class="login-error" role="alert">{{ error }}</p>
    <p v-else-if="notice" class="muted-label" role="status">{{ notice }}</p>
    <dl v-if="rows.length" class="details-list"><div v-for="field in rows" :key="field.key"><dt>{{ field.label }}</dt><dd>{{ format(field.value) }}</dd></div></dl>
    <p v-else class="quiet-empty">{{ snapshot.fields.length ? '没有匹配的资源' : '没有可显示的资源' }}</p>
  </section>
</template>

<style scoped>
.resource-tools { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 8px; margin-bottom: 8px; }
.section-title h2 { min-width: 0; overflow-wrap: anywhere; }
.section-title span { flex: none; }
</style>
