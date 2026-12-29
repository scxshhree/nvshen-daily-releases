<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NInput, NSelect, NDataTable, NModal, NTag, NSwitch, type DataTableColumns } from 'naive-ui'
import { LogIn, LogOut, Search, Square, UserPlus, Pin, RefreshCw, PackageOpen } from '@lucide/vue'
import type { AccountStoreSnapshot, Channel, LoginSnapshot, RoleSummary, SavedAccount } from '../types'
import { accountLabel, accountStore, applyAccountSnapshot, channelChoices, channelLabel } from '../accounts'
import { applySavedSettings, settingsBusy, settingsLoaded, settingsState, type SettingsSnapshot } from '../settings'
import { activityLane } from '../activity-details'

const props = defineProps<{ accountRevision?: string | null; loginBlocked?: boolean }>()
const emit = defineEmits<{
  record: [name: string, state: 'success' | 'warning' | 'error', detail: string]
  saved: [snapshot: AccountStoreSnapshot]
  roleConnected: [snapshot: LoginSnapshot]
}>()
const native = isTauri()
const account = ref('')
const password = ref('')
const channel = ref<Channel>('gjx')
const server = ref('')
const busy = ref(false)
const error = ref('')
async function importChannelPackage() {
  if (!native || working.value || props.loginBlocked) return
  busy.value = true
  error.value = ''
  try {
    const result = await foreground(() => invoke<{ gameName: string } | null>('import_xigu_sdk'))
    if (result && alive) emit('record', '渠道包', 'success', result.gameName)
  } catch (cause) {
    if (alive) error.value = typeof cause === 'string' ? cause : '渠道包导入失败'
  } finally {
    if (alive) busy.value = false
  }
}
const snapshot = ref<LoginSnapshot | null>(null)
const selected = ref<string[]>([])
const phase = ref('idle')
const queryInputsChanged = ref(false)
const autoReconnect = ref(true)
const working = computed(() => busy.value || (!['idle','unavailable'].includes(phase.value) && !activityLane.busy))
const savedSource = ref<string | null>(null)
const prepared = ref<{ id: string; revision: string | null } | null>(null)
const stalePick = computed(() => !!prepared.value && prepared.value.revision !== (props.accountRevision ?? null))
type BindingTarget = {
  id: string; account: string; channel: Channel; revision: string | null; generation: number
  role: RoleSummary; previous: SavedAccount['primaryRole']
}
const bindingDraft = ref<BindingTarget | null>(null)
const savedOptions = computed(() => accountStore.value.accounts.filter(row => row.enabled && row.hasPassword).map(row => ({
  value: row.id, label: `${accountLabel(row)} · ${row.account} · ${channelLabel(row.channel)}`,
})))
let timer: ReturnType<typeof setInterval> | undefined
let alive = true
let attached = false
let filling = false
let loginPrefill: 'waitingForLogin' | 'waitingForSettings' | 'closed' = 'waitingForLogin'
let readEpoch = 0
let attempt = 0
let owning = false
let admissionEpoch = 0
watch(() => props.loginBlocked, blocked => { if (blocked) ++admissionEpoch }, { flush: 'sync' })
function foreground<T>(action:()=>Promise<T>, closing = false):Promise<T>{
  const request=++attempt, epoch=admissionEpoch
  return activityLane.foreground(async()=>{
    if(!alive || request!==attempt)throw '已取消操作'
    if(!closing && (props.loginBlocked || admissionEpoch!==epoch))throw '迁移状态已变化，原操作未启动'
    owning=true
    try{return await action()}finally{owning=false}
  })
}
const phases: Record<string, string> = { idle: '空闲', checkingPolicy: '检查版本与授权', authenticating: '渠道登录', loadingDirectory: '读取区服目录', queryingRoles: '核验角色', enteringRole: '进入角色', reconnecting: '重连原角色' }
const key = (row: Pick<RoleSummary, 'rid' | 'serverId'>) => `${row.rid}:${row.serverId}`
const bindingTarget = computed<BindingTarget | null>(() => {
  const state = snapshot.value, store = accountStore.value
  const row = store.accounts.find(row => row.id === savedSource.value)
  const role = state?.roles.find(role => key(role) === selected.value[0])
  if (!native || props.loginBlocked || !state || !role || selected.value.length !== 1 || !row || queryInputsChanged.value || stalePick.value
      || row.account !== state.account || row.channel !== state.channel
      || row.account !== account.value || row.channel !== channel.value || store.revision !== (props.accountRevision ?? null)) return null
  return { id: row.id, account: row.account, channel: row.channel, revision: store.revision, generation: state.generation,
    role, previous: row.primaryRole }
})
const alreadyBound = computed(() => {
  const target = bindingTarget.value
  return !!target?.previous && target.previous.rid === target.role.rid
    && target.previous.serverId === target.role.serverId && target.previous.name === target.role.name
})
function bindingMatches(draft: BindingTarget) {
  const target = bindingTarget.value
  return !!target && !alreadyBound.value && target.id === draft.id && target.account === draft.account
    && target.channel === draft.channel && target.revision === draft.revision && target.generation === draft.generation
    && key(target.role) === key(draft.role) && target.role.name === draft.role.name
}
const bindingConfirmation = computed(() => {
  const draft = bindingDraft.value
  return draft && !working.value && bindingMatches(draft) ? draft : null
})
watch(bindingConfirmation, current => { if (!current) bindingDraft.value = null })
const columns: DataTableColumns<RoleSummary> = [
  { type: 'selection', multiple: false }, { title: '角色', key: 'name', minWidth: 140 },
  { title: '区服', key: 'serverId', width: 110 }, { title: '等级', key: 'level', width: 70 },
]
watch([account,channel,server],() => {
  if (filling || busy.value) return
  loginPrefill = 'closed'
  attached = true; savedSource.value = null; prepared.value = null
  invalidateLoginResults()
}, { flush: 'sync' })
watch(password, () => { loginPrefill = 'closed' }, { flush: 'sync' })
watch(accountStore,store => {
  if (!busy.value && !prepared.value && !queryInputsChanged.value && snapshot.value?.account && snapshot.value.channel) {
    savedSource.value = store.accounts.find(row => row.account === snapshot.value?.account && row.channel === snapshot.value?.channel)?.id || null
  }
})

function prefillLogin() {
  if (loginPrefill !== 'waitingForSettings' || !settingsLoaded.value || props.loginBlocked
      || !alive || busy.value || phase.value !== 'idle') return
  const { lastLoginName, defaultLoginChannel } = settingsState.value
  if (!lastLoginName && !defaultLoginChannel) return
  loginPrefill = 'closed'
  filling = true
  if (lastLoginName) account.value = lastLoginName
  if (defaultLoginChannel) channel.value = defaultLoginChannel
  filling = false
}
watch([settingsLoaded, () => settingsState.value.lastLoginName, () => settingsState.value.defaultLoginChannel,
  () => props.loginBlocked], prefillLogin, { flush: 'sync' })

async function refresh() {
  if (!native || !alive) return
  const epoch = readEpoch
  try {
    const state = await invoke<LoginSnapshot>('login_snapshot')
    if (!alive || epoch !== readEpoch) return
    phase.value = state.phase
    autoReconnect.value = state.autoReconnect ?? true
    if (state.account || state.connected || state.roles.length) loginPrefill = 'closed'
    if (!attached && state.phase === 'idle') {
      attached = true
      if (loginPrefill === 'waitingForLogin') loginPrefill = 'waitingForSettings'
      if (!busy.value && state.account && state.channel) {
        busy.value = true
        account.value = state.account; channel.value = state.channel; server.value = state.selected?.serverId || ''
        await nextTick()
        savedSource.value = accountStore.value.accounts.find(row => row.account === state.account && row.channel === state.channel)?.id || null
        busy.value = false
      }
    }
    if (!busy.value) {
      const current = snapshot.value
      if (current && (current.generation !== state.generation || current.account !== state.account || current.channel !== state.channel)) {
        selected.value = []
      }
      snapshot.value = state.roles.length || state.connected ? state : null
    }
    prefillLogin()
  } catch { /* An in-flight command reports its own error. */ }
}

function startPolling() { if (!timer) timer = setInterval(() => { void refresh() }, 1000) }
function stopPolling() { phase.value = 'idle' }

async function queryRoles() {
  if (!native || props.loginBlocked || busy.value || stalePick.value) return
  if (!savedSource.value && (!account.value || !password.value)) return
  const source = savedSource.value, revision = prepared.value ? prepared.value.revision : props.accountRevision ?? null
  const original = source ? accountStore.value.accounts.find(row => row.id === source) : null
  readEpoch++
  busy.value = true; error.value = ''; snapshot.value = null; selected.value = []; queryInputsChanged.value = false
  const secret = password.value
  password.value = ''
  startPolling()
  let refreshConnection = false
  try {
    const state = await foreground(()=>source
      ? invoke<LoginSnapshot>('query_saved_account', { id: source, revision })
      : invoke<LoginSnapshot>('query_login_roles', { account: account.value, password: secret, channel: channel.value, serverId: server.value.trim() || null }))
    if (!alive) return
    if (source && revision !== (props.accountRevision ?? null)) throw '账号库已更新，请重新选择账号'
    prepared.value = null
    snapshot.value = state
    const binding = original?.primaryRole
    if (original && binding && revision === accountStore.value.revision && original.account === state.account && original.channel === state.channel) {
      const verified = state.roles.find(role => key(role) === key(binding) && role.name === binding.name)
      if (verified) selected.value = [key(verified)]
    }
    emit('record', '角色查询', state.discoveryComplete ? 'success' : 'warning', `核验 ${state.roles.length} 个角色${state.failedServers.length ? `，${state.failedServers.length} 个区服未确认` : ''}`)
    return snapshot.value
  } catch (cause) {
    if (!alive) return
    queryInputsChanged.value = true
    refreshConnection = true
    const message = typeof cause === 'string' ? cause : '角色查询失败'
    error.value = secret ? message.replaceAll(secret, '[redacted]') : message
    emit('record', '角色查询', 'error', error.value)
  } finally { readEpoch++; busy.value = false; stopPolling() }
  if (refreshConnection) await refresh()
}

function invalidateLoginResults() {
  selected.value = []; queryInputsChanged.value = true
  if (native && snapshot.value?.roles.length) void invoke('hold_login_recovery').catch(() => { if (alive) error.value = '重连暂停未确认' })
}
function prepareSaved(row: SavedAccount, holdRecovery = true) {
  if (working.value || !native || !row.enabled || !row.hasPassword) return false
  loginPrefill = 'closed'
  attached = true; filling = true
  account.value = row.account; channel.value = row.channel; server.value = row.primaryRole?.serverId || ''; password.value = ''
  filling = false
  savedSource.value = row.id; prepared.value = { id: row.id, revision: props.accountRevision ?? null }
  error.value = ''
  if (holdRecovery) invalidateLoginResults()
  return true
}
function chooseSaved(id: string | null) {
  if (id === null && native && !working.value) {
    loginPrefill = 'closed'
    attached = true; filling = true
    account.value = ''; channel.value = settingsState.value.defaultLoginChannel ?? 'gjx'; server.value = ''; password.value = ''
    filling = false; prepared.value = null; savedSource.value = null; error.value = ''
    invalidateLoginResults()
    return
  }
  const row = accountStore.value.accounts.find(account => account.id === id)
  if (row) prepareSaved(row)
}
async function querySaved(row: SavedAccount, connectBound = false) {
  if (props.loginBlocked || !prepareSaved(row, false)) return
  const epoch = admissionEpoch, request = attempt + 1, revision = accountStore.value.revision
  const verified = await queryRoles()
  const binding = row.primaryRole
  if (connectBound && alive && request === attempt && epoch === admissionEpoch && verified && snapshot.value === verified
      && binding && selected.value[0] === key(binding)) {
    await enterRole(() => {
      const current = accountStore.value.accounts.find(account => account.id === row.id)
      const role = current?.primaryRole
      return accountStore.value.revision === revision && savedSource.value === row.id
        && !!current?.enabled && current.hasPassword && current.account === row.account && current.channel === row.channel
        && !!role && key(role) === key(binding) && role.name === binding.name
    })
  }
}
defineExpose({ prepareSaved, querySaved })

function validateSavedRevision(snapshot: AccountStoreSnapshot, revision: string | null) {
  if (accountStore.value.revision !== revision && accountStore.value.revision !== snapshot.revision) {
    throw '账号库已更新，已保留当前版本'
  }
}

async function saveCurrent() {
  if (!native || props.loginBlocked || busy.value || !snapshot.value || queryInputsChanged.value) return
  busy.value = true; error.value = ''
  try {
    const generation = snapshot.value.generation, revision = props.accountRevision ?? null
    const saved = await foreground(() => {
      if (accountStore.value.revision !== revision) throw '账号库已更新，请重新确认保存'
      return invoke<AccountStoreSnapshot>('save_current_account', { revision, generation })
    })
    validateSavedRevision(saved, revision)
    if (!alive) { applyAccountSnapshot(saved); return }
    savedSource.value = saved.accounts.find(row => row.account === account.value && row.channel === channel.value)?.id || null
    emit('saved', saved); emit('record', '保存账号', 'success', '已加密保存到新版账号库')
  } catch (cause) { if (alive) error.value = typeof cause === 'string' ? cause : '账号保存失败' }
  finally { busy.value = false }
}

function openBinding() {
  const target = bindingTarget.value
  if (working.value || !target || alreadyBound.value) return
  bindingDraft.value = { ...target, role: { ...target.role }, previous: target.previous && { ...target.previous } }
}
async function bindRole() {
  const target = bindingConfirmation.value
  if (!target) return
  bindingDraft.value = null
  busy.value = true; error.value = ''
  try {
    const saved = await foreground(() => {
      if (!bindingMatches(target)) throw '账号资料或角色已变化，请重新确认'
      return invoke<AccountStoreSnapshot>('bind_saved_account', { revision: target.revision, id: target.id,
        generation: target.generation, rid: target.role.rid, serverId: target.role.serverId })
    })
    validateSavedRevision(saved, target.revision)
    if (!alive) { applyAccountSnapshot(saved); return }
    emit('saved', saved); emit('record', '绑定托管角色', 'success', `${target.role.name} · ${target.role.serverId}`)
  } catch (cause) { if (alive) error.value = typeof cause === 'string' ? cause : '角色绑定失败' }
  finally { busy.value = false }
}

async function reconnect() {
  if (!native || props.loginBlocked || working.value || queryInputsChanged.value) return
  busy.value = true; error.value = ''; startPolling()
  try {
    const state = await foreground(()=>invoke<LoginSnapshot>('reconnect_login'))
    if (!alive) return
    snapshot.value = state; selected.value = []
    emit('record','重连原角色','success','连接已恢复，未重放中断操作')
  } catch (cause) { if (alive) error.value = typeof cause === 'string' ? cause : '重连失败' }
  finally { busy.value = false; stopPolling() }
}
async function toggleRecovery(enabled: boolean) {
  if (!native || props.loginBlocked || !settingsLoaded.value || settingsBusy.value) return
  const revision = settingsState.value.revision
  settingsBusy.value = true
  error.value = ''
  try {
    const snapshot = await invoke<SettingsSnapshot>('set_auto_reconnect', { revision, enabled })
    if (snapshot?.workspace.autoReconnect !== enabled) throw new Error('自动重连设置未确认')
    applySavedSettings(snapshot, revision)
    if (alive) autoReconnect.value = enabled
  } catch (cause) {
    if (alive) error.value = typeof cause === 'string' ? cause : '重连设置未确认'
  } finally { settingsBusy.value = false }
}

async function enterRole(bindingCurrent?: () => boolean) {
  const state = snapshot.value
  const role = state?.roles.find(row => selected.value.includes(key(row)))
  if (!native || props.loginBlocked || !state || !role || busy.value || queryInputsChanged.value) return
  readEpoch++
  busy.value = true; error.value = ''; startPolling()
  let refreshConnection = false
  try {
    const { loginNameSaved, ...next } = await foreground(() => {
      if (bindingCurrent && !bindingCurrent()) throw '账号绑定已更新，请重新选择角色'
      return invoke<LoginSnapshot & {
        loginNameSaved?: { previousRevision: string | null; settings: SettingsSnapshot }
      }>('enter_login_role', { generation: state.generation, rid: role.rid, serverId: role.serverId })
    })
    if (loginNameSaved && next.connected && loginNameSaved.settings.lastLoginName === next.account) {
      const { settings, previousRevision } = loginNameSaved
      const current = settingsState.value.revision
      if (current === previousRevision || current === settings.revision) applySavedSettings(settings, previousRevision)
    }
    if (!alive) return
    snapshot.value = next
    if (next.connected && next.selected) emit('roleConnected', next)
    emit('record', '角色连接', 'success', `${role.name} · ${role.serverId} · 资产已确认`)
  } catch (cause) {
    if (!alive) return
    error.value = typeof cause === 'string' ? cause : '角色连接失败'
    refreshConnection = true
    emit('record', '角色连接', 'error', error.value)
  } finally { readEpoch++; busy.value = false; stopPolling() }
  if (refreshConnection) await refresh()
}

async function cancel() {
  if (!native) return
  attempt++
  if(!owning)return
  try { await invoke('cancel_login') } catch { error.value = '取消请求未确认' }
}
async function disconnect() {
  if (!native || busy.value) return
  busy.value = true
  try { await foreground(()=>invoke('disconnect_login'), true); snapshot.value = null; selected.value = []; emit('record', '断开连接', 'success', '已释放本次登录会话') }
  catch { error.value = '断开请求未确认' }
  finally { busy.value = false }
}
void refresh()
startPolling()
onBeforeUnmount(() => { alive = false; attempt++; password.value = ''; if (timer) clearInterval(timer); if (owning && native) void invoke('cancel_login') })
</script>

<template>
  <section class="login-workspace">
    <div class="section-title"><h2>临时登录</h2><NTag :type="snapshot?.connected ? 'success' : 'default'" :bordered="false" size="small">{{ working ? phases[phase] || '处理中' : snapshot?.connected ? `已连接：${snapshot.selected?.name || snapshot.account}` : '未连接' }}</NTag></div>
    <NSelect v-if="savedOptions.length" :value="stalePick ? null : savedSource" :options="savedOptions" clearable filterable placeholder="选择已保存账号" aria-label="选择已保存账号" :disabled="!native || working" @update:value="chooseSaved" />
    <form class="login-form" @submit.prevent="queryRoles">
      <label>账号<NInput v-model:value="account" placeholder="账号" :disabled="working" autocomplete="off" :input-props="{ name: 'temporary-account' }" /></label>
      <label>密码<NInput v-model:value="password" :placeholder="savedSource ? '已保存' : '密码'" :disabled="working || !!savedSource" type="password" show-password-on="click" autocomplete="new-password" :input-props="{ name: 'temporary-password' }" /></label>
      <label>渠道<NSelect v-model:value="channel" :options="channelChoices" :disabled="working" /></label>
      <label>区服<NInput v-model:value="server" placeholder="全部角色 / ns_300" :disabled="working" /></label>
      <NButton v-if="!working" attr-type="submit" secondary :disabled="!native || loginBlocked || !account || stalePick || (!password && !savedSource)"><template #icon><Search :size="15" /></template>查询角色</NButton>
      <NButton v-else secondary @click="cancel"><template #icon><Square :size="15" /></template>取消</NButton>
    </form>
    <div v-if="channel === 'xigu'" class="login-save-actions"><NButton size="small" secondary :disabled="!native || working || loginBlocked" @click="importChannelPackage"><template #icon><PackageOpen :size="15" /></template>导入渠道包</NButton></div>
    <p v-if="error" class="login-error" role="alert">{{ error }}</p>
    <p v-if="stalePick" class="login-warning" role="status">账号资料已更新，请重新选择账号。</p>
    <div class="login-recovery"><label><span>自动重连</span><NSwitch :value="autoReconnect" :disabled="!native || loginBlocked || !settingsLoaded || settingsBusy" aria-label="自动重连" @update:value="toggleRecovery" /></label><NButton v-if="snapshot?.selected" size="small" :disabled="loginBlocked || working || queryInputsChanged" @click="reconnect"><template #icon><RefreshCw :size="14" /></template>立即重连</NButton><span v-if="snapshot?.recovery?.paused" class="login-warning">{{ snapshot.recovery.error || '重连已暂停' }}</span></div>
    <div v-if="queryInputsChanged && snapshot?.roles.length" class="login-footer"><span>登录信息已更改，待重新查询</span><NButton size="small" :disabled="working" @click="disconnect">断开原会话</NButton></div>
    <template v-else-if="snapshot?.roles.length">
      <div v-if="!snapshot.discoveryComplete" class="login-warning">未确认区服：{{ snapshot.failedServers.join('、') }}</div>
      <div class="login-save-actions"><NButton v-if="!savedSource" size="small" :disabled="loginBlocked || busy || queryInputsChanged" @click="saveCurrent"><template #icon><UserPlus :size="14" /></template>保存账号</NButton><NButton v-else size="small" :disabled="working || !bindingTarget || alreadyBound" @click="openBinding"><template #icon><Pin :size="14" /></template>{{ alreadyBound ? '已设为托管角色' : '设为托管角色' }}</NButton></div>
      <NDataTable :columns="columns" :data="snapshot.roles" :row-key="key" :checked-row-keys="selected" :bordered="false" size="small" :scroll-x="430" @update:checked-row-keys="keys => selected = keys as string[]" />
      <div class="login-footer"><span>{{ snapshot.selected ? `${snapshot.selected.name} · ${snapshot.selected.serverId}` : `${snapshot.roles.length} 个已核验角色` }}</span><div><NButton :disabled="busy" @click="disconnect"><template #icon><LogOut :size="15" /></template>断开</NButton><NButton type="primary" :disabled="loginBlocked || busy || !selected.length || queryInputsChanged" @click="enterRole()"><template #icon><LogIn :size="15" /></template>连接角色</NButton></div></div>
      <dl v-if="snapshot.connected && snapshot.assets" class="login-assets"><div v-for="item in [{ key: 'lev', name: '等级' }, { key: 'gold', name: '钻石' }, { key: 'coin', name: '金币' }, { key: 'activity', name: '活跃度' }, { key: 'energy', name: '情报值' }]" :key="item.key"><dt>{{ item.name }}</dt><dd>{{ snapshot.assets[item.key]?.toLocaleString() ?? '未查询' }}</dd></div></dl>
    </template>
    <NModal v-if="bindingConfirmation" :show="true" preset="card" title="绑定托管角色" class="account-editor" @update:show="show => { if (!show) bindingDraft = null }">
      <p class="account-remove-label">{{ bindingConfirmation.account }} · {{ channelLabel(bindingConfirmation.channel) }}</p>
      <p v-if="bindingConfirmation.previous" class="account-remove-label">原绑定：{{ bindingConfirmation.previous.name }} · {{ bindingConfirmation.previous.serverId }}</p>
      <p class="account-remove-label">新绑定：{{ bindingConfirmation.role.name }} · {{ bindingConfirmation.role.serverId }}</p>
      <div class="account-editor-footer"><NButton @click="bindingDraft = null">取消</NButton><NButton type="primary" @click="bindRole"><template #icon><Pin :size="14" /></template>确认绑定</NButton></div>
    </NModal>
  </section>
</template>
