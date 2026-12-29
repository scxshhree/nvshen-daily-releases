<script setup lang="ts">
import { computed } from 'vue'
import { NButton, NTooltip } from 'naive-ui'
import { Activity, ArrowUpRight, Cpu, History, Package, RefreshCw, Square, Users } from '@lucide/vue'
import type { CoreStatus, RunRecord } from '../types'

const props = defineProps<{
  accountCount: number
  selectedAccountCount: number
  taskCount: number
  selectedTaskCount: number
  core: CoreStatus | null
  protocolCount: number
  checkingCore: boolean
  foregroundConnected: boolean
  roleName?: string
  backgroundConnections: number
  batchStatus: string
  refreshAllowed: boolean
  refreshing: boolean
  refreshStopping: boolean
  hasRefreshResult: boolean
  refreshError: boolean
  operation?: string
  latest?: RunRecord
}>()
const emit = defineEmits<{
  accounts: []
  checkCore: []
  refresh: []
  stopRefresh: []
  refreshResult: []
  history: []
}>()

const connectionCount = computed(() => Number(props.foregroundConnected) + props.backgroundConnections)
const activityLabel = computed(() => props.operation || props.batchStatus || '空闲')
const refreshStatus = computed(() => {
  if (props.refreshing) return props.refreshStopping ? '正在停止' : '正在刷新'
  if (props.hasRefreshResult) return props.refreshError ? '刷新有未完成项' : '结果可查看'
  return props.foregroundConnected ? '尚未刷新' : '等待连接角色'
})

const sweep = 76
const ticks = Array.from({ length: 39 }, (_, index) => {
  const angle = (136 + index * sweep * 3.6 / 38) * Math.PI / 180
  const length = index % 6 === 0 || index === 38 ? 9 : 4
  const point = (radius: number) => ({ x: 150 + Math.cos(angle) * radius, y: 150 + Math.sin(angle) * radius })
  return { outer: point(134), inner: point(134 - length), major: length === 9 }
})
function arc(value: number) {
  const fraction = props.taskCount > 0 ? Math.max(0, Math.min(1, value / props.taskCount)) : 0
  return `${sweep * fraction} 100`
}
</script>

<template>
  <section class="overview-instrument" aria-label="工作区状态">
    <div class="instrument-grid">
      <div class="instrument-gauge">
        <div class="instrument-bezel">
          <div class="instrument-face">
            <svg viewBox="0 0 300 300" aria-hidden="true">
              <defs>
                <linearGradient id="overview-task-arc" x1="0" x2="1" y1="0" y2="1" gradientUnits="objectBoundingBox">
                  <stop offset="0" stop-color="#9cf4b9" />
                  <stop offset=".46" stop-color="#57d69a" />
                  <stop offset="1" stop-color="#2ba96f" />
                </linearGradient>
                <linearGradient id="overview-core-arc" x1="1" x2="0" y1="0" y2="1" gradientUnits="objectBoundingBox">
                  <stop offset="0" stop-color="#ff9e5a" />
                  <stop offset="1" stop-color="#f36c37" />
                </linearGradient>
              </defs>
              <circle cx="150" cy="150" r="144" fill="none" stroke="#272e2c" />
              <line v-for="(tick, index) in ticks" :key="index" :x1="tick.outer.x" :y1="tick.outer.y"
                :x2="tick.inner.x" :y2="tick.inner.y" :stroke="tick.major ? '#788881' : '#3e4a45'" stroke-width="1.3" />
              <g fill="none" transform="rotate(136 150 150)">
                <circle cx="150" cy="150" r="115" pathLength="100" stroke="#303a36" stroke-width="9" :stroke-dasharray="`${sweep} 100`" />
                <circle cx="150" cy="150" r="99" pathLength="100" stroke="#29312e" stroke-width="3.5" :stroke-dasharray="`${sweep} 100`" />
                <circle v-if="selectedTaskCount > 0" cx="150" cy="150" r="115" pathLength="100" stroke="url(#overview-task-arc)"
                  stroke-width="9" stroke-linecap="round" :stroke-dasharray="arc(selectedTaskCount)" data-selection-arc />
                <circle v-if="core && core.executableTasks > 0" cx="150" cy="150" r="99" pathLength="100" stroke="url(#overview-core-arc)"
                  stroke-width="3.5" stroke-linecap="round" :stroke-dasharray="arc(core.executableTasks)" data-core-arc />
              </g>
            </svg>
            <div class="instrument-readout">
              <h2>已选任务</h2>
              <strong data-overview-selected>{{ selectedTaskCount }}<small>/ {{ taskCount }}</small></strong>
              <span class="instrument-capability"><i></i>{{ core ? `内核支持 ${core.executableTasks} 项` : '内核数据未读取' }}</span>
            </div>
          </div>
        </div>
      </div>

      <section class="instrument-zone zone-accounts">
        <div class="instrument-zone-heading">
          <h2><Users :size="17" />账号状态</h2>
          <NTooltip>
            <template #trigger>
              <NButton class="instrument-tool" quaternary size="small" aria-label="管理账号" @click="emit('accounts')">
                <template #icon><ArrowUpRight :size="17" /></template>
              </NButton>
            </template>
            管理账号
          </NTooltip>
        </div>
        <dl class="instrument-pair">
          <div><dt>已载入账号</dt><dd>{{ accountCount }}</dd></div>
          <div><dt>已选中</dt><dd>{{ selectedAccountCount }}</dd></div>
        </dl>
        <div class="instrument-line"><span>批量执行</span><strong>{{ batchStatus || '空闲' }}</strong></div>
      </section>

      <section class="instrument-zone zone-connections">
        <div class="instrument-zone-heading">
          <h2><Activity :size="17" />游戏连接</h2>
          <span class="instrument-indicator" :class="{ live: connectionCount > 0 }"><i></i>{{ connectionCount ? '已连接' : '未连接' }}</span>
        </div>
        <dl class="instrument-pair">
          <div><dt>连接总数</dt><dd>{{ connectionCount }}</dd></div>
          <div><dt>后台连接</dt><dd>{{ backgroundConnections }}</dd></div>
        </dl>
        <div class="instrument-line"><span>前台角色</span><strong>{{ foregroundConnected ? roleName || '已连接，未选角色' : '未登录' }}</strong></div>
      </section>

      <section class="instrument-zone zone-engine">
        <div class="instrument-zone-heading">
          <h2><Cpu :size="17" />本地内核</h2>
          <NTooltip>
            <template #trigger>
              <NButton class="instrument-tool" quaternary size="small" aria-label="运行内核检查" :loading="checkingCore" @click="emit('checkCore')">
                <template #icon><RefreshCw :size="16" /></template>
              </NButton>
            </template>
            运行内核检查
          </NTooltip>
        </div>
        <dl class="instrument-definition">
          <div><dt>版本</dt><dd>{{ core ? `Rust ${core.version}` : '未连接内核' }}</dd></div>
          <div><dt>协议目录</dt><dd>{{ protocolCount }} 条</dd></div>
          <div><dt>编解码自检</dt><dd :class="core && (core.codecVerified ? 'signal-good' : 'signal-error')">{{ core ? (core.codecVerified ? '通过' : '失败') : '未运行' }}</dd></div>
        </dl>
      </section>

      <section class="instrument-zone zone-resources">
        <div class="instrument-zone-heading"><h2><Package :size="17" />角色资源</h2></div>
        <dl class="instrument-definition">
          <div><dt>资源与背包</dt><dd :class="{ 'signal-error': hasRefreshResult && refreshError }">{{ refreshStatus }}</dd></div>
          <div><dt>消费操作</dt><dd>{{ core ? '按任务设置' : '未连接内核' }}</dd></div>
        </dl>
        <div class="instrument-actions">
          <NButton v-if="refreshing" class="instrument-action" size="small" :disabled="refreshStopping" @click="emit('stopRefresh')">
            <template #icon><Square :size="14" /></template>{{ refreshStopping ? '正在停止刷新' : '停止刷新' }}
          </NButton>
          <NButton v-else class="instrument-action" size="small" :disabled="!refreshAllowed" @click="emit('refresh')">
            <template #icon><RefreshCw :size="14" /></template>刷新资源/背包
          </NButton>
          <NButton v-if="hasRefreshResult" class="instrument-action" size="small" @click="emit('refreshResult')">查看结果</NButton>
        </div>
      </section>

      <div class="instrument-strip">
        <div class="instrument-strip-state" :title="activityLabel">
          <span class="instrument-indicator" :class="{ live: !!(operation || batchStatus) }"><i></i></span>
          <strong>{{ activityLabel }}</strong>
        </div>
        <span v-if="latest" class="instrument-strip-recent" :title="latest.name" :class="latest.state">{{ latest.time }} · {{ latest.name }}</span>
        <button type="button" class="instrument-history" @click="emit('history')"><History :size="15" />会话记录<ArrowUpRight :size="13" /></button>
      </div>
    </div>
  </section>
</template>

<style scoped>
.overview-instrument {
  --instrument-ink: #1c2823;
  --instrument-muted: #526158;
  --instrument-divider: #cbd1c9;
  --instrument-green: #17633e;
  --instrument-red: #a43b23;
  background: #e1e6df;
  color: var(--instrument-ink);
  border: 1px solid #a9b3a9;
  border-radius: 8px;
  container-type: inline-size;
}
.instrument-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1.12fr) minmax(0, 1fr);
  grid-template-areas: 'accounts dial connections' 'engine dial resources' 'strip strip strip';
  grid-template-rows: minmax(178px, auto) minmax(178px, auto) auto;
  gap: 1px;
  background: var(--instrument-divider);
  border-radius: inherit;
  overflow: hidden;
}
.instrument-zone { min-width: 0; padding: 16px 20px; background: #f2f5ef; }
.zone-accounts { grid-area: accounts; }
.zone-connections { grid-area: connections; }
.zone-engine { grid-area: engine; }
.zone-resources { grid-area: resources; }
.instrument-zone-heading {
  display: flex;
  min-height: 28px;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 12px;
}
.instrument-zone h2 { display: flex; align-items: center; gap: 8px; font-size: 14px; font-weight: 650; }
.instrument-zone h2 svg { color: var(--instrument-green); }
.zone-engine h2 svg, .zone-resources h2 svg { color: var(--instrument-red); }
.instrument-tool.n-button, .instrument-action.n-button {
  --n-text-color: var(--instrument-ink) !important;
  --n-text-color-hover: var(--instrument-green) !important;
  --n-text-color-pressed: var(--instrument-green) !important;
  --n-text-color-focus: var(--instrument-green) !important;
  --n-text-color-disabled: var(--instrument-muted) !important;
  --n-color-hover: #dce8de !important;
  --n-color-pressed: #d4e4d8 !important;
  --n-color-focus: #dce8de !important;
  --n-border: 1px solid #b6c3b9 !important;
  --n-border-hover: 1px solid #789c83 !important;
  --n-border-pressed: 1px solid #789c83 !important;
  --n-border-focus: 1px solid #789c83 !important;
}
.instrument-tool.n-button { width: 30px; padding: 0; }
.instrument-pair { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; margin: 0 0 10px; }
.instrument-pair dt, .instrument-definition dt, .instrument-line > span { color: var(--instrument-muted); font-size: 12px; }
.instrument-pair dd { margin: 0; font-size: 34px; font-weight: 650; line-height: 1.2; font-variant-numeric: tabular-nums; }
.instrument-pair > div + div { border-inline-start: 1px solid var(--instrument-divider); padding-inline-start: 14px; }
.instrument-line, .instrument-definition > div {
  display: flex;
  justify-content: space-between;
  align-items: baseline;
  gap: 12px;
  border-top: 1px solid var(--instrument-divider);
  padding-block: 7px;
  font-size: 12px;
}
.instrument-line > span, .instrument-definition dt { flex-shrink: 0; }
.instrument-line strong, .instrument-definition dd {
  margin: 0;
  min-width: 0;
  text-align: right;
  font-weight: 600;
  overflow-wrap: anywhere;
}
.instrument-definition { margin: 0; }
.instrument-actions { display: flex; flex-wrap: wrap; gap: 7px; margin-top: 8px; }
.instrument-indicator { display: inline-flex; flex: none; align-items: center; gap: 5px; color: var(--instrument-muted); font-size: 11px; }
.instrument-indicator i, .instrument-capability i { width: 6px; height: 6px; border-radius: 50%; background: #839086; flex: none; }
.instrument-indicator.live { color: var(--instrument-green); }
.instrument-indicator.live i { background: #32875a; }
.signal-good { color: var(--instrument-green); }
.signal-error { color: var(--instrument-red); }
.instrument-gauge {
  grid-area: dial;
  display: grid;
  place-items: center;
  min-width: 0;
  padding: 16px;
  background: #e5e9e1;
}
.instrument-bezel {
  width: min(100%, 352px);
  aspect-ratio: 1;
  padding: 11px;
  border-radius: 50%;
  background: #cdd6ce;
  border: 1px solid #abb9ac;
  box-shadow: inset 0 0 0 5px #dce2d8, 0 4px 8px #29372a1a;
}
.instrument-face {
  position: relative;
  width: 100%;
  height: 100%;
  display: grid;
  place-items: center;
  border-radius: 50%;
  border: 2px solid #101513;
  background: radial-gradient(circle at 50% 45%, #222d28, #111715 74%);
  color: #f4f7ef;
}
.instrument-face svg { position: absolute; inset: 0; width: 100%; height: 100%; }
.instrument-readout { position: relative; min-width: 0; text-align: center; }
.instrument-readout h2 { color: #adcfb8; font-size: 13px; font-weight: 600; }
.instrument-readout strong {
  display: flex;
  align-items: baseline;
  justify-content: center;
  gap: 5px;
  margin: 2px 0 5px;
  font-size: 54px;
  line-height: 1.12;
  font-family: Bahnschrift, "Segoe UI", sans-serif;
  font-weight: 650;
  font-variant-numeric: tabular-nums;
}
.instrument-readout small { color: #b8c7bc; font-size: 20px; font-weight: 500; }
.instrument-capability { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: #e0c0a9; }
.instrument-capability i { background: #f38753; }
.instrument-strip {
  grid-area: strip;
  display: flex;
  align-items: center;
  gap: 14px;
  min-height: 48px;
  min-width: 0;
  padding: 6px 14px;
  background: #18211d;
  color: #eef3eb;
  font-size: 12px;
}
.instrument-strip-state { display: flex; gap: 8px; align-items: center; min-width: 0; }
.instrument-strip-state strong, .instrument-strip-recent { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.instrument-strip-recent { color: #bbcac0; border-inline-start: 1px solid #425249; padding-inline-start: 14px; }
.instrument-strip-recent.success { color: #8de1ae; }
.instrument-strip-recent.warning { color: #f2c38f; }
.instrument-strip-recent.error { color: #ffc0ac; }
.instrument-history {
  display: flex;
  flex-shrink: 0;
  align-items: center;
  gap: 6px;
  min-height: 32px;
  margin-inline-start: auto;
  padding-inline: 9px;
  border: 1px solid #43584c;
  border-radius: 5px;
  background: #27362e;
  color: #f2f7ef;
}
.instrument-history:hover { background: #33473a; }
.instrument-history:focus-visible { outline-offset: 1px; }

@container (width < 840px) {
  .instrument-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    grid-template-areas: 'dial dial' 'accounts connections' 'engine resources' 'strip strip';
    grid-template-rows: auto;
  }
  .instrument-bezel { max-width: 300px; }
}
@container (width < 480px) {
  .instrument-grid {
    grid-template-columns: minmax(0, 1fr);
    grid-template-areas: 'dial' 'accounts' 'connections' 'engine' 'resources' 'strip';
  }
  .instrument-gauge { padding: 12px; }
  .instrument-bezel { max-width: 232px; padding: 8px; }
  .instrument-readout strong { font-size: 38px; }
  .instrument-readout small { font-size: 16px; }
  .instrument-zone { padding: 12px 14px; }
  .instrument-strip { column-gap: 8px; row-gap: 3px; flex-wrap: wrap; }
  .instrument-strip-recent { order: 3; flex: 0 0 100%; border: 0; padding-inline-start: 0; }
}
</style>
