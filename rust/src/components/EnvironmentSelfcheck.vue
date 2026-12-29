<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton } from 'naive-ui'
import { ClipboardCheck } from '@lucide/vue'

const checks = [
  { key: 'core', title: '内核与协议', absent: '未检查' },
  { key: 'directory', title: '应用数据目录', absent: '尚未建立' },
  { key: 'settings', title: '工作台设置', absent: '尚未保存，使用默认设置' },
  { key: 'accounts', title: '账号库文件', absent: '尚未保存账号' },
] as const
const labels = { ready: '正常', needsAttention: '需要检查部分设置', unavailable: '不可读取', notChecked: '未检查' } as const
type Check = keyof typeof labels | 'notSaved'
type Report = Record<typeof checks[number]['key'], Check>
const native = isTauri()
const report = ref<Report | null>(null)
const busy = ref(false)
const failed = ref(false)
let disposed = false

const status = computed(() => {
  if (!native) return '仅原生客户端可运行环境自检'
  if (busy.value) return '正在自检'
  if (failed.value) return '环境自检未完成'
  if (!report.value) return '尚未运行'
  return checks.every(({ key }) => report.value?.[key] === 'ready' || report.value?.[key] === 'notSaved')
    ? '自检完成，未发现异常' : '自检发现需要处理的项目'
})

function checkText(state: Check, absent: string) {
  return state === 'notSaved' ? absent : labels[state]
}

async function run() {
  if (!native || disposed || busy.value) return
  busy.value = true
  failed.value = false
  report.value = null
  try {
    const result = await invoke<Report>('environment_selfcheck')
    if (!disposed) {
      if (!result || !checks.every(({ key }) => result[key] === 'notSaved' || Object.hasOwn(labels, result[key]))) failed.value = true
      else report.value = result
    }
  } catch {
    if (!disposed) failed.value = true
  } finally {
    if (!disposed) busy.value = false
  }
}

onBeforeUnmount(() => { disposed = true })
</script>

<template>
  <section class="settings-section" aria-label="环境自检">
    <div class="section-title">
      <h2>环境自检</h2>
      <NButton v-if="native" :loading="busy" :disabled="busy" @click="run">
        <template #icon><ClipboardCheck :size="16" /></template>
        运行自检
      </NButton>
    </div>
    <p role="status">{{ status }}</p>
    <dl v-if="report" class="details-list">
      <div v-for="check in checks" :key="check.key">
        <dt>{{ check.title }}</dt>
        <dd>{{ checkText(report[check.key], check.absent) }}</dd>
      </div>
    </dl>
  </section>
</template>
