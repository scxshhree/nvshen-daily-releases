<script setup lang="ts">
import { computed, h, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NInput, NSelect, NDataTable, NTag, NModal, NSwitch, NTooltip, NCheckbox, type DataTableColumns } from 'naive-ui'
import { UserPlus, FolderInput, RefreshCw, Pencil, Trash2, LogIn, Save, List, Search, Square, X } from '@lucide/vue'
import LoginPanel from './LoginPanel.vue'
import AccountBatch from './AccountBatch.vue'
import { accountStore, accountStoreError, applyAccountSnapshot, refreshAccountStore, channelChoices, channelLabel, accountLabel } from '../accounts'
import { useForegroundRequest } from '../foreground-request'
import type { AccountBinding, AccountRoleCache, AccountStoreSnapshot, Channel, LoginSnapshot, SavedAccount } from '../types'

type RemovalTarget = Pick<SavedAccount, 'id' | 'account' | 'channel' | 'primaryRole'>
type Removal = { rows: RemovalTarget[]; revision: string | null; batch: boolean }
type CacheTarget = RemovalTarget & { revision: string | null }
type LookupTarget = { rows: RemovalTarget[]; revision: string | null }
type LookupRow = { id: string; count: number | null; error: string | null }
type LookupResult = { snapshot: AccountStoreSnapshot; cancelled: boolean; rows: LookupRow[] }
type ImportReceipt = { kind: 'saved'; snapshot: AccountStoreSnapshot; added: number; restored: number }
type ImportReview = {
  kind: 'review'; token: string; revision: string | null; added: number
  bindings: { id: string; account: string; channel: Channel; legacyRole: AccountBinding; currentRole: AccountBinding | null }[]
}

const props = defineProps<{ selected: string[]; tasks: string[]; enabledTasks: string[]; bulkRemovalBlocked?: boolean; loginBlocked?: boolean; manualDaily?: boolean; dailyRefresh?: boolean; fullApproval?: boolean }>()
const emit = defineEmits<{
  selection: [ids: string[]]
  record: [name: string, state: 'success' | 'warning' | 'error', detail: string]
  dailyRefresh: [enabled: boolean]
  roleConnected: [snapshot: LoginSnapshot]
}>()
const native = isTauri()
const pending = ref(false)
const importReview = shallowRef<ImportReview | null>(null)
const restoreImportIds = ref(new Set<string>())
const accountWritesBlocked = computed(() => !native || pending.value || !!importReview.value || !!props.loginBlocked)
const loginPanel = ref<InstanceType<typeof LoginPanel> | null>(null)
const query = ref('')
const editor = ref(false)
const editing = ref<SavedAccount | null>(null)
const remove = ref<Removal | null>(null)
const account = ref('')
const password = ref('')
const channel = ref<Channel>('gjx')
const importChannel = ref<Channel>('gjx')
const note = ref('')
const enabled = ref(true)
const clearBinding = ref(false)
const error = ref('')
const editRevision = ref<string | null>(null)
const cacheTarget = shallowRef<CacheTarget | null>(null)
const cachedRoles = shallowRef<AccountRoleCache | null>(null)
const cacheError = ref('')
const lookup = shallowRef<LookupTarget | null>(null)
const lookupRows = shallowRef<LookupRow[] | null>(null)
const lookupStatus = ref('')
const lookupError = ref('')
const foreground = useForegroundRequest()
const lookupBusy = foreground.busy
const lookupStopId = foreground.stopId
let alive = true
const rows = computed(() => accountStore.value.accounts.filter(row => `${row.account} ${row.note} ${row.primaryRole?.name || ''} ${row.primaryRole?.serverId || ''}`.toLowerCase().includes(query.value.toLowerCase())))
const selectedRows = computed(() => {
  const ids = new Set(props.selected)
  return accountStore.value.accounts.filter(row => ids.has(row.id))
})
const lookupIssue = computed(() => {
  if (!props.selected.length) return '没有选择账号'
  if (selectedRows.value.length !== props.selected.length) return '所选账号已变化或重复'
  const names = new Set<string>()
  for (const row of selectedRows.value) {
    if (!row.enabled || !row.hasPassword) return `${row.account}：${row.enabled ? '缺少密码' : '已停用'}`
    if (names.has(row.account)) return '所选账号名称重复，请分开查询'
    names.add(row.account)
  }
  return ''
})
function closeLookup() {
  if (pending.value || lookupBusy.value) return
  lookup.value = null
  lookupRows.value = null; lookupStatus.value = ''; lookupError.value = ''
}
async function startLookup() {
  if (accountWritesBlocked.value || props.bulkRemovalBlocked || lookupIssue.value) return
  const target = { revision: accountStore.value.revision, rows: selectedRows.value.map(({ id, account, channel, primaryRole }) => ({ id, account, channel, primaryRole })) }
  pending.value = true
  lookup.value = target
  lookupRows.value = null; lookupError.value = ''; lookupStatus.value = `正在查询 ${target.rows.length} 个账号…`
  try {
    const ids = target.rows.map(row => row.id)
    const result = await foreground.run<LookupResult>('query_saved_account_roles', { revision: target.revision, ids }, () => lookup.value === target)
    lookupError.value = ''
    if (result.cancelled) {
      if (alive) { lookupRows.value = []; lookupStatus.value = '查询已停止，未更新角色缓存' }
      return
    }
    if (result.rows.length !== ids.length || result.rows.some((row, index) => row.id !== ids[index])) throw '返回的查询结果与所选账号不符'
    if (accountStore.value.revision !== target.revision && accountStore.value.revision !== result.snapshot.revision) {
      throw '账号库已更新，已保留当前版本'
    }
    if (alive) saved(result.snapshot)
    else { applyAccountSnapshot(result.snapshot); return }
    lookupRows.value = result.rows
    const succeeded = result.rows.filter(row => row.count !== null).length
    const failed = ids.length - succeeded
    lookupStatus.value = `查询结束：成功 ${succeeded}，失败 ${failed}${failed ? '；失败账号保留原角色缓存' : ''}`
    emit('record', '批量查角色', failed ? 'warning' : 'success', lookupStatus.value)
  } catch (cause) {
    if (alive) {
      lookupRows.value = []; lookupStatus.value = ''
      lookupError.value = typeof cause === 'string' ? cause : '批量角色查询未完成'
    }
  } finally { pending.value = false }
}
async function stopLookup(id: string | null) {
  try {
    if (await foreground.stop(id) && alive && lookupBusy.value) lookupStatus.value = '正在停止查询，等待已发出的请求结束…'
  } catch {
    if (alive && lookupBusy.value) lookupError.value = '停止请求未确认，请等待查询结束'
  }
}
function closeCache() {
  cacheTarget.value = null; cachedRoles.value = null; cacheError.value = ''
}
async function openCache(id: string) {
  if (!native || pending.value) return
  const row = accountStore.value.accounts.find(row => row.id === id)
  if (!row) return
  const target = { id, account: row.account, channel: row.channel, primaryRole: row.primaryRole, revision: accountStore.value.revision }
  cacheTarget.value = target; cachedRoles.value = null; cacheError.value = ''
  try {
    const result = await invoke<AccountRoleCache>('saved_account_role_cache', { id, revision: target.revision })
    if (!alive || cacheTarget.value !== target) return
    if (result.id !== id || result.revision !== target.revision) throw '返回的缓存与所选账号资料不符'
    cachedRoles.value = result
  } catch (cause) {
    if (alive && cacheTarget.value === target) cacheError.value = typeof cause === 'string' ? cause : '角色缓存读取未完成'
  }
}
function isCachedBinding(role: AccountRoleCache['roles'][number]) {
  const bound = cacheTarget.value?.primaryRole
  return !!bound && bound.rid === role.rid && bound.serverId === role.serverId && bound.name === role.name
}
function currentRemoval(target: Removal) {
  return !props.loginBlocked && (!target.batch || (target.revision === accountStore.value.revision && !props.bulkRemovalBlocked && target.rows.length === selectedRows.value.length
    && target.rows.every((row, index) => row.id === selectedRows.value[index]?.id)))
}
watch([() => accountStore.value.revision, selectedRows, () => props.bulkRemovalBlocked, () => props.loginBlocked], () => {
  if (remove.value && !pending.value && !currentRemoval(remove.value)) remove.value = null
}, { flush: 'sync' })
watch(() => accountStore.value.revision, closeCache, { flush: 'sync' })
watch([() => accountStore.value.revision, () => props.loginBlocked], ([revision, blocked]) => {
  if (!importReview.value || pending.value) return
  const stale = revision !== importReview.value.revision
  if (stale || blocked) {
    void cancelImportReview()
    if (stale) accountStoreError.value = '账号库已更新，请重新导入核对'
  }
})
function saved(snapshot: AccountStoreSnapshot) {
  applyAccountSnapshot(snapshot)
  emit('selection', props.selected.filter(id => snapshot.accounts.some(row => row.id === id)))
}
function openEditor(row: SavedAccount | null) {
  if (accountWritesBlocked.value) return
  editing.value = row; account.value = row?.account || ''; channel.value = row?.channel || 'gjx'
  note.value = row?.note || ''; enabled.value = row?.enabled ?? true; password.value = ''; error.value = ''; clearBinding.value = false
  editRevision.value = accountStore.value.revision; editor.value = true
}
function closeEditor() { if (pending.value) return; password.value = ''; editor.value = false; editing.value = null }
async function saveEditor() {
  if (!editor.value || accountWritesBlocked.value) return
  const revision = editRevision.value
  if (accountStore.value.revision !== revision) {
    error.value = '账号库已更新，已保留当前版本，请重新打开编辑'
    return
  }
  const target = editing.value
  pending.value = true; error.value = ''
  const secret = password.value; password.value = ''
  try {
    let snapshot: AccountStoreSnapshot
    if (target) {
      snapshot = await invoke<AccountStoreSnapshot>('edit_saved_account', { revision, id: target.id, edit: { account: account.value.trim(), channel: channel.value, note: note.value, enabled: enabled.value, password: secret || null, clearBinding: clearBinding.value } })
    } else {
      snapshot = await invoke<AccountStoreSnapshot>('add_saved_account', { revision, account: account.value.trim(), password: secret, channel: channel.value, note: note.value })
    }
    if (accountStore.value.revision !== revision && accountStore.value.revision !== snapshot.revision) {
      if (alive) error.value = '账号库已更新，已保留当前版本，请重新打开编辑'
      return
    }
    if (!alive) { applyAccountSnapshot(snapshot); return }
    saved(snapshot); editor.value = false
    emit('record', target ? '编辑账号' : '添加账号', 'success', '已加密保存，未登录')
  } catch (cause) { if (alive) error.value = typeof cause === 'string' ? cause : '账号保存失败' }
  finally { pending.value = false }
}
function applyImportReceipt({ snapshot, added, restored }: ImportReceipt, revision: string | null) {
  if (accountStore.value.revision !== revision && accountStore.value.revision !== snapshot.revision) {
    if (alive) accountStoreError.value = '账号库已更新，已保留当前版本'
    return
  }
  if (!alive) { applyAccountSnapshot(snapshot); return }
  saved(snapshot)
  emit('record', '导入账号', 'success', `新增 ${added} 个账号，补回 ${restored} 条角色绑定，原文件未改动`)
}
function bindingLabel(role: AccountBinding | null) {
  return role ? `${role.name} · ${role.serverId} · RID ${role.rid}` : '未绑定'
}
function toggleImportBinding(id: string, checked: boolean) {
  if (checked) restoreImportIds.value.add(id)
  else restoreImportIds.value.delete(id)
}
function clearImportReview() {
  importReview.value = null
  restoreImportIds.value.clear()
}
async function discardImportReview(review: ImportReview) {
  try { await invoke('discard_saved_account_import', { token: review.token }) }
  catch { /* The native draft is time-limited and does not write account data. */ }
}
async function cancelImportReview() {
  const review = importReview.value
  if (!review || pending.value) return
  clearImportReview()
  pending.value = true
  try { await discardImportReview(review) }
  finally { pending.value = false }
}
async function confirmImportReview() {
  const review = importReview.value
  if (!review || pending.value) return
  const stale = review.revision !== accountStore.value.revision
  if (props.loginBlocked || stale) {
    if (stale) accountStoreError.value = '账号库已更新，请重新导入核对'
    await cancelImportReview()
    return
  }
  const restoreIds = review.bindings.filter(row => !row.currentRole && restoreImportIds.value.has(row.id)).map(row => row.id)
  pending.value = true; accountStoreError.value = ''
  try {
    const receipt = await invoke<ImportReceipt>('confirm_saved_account_import', { token: review.token, restoreIds })
    clearImportReview()
    applyImportReceipt(receipt, review.revision)
  } catch (cause) {
    clearImportReview()
    if (alive) accountStoreError.value = typeof cause === 'string' ? cause : '账号导入未确认，请重新读取账号库'
    await discardImportReview(review)
  } finally { pending.value = false }
}
async function importAccounts() {
  if (accountWritesBlocked.value) return
  const revision = accountStore.value.revision
  pending.value = true; accountStoreError.value = ''
  try {
    const result = await invoke<ImportReceipt | ImportReview | null>('import_saved_accounts', { revision, defaultChannel: importChannel.value })
    if (result === null) return
    if (result.kind === 'saved') { applyImportReceipt(result, revision); return }
    const stale = result.revision !== revision || accountStore.value.revision !== revision
    if (!alive || props.loginBlocked || stale) {
      if (alive && stale) accountStoreError.value = '账号库已更新，请重新导入核对'
      await discardImportReview(result)
    } else {
      importReview.value = result
    }
  } catch (cause) { if (alive) accountStoreError.value = typeof cause === 'string' ? cause : '账号导入失败' }
  finally { pending.value = false }
}
function openRemove(rows: SavedAccount[], batch: boolean) {
  if (accountWritesBlocked.value || !rows.length || (batch && props.bulkRemovalBlocked)) return
  remove.value = { rows: rows.map(({ id, account, channel, primaryRole }) => ({
    id, account, channel, primaryRole: primaryRole ? { ...primaryRole } : null,
  })), revision: accountStore.value.revision, batch }
  error.value = ''
}
async function confirmRemove() {
  if (accountWritesBlocked.value || !remove.value) return
  if (!currentRemoval(remove.value)) { remove.value = null; return }
  const target = remove.value; pending.value = true; error.value = ''
  try {
    const snapshot = target.batch
      ? await invoke<AccountStoreSnapshot>('remove_saved_accounts', { revision: target.revision, ids: target.rows.map(row => row.id) })
      : await invoke<AccountStoreSnapshot>('remove_saved_account', { revision: target.revision, id: target.rows[0]!.id })
    if (accountStore.value.revision !== target.revision && accountStore.value.revision !== snapshot.revision) {
      if (alive) { remove.value = null; accountStoreError.value = '账号库已更新，已保留当前版本' }
      return
    }
    if (!alive) { applyAccountSnapshot(snapshot); return }
    saved(snapshot); remove.value = null
    if (target.batch) emit('record', '移除所选账号', 'success', `已移除 ${target.rows.length} 个账号，旧账号文件未改动`)
    else emit('record', '移除账号', 'success', '已从新版列表移除，旧账号文件未改动')
  } catch (cause) { if (alive) error.value = typeof cause === 'string' ? cause : '账号移除失败' }
  finally { pending.value = false }
}
function iconButton(label: string, icon: typeof Pencil, action: () => void, disabled = false) {
  return h(NTooltip, null, { trigger: () => h(NButton, { quaternary: true, circle: true, size: 'small', disabled: !native || pending.value || disabled, 'aria-label': label, onClick: action }, { icon: () => h(icon, { size: 15 }) }), default: () => label })
}
const columns: DataTableColumns<SavedAccount> = [
  { type: 'selection' },
  { title: '账号 / 角色', key: 'account', minWidth: 170, render: row => h('div', { class: 'account-identity' }, [h('span', accountLabel(row)), h('small', row.account)]) },
  { title: '渠道', key: 'channel', width: 100, render: row => channelLabel(row.channel) },
  { title: '托管角色', key: 'primaryRole', minWidth: 145, render: row => row.primaryRole ? `${row.primaryRole.name} · ${row.primaryRole.serverId}` : '未绑定' },
  { title: '状态', key: 'enabled', width: 95, render: row => h(NTag, { size: 'small', bordered: false, type: !row.hasPassword ? 'warning' : row.enabled ? 'success' : 'default' }, { default: () => !row.hasPassword ? '缺少密码' : row.enabled ? '已启用' : '已停用' }) },
  { title: '', key: 'actions', width: 148, render: row => h('div', { class: 'account-row-actions', onDblclick: (event: MouseEvent) => event.stopPropagation() }, [
    iconButton(`登录${row.account}`, LogIn, () => { if (!props.loginBlocked) void loginPanel.value?.querySaved(row, true) }, props.loginBlocked || !row.enabled || !row.hasPassword),
    iconButton(`查看${row.account}的角色缓存`, List, () => { void openCache(row.id) }),
    iconButton(`编辑${row.account}`, Pencil, () => openEditor(row), props.loginBlocked),
    iconButton(`移除${row.account}`, Trash2, () => openRemove([row], false), props.loginBlocked),
  ]) },
]
onMounted(() => { void refreshAccountStore() })
onBeforeUnmount(() => {
  if (lookupStopId.value) void stopLookup(lookupStopId.value)
  alive = false; password.value = ''
  void cancelImportReview()
})
</script>

<template>
  <LoginPanel ref="loginPanel" :account-revision="accountStore.revision" :login-blocked="loginBlocked" @saved="saved" @role-connected="emit('roleConnected', $event)" @record="(name, state, detail) => emit('record', name, state, detail)" />
  <div class="account-toolbar"><h2>已保存账号 <small>{{ accountStore.accounts.length }}</small></h2><div><NButton :disabled="accountWritesBlocked" @click="openEditor(null)"><template #icon><UserPlus :size="15" /></template>添加账号</NButton><NSelect v-model:value="importChannel" :options="channelChoices" :disabled="accountWritesBlocked" aria-label="导入默认渠道" style="width: 142px" /><NButton :disabled="accountWritesBlocked" @click="importAccounts"><template #icon><FolderInput :size="15" /></template>导入旧账号</NButton><NTooltip><template #trigger><NButton quaternary circle :disabled="!native || pending" aria-label="刷新账号" @click="refreshAccountStore"><template #icon><RefreshCw :size="16" /></template></NButton></template>刷新账号</NTooltip></div></div>
  <div class="account-filter">
    <NInput v-model:value="query" clearable placeholder="搜索账号、角色或区服" />
    <span>{{ selectedRows.length }} 个已选中</span>
    <NButton size="small" :disabled="accountWritesBlocked || bulkRemovalBlocked || !!lookupIssue" @click="startLookup"><template #icon><Search :size="15" /></template>批量查角色</NButton>
    <NButton size="small" :disabled="accountWritesBlocked || bulkRemovalBlocked || !selectedRows.length" @click="openRemove(selectedRows, true)"><template #icon><Trash2 :size="15" /></template>移除所选</NButton>
  </div>
  <p v-if="selectedRows.length && lookupIssue" class="batch-hint">{{ lookupIssue }}</p>
  <p v-if="accountStoreError" class="login-error" role="alert">{{ accountStoreError }}</p>
  <AccountBatch :selected="selected" :tasks="tasks" :enabled-tasks="enabledTasks" :manual-daily="manualDaily" :start-blocked="accountWritesBlocked || bulkRemovalBlocked || lookupBusy" :daily-refresh="dailyRefresh" :full-approval="fullApproval" @daily-refresh="emit('dailyRefresh', $event)" @selection="emit('selection', $event)">
    <NDataTable :columns="columns" :data="rows" :row-key="row => row.id" :checked-row-keys="selected" allow-checking-not-loaded :bordered="false" size="small" :scroll-x="784" :max-height="420" :row-props="row => ({ onDblclick: () => loginPanel?.prepareSaved(row) })" @update:checked-row-keys="keys => emit('selection', keys as string[])"><template #empty><div class="empty-block"><strong>暂无已保存账号</strong></div></template></NDataTable>
  </AccountBatch>
  <NModal :show="!!importReview" preset="card" title="核对旧账号绑定" class="account-editor" :closable="!pending"
    :mask-closable="false" :close-on-esc="!pending" @update:show="value => { if (!value) void cancelImportReview() }">
    <p>将新增 {{ importReview?.added ?? 0 }} 个账号。</p>
    <ul class="account-remove-list">
      <li v-for="row in importReview?.bindings" :key="row.id" class="account-remove-label account-import-row">
        <strong>{{ row.account }} · {{ channelLabel(row.channel) }}</strong>
        <div>旧版角色：{{ bindingLabel(row.legacyRole) }}</div>
        <div>新版角色：{{ bindingLabel(row.currentRole) }}</div>
        <NCheckbox v-if="!row.currentRole" :checked="restoreImportIds.has(row.id)" :disabled="pending"
          :aria-label="`补回${row.account}的旧版绑定`" @update:checked="checked => toggleImportBinding(row.id, checked)">补回旧版绑定</NCheckbox>
        <div v-else>保留新版绑定</div>
      </li>
    </ul>
    <div class="account-editor-footer">
      <NButton :disabled="pending" @click="cancelImportReview">取消</NButton>
      <NButton type="primary" :loading="pending" :disabled="pending || loginBlocked" @click="confirmImportReview">确认导入</NButton>
    </div>
  </NModal>
  <NModal :show="!!lookup" preset="card" :title="`批量查角色 · ${lookup?.rows.length ?? 0} 个账号`" class="account-editor" :closable="!lookupBusy" :mask-closable="!lookupBusy" :close-on-esc="!lookupBusy" @update:show="value => { if (!value) closeLookup() }">
    <p v-if="lookupStatus" role="status">{{ lookupStatus }}</p>
    <p v-if="lookupError" class="login-error" role="alert">{{ lookupError }}</p>
    <ul v-if="lookupRows === null || lookupRows.length" class="account-remove-list">
      <li v-for="(row, index) in lookup?.rows" :key="row.id" class="account-remove-label">
        {{ row.account }} · {{ channelLabel(row.channel) }}<template v-if="row.primaryRole"> · {{ row.primaryRole.name }}（{{ row.primaryRole.serverId }}）</template>
        <template v-if="lookupRows?.[index]">：{{ lookupRows[index]?.count === null ? lookupRows[index]?.error || '查询失败' : `${lookupRows[index]?.count} 个角色` }}</template>
      </li>
    </ul>
    <div class="account-editor-footer">
      <NButton v-if="lookupBusy" :disabled="!lookupStopId" :data-request-id="lookupStopId" @click="event => stopLookup((event.currentTarget as HTMLElement).dataset.requestId ?? null)"><template #icon><Square :size="15" /></template>停止查询</NButton>
      <NButton v-else @click="closeLookup">关闭</NButton>
    </div>
  </NModal>
  <NModal :show="!!cacheTarget" preset="card" title="角色缓存" class="account-editor" @update:show="value => { if (!value) closeCache() }">
    <p v-if="cacheTarget" class="account-remove-label">{{ cacheTarget.account }} · {{ channelLabel(cacheTarget.channel) }}</p>
    <p v-if="cacheError" class="login-error" role="alert">{{ cacheError }}</p>
    <p v-else-if="!cachedRoles" role="status">正在读取角色缓存…</p>
    <p v-else-if="cachedRoles.state === 'missing'" role="status">没有角色缓存</p>
    <p v-else-if="cachedRoles.state === 'invalid'" role="status">角色缓存无效或与当前账号不匹配</p>
    <p v-else-if="!cachedRoles.roles.length" role="status">缓存中没有角色</p>
    <template v-else>
      <p role="status">{{ cachedRoles.roles.length }} 个缓存角色</p>
      <ul class="account-remove-list">
        <li v-for="role in cachedRoles.roles" :key="`${role.serverId}:${role.rid}`" class="account-remove-label">
          {{ role.name }} · {{ role.serverId }} · RID {{ role.rid }} · {{ role.level === null ? '等级未记录' : `${role.level} 级` }}
          <NTag v-if="isCachedBinding(role)" size="small" :bordered="false">已保存绑定</NTag>
        </li>
      </ul>
    </template>
    <div class="account-editor-footer"><NButton @click="closeCache">关闭</NButton></div>
  </NModal>
  <NModal :show="editor" preset="card" :title="editing ? '编辑账号' : '添加账号'" class="account-editor" :mask-closable="!pending" :close-on-esc="!pending" @update:show="value => { if (!value) closeEditor() }">
    <form class="account-editor-form" @submit.prevent="saveEditor">
      <label>账号<NInput v-model:value="account" placeholder="账号" :disabled="pending" autocomplete="off" /></label>
      <label>渠道<NSelect v-model:value="channel" :options="channelChoices" :disabled="pending" /></label>
      <label>密码<NInput v-model:value="password" type="password" show-password-on="click" :placeholder="editing && editing.account === account.trim() && editing.channel === channel ? '留空保留原密码' : '密码'" :disabled="pending" autocomplete="new-password" /></label>
      <label>备注<NInput v-model:value="note" placeholder="备注" :disabled="pending" /></label>
      <template v-if="editing"><div class="account-enabled"><span>启用</span><NSwitch v-model:value="enabled" :disabled="pending" aria-label="启用账号" /></div><NCheckbox v-if="editing.primaryRole" v-model:checked="clearBinding" :disabled="pending">解除托管角色绑定</NCheckbox></template>
      <p v-if="error" class="login-error" role="alert">{{ error }}</p><div class="account-editor-footer"><NButton :disabled="pending" @click="closeEditor"><template #icon><X :size="15" /></template>取消</NButton><NButton type="primary" attr-type="submit" :loading="pending" :disabled="accountWritesBlocked || !account || (!editing && !password)"><template #icon><Save :size="15" /></template>保存</NButton></div>
    </form>
  </NModal>
  <NModal :show="!!remove" preset="card" :title="remove?.batch ? `移除 ${remove.rows.length} 个账号` : '移除账号'" class="account-editor" :mask-closable="!pending" :close-on-esc="!pending" @update:show="value => { if (!value && !pending) remove = null }">
    <ul class="account-remove-list">
      <li v-for="row in remove?.rows" :key="row.id" class="account-remove-label">
        {{ row.account }} · {{ channelLabel(row.channel) }}<template v-if="row.primaryRole"> · {{ row.primaryRole.name }}（{{ row.primaryRole.serverId }}）</template>
      </li>
    </ul>
    <p v-if="error" class="login-error" role="alert">{{ error }}</p>
    <div class="account-editor-footer"><NButton :disabled="pending" @click="remove = null">取消</NButton><NButton type="error" :loading="pending" :disabled="accountWritesBlocked" @click="confirmRemove"><template #icon><Trash2 :size="15" /></template>移除</NButton></div>
  </NModal>
</template>

<style scoped>
.account-remove-list { max-height: 45dvh; overflow: auto; padding-inline-start: 20px; }
.account-remove-label { overflow-wrap: anywhere; }
.account-import-row + .account-import-row { margin-block-start: 8px; }
</style>
