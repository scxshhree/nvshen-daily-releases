<script setup lang="ts">
import { computed } from 'vue'
import { NTag } from 'naive-ui'
import type { TaskOutcome } from '../types'
import { observationLabel, outcomeLabel, remainingRewardLabel } from '../task-outcome-text'
const props = defineProps<{ outcome:TaskOutcome; manualDaily?:boolean }>()
const label = computed(() => outcomeLabel(props.outcome, props.manualDaily))
</script>

<template>
  <section class="task-outcome" role="status">
    <NTag :type="label === '待核实' ? 'warning' : outcome.kind === 'failed' ? 'error' : ['skipped','pending','deferred'].includes(outcome.kind) ? 'warning' : (outcome.kind === 'queried' || (outcome.kind === 'ready' && outcome.done === 0)) ? 'info' : 'success'" :bordered="false" size="small">{{ label }}</NTag>
    <strong v-if="outcome.done">已确认 {{ outcome.done }} 项</strong>
    <strong v-else-if="outcome.kind === 'queried' || outcome.kind === 'ready'">仅查询 / 无可执行项</strong>
    <strong v-if="outcome.remainingRewards">{{ remainingRewardLabel(outcome, manualDaily) }} {{ outcome.remainingRewards }} 项</strong>
    <p>{{ outcome.detail }}</p>
    <dl v-if="outcome.observations?.length" class="task-observations">
      <div v-for="(row,index) in outcome.observations" :key="`${row.label}-${index}`">
        <dt>{{ row.label }}<NTag :type="row.state==='failed'?'error':row.state==='ready'?'success':row.state==='pending'?'warning':'default'" :bordered="false" size="small">{{ observationLabel(row, outcome, manualDaily) }}</NTag></dt>
        <dd>{{ row.detail }}</dd>
      </div>
    </dl>
  </section>
</template>
