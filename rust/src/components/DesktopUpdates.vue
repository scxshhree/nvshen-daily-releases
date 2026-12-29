<script setup lang="ts">
import { computed, ref } from 'vue'
import { NButton, NSwitch } from 'naive-ui'
import { updateActionAllowed, updatePreferenceAllowed, type DesktopUpdater, type UpdatePhase } from '../update-runtime'
const props = defineProps<{ updater: DesktopUpdater; currentVersion?: string; migrationBlocked?: boolean }>()
const state = computed(() => props.updater.state.value)
const snapshot = computed(() => state.value.snapshot)
const installed = computed(() => state.value.android?.installed)
const restart = ref(true)
const labels: Record<UpdatePhase, string> = {
  idle: '尚未检查', current: '当前版本可用', checking: '正在检查更新', available: '有可用更新', downloading: '正在下载更新',
  staged: '更新已下载并校验', cancelled: '更新操作已取消', error: '更新未完成', prepared: '正在准备正常退出',
  shuttingDown: '正在等待任务和连接完成收尾', awaitingExit: '更新助手已就绪，等待程序退出', restartRequired: '请关闭并重新启动原程序后重试',
}
const phaseLabel = computed(() => snapshot.value
  ? state.value.android && snapshot.value.phase === 'prepared' ? '正在准备系统安装' : labels[snapshot.value.phase]
  : '更新状态尚未读取')
const policy = computed(() => snapshot.value?.release ? snapshot.value.release.rollback ? '签名策略指定的回退版本'
  : snapshot.value.release.required ? '必须更新后才能继续登录' : '可选更新，可稍后处理' : '')
const progress = computed(() => snapshot.value?.total ? `${Math.floor(snapshot.value.downloaded / snapshot.value.total * 100)}%` : '')
const can = (action: 'check' | 'download' | 'install' | 'cancel') =>
  (!props.migrationBlocked || action === 'cancel') && updateActionAllowed(state.value, action, props.updater.native)
const canSavePreference = computed(() => !props.migrationBlocked && updatePreferenceAllowed(state.value, props.updater.native))
function saveOptionalDownload(enabled: boolean) {
  if (canSavePreference.value) void props.updater.setAutoDownloadOptional(enabled)
}
</script>

<template>
  <section class="settings-section" aria-label="软件更新">
    <h2>软件更新</h2>
    <p v-if="!updater.native" role="status">请在桌面程序中检查和安装更新</p>
    <div v-if="!state.android && updater.native && typeof snapshot?.autoDownloadOptional === 'boolean'" class="setting-row">
      <strong>自动下载可选更新</strong>
      <NSwitch aria-label="自动下载可选更新" :value="snapshot.autoDownloadOptional" :loading="state.preferencePending"
        :disabled="!canSavePreference" @update:value="saveOptionalDownload" />
    </div>
    <p v-if="state.preferenceError" class="login-error" role="alert">{{ state.preferenceError }}</p>
    <dl class="details-list">
      <template v-if="installed">
        <div><dt>已安装版本</dt><dd>{{ installed.versionName || '系统未提供' }}</dd></div>
        <div><dt>版本码</dt><dd>{{ installed.versionCode }}</dd></div>
        <div><dt>应用包名</dt><dd>{{ installed.packageName }}</dd></div>
        <div><dt>安装程序</dt><dd>{{ installed.installerPackage || '系统未提供' }}</dd></div>
      </template>
      <div v-else-if="!state.android"><dt>当前版本</dt><dd>{{ currentVersion || '正在读取' }}</dd></div>
      <div v-if="!state.android || snapshot"><dt>更新状态</dt><dd role="status">{{ phaseLabel }}</dd></div>
      <div v-if="snapshot?.release"><dt>发行版本</dt><dd>{{ snapshot.release.version }} · {{ snapshot.release.build }}</dd></div>
      <div v-if="policy"><dt>版本策略</dt><dd>{{ policy }}</dd></div>
      <div v-if="snapshot?.phase === 'downloading'"><dt>下载进度</dt><dd>{{ progress }}</dd></div>
    </dl>
    <p v-if="snapshot?.release?.notes">{{ snapshot.release.notes }}</p>
    <p v-if="snapshot?.cancelRequested" role="status">已请求取消，等待原更新操作停止</p>
    <p v-if="state.installAccepted" role="status">已提交正常退出安装请求，请等待任务和连接收尾</p>
    <p v-if="state.android?.updateStatus === 'settingsOpened'" role="status">已打开系统安装权限。返回后可重新请求安装。</p>
    <p v-if="state.android?.updateStatus === 'installerOpened'" role="status">已交给 Android 系统安装。当前版本以重新打开应用后读到的结果为准。</p>
    <p v-if="state.android && !snapshot && !state.error" role="status">此安装包没有应用内更新渠道。</p>
    <p v-if="state.error || snapshot?.error" class="login-error" role="alert">{{ state.error || snapshot?.error }}</p>
    <div class="parameter-actions">
      <NButton :disabled="!updater.native" @click="updater.reload">{{ state.android && !snapshot ? '重新读取安装信息' : '重新读取更新状态' }}</NButton>
      <NButton v-if="!state.android || snapshot" :disabled="!can('check')" :loading="state.pending === 'check'" @click="updater.check">{{ snapshot?.phase === 'error' || snapshot?.phase === 'cancelled' ? '重新检查更新' : '检查更新' }}</NButton>
      <NButton v-if="snapshot?.phase === 'available'" :disabled="!can('download')" :loading="state.pending === 'download'" @click="updater.download">{{ snapshot.release?.rollback ? '下载回退版本' : '下载更新' }}</NButton>
      <NButton v-if="snapshot?.busy && !['prepared','shuttingDown','awaitingExit','restartRequired'].includes(snapshot.phase)" :disabled="!can('cancel')" :loading="state.cancelPending" @click="updater.cancel">取消更新操作</NButton>
    </div>
    <NButton v-if="state.android && snapshot?.phase === 'staged'" :disabled="!can('install')"
      :loading="state.pending === 'install'" @click="updater.install(false)">打开系统安装</NButton>
    <template v-else-if="snapshot?.phase === 'staged'">
      <div class="setting-row"><strong>安装后重新启动</strong><NSwitch v-model:value="restart" aria-label="安装后重新启动" :disabled="!can('install')" /></div>
      <p>确认后将正常停止任务和连接、退出程序，再由更新助手安装。</p>
      <NButton :disabled="!can('install')" :loading="state.pending === 'install'" @click="updater.install(restart)">退出并安装</NButton>
    </template>
  </section>
</template>
