<script setup lang="ts">
import { computed } from 'vue'
import { NButton, NModal } from 'naive-ui'
import { CheckCheck } from '@lucide/vue'
import { guildsecretBoss } from '../guildsecret-bosses'
import type { ManualTaskSpendItem } from '../manual-task-spending'
import catalog from '../../data/tasks.json'

const props = defineProps<{ items: ManualTaskSpendItem[]; scope: string; confirmationId?: number }>()
const emit = defineEmits<{ confirm: [id?: number]; cancel: [] }>()
const taskName = (key: string) => catalog.find(task => task.key === key)?.name || key
const guildSpend = computed(() => props.items.find(item => item.guildBossId !== undefined))
const guildBoss = computed(() => guildsecretBoss(guildSpend.value?.guildBossId))
</script>

<template>
  <NModal :show="true" preset="card" :title="guildSpend ? '确认消耗公会共享活跃' : '确认钻石消费'" class="spending-confirm"
    @update:show="show => { if (!show) emit('cancel') }">
    <p>{{ scope }}</p>
    <template v-if="guildSpend && guildBoss">
      <p>{{ guildBoss.label }}（{{ guildBoss.id }}）</p>
      <p>消耗公会共享活跃 {{ guildBoss.cost.toLocaleString('zh-CN') }} 点。</p>
    </template>
    <template v-else>
      <ul>
        <li v-for="(item, index) in items" :key="`${item.key}:${index}`">
          {{ taskName(item.key) }}：
          {{ item.estimatedDiamonds === null ? '可能消费，金额取决于剩余次数和游戏价格' : `每个角色预估 ${item.estimatedDiamonds} 钻` }}
        </li>
      </ul>
      <p>按已保存的任务条件执行，原有预算和交易检查仍然生效。</p>
    </template>
    <template #footer>
      <div class="spending-actions">
        <NButton @click="emit('cancel')">取消</NButton>
        <NButton type="primary" @click="emit('confirm', confirmationId)">
          <template v-if="guildSpend" #icon><CheckCheck :size="15" /></template>
          {{ guildSpend ? '确认开启' : '确认消费并执行' }}
        </NButton>
      </div>
    </template>
  </NModal>
</template>

<style scoped>
.spending-confirm { width: min(440px, calc(100vw - 24px)); overflow-wrap: anywhere; }
.spending-actions { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 8px; }
</style>
