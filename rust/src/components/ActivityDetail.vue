<script setup lang="ts">
import { NButton, NTag, NTooltip } from 'naive-ui'
import { CheckCheck, RefreshCw } from '@lucide/vue'
import type { ActivityDetailSnapshot } from '../types'
defineProps<{snapshot:ActivityDetailSnapshot|null;busy:boolean;error:string;supported:boolean;connected:boolean;claimAvailable?:boolean;claimEnabled?:boolean;tierClaimAims?:number[]}>()
const emit=defineEmits<{refresh:[];claim:[];claimTier:[aim:number]}>()
</script>

<template>
  <section class="activity-detail">
    <div class="section-title"><h2>获取条件与奖励</h2><NButton v-if="claimAvailable" size="small" :disabled="!claimEnabled" @click="emit('claim')"><template #icon><CheckCheck :size="15" /></template>领取本活动奖励</NButton><NTooltip><template #trigger><NButton quaternary circle :loading="busy" :disabled="!connected || !supported" aria-label="刷新活动详情" @click="emit('refresh')"><template #icon><RefreshCw :size="15" /></template></NButton></template>刷新详情</NTooltip></div>
    <p v-if="error" class="login-error" role="alert">{{ error }}</p>
    <p v-else-if="busy" class="muted-label">正在读取当前活动</p>
    <p v-else-if="!supported" class="muted-label">此活动使用独立界面，详情尚未迁移</p>
    <template v-else-if="snapshot">
      <p v-if="!snapshot.rows.length && !snapshot.observations.length" class="muted-label">当前未返回奖励档位</p>
      <article v-for="row in snapshot.rows" :key="`${row.aim}:${row.label??''}`" class="activity-reward-row">
        <header>
          <strong>{{ row.label??`档位 ${row.aim}` }}</strong>
          <NTag :type="['可领取','可兑换'].includes(row.status)?'success':['未解锁','待補簽','已过期'].includes(row.status)?'warning':'default'" size="small" :bordered="false">{{ row.status }}</NTag>
          <NButton v-if="tierClaimAims?.includes(row.aim)" size="small" :aria-label="`领取第 ${row.aim} 档奖励`" :disabled="!claimEnabled" @click="emit('claimTier',row.aim)"><template #icon><CheckCheck :size="15" /></template>领取此档</NButton>
        </header>
        <p class="activity-conditions"><span v-for="(part,index) in row.condition.split('；')" :key="index">{{ part }}{{ index<row.condition.split('；').length-1?'；':'' }}</span></p>
        <div class="activity-items">{{ row.rewards.length?row.rewards.map(item=>`${item.name} × ${item.num.toLocaleString()}`).join('、'):'服务端未提供奖励明细' }}</div>
      </article>
      <dl v-if="snapshot.observations.length" class="task-observations"><div v-for="(row,index) in snapshot.observations" :key="index"><dt>{{ row.label }}</dt><dd>{{ row.detail }}</dd></div></dl>
    </template>
    <p v-else-if="!busy && !error && supported" class="muted-label">尚未读取当前活动详情</p>
  </section>
</template>
