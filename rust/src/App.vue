<script setup lang="ts">
import { computed, defineAsyncComponent, h, nextTick, onMounted, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import {
  NConfigProvider, NMessageProvider, NDialogProvider, NButton, NInput, NInputNumber, NCheckbox,
  NDataTable, NTag, NDrawer, NDrawerContent, NEmpty, NModal, NSelect, NTooltip, darkTheme,
  type DataTableColumns,
} from 'naive-ui'
import {
  Star, Users, ListChecks, CalendarDays, Clock3, History, Settings2, Search,
  ArrowUpRight, Play, RefreshCw, ChevronRight, PanelLeftClose,
  PanelLeftOpen, ShieldCheck, Cpu, CheckCheck, Save, Square, Trash2,
} from '@lucide/vue'
import catalog from '../data/tasks.json'
import contract from '../data/contract.json'
import { bulkTaskKeys, canonicalTaskSelection, changeTaskSelection, dailyDungeonTasks, filterTasks, invertTaskSelection, isRetiredTask, restoreSelection, selectableTasks, toggleTaskSelection, weeklyActivityKeys, weeklyActivityTasks, withoutRetiredTasks } from './workspace'
import type { AccountSummary, CoreStatus, LoginSnapshot, ManualDailyStep, MigrationStatus, Page, RunRecord, TaskSpec, ResourceSnapshot, ActivitySnapshot, ActivityDetailSnapshot, TaskBatch } from './types'
import AccountsManager from './components/AccountsManager.vue'
import { accountStore, refreshAccountStore, channelLabel } from './accounts'
import { settingsState, settingsLoaded, settingsBusy, loadSettings, applySavedSettings, saveActivityDiscovery, saveWorkspace, setFullApproval, type SettingsSnapshot } from './settings'
import WorkspaceSettings from './components/WorkspaceSettings.vue'
import LicenseStatus from './components/LicenseStatus.vue'
import DataTransfer from './components/DataTransfer.vue'
import SchedulePanel from './components/SchedulePanel.vue'
import { createDesktopUpdater } from './update-runtime'
import TaskParameters from './components/TaskParameters.vue'
import TaskBulkParameterPresets from './components/TaskBulkParameterPresets.vue'
import GiftCodePreview from './components/GiftCodePreview.vue'
import StarGodEquipment from './components/StarGodEquipment.vue'
import CareSettings from './components/CareSettings.vue'
import GemOccupation from './components/GemOccupation.vue'
import TaskResources from './components/TaskResources.vue'
import ActivityOverview from './components/ActivityOverview.vue'
import OverviewDashboard from './components/OverviewDashboard.vue'
import TaskOutcome from './components/TaskOutcome.vue'
import TaskInventory from './components/TaskInventory.vue'
import ManualSpendingConfirm from './components/ManualSpendingConfirm.vue'
import { hasManualSpendCandidate, previewManualSpending, type ManualForegroundSpendInput, type ManualTaskSpendPreview } from './manual-task-spending'
import { runnableKeys, sameInventorySession, sameResourceSession, sameTaskSession } from './task-runtime'
import { batchBusy, batchState, refreshBatch } from './batch'
import { readCare } from './care-fields'
import { activityClaimScope, activityLane, activityScope, activityTierClaimAims, hasActivityClaim, sameActivityDetail, type ActivityClaimTarget } from './activity-details'
import { activityDiscoveryDelay, activityDiscoveryRetry } from './activity-discovery'
import { newForegroundRequestId, useForegroundRequest } from './foreground-request'
import { careRuntime } from './care-runtime'
import { workspaceTheme as theme } from './ui-theme'
import { dailyStepLabels } from './daily-progress'
import { guildsecretBoss } from './guildsecret-bosses'

const tasks: TaskSpec[] = catalog.map(task => isRetiredTask(task.key)
  ? { ...task, name: '旧公会副本（已停用）', description: '普通挑战和扫荡请使用公会 Boss。', selectedByDefault: false }
  : task)
const taskChoices = selectableTasks(tasks)
const dungeonGroups = dailyDungeonTasks(tasks)
const dungeonKeys = dungeonGroups.flatMap(group => group.tasks.map(task => task.key))
const dungeonPlusKeys = ['reset_2day']
const gemHuntKeys = ['gemrealm']
const guildsecretKeys = ['guildsecret']
const dungeonLadderKeys = ['crossladder']
const activityClaimKeys = ['actclaim']
const gapscanTask = tasks.find(task => task.key === 'gapscan')
const overviewRefreshKeys = ['resources', 'bag']
const ExecutionHistory = defineAsyncComponent(()=>import('./components/ExecutionHistory.vue'))
const LegacyExecutionHistory = defineAsyncComponent(()=>import('./components/LegacyExecutionHistory.vue'))
const DiamondLedger = defineAsyncComponent(()=>import('./components/DiamondLedger.vue'))
const DesktopUpdates = defineAsyncComponent(()=>import('./components/DesktopUpdates.vue'))
const DesktopSettings = defineAsyncComponent(()=>import('./components/DesktopSettings.vue'))
const ApplicationTools = defineAsyncComponent(()=>import('./components/ApplicationTools.vue'))
const EnvironmentSelfcheck = defineAsyncComponent(()=>import('./components/EnvironmentSelfcheck.vue'))
const FormationEditor = defineAsyncComponent(()=>import('./components/FormationEditor.vue'))
const HolyRefine = defineAsyncComponent(()=>import('./components/HolyRefine.vue'))
const PublicProfile = defineAsyncComponent(()=>import('./components/PublicProfile.vue'))
const native = isTauri()
const updater = createDesktopUpdater({ native, preferenceSaved: loadSettings })
const updateState = updater.state
const buildLabel = import.meta.env.DEV ? '开发预览' : '正式版'
const buildVersion = computed(() => updateState.value.android?.installed?.versionCode
  ?? updateState.value.snapshot?.installedSequence ?? core.value?.version ?? '')
const isAndroid = computed(() => native && (updateState.value.android !== null || /\bAndroid\b/i.test(navigator.userAgent)))
const dataTransfer = ref<InstanceType<typeof DataTransfer> | null>(null)
const page = ref<Page>('overview')
const advancedMode = ref(false)
const advancedNotice = ref(false)
let overviewClicks = 0
let lastOverviewClick = 0
let advancedNoticeTimer: ReturnType<typeof setTimeout> | undefined
watch(page, value => {
  if (value !== 'overview') overviewClicks = 0
}, { flush: 'sync' })
function onNavClick(target: Page) {
  page.value = target
  if (target !== 'overview' || advancedMode.value || !native) return
  const now = performance.now()
  overviewClicks = now - lastOverviewClick < 2000 ? overviewClicks + 1 : 1
  lastOverviewClick = now
  if (overviewClicks !== 10) return
  advancedMode.value = true
  advancedNotice.value = true
  advancedNoticeTimer = setTimeout(() => { advancedNotice.value = false }, 5000)
}
const compactSidebar = ref(false)
const query = ref('')
const category = ref('全部')
const onlyDefault = ref(false)
const selected = ref(restoreSelection(tasks, localStorage.getItem('nvshen.preview.tasks.v1')))
const selectedRunKeys = computed(() => withoutRetiredTasks(selected.value))
const accounts = computed<AccountSummary[]>(() => accountStore.value.accounts.map(row => ({id:row.id,account:row.account,channel:row.channel,note:row.note,role:row.primaryRole?.name || null,server:row.primaryRole?.serverId || null})))
const accountKeys = ref<string[]>([])
watch(() => accountStore.value.accounts, rows => {
  const ids = new Set(rows.map(row => row.id))
  accountKeys.value = accountKeys.value.filter(id => ids.has(id))
})
const core = ref<CoreStatus | null>(null)
const loginState = ref<LoginSnapshot | null>(null)
const desktopUnlisten: UnlistenFn[]=[]
let desktopDisposed=false
let loginRead = 0
let appliedLoginRead = 0
function applyConnectedRole(state: LoginSnapshot) {
  appliedLoginRead = ++loginRead
  loginState.value = state
}
async function readLoginState() {
  const request = ++loginRead
  const state = await invoke<LoginSnapshot>('login_snapshot').catch(() => null)
  if (!state || desktopDisposed || request < appliedLoginRead) return false
  appliedLoginRead = request
  loginState.value = state
  return true
}
const desktopListenerError=ref('')
const migrationStatus = ref<MigrationStatus | null>(null)
const migrationStatusReady = ref(false)
const migrationStatusError = ref('')
let migrationRead = 0
const migrationBlocksChanges = computed(() => {
  const status = migrationStatus.value
  return !!(status && (status.busy || status.paused || status.restartRequired))
})
const updateSection = ref<HTMLElement | null>(null)
async function openUpdates() {
  page.value = 'settings'
  await nextTick()
  if (page.value !== 'settings') return
  updateSection.value?.focus({ preventScroll: true })
  updateSection.value?.scrollIntoView?.({ block: 'start' })
}
const legacyArchiveBlockedReason = computed(() => {
  const status = migrationStatus.value
  if (!migrationStatusReady.value || !status) return '迁移状态未读到，暂不能归档。'
  if (status.restartRequired) return '跨设备迁移后需重启应用，暂不能归档。'
  if (status.busy) return '正在处理跨设备迁移，暂不能归档。'
  return status.paused ? '本机处于迁移暂停，暂不能归档。' : ''
})
function invalidateMigration() {
  migrationStatusReady.value = false
  migrationStatusError.value = ''
  return ++migrationRead
}
function readMigrationView(view: MigrationStatus | null): MigrationStatus {
  if (typeof view?.busy !== 'boolean' || typeof view.paused !== 'boolean'
    || typeof view.restartRequired !== 'boolean'
    || (view.error != null && typeof view.error !== 'string')) throw new Error('invalid migration status')
  return { ...view, error: view.error ?? null }
}
function applyMigrationView(view: MigrationStatus) {
  migrationStatus.value = view
  migrationStatusError.value = ''
  migrationStatusReady.value = true
}
async function refreshMigration() {
  if (!native || desktopDisposed) return
  const request = invalidateMigration()
  try {
    const view = await invoke<MigrationStatus>('migration_snapshot')
    if (!desktopDisposed && request === migrationRead) {
      applyMigrationView(readMigrationView(view))
    }
  } catch (cause) {
    if (!desktopDisposed && request === migrationRead) {
      migrationStatusError.value = typeof cause === 'string' ? cause : '迁移状态读取未完成，请重新读取。'
    }
  }
}
function migrationChanged(payload: MigrationStatus | null) {
  try {
    const view = readMigrationView(payload)
    ++migrationRead
    applyMigrationView(view)
  } catch { void refreshMigration() }
}
let loginTimer: ReturnType<typeof setInterval> | undefined
const records = ref<RunRecord[]>([])
let recordSerial = 0
const exportingLog = ref(false), exportMessage = ref(''), exportError = ref('')
const autoLogFailed = ref(false)
const autoLogRows: Omit<RunRecord, 'id'>[] = []
let autoLogging = false
const historyView = ref<'saved'|'legacy'|'ledger'|'session'>('saved')
const detail = ref<TaskSpec | null>(null)
const shopEditorPending = ref(false)
const pending = ref(false)
const taskBusy = ref(false)
const taskError = ref('')
const dailyRunStage = ref<'queued' | 'running' | 'finishing' | null>(null)
const dailyRunBusy = computed(() => dailyRunStage.value !== null)
const dailyStopRequested = ref(false)
const dailyError = ref<Pick<TaskBatch, 'role' | 'generation'> & { text: string } | null>(null)
const dailyResult = ref<TaskBatch | null>(null)
const dailyResultsOpen = ref(false)
const dailyRefreshOverride = ref<boolean>()
const dailyRefresh = computed(() => dailyRefreshOverride.value ?? (readCare(settingsState.value.care, 'dispatch.diamond_refresh') === true))
const resources = ref<ResourceSnapshot | null>(null)
const lastBatch = ref<TaskBatch | null>(null)
const dungeonSelection = ref(new Set<string>())
const dungeonGroup = ref('')
const dungeonSearch = ref('')
const dungeonGroupOptions = [{ label: '全部分组', value: '' }, ...dungeonGroups.map(({ name }) => ({ label: name, value: name }))]
const dungeonSearchText = computed(() => (dungeonSearch.value || '').trim().toLocaleLowerCase())
const dungeonFiltered = computed(() => !!dungeonGroup.value || !!dungeonSearchText.value)
const visibleDungeonGroups = computed(() => dungeonGroups
  .filter(group => !dungeonGroup.value || group.name === dungeonGroup.value)
  .map(group => ({ ...group, tasks: group.tasks.filter(task => {
    const name = task.key === 'guildboss' ? `${task.name} 公会副本 公會副本 公会 Boss` : task.name
    return name.toLocaleLowerCase().includes(dungeonSearchText.value)
  }) }))
  .filter(group => group.tasks.length))
const visibleDungeonKeys = computed(() => visibleDungeonGroups.value.flatMap(group => group.tasks.map(task => task.key)))
const dungeonSelectedKeys = computed(() => visibleDungeonKeys.value.filter(key => dungeonSelection.value.has(key)))
const weeklySelection = ref(new Set<string>())
const weeklyPeriod = ref('')
const weeklyQuery = ref('')
const weeklyGroups = weeklyActivityTasks(tasks)
const weeklyKeys = weeklyActivityKeys(weeklyGroups)
const weeklyPeriodOptions = [{ label: '全部周期', value: '' }, ...weeklyGroups.map(({ name, period }) => ({ label: name, value: period }))]
const visibleWeeklyGroups = computed(() => weeklyActivityTasks(tasks, weeklyPeriod.value, weeklyQuery.value || ''))
const visibleWeeklyKeys = computed(() => weeklyActivityKeys(visibleWeeklyGroups.value))
const visibleWeeklyCount = computed(() => visibleWeeklyGroups.value.reduce((count, group) => count + group.tasks.length, 0))
const weeklySelectedKeys = computed(() => visibleWeeklyKeys.value.filter(key => weeklySelection.value.has(key)))
const weeklyFiltered = computed(() => !!weeklyPeriod.value || !!weeklyQuery.value?.trim())
type LobbySurface = 'dungeon' | 'weekly' | 'activity'
type LobbyReport = { scope: RefreshScope; batch: TaskBatch | null; error: string; plus: boolean }
const lobbyReports = ref<Record<LobbySurface, LobbyReport | null>>({ dungeon: null, weekly: null, activity: null })
function currentLobbyReport(surface: LobbySurface) {
  const report = lobbyReports.value[surface]
  return report && sameExecutionSession(report.scope) ? report : null
}
const currentDungeonReport = computed(() => currentLobbyReport('dungeon'))
const dungeonResult = computed(() => currentDungeonReport.value?.batch ?? null)
const dungeonOutcomes = computed(() => new Map((dungeonResult.value?.results ?? []).map(row => [row.task, row])))
const currentWeeklyReport = computed(() => currentLobbyReport('weekly'))
const currentActivityClaimReport = computed(() => currentLobbyReport('activity'))
const weeklyResult = computed(() => currentWeeklyReport.value?.batch ?? null)
const weeklyOutcomes = computed(() => new Map((weeklyResult.value?.results ?? []).map(row => [row.task, row])))
const activeLobby = ref<LobbySurface | null>(null)
const lobbyStopping = ref(false)
const gemHuntDraft = ref<(RefreshScope & { revision: string | null; target: string; hours: number | null }) | null>(null)
type ActivityClaimPreview = { token: string | null; previewOnly: boolean; rows: {
  bid: number; title: string; available: number; aim?: number; condition?: string; rewards?: ActivityDetailSnapshot['rows'][number]['rewards']
}[] }
type ActivityClaimDraft = RefreshScope & {
  id: number; revision: string | null; epoch: number | undefined; preview: ActivityClaimPreview | null; error: string
  scope: (NonNullable<ReturnType<typeof activityClaimScope>> & { target: ActivityClaimTarget }) | null
}
const activityClaimDraft = shallowRef<ActivityClaimDraft | null>(null)
let activityClaimSerial = 0
const activityClaimRead = useForegroundRequest()
const {busy:activityClaimReading,stopId:activityClaimStopId} = activityClaimRead
const detailOutcome = computed(() => sameTaskSession(lastBatch.value, loginState.value) ? lastBatch.value?.results.find(row=>row.task===detail.value?.key) : null)
const activities = ref<ActivitySnapshot | null>(null)
const activitiesBusy = ref(false)
const activitiesError = ref('')
const activityDetails = ref<Record<number,{snapshot:ActivityDetailSnapshot;received:number}>>({})
const activityDetailBusyBid = ref<number|null>(null)
const activityDetailErrors = ref<Record<string,{error:string;until:number}>>({})
const warmingPaused = ref(false)
const activityRead=useForegroundRequest()
const countJob=ref<number|null>(null)
let activitySerial=0
let activityPageEpoch=0
let readingForCount:number|null=null
const queuedActivity=ref<string|null>(null)
const activityStopId=computed(()=>countJob.value!==null?`count:${countJob.value}`:queuedActivity.value??activityRead.stopId.value)
function activityIdentity(s:LoginSnapshot|null){
  return s?.connected&&s.selected?JSON.stringify([s.generation,s.account,s.channel,s.selected.rid,s.selected.serverId,s.selected.name,s.activityEpoch]):''
}
let manualDetailRequest = 0
let taskCancelRequested = false
let activityDue = 0
let activityFailures = 0
let automaticActivityRead: string | null = null
const activityDiscoveryEnabled = computed(() => settingsLoaded.value && settingsState.value.activityDiscoveryEnabled !== false)
const activityDiscoveryError = ref('')
const currentActivities = computed(() => sameResourceSession(activities.value, loginState.value)
  && activities.value?.epoch === loginState.value?.activityEpoch ? activities.value : null)
const currentActivityDetails = computed(()=>Object.fromEntries(Object.entries(activityDetails.value)
  .filter(([,entry])=>sameActivityDetail(entry.snapshot,loginState.value,currentActivities.value,(performance.now()-entry.received)/1000))
  .map(([key,entry])=>[key,entry.snapshot])))
const currentActivityDetailErrors = computed(()=>Object.fromEntries((currentActivities.value?.activities || []).map(event=>{
  const failure=activityDetailErrors.value[activityScope(event,currentActivities.value!)]
  return [event.bid,failure && failure.until>performance.now()?failure.error:'']
})))
const currentResources = computed(() => sameResourceSession(resources.value, loginState.value) ? resources.value : null)
const currentInventory = computed(()=>sameInventorySession(lastBatch.value?.inventory || null,loginState.value) ? lastBatch.value?.inventory : null)
const overviewRefreshBusy = ref(false)
const overviewRefreshStopping = ref(false)
const overviewRefreshOpen = ref(false)
const overviewRefreshTab = ref<'resources' | 'bag'>('resources')
type RefreshScope = Pick<TaskBatch, 'generation' | 'role'> & Pick<LoginSnapshot, 'account' | 'channel'>
type ForegroundTaskStep = ManualDailyStep & { progressId?: string; taskIndex?: number }
const foregroundTaskProgress = ref<{
  id: string; keys: string[]; scope: RefreshScope; page: Page
  step: { index: number; phase: ManualDailyStep['phase'] } | null
} | null>(null)
const overviewRefreshReport = ref<{ scope: RefreshScope; batch: TaskBatch | null; error: string } | null>(null)
function sameExecutionSession(scope: RefreshScope) {
  return sameTaskSession(scope, loginState.value)
    && scope.account === loginState.value?.account && scope.channel === loginState.value?.channel
}
function sameRefreshSession(scope: RefreshScope) {
  return !!loginState.value?.connected && sameExecutionSession(scope)
}
const currentTaskProgress = computed(() => {
  const progress = foregroundTaskProgress.value
  return progress && page.value === progress.page && sameRefreshSession(progress.scope) ? progress : null
})
const currentTaskProgressText = computed(() => {
  const progress = currentTaskProgress.value
  if (!progress) return ''
  const { step, keys } = progress
  if (!step) return `正在准备 ${keys.length} 项任务`
  const key = keys[step.index]
  const name = tasks.find(task => task.key === key)?.name ?? key
  const state = step.phase === 'started' ? '正在执行' : dailyStepLabels[step.phase]
  return `${step.index + 1} / ${keys.length} · ${name} · ${state}`
})
function startTaskProgress(keys: string[], scope: RefreshScope, surface: Page) {
  const id = newForegroundRequestId()
  foregroundTaskProgress.value = { id, keys: [...keys], scope, page: surface, step: null }
  return { progressId: id }
}
const currentRefreshReport = computed(() => {
  const report = overviewRefreshReport.value
  return report && sameRefreshSession(report.scope) ? report : null
})
const refreshedResources = computed(() => {
  const snapshot = currentRefreshReport.value?.batch?.resources ?? null
  return sameResourceSession(snapshot, loginState.value) ? snapshot : null
})
const refreshedInventory = computed(() => {
  const snapshot = currentRefreshReport.value?.batch?.inventory ?? null
  return sameInventorySession(snapshot, loginState.value) ? snapshot : null
})
watch(currentRefreshReport, report => {
  if (!report) { overviewRefreshReport.value = null; overviewRefreshOpen.value = false }
})
const canExecute = (keys: string[], orderedPreset = false) => native && !migrationBlocksChanges.value
  && (migrationStatusReady.value || (!hasManualSpendCandidate(keys) && !keys.includes('guildsecret')))
  && settingsLoaded.value && !settingsBusy.value && !taskBusy.value && !activitiesBusy.value && loginState.value?.connected && (loginState.value.phase === 'idle' || activityDetailBusyBid.value!==null) && !keys.some(isRetiredTask) && runnableKeys(keys, core.value, orderedPreset)
const exclusiveChangeBlocked = computed(() => taskBusy.value || batchState.value.active || batchState.value.stopping
  || batchState.value.holdsSessions || !!careRuntime.view.value?.owner || careRuntime.busy.value || migrationBlocksChanges.value)
const foregroundChangeBlocked = computed(() => exclusiveChangeBlocked.value || activitiesBusy.value
  || activityDetailBusyBid.value !== null || countJob.value !== null || loginState.value?.phase !== 'idle')
const presetChangeBlocked = computed(() => foregroundChangeBlocked.value || shopEditorPending.value)
const canGapscan = computed(() => !!gapscanTask && !!loginState.value?.selected
  && !presetChangeBlocked.value && canExecute(['gapscan']))
const canRunDungeon = (keys: string[]) => !!loginState.value?.selected && !presetChangeBlocked.value
  && !batchBusy.value && canExecute(keys)
const guildsecretOpenRequested = computed(() => {
  const params = settingsState.value.params.guildsecret
  return settingsState.value.taskSource === 'local' && params?.start === true && params.dry_run !== true
})
const configuredGuildsecretBoss = computed(() => {
  const params = settingsState.value.params.guildsecret
  return guildsecretOpenRequested.value && params?.allow_guild_spend === true
    ? guildsecretBoss(params.boss_id) : undefined
})
const canOpenGuildsecret = computed(() => detail.value?.key === 'guildsecret' && !!configuredGuildsecretBoss.value
  && !activeLobby.value && canRunDungeon(guildsecretKeys))
const activityClaimSupported = computed(() => core.value?.executableTaskKeys.includes('actclaim') ?? false)
const canActivityClaim = computed(() => page.value === 'activities' && activityClaimSupported.value
  && !activeLobby.value && !activityClaimReading.value && !activitiesBusy.value && activityDetailBusyBid.value===null
  && countJob.value===null && !queuedActivity.value && canRunDungeon(activityClaimKeys))
function isActivityTargetClaimable(target: ActivityClaimTarget) {
  if (target.kind === 'cadence') return true
  const detail = currentActivityDetails.value[target.bid]
  return !currentActivityDetailErrors.value[target.bid] && (target.kind === 'single'
    ? hasActivityClaim(detail) : activityTierClaimAims(detail).includes(target.aim))
}
const isActivityClaimScopeCurrent = (draft: ActivityClaimDraft) => !desktopDisposed && page.value === 'activities'
  && sameRefreshSession(draft) && draft.epoch === loginState.value?.activityEpoch && draft.revision === settingsState.value.revision
  && !migrationBlocksChanges.value
  && (!draft.scope || activityClaimScope(draft.scope.target,currentActivities.value)?.identity === draft.scope.identity
    && (draft.scope.target.kind !== 'tier' || isActivityTargetClaimable(draft.scope.target)))
const currentActivityClaim = computed(() => {
  const draft = activityClaimDraft.value
  return draft && isActivityClaimScopeCurrent(draft) ? draft : null
})
const canConfirmActivityClaim = computed(() => !!currentActivityClaim.value?.preview?.token && !currentActivityClaim.value.preview.previewOnly && canActivityClaim.value)
watch(currentActivityClaim, current => { if (!current) activityClaimDraft.value = null })
const canGemHunt = computed(() => core.value?.gemShortcut === true && page.value === 'dailyDungeon'
  && !activeLobby.value && canRunDungeon(gemHuntKeys))
const currentGemHunt = computed(() => {
  const draft = gemHuntDraft.value
  return draft && canGemHunt.value && sameRefreshSession(draft) && draft.revision === settingsState.value.revision ? draft : null
})
const gemHuntTarget = computed(() => currentGemHunt.value?.target.trim() ?? '')
const gemHuntTargetValid = computed(() => [...gemHuntTarget.value].length <= 128 && !/\p{Cc}/u.test(gemHuntTarget.value))
const gemHuntCutoff = computed(() => {
  if (!gemHuntTarget.value) return 7
  const hours = currentGemHunt.value?.hours
  return typeof hours === 'number' && Number.isFinite(hours) && hours > 0 && hours <= 24 ? hours : null
})
watch(currentGemHunt, current => { if (!current) gemHuntDraft.value = null })
const canOverviewRefresh = computed(() => !!loginState.value?.selected
  && !overviewRefreshBusy.value && !presetChangeBlocked.value && !batchBusy.value && canExecute(overviewRefreshKeys))
const dailyActivityRead = computed(() => activityRead.busy.value &&
  ['checkingPolicy', 'loadingActivities', 'loadingActivityDetail'].includes(loginState.value?.phase ?? ''))
const canManualDaily = computed(() => native && core.value?.manualDaily === true && !!loginState.value?.connected
  && !!loginState.value.selected && (loginState.value.phase === 'idle' || dailyActivityRead.value)
  && settingsLoaded.value && !settingsBusy.value && !batchBusy.value && !exclusiveChangeBlocked.value && !shopEditorPending.value
  && !dailyRunBusy.value && !manualSpendDraft.value && (page.value === 'overview' || page.value === 'dailyDungeon'))
const currentDailyResult = computed(() => sameResourceSession(dailyResult.value, loginState.value) ? dailyResult.value : null)
const currentDailyError = computed(() => sameResourceSession(dailyError.value, loginState.value) ? dailyError.value?.text : '')
const foregroundRoleLabel = computed(() => {
  const role = loginState.value?.selected
  return loginState.value?.connected && role ? `${role.name} · ${role.serverId}` : undefined
})
const dense = computed(() => settingsState.value.workspace.dense)
const fullApprovalEnabled = computed(() => settingsState.value.workspace.fullApproval === true)
const fullApprovalBusy = ref(false)
const fullApprovalNotice = ref('')
let fullApprovalNoticeTimer: ReturnType<typeof setTimeout> | undefined
async function toggleFullApproval(next?: boolean) {
  if (!native || fullApprovalBusy.value || settingsBusy.value) return
  const target = typeof next === 'boolean' ? next : !fullApprovalEnabled.value
  const revision = settingsState.value.revision
  fullApprovalBusy.value = true
  try {
    await setFullApproval(target, revision)
    if (desktopDisposed) return
    const text = target
      ? '已开启完全审批模式：默认放行拦截，仍保留流水记账'
      : '已切回严格审批模式'
    fullApprovalNotice.value = text
    appendRecord('完全审批模式', target ? 'warning' : 'info', text)
    if (fullApprovalNoticeTimer) clearTimeout(fullApprovalNoticeTimer)
    fullApprovalNoticeTimer = setTimeout(() => { fullApprovalNotice.value = '' }, 5000)
  } catch (cause) {
    if (!desktopDisposed) {
      const msg = typeof cause === 'string' ? cause : cause instanceof Error ? cause.message : '完全审批模式切换失败'
      fullApprovalNotice.value = msg
      appendRecord('完全审批模式', 'error', msg)
    }
  } finally {
    fullApprovalBusy.value = false
  }
}
const activeView = ref<'all' | 'selected'>('all')
const nav = [
  { key: 'overview' as Page, name: '概览', icon: Star },
  { key: 'accounts' as Page, name: '账号管理', icon: Users },
  { key: 'tasks' as Page, name: '任务中心', icon: ListChecks },
  { key: 'dailyDungeon' as Page, name: '日常副本', icon: ShieldCheck },
  { key: 'weeklyActivities' as Page, name: '周活动', icon: CalendarDays },
  { key: 'gemOccupation' as Page, name: '自动上宝石', icon: ShieldCheck },
  { key: 'activities' as Page, name: '活动', icon: CalendarDays },
  { key: 'formation' as Page, name: '布阵', icon: Users },
  { key: 'refine' as Page, name: '戰體洗練', icon: ShieldCheck },
  { key: 'schedule' as Page, name: '定时任务', icon: Clock3 },
  { key: 'profile' as Page, name: '玩家公开资料', icon: Search },
  { key: 'care' as Page, name: '全天托管', icon: Clock3 },
  { key: 'history' as Page, name: '执行记录', icon: History },
  { key: 'settings' as Page, name: '设置', icon: Settings2 },
]
const visibleNav = computed(() => nav.filter(item => item.key !== 'gemOccupation' || core.value?.gemAutoOccupy === true))
const title = computed(() => visibleNav.value.find(item => item.key === page.value)?.name ?? '概览')
function onDesktopShortcut(event: KeyboardEvent) {
  if (isAndroid.value || event.defaultPrevented || event.repeat || event.isComposing ||
      !event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return
  const key = event.key.toLowerCase()
  const destination = key === 't' ? 'schedule' : key === '4' ? 'formation' : null
  if (!destination) return
  const target = event.target instanceof Element ? event.target : document.activeElement
  const editing = 'input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="textbox"], [role="combobox"]'
  if (target?.closest(editing) || document.querySelector('[aria-modal="true"], dialog[open]')) return
  event.preventDefault()
  page.value = destination
}
const categories = computed(() => ['全部', ...new Set(taskChoices.map(task => task.category))])
const overviewGroups = computed(() => {
  const counts = new Map<string, { name: string; selected: number; total: number }>()
  for (const task of tasks) {
    const count = counts.get(task.category) ?? { name: task.category, selected: 0, total: 0 }
    count.total++
    if (selected.value.has(task.key)) count.selected++
    counts.set(task.category, count)
  }
  return categories.value.slice(1).map(name => counts.get(name)!)
})
const overviewBatchStatus = computed(() => batchState.value.stopping ? '批次收尾中'
  : batchState.value.active ? '多账号执行中' : batchState.value.holdsSessions ? '批次会话待释放' : '')
const overviewOperation = computed(() => dailyRunBusy.value
  ? dailyRunStage.value === 'queued' && !dailyStopRequested.value ? '等待活动查询结束'
    : dailyStopRequested.value ? '正在停止日常' : dailyRunStage.value === 'finishing' ? '日常收尾中' : '日常执行中'
  : currentTaskProgressText.value || (overviewRefreshBusy.value ? '正在刷新角色资源' : ''))
const visibleTasks = computed(() => filterTasks(taskChoices, query.value, category.value, selected.value, activeView.value === 'selected', onlyDefault.value))
const visibleRunKeys = computed(() => withoutRetiredTasks(canonicalTaskSelection(visibleTasks.value.map(task => task.key))))
const visibleCheckedRunKeys = computed(() => withoutRetiredTasks(
  visibleTasks.value.filter(task => selected.value.has(task.key)).map(task => task.key),
))
const visibleParameterTasks = computed(() => visibleTasks.value.filter(task => !isRetiredTask(task.key)))
const visibleBulkKeys = computed(() => bulkTaskKeys(visibleTasks.value, selected.value))
const allBulkKeys = computed(() => bulkTaskKeys(taskChoices, new Set()))
const hasAllVisible = computed(() => visibleBulkKeys.value.length > 0 && visibleBulkKeys.value.every(key => selected.value.has(key)))
const partialVisible = computed(() => !hasAllVisible.value && visibleBulkKeys.value.some(key => selected.value.has(key)))
const selectedAccounts = computed(() => accounts.value.filter(account => accountKeys.value.includes(account.id)))
const mainTasks = computed(() => visibleTasks.value)
const dungeonDetail = computed(() => page.value === 'dailyDungeon' && !!detail.value && dungeonKeys.includes(detail.value.key))
const weeklyDetail = computed(() => page.value === 'weeklyActivities' && !!detail.value && weeklyKeys.includes(detail.value.key))
watch(selected, value => { if (!native) localStorage.setItem('nvshen.preview.tasks.v1', JSON.stringify([...value])) }, { deep: true })
let selectionSave: { draft: Set<string>; key: string; progressId?: string; revision?: string | null } | null = null
let batchSelectionSave: { draft: Set<string>; key: string; revision: string | null } | null = null
const selectionWritable = computed(() => native && settingsLoaded.value && !settingsBusy.value && !batchBusy.value && !migrationBlocksChanges.value)
watch(() => settingsState.value.selected, (value, previous) => {
  if (!native) return
  const key = JSON.stringify(value)
  if (key === JSON.stringify(previous)) return
  const runKey = JSON.stringify(withoutRetiredTasks(value))
  // Keep edits made after submitting this exact selection.
  if ((selectionSave && selectionSave.key === (selectionSave.progressId ? runKey : key) && selected.value !== selectionSave.draft)
    || (batchSelectionSave?.key === runKey && selected.value !== batchSelectionSave.draft)) return
  selected.value = canonicalTaskSelection(value)
}, { flush: 'sync' })
watch(batchBusy, busy => {
  batchSelectionSave = busy && page.value === 'accounts'
    ? { draft: selected.value, key: JSON.stringify(selectedRunKeys.value), revision: settingsState.value.revision }
    : null
}, { flush: 'sync' })
async function saveSelection() {
  if (!selectionWritable.value || selectionSave) return
  const draft = selected.value
  const keys = [...draft]
  selectionSave = { draft, key: JSON.stringify(keys) }
  try {
    await saveWorkspace(settingsState.value.workspace, keys)
    if (!desktopDisposed) appendRecord('保存任务选择', 'success', `已保存 ${keys.length} 项，未执行任务`)
  } catch (cause) {
    if (!desktopDisposed) appendRecord('保存任务选择', 'error', typeof cause === 'string' ? cause : '保存失败')
  } finally { selectionSave = null }
}
function receiveRememberedSelection(payload: { progressId: string; previousRevision: string | null; settings: SettingsSnapshot }) {
  const pending = selectionSave
  if (!pending?.progressId || pending.progressId !== payload.progressId || pending.revision !== payload.previousRevision
    || pending.key !== JSON.stringify(withoutRetiredTasks(payload.settings.selected))) return
  const current = settingsState.value.revision
  if (current === payload.previousRevision || current === payload.settings.revision) {
    applySavedSettings(payload.settings, payload.previousRevision)
  }
}
function receiveBatchSelection(payload: { previousRevision: string | null; settings: SettingsSnapshot }) {
  const pending = batchSelectionSave
  if (!pending || pending.revision !== payload.previousRevision
    || pending.key !== JSON.stringify(withoutRetiredTasks(payload.settings.selected))) return
  const current = settingsState.value.revision
  if (current === payload.previousRevision || current === payload.settings.revision) {
    applySavedSettings(payload.settings, payload.previousRevision)
  }
}

function toggleTask(key: string, checked: boolean) {
  if (isRetiredTask(key)) return
  selected.value = changeTaskSelection(selected.value, key, checked)
}
function toggleVisible(checked: boolean) {
  selected.value = toggleTaskSelection(selected.value, visibleBulkKeys.value, checked)
}
function appendRecord(name: string, state: RunRecord['state'], text: string) {
  const row = { time: new Date().toLocaleTimeString('zh-CN', { hour12: false }), name, state, detail: text }
  records.value.unshift({ id: ++recordSerial, ...row })
  records.value = records.value.slice(0, 200)
  if (!native || desktopDisposed) return
  autoLogRows.push(row)
  if (!autoLogging) {
    autoLogging = true
    queueMicrotask(() => void persistSessionRecords())
  }
}
function appendDailyStep(step: ForegroundTaskStep) {
  const name = tasks.find(task => task.key === step.task)?.name || step.task
  const state = step.phase === 'completed' ? 'success' : step.phase === 'failed' ? 'error' : 'warning'
  appendRecord(`${name} · ${dailyStepLabels[step.phase]}`, state,
    `${step.roleName} · ${step.serverId} · ${step.rid} · ${step.detail}`)
  const progress = foregroundTaskProgress.value, index = step.taskIndex
  if (!progress || step.progressId !== progress.id || !sameRefreshSession(progress.scope)
    || index === undefined || !Number.isSafeInteger(index) || index < 0 || progress.keys[index] !== step.task
    || step.rid !== progress.scope.role.rid || step.serverId !== progress.scope.role.serverId
    || step.roleName !== progress.scope.role.name) return
  const prior = progress.step
  if (prior && (index < prior.index || index === prior.index && (prior.phase !== 'started' || step.phase === 'started'))) return
  progress.step = { index, phase: step.phase }
}
async function persistSessionRecords() {
  try {
    while (autoLogRows.length) {
      const rows = autoLogRows.splice(0, 32)
      try { await invoke('append_session_log', { rows }) }
      catch { autoLogFailed.value = true }
    }
  } finally { autoLogging = false }
}
function clearSessionLog() {
  if (exportingLog.value || !records.value.length) return
  records.value = []
  exportMessage.value = ''
  exportError.value = ''
}
async function exportSessionLog() {
  if (!native || exportingLog.value || !records.value.length) return
  exportingLog.value = true; exportMessage.value = ''; exportError.value = ''
  const rows = records.value.map(({ time, name, state, detail }) => ({ time, name, state, detail })).reverse()
  try {
    const saved = await invoke<boolean>('export_session_log', { rows })
    exportMessage.value = saved ? `已导出 ${rows.length} 条会话记录` : '已取消导出'
  } catch (cause) { exportError.value = typeof cause === 'string' ? cause : '会话日志导出失败' }
  finally { exportingLog.value = false }
}
async function checkCore() {
  if (!native) { appendRecord('内核检查', 'warning', '浏览器预览未连接桌面内核'); return }
  pending.value = true
  try {
    core.value = await invoke<CoreStatus>('core_status')
    appendRecord('内核检查', core.value.codecVerified ? 'success' : 'error',
      `Rust ${core.value.version} · ${core.value.sendProtocols + core.value.receiveProtocols} 条协议 · 编解码${core.value.codecVerified ? '通过' : '失败'}`)
  } catch { appendRecord('内核检查', 'error', '内核响应失败，请检查桌面日志') }
  finally { pending.value = false }
}
async function inspectPlan(keys = selectedRunKeys.value) {
  if (!native) { appendRecord('执行检查', 'warning', '浏览器预览未连接桌面内核'); return }
  try {
    const plan = await invoke<{ selected: number; runnable: boolean; reason: string }>('inspect_plan', { keys })
    appendRecord('执行检查', plan.runnable ? 'success' : 'warning', `${plan.selected} 项 · ${plan.reason}`)
  } catch { appendRecord('执行检查', 'error', '任务检查失败，未执行操作') }
}
type TaskRunMode = 'selected' | 'checked' | 'refresh' | 'dungeonLobby' | 'dailyPlus'
type ManualSpendDraft = {
  id: number
  input: ManualForegroundSpendInput; scope: RefreshScope; context: string
  mode: TaskRunMode; preview: ManualTaskSpendPreview | null
  stillCurrent?: () => boolean
  guildBoss?: NonNullable<ReturnType<typeof guildsecretBoss>>; lobbyReport?: 'dungeon' | 'weekly'
}
const manualSpendDraft = shallowRef<ManualSpendDraft | null>(null)
let manualSpendSerial = 0
const manualSpendContext = () => JSON.stringify([page.value, detail.value?.key, [...selected.value], accountStore.value.revision])
const manualSpendScopeCurrent = (draft: ManualSpendDraft) => !desktopDisposed && migrationStatusReady.value && !migrationBlocksChanges.value
  && settingsLoaded.value && !settingsBusy.value && !shopEditorPending.value
  && !batchBusy.value && !batchState.value.active && !batchState.value.holdsSessions
  && sameRefreshSession(draft.scope) && draft.input.revision === settingsState.value.revision
  && draft.context === manualSpendContext() && (draft.stillCurrent?.() ?? true)
  && (!draft.guildBoss || draft.guildBoss === configuredGuildsecretBoss.value)
const canConfirmManualSpend = (draft: ManualSpendDraft) => manualSpendScopeCurrent(draft) && canExecute(draft.input.keys, !!draft.input.presetKey)
  && (!draft.guildBoss || !activeLobby.value && canRunDungeon(draft.input.keys))
watch(() => manualSpendDraft.value ? canConfirmManualSpend(manualSpendDraft.value) : true,
  current => { if (!current) manualSpendDraft.value = null }, { flush: 'sync' })

async function executeTasks(keys = selectedRunKeys.value, mode: TaskRunMode = 'selected', draft?: ManualSpendDraft, presetKey = draft?.input.presetKey, stillCurrent = draft?.stillCurrent) {
  if (!canExecute(keys, !!presetKey) || !loginState.value?.selected || shopEditorPending.value) return
  const state = loginState.value, role = state.selected!
  const scope = { role: { ...role }, generation: state.generation, account: state.account, channel: state.channel }
  const surface = page.value
  const revision = settingsState.value.revision
  const checked = mode === 'checked' ? selected.value : null
  const savedKeys = checked ? withoutRetiredTasks(checked) : null
  const savedKey = savedKeys && JSON.stringify(savedKeys)
  const spendToken = draft?.preview?.token
  let pendingSave: typeof selectionSave = null
  try { return await executeTaskBatch(() => {
    if (stillCurrent && !stillCurrent()) throw '账号或设置已变化，未启动任务'
    if (draft && !manualSpendScopeCurrent(draft)) throw '消费确认已失效，未启动任务'
    if (checked && (selectionSave || settingsBusy.value || !sameRefreshSession(scope) || settingsState.value.revision !== revision))
      throw '账号或设置已变化，未启动任务'
    const progress = mode === 'refresh' ? undefined : startTaskProgress(keys, scope, surface)
    if (checked && savedKey && progress) {
      pendingSave = selectionSave = { draft: checked, key: savedKey, progressId: progress.progressId, revision }
    }
    return invoke<TaskBatch>('execute_tasks', { keys, generation: state.generation, rid: role.rid, serverId: role.serverId, revision, ...progress, ...(presetKey ? { presetKey } : {}),
      ...(mode === 'dungeonLobby' ? { dungeonLobby: true } : {}),
      ...(savedKeys ? { rememberSelection: true, ...(savedKey !== JSON.stringify(keys) ? { selectionKeys: savedKeys } : {}) } : {}),
      ...(spendToken ? { spendToken } : {}) })
  }, mode === 'dungeonLobby' || mode === 'checked' ? 'selected' : mode)
  } finally {
    if (pendingSave && selectionSave === pendingSave) selectionSave = null
  }
}
async function requestManualTasks(keys = selectedRunKeys.value, mode: TaskRunMode = 'selected', lobbyReport?: 'dungeon' | 'weekly', presetKey?: string, stillCurrent?: () => boolean) {
  if (manualSpendDraft.value) return
  const guildOpening = keys.length === 1 && keys[0] === 'guildsecret' && (mode === 'selected' || mode === 'checked') && guildsecretOpenRequested.value
  const guildBoss = guildOpening ? configuredGuildsecretBoss.value : undefined
  if (guildOpening && !guildBoss) {
    taskError.value = '请先保存公会秘境的领主和共享活跃消费授权'
    return
  }
  if (!guildOpening && (fullApprovalEnabled.value || !hasManualSpendCandidate(keys))) return executeTasks(keys, mode, undefined, presetKey, stillCurrent)
  const state = loginState.value
  if (!state?.selected) return
  const role = { ...state.selected }
  const draft: ManualSpendDraft = {
    id: ++manualSpendSerial,
    input: { kind: 'foreground', keys: [...keys], generation: state.generation, rid: role.rid, serverId: role.serverId,
      revision: settingsState.value.revision, ...(presetKey ? { presetKey } : {}) },
    scope: { role, generation: state.generation, account: state.account, channel: state.channel },
    context: manualSpendContext(), mode, preview: null, guildBoss, lobbyReport, stillCurrent,
  }
  if (!canConfirmManualSpend(draft)) return
  manualSpendDraft.value = draft
  taskError.value = ''
  try {
    const preview = await previewManualSpending(draft.input)
    if (manualSpendDraft.value !== draft || !canConfirmManualSpend(draft)) return
    if (guildBoss && (!preview.token || preview.items[0]?.guildBossId !== guildBoss.id))
      throw '公会秘境消费预检与已保存领主不符，未开启秘境'
    if (preview.token) manualSpendDraft.value = { ...draft, preview }
    else {
      manualSpendDraft.value = null
      return executeTasks(draft.input.keys, mode, draft)
    }
  } catch (cause) {
    if (manualSpendDraft.value !== draft) return
    manualSpendDraft.value = null
    taskError.value = typeof cause === 'string' ? cause : '消费检查未完成；未执行任务'
  }
}
function runVisibleCheckedTasks() {
  const keys = visibleCheckedRunKeys.value
  const signature = JSON.stringify(keys)
  return requestManualTasks(keys, 'checked', undefined, undefined,
    () => signature === JSON.stringify(visibleCheckedRunKeys.value))
}
const canRunVisibleTasks = computed(() => !manualSpendDraft.value && !activeLobby.value
  && canRunDungeon(visibleRunKeys.value))
function runVisibleTasks() {
  if (canRunVisibleTasks.value) return requestManualTasks(visibleRunKeys.value)
}
const blackshopKeys = ['blackshop']
const savingAndRunningBlackshop = ref(false)
const canStartBlackshop = () => !desktopDisposed && !!loginState.value?.selected && !foregroundChangeBlocked.value && !batchBusy.value
  && !activeLobby.value && !manualSpendDraft.value && canExecute(blackshopKeys)
async function saveAndRunBlackshop(save: () => Promise<string | null | undefined>) {
  const state = loginState.value, editor = detail.value, sourcePage = page.value
  if (editor?.key !== 'blackshop' || !state?.selected || savingAndRunningBlackshop.value || !canStartBlackshop()) return
  const scope = { role: { ...state.selected }, generation: state.generation, account: state.account, channel: state.channel }
  const accountRevision = accountStore.value.revision
  savingAndRunningBlackshop.value = true
  taskError.value = ''
  try {
    const revision = await save()
    if (revision === undefined || desktopDisposed) return
    const current = () => !desktopDisposed && !migrationBlocksChanges.value
      && page.value === sourcePage && sameRefreshSession(scope)
      && accountStore.value.revision === accountRevision && settingsState.value.revision === revision
    const changed = () => { taskError.value = '黑市参数已保存，账号或执行条件已变化，未执行黑市' }
    if (detail.value !== editor || !canStartBlackshop() || !current()) return changed()
    detail.value = null
    await nextTick()
    const ready = () => !detail.value && !shopEditorPending.value && current()
    if (!canStartBlackshop() || !ready()) return changed()
    await requestManualTasks(blackshopKeys, 'selected', undefined, undefined, ready)
  } finally {
    savingAndRunningBlackshop.value = false
  }
}
const presetRunError = ref('')
function dailyPresetKeys(snapshot: SettingsSnapshot, key: string) {
  if (key.startsWith('parameters:') || !Object.hasOwn(snapshot.presets, key)) return []
  return withoutRetiredTasks(snapshot.presets[key]!.tasks)
}
function canRunDailyPreset(key: string) {
  return page.value === 'settings' && !!settingsState.value.taskSource && !!loginState.value?.selected
    && !presetChangeBlocked.value && !batchBusy.value && !activeLobby.value
    && !manualSpendDraft.value && !!canExecute(dailyPresetKeys(settingsState.value, key), true)
}
async function runDailyPreset(key: string) {
  const state = loginState.value
  if (!canRunDailyPreset(key) || !state?.selected) return
  const before = settingsState.value
  const keys = dailyPresetKeys(before, key)
  const scope = { role: { ...state.selected }, generation: state.generation, account: state.account, channel: state.channel }
  const accountRevision = accountStore.value.revision
  settingsBusy.value = true
  presetRunError.value = ''
  let saved: SettingsSnapshot
  try {
    saved = await invoke<SettingsSnapshot>('apply_task_preset', { revision: before.revision, key, parametersOnly: true })
    if (JSON.stringify(saved.selected) !== JSON.stringify(before.selected)
      || JSON.stringify(dailyPresetKeys(saved, key)) !== JSON.stringify(keys)) {
      throw '套用结果与原预设或勾选不一致，未执行任务'
    }
    applySavedSettings(saved, before.revision)
  } catch (cause) {
    if (!desktopDisposed) presetRunError.value = typeof cause === 'string' ? cause : '未能确认已套用参数，未执行任务'
    return
  } finally {
    settingsBusy.value = false
  }
  if (desktopDisposed) return
  if (!sameRefreshSession(scope) || accountStore.value.revision !== accountRevision
    || settingsState.value.revision !== saved.revision || !canRunDailyPreset(key)) {
    presetRunError.value = '预设参数已保存，执行条件已变化，未执行任务'
    return
  }
  page.value = 'tasks'
  await requestManualTasks(keys, 'selected', undefined, key)
}
function confirmManualSpending(id?: number) {
  const draft = manualSpendDraft.value
  if (!draft?.preview?.token || id !== draft.id || !canConfirmManualSpend(draft)) return
  manualSpendDraft.value = null
  const keys = draft.input.keys
  const run = () => executeTasks(keys, draft.mode, draft)
  return draft.lobbyReport ? runLobbyBatch(draft.lobbyReport, keys, run) : run()
}
function setDungeonChecked(key: string, checked: boolean) {
  if (checked) dungeonSelection.value.add(key)
  else dungeonSelection.value.delete(key)
}
function setWeeklyChecked(key: string, checked: boolean) {
  if (checked) weeklySelection.value.add(key)
  else weeklySelection.value.delete(key)
}
async function runLobbyBatch(surface: LobbySurface, keys: string[], run: () => ReturnType<typeof executeTasks>, plus = false) {
  const state = loginState.value
  if (!state?.selected || !canRunDungeon(keys) || activeLobby.value) return
  const scope = { role: { ...state.selected }, generation: state.generation, account: state.account, channel: state.channel }
  activeLobby.value = surface
  lobbyStopping.value = false
  lobbyReports.value[surface] = null
  try {
    const result = await run()
    if (!result || desktopDisposed || !sameExecutionSession(scope)
      || (result.batch && !sameTaskSession(result.batch, loginState.value))) return
    lobbyReports.value[surface] = { scope, ...result, plus }
    return result
  }
  finally { activeLobby.value = null; lobbyStopping.value = false }
}
function runDungeon(keys: string[]) {
  return runLobbyBatch('dungeon', keys, () => executeTasks(keys, 'dungeonLobby'))
}
function runWeekly(keys: string[]) {
  if (manualSpendDraft.value) return
  return runLobbyBatch('weekly', keys, () => executeTasks(keys, 'dungeonLobby'))
}
function runDungeonPlus() {
  if (core.value?.dailyPlus !== true) return
  return runLobbyBatch('dungeon', dungeonPlusKeys, () => executeTasks(dungeonPlusKeys, 'dailyPlus'), true)
}
async function openActivityClaim(target?: ActivityClaimTarget, identity?: string) {
  const state = loginState.value
  if (!canActivityClaim.value || !state?.selected || activityClaimDraft.value) return
  const scope = target && activityClaimScope(target, currentActivities.value)
  if (target && (!scope || scope.identity !== identity || !isActivityTargetClaimable(target))) return
  const draft: ActivityClaimDraft = {
    generation: state.generation, account: state.account, channel: state.channel, role: { ...state.selected },
    id: ++activityClaimSerial, revision: settingsState.value.revision, epoch: state.activityEpoch, preview: null, error: '',
    scope: scope && target ? { ...scope, target } : null,
  }
  activityClaimDraft.value = draft
  const current = () => currentActivityClaim.value === draft
  try {
    const bids = draft.scope?.bids
    const requestedTier = target?.kind === 'tier' ? { bid: target.bid, aim: target.aim } : undefined
    const preview = await activityClaimRead.run<ActivityClaimPreview>('preview_activity_claims', {
      generation: draft.generation, rid: draft.role.rid, serverId: draft.role.serverId, revision: draft.revision,
      ...(bids ? { requestedBids: bids } : {}),
      ...(requestedTier ? { requestedTier } : {}),
    }, current)
    if (requestedTier) {
      const [row] = preview.rows
      if (preview.rows.length > 1 || (!row && preview.token)
        || row && (row.bid !== requestedTier.bid || row.aim !== requestedTier.aim || row.available !== 1))
        throw '活动奖励档位已变化，请重新读取'
    } else if (preview.rows.some(row => row.aim != null || bids && !bids.includes(row.bid))) {
      throw '活动预览范围已变化，请重新读取'
    }
    if (current()) activityClaimDraft.value = { ...draft, preview }
  } catch (cause) {
    if (current()) activityClaimDraft.value = { ...draft, error: typeof cause === 'string' ? cause : '活动领奖预览读取失败' }
  }
}
async function stopActivityClaimPreview(event: MouseEvent) {
  const draft = currentActivityClaim.value, id = (event.currentTarget as HTMLElement).dataset.requestId
  if (!draft || !id || id !== activityClaimStopId.value) return
  try {
    if (await activityClaimRead.stop(id) && currentActivityClaim.value === draft) activityClaimDraft.value = null
  } catch (cause) {
    if (currentActivityClaim.value === draft) appendRecord('活动领奖预览', 'warning', typeof cause === 'string' ? cause : '停止请求未确认')
  }
}
async function confirmActivityClaim(event: MouseEvent) {
  const draft = currentActivityClaim.value, activityClaimToken = draft?.preview?.token
  const id = (event.currentTarget as HTMLElement).dataset.previewId
  if (!draft || String(draft.id) !== id || !activityClaimToken || !canConfirmActivityClaim.value) return
  activityClaimDraft.value = null
  const result = await runLobbyBatch('activity', activityClaimKeys, () => executeTaskBatch(() => {
    if (!isActivityClaimScopeCurrent(draft)) throw '当前角色、页面、活动批次或任务设置已变化，未启动活动领奖'
    return invoke<TaskBatch>('execute_tasks', {
      keys: activityClaimKeys, generation: draft.generation, rid: draft.role.rid,
      serverId: draft.role.serverId, revision: draft.revision, activityClaimToken,
    })
  }))
  const outcome = result?.batch?.results.find(row => row.task === 'actclaim')
  if (desktopDisposed || page.value !== 'activities' || !sameRefreshSession(draft)) return
  const target = draft.scope?.target
  if (target?.kind === 'tier' && outcome?.kind === 'pending') {
    const details = { ...activityDetails.value }
    delete details[target.bid]
    activityDetails.value = details
  }
  if (outcome?.kind !== 'completed' || outcome.done <= 0) return
  activityDetails.value = {}
  activityDetailErrors.value = {}
  await loadActivities(true)
  const catalog = currentActivities.value
  if (!target || target.kind === 'cadence' || desktopDisposed || page.value !== 'activities' || !sameRefreshSession(draft)
    || !catalog?.activities.some(row => row.bid === target.bid)) return
  if (target.kind === 'tier' && activityClaimScope(target,{ ...catalog, epoch: draft.epoch ?? catalog.epoch })?.identity !== draft.scope?.identity) return
  await loadActivityDetail(target.bid, true)
}
function openGemHunt() {
  const state = loginState.value
  if (!canGemHunt.value || !state?.selected) return
  gemHuntDraft.value = {
    generation: state.generation, account: state.account, channel: state.channel, role: { ...state.selected },
    revision: settingsState.value.revision, target: '', hours: 7,
  }
}
function confirmGemHunt() {
  const draft = currentGemHunt.value, cutoffHours = gemHuntCutoff.value
  if (!draft || !gemHuntTargetValid.value || cutoffHours === null) return
  const gemShortcut = { targetName: gemHuntTarget.value, cutoffHours }
  const surface = page.value
  gemHuntDraft.value = null
  return runLobbyBatch('dungeon', gemHuntKeys, () => executeTaskBatch(() => invoke<TaskBatch>('execute_tasks', {
    keys: gemHuntKeys, generation: draft.generation, rid: draft.role.rid, serverId: draft.role.serverId, revision: draft.revision, gemShortcut,
    ...startTaskProgress(gemHuntKeys, draft, surface),
  })))
}
function openGuildsecret() {
  if ((dungeonDetail.value || weeklyDetail.value) && canOpenGuildsecret.value)
    return requestManualTasks(guildsecretKeys, 'selected', weeklyDetail.value ? 'weekly' : 'dungeon')
}
async function stopLobby(surface: LobbySurface) {
  if (activeLobby.value !== surface || lobbyStopping.value) return
  lobbyStopping.value = true
  await stopTask()
}
async function executeTaskBatch(run: () => Promise<TaskBatch>, mode: 'selected' | 'manualDaily' | 'dailyPlus' | 'refresh' = 'selected') {
  const manualDaily = mode === 'manualDaily'
  countJob.value=null
  taskCancelRequested = false
  taskBusy.value = true; taskError.value = ''
  if (mode !== 'refresh') { resources.value = null; lastBatch.value = null }
  try {
    const result = await activityLane.foreground(()=>{
      if(taskCancelRequested)throw '任务已停止，未启动新任务'
      return run()
    })
    if (mode !== 'refresh') lastBatch.value = result
    if (manualDaily) dailyResult.value = result
    if (result.resources) {
      if (mode !== 'refresh') {
        resources.value = result.resources
        detail.value = tasks.find(task => task.key === 'resources') || null
      }
      appendRecord('資源面板', 'success', `${result.role.name} · 已查询 ${result.resources.fields.length} 项`)
    }
    for (const row of result.results) {
      const state: RunRecord['state'] = row.kind === 'failed'
        ? 'error'
        : ['skipped', 'pending', 'deferred'].includes(row.kind)
          ? 'warning'
          : (row.kind === 'queried' || (row.kind === 'ready' && row.done === 0))
            ? 'info'
            : 'success'
      const prefix = row.done > 0
        ? `已执行 ${row.done} 项 · `
        : (row.kind === 'queried' || (row.kind === 'ready' && row.done === 0))
          ? '仅查询 / 无可执行项 · '
          : ''
      appendRecord(tasks.find(task => task.key === row.task)?.name || row.task, state, `${result.role.name} · ${prefix}${row.detail}`)
    }
    if (result.stopReason) {
      const unfinished = manualDaily || mode === 'dailyPlus' || activeLobby.value === 'dungeon'
      taskError.value = `${result.stopReason}${result.remaining.length ? `；${result.remaining.length} 项${unfinished ? '未结清' : '未执行'}` : ''}`
      appendRecord('任务中止', 'warning', taskError.value)
    }
    if (result.historyError) appendRecord('历史保存', 'warning', result.historyError)
    return { batch: result, error: taskError.value }
  } catch (cause) {
    taskError.value = typeof cause === 'string' ? cause : '任务未完成'
    appendRecord(manualDaily ? '一键日常' : mode === 'dailyPlus' ? '日常 Plus' : mode === 'refresh' ? '刷新资源/背包' : '任务执行', 'error', taskError.value)
    return { batch: null, error: taskError.value }
  } finally {
    foregroundTaskProgress.value = null
    try { await readLoginState() }
    finally { taskBusy.value = false }
  }
}
async function runManualDaily() {
  const state = loginState.value
  if (desktopDisposed || !canManualDaily.value || !state?.selected) return
  const draft = {
    generation: state.generation, account: state.account, channel: state.channel, role: { ...state.selected },
    revision: settingsState.value.revision,
    dispatchRefreshDiamonds: dailyRefresh.value,
  }
  dailyResult.value = null; dailyResultsOpen.value = false
  dailyError.value = null; dailyStopRequested.value = false
  dailyRunStage.value = 'queued'
  try {
    await executeTaskBatch(() => {
      if (desktopDisposed || !sameRefreshSession(draft) || settingsBusy.value
        || migrationBlocksChanges.value || draft.revision !== settingsState.value.revision) {
        throw '角色或工作区状态已变化，未启动日常'
      }
      dailyRunStage.value = 'running'
      return invoke<TaskBatch>('execute_manual_daily', {
        generation: draft.generation, rid: draft.role.rid, serverId: draft.role.serverId,
        revision: draft.revision, dispatchRefreshDiamonds: draft.dispatchRefreshDiamonds,
      }).finally(() => { dailyRunStage.value = 'finishing' })
    }, 'manualDaily')
  } finally {
    if (taskError.value) dailyError.value = { role: draft.role, generation: draft.generation, text: taskError.value }
    dailyRunStage.value = null
    dailyStopRequested.value = false
  }
}
async function stopManualDaily() {
  if (!dailyRunStage.value || dailyRunStage.value === 'finishing' || dailyStopRequested.value) return
  dailyStopRequested.value = true
  if (dailyRunStage.value === 'queued') {
    taskCancelRequested = true
    return
  }
  await stopTask()
}
function runGapscan() {
  if (!gapscanTask || !canGapscan.value) return
  detail.value = gapscanTask
  void executeTasks(['gapscan'])
}
async function runOverviewRefresh() {
  const state = loginState.value
  if (!canOverviewRefresh.value || !state?.selected || page.value !== 'overview') return
  const scope = { role: { ...state.selected }, generation: state.generation, account: state.account, channel: state.channel }
  overviewRefreshBusy.value = true
  overviewRefreshStopping.value = false
  overviewRefreshReport.value = null
  overviewRefreshOpen.value = false
  try {
    const result = await executeTasks(overviewRefreshKeys, 'refresh')
    if (!result || desktopDisposed) return
    const { batch, error } = result
    if (!sameRefreshSession(scope) || (batch && !sameResourceSession(batch, loginState.value))) return
    overviewRefreshReport.value = { scope, batch, error }
    overviewRefreshTab.value = !batch?.resources && batch?.inventory ? 'bag' : 'resources'
    overviewRefreshOpen.value = page.value === 'overview'
  } finally {
    overviewRefreshBusy.value = false
    overviewRefreshStopping.value = false
  }
}
async function stopOverviewRefresh() {
  if (!overviewRefreshBusy.value || overviewRefreshStopping.value) return
  overviewRefreshStopping.value = true
  await stopTask()
}
async function stopTask() {
  activityLane.cancelQueued()
  taskCancelRequested = true
  warmingPaused.value = true
  manualDetailRequest++
  try { await invoke('cancel_login') } catch { taskError.value = '停止请求未确认' }
}
async function stopActivity(id:string){
  if(!id || activityStopId.value!==id)return
  const nativeId=activityRead.stopId.value
  warmingPaused.value=true
  if(id.startsWith('count:')){
    const own=countJob.value
    countJob.value=null
    if(readingForCount!==own)return
  }
  if(queuedActivity.value===id){queuedActivity.value=null;manualDetailRequest++;return}
  if(nativeId)try{await activityRead.stop(nativeId,id.startsWith('count:'))}catch(cause){activitiesError.value=typeof cause==='string'?cause:'活动查询停止失败'}
}
async function loadActivities(force = false, countAfterRefresh = false) {
  const session = loginState.value
  if (!native || activitiesBusy.value || taskBusy.value || activityClaimDraft.value || activityClaimReading.value || !session?.connected || (session.phase !== 'idle' && !(force && activityDetailBusyBid.value!==null)) || !session.selected) return
  if (!force && (!canDiscoverActivities() || performance.now() < activityDue)) return
  if(force)countJob.value=null
  const identity=activityIdentity(session), pageEpoch=activityPageEpoch
  let refreshed:ActivitySnapshot|null=null
  // The initial read can use the session cache. A due poll must check the actual catalog again.
  const fresh = force || !!currentActivities.value
  activitiesBusy.value = true; activitiesError.value = ''
  const ticket=`catalog:${++activitySerial}`
  queuedActivity.value=ticket
  if (!force) automaticActivityRead = ticket
  const stillAutomatic = () => activityDiscoveryEnabled.value && automaticActivityRead === ticket
  const current=()=>!desktopDisposed&&identity===activityIdentity(loginState.value)
    && (!countAfterRefresh || page.value==='activities' && pageEpoch===activityPageEpoch)
    && (force || automaticActivityRead === ticket)
  try {
    if(force)warmingPaused.value=false
    const read=async():Promise<ActivitySnapshot|null>=>{
      if(queuedActivity.value!==ticket||!current()||(!force&&!stillAutomatic()))return null
      queuedActivity.value=null
      const result=await activityRead.run<ActivitySnapshot>('query_activity_snapshot', { generation: session.generation, rid: session.selected!.rid, serverId: session.selected!.serverId, force: fresh },current)
      if(!current()||(!force&&!stillAutomatic())||warmingPaused.value)return null
      if(!sameResourceSession(result,loginState.value)||result.epoch!==loginState.value?.activityEpoch) {
        activityDue = performance.now() + 5000
        return null
      }
      activities.value=result
      activityDue = performance.now() + activityDiscoveryDelay(result)
      activityFailures = 0
      const ids=new Set(activities.value.activities.map(event=>event.bid))
      activityDetails.value=Object.fromEntries(Object.entries(activityDetails.value).filter(([key])=>ids.has(Number(key))))
      activityDetailErrors.value=Object.fromEntries(Object.entries(activityDetailErrors.value).filter(([,failure])=>failure.until>performance.now()))
      return activities.value
    }
    if(force)refreshed=await activityLane.foreground(read)
    else await activityLane.warm(async()=>{await read()})
  } catch (cause) {
    if(!current()||warmingPaused.value)return
    activityDue = performance.now() + activityDiscoveryRetry(++activityFailures)
    activitiesError.value = typeof cause === 'string' ? cause : '活动查询失败'
  } finally {
    if(queuedActivity.value===ticket)queuedActivity.value=null
    if(automaticActivityRead===ticket)automaticActivityRead=null
    activitiesBusy.value = false
  }
  if(force&&countAfterRefresh&&refreshed&&refreshed===currentActivities.value&&current()&&!warmingPaused.value){
    const taskBids=refreshed.activities.filter(event=>event.detailRoute==='general').map(event=>event.bid)
    await countActivityDetails(taskBids,true)
  }
}
function canDiscoverActivities() {
  return activityDiscoveryEnabled.value && !warmingPaused.value && !activityLane.busy && countJob.value===null
    && !manualSpendDraft.value && !migrationStatus.value?.busy
    && !migrationStatus.value?.paused && !migrationStatus.value?.restartRequired
    && !batchBusy.value && !batchState.value.active && !batchState.value.holdsSessions
    && !document.querySelector('[aria-modal="true"], dialog[open]')
}
watch(activityDiscoveryEnabled, enabled => {
  activityDue = 0; activityFailures = 0
  if (enabled) { warmingPaused.value = false; return }
  if (!automaticActivityRead) return
  if (queuedActivity.value === automaticActivityRead) queuedActivity.value = null
  const id = activityRead.stopId.value
  if (id) void activityRead.stop(id).catch(() => {})
  automaticActivityRead = null
}, { flush: 'sync' })
async function setActivityDiscovery(enabled: boolean) {
  activityDiscoveryError.value = ''
  try { await saveActivityDiscovery(enabled) }
  catch (cause) { activityDiscoveryError.value = typeof cause === 'string' ? cause : '自动发现设置未保存' }
}
async function readActivityDetail(bid:number,force:boolean,allowed:()=>boolean=()=>true){
  const session=loginState.value, catalog=currentActivities.value
  if(!native || !session?.connected || !session.selected || !catalog)return
  const event=catalog.activities.find(row=>row.bid===bid)
  if(!event || !event.detailRoute || event.detailRoute==='unavailable')return
  if(!force && currentActivityDetails.value[bid])return
  const key=activityScope(event,catalog)
  const identity=activityIdentity(session)
  const current=()=>!desktopDisposed&&allowed()&&identity===activityIdentity(loginState.value)&&currentActivities.value?.activities.some(e=>e.bid===bid&&activityScope(e,currentActivities.value!)===key)===true
  activityDetailBusyBid.value=bid
  try{
    const snapshot=await activityRead.run<ActivityDetailSnapshot>('query_activity_detail',{generation:session.generation,rid:session.selected.rid,serverId:session.selected.serverId,bid,force},current)
    if(!current()||warmingPaused.value||snapshot.event.bid!==bid||!sameActivityDetail(snapshot,loginState.value,currentActivities.value,snapshot.cacheAgeSeconds))return
    activityDetails.value={...activityDetails.value,[bid]:{snapshot,received:performance.now()-snapshot.cacheAgeSeconds*1000}}
    const errors={...activityDetailErrors.value};delete errors[key];activityDetailErrors.value=errors
  }catch(cause){
    if(!current()||warmingPaused.value)return
    const error=typeof cause==='string'?cause:'当前活动详情读取失败'
    const details={...activityDetails.value};delete details[bid];activityDetails.value=details
    activityDetailErrors.value={...activityDetailErrors.value,[key]:{error,until:performance.now()+300000}}
  }finally{activityDetailBusyBid.value=null}
}
async function loadActivityDetail(bid:number,force=false){
  if(taskBusy.value || activitiesBusy.value || activityClaimDraft.value || activityClaimReading.value)return
  countJob.value=null
  const request=++manualDetailRequest
  const owner=activityIdentity(loginState.value),ticket=`detail:${++activitySerial}`
  queuedActivity.value=ticket
  warmingPaused.value=false
  try{
    await activityLane.foreground(async()=>{
      if(queuedActivity.value!==ticket||request!==manualDetailRequest||owner!==activityIdentity(loginState.value))return
      queuedActivity.value=null
      await readActivityDetail(bid,force)
    })
  }catch(cause){
    if(cause!=='已取消排队操作')appendRecord('活动详情','warning',typeof cause==='string'?cause:'活动详情读取未完成')
  }finally{if(queuedActivity.value===ticket)queuedActivity.value=null}
}
async function countActivityDetails(bids:number[],force=false){
  const session=loginState.value,catalog=currentActivities.value
  if(!native||page.value!=='activities'||!session?.connected||!catalog||taskBusy.value||activitiesBusy.value||activityClaimDraft.value||activityClaimReading.value||countJob.value!==null)return
  const owner=activityIdentity(session), request=++activitySerial
  const scopes=new Map(catalog.activities.filter(e=>e.detailRoute&&e.detailRoute!=='unavailable').map(e=>[e.bid,activityScope(e,catalog)]))
  const ids=[...new Set(bids)].filter(b=>scopes.has(b))
  if(!ids.length)return
  warmingPaused.value=false;countJob.value=request
  const current=()=>countJob.value===request&&!desktopDisposed&&!taskBusy.value&&page.value==='activities'&&owner===activityIdentity(loginState.value)
  try{
    for(const bid of ids){
      if(!current())break
      await activityLane.foreground(async()=>{
        const cat=currentActivities.value, event=cat?.activities.find(e=>e.bid===bid)
        if(current()&&cat&&event&&scopes.get(bid)===activityScope(event,cat)&&(force||!currentActivityDetails.value[bid])){
          readingForCount=request
          try{await readActivityDetail(bid,force,current)}finally{readingForCount=null}
        }
      })
    }
  }catch(cause){if(current())activitiesError.value=typeof cause==='string'?cause:'活动档数读取未完成'}
  finally{if(countJob.value===request)countJob.value=null}
}
async function warmActivityDetail(){
  const session=loginState.value,catalog=currentActivities.value
  if(!native || !canDiscoverActivities() || taskBusy.value || activitiesBusy.value || activityClaimDraft.value || activityClaimReading.value || !session?.connected || session.phase!=='idle' || !catalog)return
  const next=[...catalog.activities].sort((a,b)=>Number(b.claimable>0)-Number(a.claimable>0)).find(event=>
    event.detailRoute && event.detailRoute!=='unavailable' && !currentActivityDetails.value[event.bid]
    && (activityDetailErrors.value[activityScope(event,catalog)]?.until || 0)<=performance.now())
  if(next){
    const ticket=`warm:${++activitySerial}`
    automaticActivityRead=ticket
    try{await activityLane.warm(async()=>{
      const allowed=()=>automaticActivityRead===ticket && activityDiscoveryEnabled.value
      if(allowed())await readActivityDetail(next.bid,false,allowed)
    })}
    catch(cause){if(cause!=='已取消排队操作')appendRecord('活动预取','warning',typeof cause==='string'?cause:'活动预取未完成')}
    finally{if(automaticActivityRead===ticket)automaticActivityRead=null}
  }
}
watch(()=>activityIdentity(loginState.value),(next,previous)=>{
  if(next!==previous){warmingPaused.value=false;manualDetailRequest++;countJob.value=null;queuedActivity.value=null;activityDue=0;activityFailures=0;activities.value=null;activitiesError.value='';activityDetailErrors.value={};activityDetails.value={}}
}, { flush: 'sync' })
watch(page,(next,prior)=>{if(prior==='activities'&&next!==prior){activityPageEpoch++;countJob.value=null;queuedActivity.value=null;manualDetailRequest++}}, { flush: 'sync' })
function taskMenu(event: MouseEvent, task: TaskSpec) { event.preventDefault(); detail.value = task }
const accountColumns: DataTableColumns<AccountSummary> = [
  { type: 'selection' },
  { title: '账号 / 角色', key: 'role', minWidth: 180, render: row => h('div', { class: 'account-identity' }, [
    h('span', row.role || row.note || row.account), h('small', row.account),
  ]) },
  { title: '渠道', key: 'channel', width: 110, render: row => channelLabel(row.channel) },
  { title: '区服', key: 'server', width: 110, render: row => row.server || '未绑定' },
  { title: '连接状态', key: 'status', width: 130, render: row => {
    const connected = loginState.value?.connected && loginState.value.account === row.account && loginState.value.channel === row.channel
    return h(NTag, { size: 'small', bordered: false, type: connected ? 'success' : 'default' }, { default: () => connected ? '已连接' : '未连接' })
  } },
  { title: '日常进度', key: 'progress', width: 120, render: () => '未查询' },
]
const historyColumns: DataTableColumns<RunRecord> = [
  { title: '时间', key: 'time', width: 100 }, { title: '操作', key: 'name', width: 130 },
  { title: '结果', key: 'state', width: 95, render: row => h(NTag, { type: row.state, size: 'small', bordered: false }, { default: () => ({ success: '通过', warning: '待处理', error: '失败', info: '已查询' })[row.state] }) },
  { title: '详情', key: 'detail', minWidth: 260 },
]
onMounted(() => {
  updater.start()
  if(import.meta.env.DEV && !native && new URLSearchParams(location.search).get('ui-check')==='workspace'){
    void import('./dev/workspace-fixture').then(({workspaceFixture}) => { accountStore.value = workspaceFixture() })
    return
  }
  if(import.meta.env.DEV && !native && new URLSearchParams(location.search).get('ui-check')==='activity'){
    void import('./dev/activity-fixture').then(async({activityFixture})=>{
      const fixture=activityFixture()
      loginState.value=fixture.session
      await nextTick()
      activities.value=fixture.catalog
      activityDetails.value=Object.fromEntries(fixture.details.map(snapshot=>[snapshot.event.bid,{snapshot,received:performance.now()}]))
      page.value='activities'
    })
    return
  }
  if (!native) return
  window.addEventListener('keydown', onDesktopShortcut)
  const keepDesktopListener=(stop:UnlistenFn)=>{if(desktopDisposed)stop();else desktopUnlisten.push(stop)}
  const listenDesktop=<T,>(event:string,handler:(payload:T)=>void)=>{
    void listen<T>(event,result=>{if(!desktopDisposed)handler(result.payload)}).then(keepDesktopListener)
      .catch(cause=>{if(!desktopDisposed)desktopListenerError.value=`桌面事件监听未启动：${typeof cause==='string'?cause:cause instanceof Error?cause.message:'请重新打开桌面程序'}`})
  }
  listenDesktop<string>('desktop-navigate', payload=>{if(payload==='care'||payload==='settings')page.value=payload;else if(payload==='ledger'){historyView.value='ledger';page.value='history'}})
  listenDesktop('desktop-lifecycle-changed',()=>{void loadSettings()})
  void refreshMigration()
  listenDesktop('migration-transfer-changed',migrationChanged)
  listenDesktop('migration-data-changed',()=>{window.location.reload()})
  listenDesktop('desktop-toggle-care',()=>{page.value='care';void nextTick().then(()=>{if(!desktopDisposed)return careRuntime.requestFromTray()})})
  listenDesktop<ForegroundTaskStep>('manual-daily-step',appendDailyStep)
  listenDesktop<Parameters<typeof receiveRememberedSelection>[0]>('task-selection-saved',receiveRememberedSelection)
  listenDesktop<Parameters<typeof receiveBatchSelection>[0]>('batch-task-selection-saved',receiveBatchSelection)
  void checkCore()
  void refreshAccountStore()
  void refreshBatch()
  void loadSettings().then(() => { if (settingsLoaded.value) selected.value = canonicalTaskSelection(settingsState.value.selected) })
  loginTimer = setInterval(async () => {
    void refreshBatch()
    if (await readLoginState()) {
      void loadActivities()
      void warmActivityDetail()
    }
  }, 1500)
})
onBeforeUnmount(() => { desktopDisposed=true;window.removeEventListener('keydown',onDesktopShortcut);activityClaimRead.forget();desktopUnlisten.forEach(stop=>stop());updater.dispose(); if (loginTimer) clearInterval(loginTimer); clearTimeout(advancedNoticeTimer); clearTimeout(fullApprovalNoticeTimer) })
</script>

<template>
  <NConfigProvider :theme="darkTheme" :theme-overrides="theme">
    <NMessageProvider><NDialogProvider>
      <div class="app-shell" :class="{ 'narrow-sidebar': compactSidebar }">
        <aside class="sidebar">
          <div class="brand"><img src="/app-icon.png" alt="女神日常" /><div v-if="!compactSidebar"><strong>女神日常</strong><span>本地工作区</span></div></div>
          <div v-if="!compactSidebar" class="sidebar-label">工作区</div>
          <nav aria-label="主导航">
            <button v-for="item in visibleNav" :key="item.key" class="nav-item" :class="{ active: page === item.key }" :title="item.name" :aria-current="page === item.key ? 'page' : undefined" @click="onNavClick(item.key)">
              <component :is="item.icon" :size="18" :stroke-width="1.7" /><span v-if="!compactSidebar">{{ item.name }}</span>
              <span v-if="!compactSidebar && item.key === 'accounts'" class="nav-count">{{ accounts.length }}</span>
            </button>
          </nav>
          <div class="sidebar-bottom"><div v-if="!compactSidebar" class="build-label"><span class="status-dot muted"></span>{{ buildLabel }} <span>{{ buildVersion }}</span></div>
            <button class="collapse-button" :title="compactSidebar ? '展开侧栏' : '收起侧栏'" @click="compactSidebar = !compactSidebar"><PanelLeftOpen v-if="compactSidebar" :size="17" /><PanelLeftClose v-else :size="17" /></button>
          </div>
        </aside>
        <div class="workspace">
          <header class="topbar"><div class="breadcrumb">工作台 <ChevronRight :size="13" /><span>{{ title }}</span></div>
            <div class="topbar-right">
              <button
                type="button"
                data-testid="full-approval-toggle"
                class="full-approval-toggle"
                :class="{ active: fullApprovalEnabled }"
                :aria-pressed="fullApprovalEnabled"
                :disabled="!native || fullApprovalBusy || settingsBusy"
                title="开启后默认放行消费确认、消费限额、活动预览令牌与免费任务只读默认，不再反复弹窗拦截（仍保留钻石流水记账与防顶号保护）"
                @click="toggleFullApproval()"
              ><span class="status-dot" :class="fullApprovalEnabled ? 'warning' : 'muted'"></span>{{ fullApprovalEnabled ? '完全审批：开' : '严格审批' }}</button>
              <NButton text aria-label="打开软件更新" @click="openUpdates">{{ updateState.snapshot?.release?.required ? '需要更新' : '软件更新' }}</NButton><span class="connection"><span class="status-dot" :class="{ muted: !native }"></span>{{ native ? 'Rust 本地内核' : '浏览器预览' }}</span><span class="topbar-divider"></span><NTooltip><template #trigger><NButton quaternary circle aria-label="检查内核" :loading="pending" @click="checkCore"><template #icon><RefreshCw :size="16" /></template></NButton></template>检查内核</NTooltip>
            </div>
          </header>
          <main>
            <p v-if="fullApprovalNotice" role="status" class="login-warning">{{ fullApprovalNotice }}</p>
            <p v-if="desktopListenerError" class="login-error" role="alert">{{ desktopListenerError }}</p>
            <p v-if="migrationStatus?.paused || migrationStatus?.restartRequired" role="status">本机处于迁移暂停。<NButton text @click="page = 'settings'">查看跨设备迁移</NButton></p>
            <p v-else-if="page === 'tasks' && migrationStatusError && hasManualSpendCandidate(visibleCheckedRunKeys)" role="status">暂不能确认消费任务。<NButton text @click="refreshMigration">重读迁移状态</NButton></p>
            <section class="page-heading"><div><h1>{{ title }}</h1><p v-if="currentTaskProgressText" class="muted-label" role="status" data-foreground-progress>{{ currentTaskProgressText }}</p></div>
              <div class="heading-actions"><StarGodEquipment v-if="advancedMode" :connected="!!loginState?.connected" :disabled="taskBusy || activitiesBusy || batchState.active || loginState?.phase !== 'idle'" :session-scope="`${loginState?.generation ?? 0}/${loginState?.selected?.rid ?? 0}/${loginState?.selected?.serverId ?? ''}`" /><NButton v-if="page === 'overview' && accounts.length" @click="page = 'accounts'"><template #icon><Users :size="16" /></template>管理账号</NButton>
                <template v-if="(page === 'overview' || page === 'dailyDungeon') && core?.manualDaily">
                  <NButton v-if="dailyRunBusy" :disabled="dailyStopRequested || dailyRunStage === 'finishing'" @click="stopManualDaily"><template #icon><Square :size="15" /></template>{{ dailyStopRequested ? '正在停止日常' : dailyRunStage === 'queued' ? '取消等待' : dailyRunStage === 'finishing' ? '正在收尾' : '停止日常' }}</NButton>
                  <template v-else>
                    <NCheckbox v-if="loginState?.connected" class="daily-refresh-option" :checked="dailyRefresh" :disabled="!canManualDaily" @update:checked="dailyRefreshOverride = $event">派遣钻刷</NCheckbox>
                    <NButton type="primary" title="按已保存的日常任务参数和钻石额度执行" :disabled="!canManualDaily" @click="runManualDaily"><template #icon><Play :size="15" /></template>一键日常</NButton>
                  </template>
                  <NButton v-if="currentDailyResult" @click="dailyResultsOpen = true"><template #icon><ListChecks :size="15" /></template>日常结果</NButton>
                </template>
                <template v-if="page === 'activities' && activityClaimSupported">
                  <NButton v-if="activeLobby === 'activity'" :disabled="lobbyStopping" @click="stopLobby('activity')"><template #icon><Square :size="15" /></template>{{ lobbyStopping ? '正在停止领奖' : '停止领奖' }}</NButton>
                  <NButton v-else type="primary" :disabled="!canActivityClaim" @click="openActivityClaim()"><template #icon><CheckCheck :size="15" /></template>领取可用奖励</NButton>
                </template>
              </div>
            </section>

            <p v-if="(page === 'overview' || page === 'dailyDungeon') && currentDailyError" class="login-error" role="alert">{{ currentDailyError }}</p>
            <template v-if="page === 'overview'">
              <OverviewDashboard
                :account-count="accounts.length" :selected-account-count="selectedAccounts.length"
                :task-count="tasks.length" :selected-task-count="selected.size"
                :core="core" :protocol-count="contract.sendProtocols + contract.receiveProtocols" :checking-core="pending"
                :foreground-connected="!!loginState?.connected" :role-name="foregroundRoleLabel"
                :background-connections="batchState.rows.filter(row => row.connected).length" :batch-status="overviewBatchStatus"
                :refresh-allowed="!!canOverviewRefresh" :refreshing="overviewRefreshBusy" :refresh-stopping="overviewRefreshStopping"
                :has-refresh-result="!!currentRefreshReport" :refresh-error="!!currentRefreshReport?.error"
                :operation="overviewOperation" :latest="records[0]"
                @accounts="page = 'accounts'" @check-core="checkCore" @refresh="runOverviewRefresh"
                @stop-refresh="stopOverviewRefresh" @refresh-result="overviewRefreshOpen = true"
                @history="historyView = 'session'; page = 'history'"
              />
              <div class="overview-lists">
                <section class="account-section">
                  <div class="section-title"><h2>账号列表 <small v-if="accounts.length">{{ accounts.length }}</small></h2></div>
                  <NDataTable v-if="accounts.length" :columns="accountColumns" :data="accounts" :row-key="row => row.id" :checked-row-keys="accountKeys" :bordered="false" :size="dense ? 'small' : 'medium'" :scroll-x="650" @update:checked-row-keys="keys => accountKeys = keys as string[]" />
                  <div v-else class="empty-block account-empty"><Users :size="28" :stroke-width="1.2" /><strong>暂无已保存账号</strong><NButton size="small" type="primary" @click="page = 'accounts'"><template #icon><Users :size="15" /></template>管理账号</NButton></div>
                </section>
                <section class="overview-plans">
                  <div class="section-title"><h2>任务方案</h2><div class="heading-actions">
                    <NButton text :disabled="!canGapscan" @click="runGapscan"><template #icon><CheckCheck :size="15" /></template>查漏补缺</NButton>
                    <NButton text @click="page = 'tasks'">全部任务 <template #icon><ArrowUpRight :size="15" /></template></NButton>
                  </div></div>
                  <div class="category-summary">
                    <button v-for="group in overviewGroups" :key="group.name" @click="category = group.name; page = 'tasks'">
                      <span>{{ group.name }}</span><span>{{ group.selected }}<small> / {{ group.total }}</small><ChevronRight :size="14" /></span>
                    </button>
                  </div>
                </section>
              </div>
              <section class="overview-recent">
                <div class="section-title"><h2>最近会话记录</h2><History :size="16" /></div>
                <div v-if="!records.length" class="quiet-empty">暂无执行记录</div>
                <div v-else class="overview-recent-items">
                  <div v-for="record in records.slice(0, 3)" :key="record.id" class="recent-row">
                    <span class="status-dot" :class="record.state"></span><div><strong>{{ record.name }}</strong><p>{{ record.detail }}</p><small>{{ record.time }}</small></div>
                  </div>
                </div>
              </section>
            </template>

            <template v-else-if="page === 'tasks'">
              <section class="task-workspace">
                <div class="task-toolbar"><div class="segmented"><button :class="{ selected: activeView === 'all' }" @click="activeView = 'all'">全部任务 <span>{{ taskChoices.length }}</span></button><button :class="{ selected: activeView === 'selected' }" @click="activeView = 'selected'">已选择 <span>{{ selected.size }}</span></button></div>
                  <NCheckbox v-model:checked="onlyDefault" aria-label="只显示默认启用">只显示默认启用</NCheckbox>
                  <NInput v-model:value="query" clearable placeholder="搜索任务" :input-props="{ 'aria-label': '搜索任务名、键、分类或说明' }" class="task-search"><template #prefix><Search :size="15" /></template></NInput>
                </div>
                <div class="filterbar"><div class="category-tabs"><button v-for="name in categories" :key="name" :class="{ current: category === name }" @click="category = name">{{ name }}</button></div></div>
                <TaskBulkParameterPresets :tasks="visibleParameterTasks" :blocked="presetChangeBlocked" @record="appendRecord" />
                <div class="task-table-head"><NCheckbox :checked="hasAllVisible" :indeterminate="partialVisible" :disabled="!visibleBulkKeys.length" aria-label="选择当前任务" @update:checked="toggleVisible" /><span>任务名称</span><span>分类</span><span>执行状态</span><span></span></div>
                <div class="task-rows"><div v-for="task in mainTasks" :key="task.key" :data-task-key="task.key" class="task-row" :class="{ checked: selected.has(task.key) }" @contextmenu="taskMenu($event, task)">
                    <NCheckbox :checked="selected.has(task.key)" :disabled="isRetiredTask(task.key)" :aria-label="`选择${task.name}`" @update:checked="checked => toggleTask(task.key, checked)" /><button class="task-name" @click="detail = task"><strong>{{ task.name }}</strong><span>{{ task.description }}</span></button><span class="task-category">{{ task.category }}</span><span class="migration-state"><span class="status-dot" :class="{ muted: isRetiredTask(task.key) || !core?.executableTaskKeys.includes(task.key) }"></span>{{ isRetiredTask(task.key) ? '已停用' : core ? (core.executableTaskKeys.includes(task.key) ? '已接入' : '待迁移') : '未连接' }}</span><NButton quaternary circle :aria-label="`查看${task.name}`" :title="`查看${task.name}`" @click="detail = task"><template #icon><ChevronRight :size="16" /></template></NButton>
                  </div><NEmpty v-if="mainTasks.length === 0" description="没有匹配的任务" class="list-empty" /></div>
                <p v-if="taskError" class="login-error" role="alert">{{ taskError }}</p>
                <div class="task-footer">
                  <span>已选 <b>{{ selected.size }}</b> 项 <span class="footer-divider">/</span> 当前 {{ visibleTasks.length }} 项</span>
                  <div>
                    <NButton text :disabled="!visibleBulkKeys.length" @click="selected = invertTaskSelection(selected, visibleBulkKeys)">反选当前</NButton>
                    <NButton text @click="selected = toggleTaskSelection(selected, allBulkKeys, false)">清空普通任务</NButton>
                    <NButton :disabled="!selectionWritable || taskBusy" @click="saveSelection"><template #icon><Save :size="15" /></template>保存选择</NButton>
                    <NButton secondary @click="inspectPlan()"><template #icon><CheckCheck :size="15" /></template>检查所选</NButton>
                    <NButton v-if="taskBusy" @click="stopTask"><template #icon><Square :size="15" /></template>停止</NButton>
                    <template v-else>
                      <NButton secondary :disabled="!canRunVisibleTasks" @click="runVisibleTasks"><template #icon><Play :size="15" /></template>运行当前筛选</NButton>
                      <NButton type="primary" :disabled="!!manualSpendDraft || !canExecute(visibleCheckedRunKeys)" @click="runVisibleCheckedTasks"><template #icon><Play :size="15" /></template>执行所选</NButton>
                    </template>
                  </div>
                </div>
              </section>
            </template>

            <template v-else-if="page === 'dailyDungeon'">
              <section class="task-workspace" aria-label="日常副本大厅">
                <div class="dungeon-toolbar">
                  <span>{{ foregroundRoleLabel || '未连接角色' }}</span>
                  <div class="heading-actions">
                    <NButton v-if="activeLobby === 'dungeon'" :disabled="lobbyStopping" @click="stopLobby('dungeon')"><template #icon><Square :size="15" /></template>{{ lobbyStopping ? '正在停止' : '停止副本' }}</NButton>
                    <template v-else>
                      <NButton v-if="core?.gemShortcut === true" secondary :disabled="!canGemHunt" @click="openGemHunt"><template #icon><Search :size="15" /></template>宝石专杀</NButton>
                      <NButton v-if="core?.dailyPlus === true" secondary :disabled="!canRunDungeon(dungeonPlusKeys)" @click="runDungeonPlus"><template #icon><Play :size="15" /></template>日常 Plus</NButton>
                      <NButton secondary :disabled="!canRunDungeon(dungeonLadderKeys)" @click="runDungeon(dungeonLadderKeys)"><template #icon><Play :size="15" /></template>跨服天梯</NButton>
                      <NButton secondary :disabled="!canRunDungeon(visibleDungeonKeys)" @click="runDungeon(visibleDungeonKeys)">{{ dungeonFiltered ? '运行当前筛选' : '运行全部' }}</NButton>
                      <NButton type="primary" :disabled="!canRunDungeon(dungeonSelectedKeys)" @click="runDungeon(dungeonSelectedKeys)"><template #icon><Play :size="15" /></template>运行勾选项 ({{ dungeonSelectedKeys.length }})</NButton>
                    </template>
                  </div>
                </div>
                <div class="dungeon-filters">
                  <NSelect v-model:value="dungeonGroup" :options="dungeonGroupOptions" aria-label="副本分组" :disabled="taskBusy" />
                  <NInput v-model:value="dungeonSearch" clearable placeholder="搜索任务名称" :input-props="{ 'aria-label': '搜索副本任务' }" :disabled="taskBusy"><template #prefix><Search :size="15" /></template></NInput>
                  <span class="muted-label" aria-live="polite">{{ visibleDungeonKeys.length }} 项</span>
                </div>
                <p v-if="currentDungeonReport?.error || (activeLobby === 'dungeon' && taskError)" class="login-error" role="alert">{{ currentDungeonReport?.error || taskError }}</p>
                <p v-if="dungeonResult?.historyError" class="login-error" role="alert">{{ dungeonResult.historyError }}</p>
                <p v-if="dungeonResult?.remaining.length" class="history-remaining">未结清：{{ dungeonResult.remaining.map(key => tasks.find(task => task.key === key)?.name || key).join('、') }}</p>
                <TaskOutcome v-if="currentDungeonReport?.plus && dungeonOutcomes.has('reset_2day')" :outcome="dungeonOutcomes.get('reset_2day')!" />
                <section v-for="group in visibleDungeonGroups" :key="group.name" :aria-label="group.name" class="dungeon-group">
                  <div class="section-title"><h2>{{ group.name }}</h2></div>
                  <div v-for="task in group.tasks" :key="task.key" :data-dungeon-key="task.key" class="dungeon-row">
                    <NCheckbox :checked="dungeonSelection.has(task.key)" :disabled="taskBusy" :aria-label="`勾选${task.name}`" @update:checked="checked => setDungeonChecked(task.key, checked)" />
                    <button class="task-name" @click="detail = task"><strong>{{ task.name }}</strong><span>{{ task.description }}</span></button>
                    <NButton size="small" quaternary :aria-label="`运行${task.name}`" :title="`运行${task.name}`" :disabled="!canRunDungeon([task.key])" @click="runDungeon([task.key])"><template #icon><Play :size="16" /></template></NButton>
                    <TaskOutcome v-if="dungeonOutcomes.has(task.key)" class="dungeon-outcome" :outcome="dungeonOutcomes.get(task.key)!" />
                  </div>
                </section>
                <NEmpty v-if="!visibleDungeonKeys.length" description="没有匹配的任务" class="list-empty" />
              </section>
            </template>

            <template v-else-if="page === 'weeklyActivities'">
              <section class="task-workspace" aria-label="周活动任务">
                <div class="dungeon-toolbar">
                  <span>{{ loginState?.connected ? loginState.selected?.name : '未连接角色' }}</span>
                  <div class="heading-actions">
                    <NButton v-if="activeLobby === 'weekly'" :disabled="lobbyStopping" @click="stopLobby('weekly')"><template #icon><Square :size="15" /></template>{{ lobbyStopping ? '正在停止' : '停止周活动' }}</NButton>
                    <template v-else>
                      <NButton secondary :disabled="!canRunDungeon(visibleWeeklyKeys)" @click="runWeekly(visibleWeeklyKeys)">{{ weeklyFiltered ? '运行当前筛选' : '运行全部' }}</NButton>
                      <NButton type="primary" :disabled="!canRunDungeon(weeklySelectedKeys)" @click="runWeekly(weeklySelectedKeys)"><template #icon><Play :size="15" /></template>运行勾选项 ({{ weeklySelectedKeys.length }})</NButton>
                    </template>
                  </div>
                </div>
                <div class="dungeon-filters">
                  <NSelect v-model:value="weeklyPeriod" :options="weeklyPeriodOptions" aria-label="周活动周期" :disabled="taskBusy" />
                  <NInput v-model:value="weeklyQuery" clearable placeholder="搜索任务名称" :input-props="{ 'aria-label': '搜索周活动' }" :disabled="taskBusy"><template #prefix><Search :size="15" /></template></NInput>
                  <span class="muted-label" aria-live="polite">{{ visibleWeeklyCount }} 项</span>
                </div>
                <p v-if="currentWeeklyReport?.error || (activeLobby === 'weekly' && taskError)" class="login-error" role="alert">{{ currentWeeklyReport?.error || taskError }}</p>
                <p v-if="weeklyResult?.historyError" class="login-error" role="alert">{{ weeklyResult.historyError }}</p>
                <p v-if="weeklyResult?.remaining.length" class="history-remaining">未执行：{{ weeklyResult.remaining.map(key => tasks.find(task => task.key === key)?.name || key).join('、') }}</p>
                <section v-for="group in visibleWeeklyGroups" :key="group.period" :aria-label="group.name" :data-weekly-period="group.period" class="dungeon-group">
                  <div class="section-title"><h2>{{ group.name }}</h2></div>
                  <div v-for="task in group.tasks" :key="task.key" :data-weekly-key="task.key" class="dungeon-row">
                    <NCheckbox :checked="weeklySelection.has(task.key)" :disabled="taskBusy" :aria-label="`勾选${task.name}`" @update:checked="checked => setWeeklyChecked(task.key, checked)" />
                    <button class="task-name" @click="detail = task"><strong>{{ task.name }}</strong><span>{{ task.description }}</span></button>
                    <NButton size="small" quaternary :aria-label="`运行${task.name}`" :title="`运行${task.name}`" :disabled="!canRunDungeon([task.key])" @click="runWeekly([task.key])"><template #icon><Play :size="16" /></template></NButton>
                    <TaskOutcome v-if="weeklyOutcomes.has(task.key)" class="dungeon-outcome" :outcome="weeklyOutcomes.get(task.key)!" />
                  </div>
                </section>
                <NEmpty v-if="!visibleWeeklyCount" description="没有匹配的任务" class="list-empty" />
              </section>
            </template>

            <template v-else-if="page === 'gemOccupation' && core?.gemAutoOccupy === true">
              <GemOccupation :blocked="presetChangeBlocked" />
            </template>

            <template v-else-if="page === 'accounts'">
              <AccountsManager :selected="accountKeys" :tasks="selectedRunKeys" :enabled-tasks="core?.executableTaskKeys || []" :bulk-removal-blocked="presetChangeBlocked" :login-blocked="migrationBlocksChanges" :manual-daily="core?.manualDaily" :daily-refresh="dailyRefresh" :full-approval="fullApprovalEnabled" @daily-refresh="dailyRefreshOverride = $event" @selection="keys => accountKeys = keys" @role-connected="applyConnectedRole" @record="appendRecord" />
            </template>

            <template v-else-if="page === 'formation'">
              <FormationEditor :session="loginState" :blocked="taskBusy || activitiesBusy || batchState.active || batchState.holdsSessions || !!careRuntime.view.value?.owner || careRuntime.busy.value || !!migrationStatus?.busy || !!migrationStatus?.paused || !!migrationStatus?.restartRequired" @record="appendRecord" />
            </template>

            <template v-else-if="page === 'refine'">
              <HolyRefine :session="loginState" @record="appendRecord" />
            </template>

            <template v-else-if="page === 'schedule'">
              <SchedulePanel :migration-blocked="migrationBlocksChanges" @refresh-migration="refreshMigration" />
            </template>

            <template v-else-if="page === 'profile'">
              <PublicProfile :session="loginState" :blocked="taskBusy || activitiesBusy || batchState.active || batchState.holdsSessions || !!careRuntime.view.value?.owner || careRuntime.busy.value || !!migrationStatus?.busy || !!migrationStatus?.paused || !!migrationStatus?.restartRequired" />
            </template>

            <template v-else-if="page === 'care'">
              <CareSettings :migration-blocked="migrationBlocksChanges" :legacy-archive-blocked-reason="legacyArchiveBlockedReason" @refresh-migration="refreshMigration" @record="appendRecord" />
            </template>

            <template v-else-if="page === 'history'">
              <div class="history-view-switch segmented"><button :class="{selected:historyView==='saved'}" @click="historyView='saved'">任务历史</button><button :class="{selected:historyView==='legacy'}" @click="historyView='legacy'">旧版记录</button><button :class="{selected:historyView==='ledger'}" @click="historyView='ledger'">钻石账本</button><button :class="{selected:historyView==='session'}" @click="historyView='session'">本次会话</button></div>
              <ExecutionHistory v-if="historyView==='saved'" />
              <LegacyExecutionHistory v-else-if="historyView==='legacy'" :archive-blocked-reason="legacyArchiveBlockedReason" @refresh-migration="refreshMigration" />
              <DiamondLedger v-else-if="historyView==='ledger'" />
              <template v-else-if="historyView==='session'">
                <div class="section-title">
                  <h2>本次会话</h2>
                  <div class="heading-actions">
                    <NButton :disabled="exportingLog || !records.length" @click="clearSessionLog"><template #icon><Trash2 :size="15"/></template>清空日志</NButton>
                    <NButton :disabled="!native || exportingLog || !records.length" :loading="exportingLog" @click="exportSessionLog"><template #icon><Save :size="15"/></template>保存日志</NButton>
                  </div>
                </div>
                <p v-if="autoLogFailed" class="login-error" role="alert">会话日志自动保存失败，界面日志仍保留</p>
                <p v-if="exportError" class="login-error" role="alert">{{ exportError }}</p><p v-else-if="exportMessage" role="status">{{ exportMessage }}</p>
                <NDataTable :columns="historyColumns" :data="records" :row-key="row => row.id" :bordered="false" :scroll-x="650"><template #empty><div class="empty-block tall"><History :size="32" :stroke-width="1.2" /><strong>暂无执行记录</strong><span>当前会话尚无操作记录</span></div></template></NDataTable>
              </template>
            </template>

            <template v-else-if="page === 'activities'">
              <p v-if="currentActivityClaimReport?.error || (activeLobby === 'activity' && taskError)" class="login-error" role="alert">{{ currentActivityClaimReport?.error || taskError }}</p>
              <p v-if="currentActivityClaimReport?.batch?.historyError" class="login-error" role="alert">{{ currentActivityClaimReport.batch.historyError }}</p>
              <TaskOutcome v-for="outcome in currentActivityClaimReport?.batch?.results" :key="outcome.task" :outcome="outcome" />
              <ActivityOverview :snapshot="currentActivities" :busy="activitiesBusy" :connected="!!loginState?.connected" :error="activitiesError" :details="currentActivityDetails" :detail-errors="currentActivityDetailErrors" :detail-busy-bid="activityDetailBusyBid" :count-busy="countJob!==null" :stop-id="activityStopId" :claim-supported="activityClaimSupported" :claim-enabled="canActivityClaim && !currentActivityClaim" :auto-discovery="activityDiscoveryEnabled" :discovery-disabled="!settingsLoaded || settingsBusy || !!migrationStatus?.busy || !!migrationStatus?.paused || !!migrationStatus?.restartRequired" :discovery-error="activityDiscoveryError" @discovery="setActivityDiscovery" @claim="openActivityClaim" @count="countActivityDetails" @detail="loadActivityDetail" @refresh="loadActivities(true, $event)" @stop="stopActivity" />
            </template>

            <template v-else-if="page === 'settings'">
              <WorkspaceSettings :daily-preset-blocked="presetChangeBlocked" :can-run-preset="canRunDailyPreset" :preset-run-error="presetRunError"
                :migration-blocked="migrationBlocksChanges" :android="isAndroid" :full-approval-busy="fullApprovalBusy" @toggle-full-approval="toggleFullApproval" @run-preset="runDailyPreset" @open-transfer="dataTransfer?.focusImport()" @record="appendRecord" />
              <DesktopSettings :migration-blocked="migrationBlocksChanges" />
              <ApplicationTools />
              <EnvironmentSelfcheck />
              <DataTransfer ref="dataTransfer" :busy-operations="taskBusy || activitiesBusy || batchState.active || batchState.holdsSessions || !!loginState?.connected || !!careRuntime.view.value?.owner || careRuntime.busy.value" :migration-status="migrationStatus" :status-ready="migrationStatusReady" :status-error="migrationStatusError" :refresh-status="refreshMigration" @invalidate-status="invalidateMigration" @record="appendRecord" />
              <div ref="updateSection" tabindex="-1" role="group" aria-label="更新操作">
                <DesktopUpdates :updater="updater" :current-version="core?.version" :migration-blocked="migrationBlocksChanges" />
              </div>
              <LicenseStatus />
              <div class="settings-section"><h2>版本与内核</h2><dl class="details-list"><div><dt>工作台版本</dt><dd>0.2.0-dev</dd></div><div><dt>运行环境</dt><dd>{{ native ? 'Tauri 2' : '浏览器预览' }}</dd></div><div><dt>任务执行</dt><dd>{{ core ? `${core.executableTasks} 项已接入` : '未连接内核' }}</dd></div></dl><NButton secondary :loading="pending" @click="checkCore"><template #icon><Cpu :size="16" /></template>检查 Rust 内核</NButton></div>
            </template>
          </main>
          <footer class="statusbar"><span><span class="status-dot" :class="{ muted: !taskBusy && !activitiesBusy && !batchState.active }"></span>{{ batchState.stopping ? '多账号正在收尾' : batchState.active ? '多账号执行中' : taskBusy ? '任务执行中' : activitiesBusy ? '活动预取中' : '无运行任务' }}</span><span v-if="advancedNotice" role="status">高级模式已开启</span><span v-else>{{ native ? '本地桌面' : 'Web 预览' }}<span class="footer-divider">·</span>{{ buildLabel }}</span></footer>
        </div>
      </div>

      <NModal v-if="currentActivityClaim" :show="true" preset="card" :title="currentActivityClaim.scope?.target.kind === 'tier' ? '领取活动档位' : '领取可用奖励'" class="account-editor" :closable="!activityClaimReading" :mask-closable="!activityClaimReading" :close-on-esc="!activityClaimReading" @update:show="show => { if (!show && !activityClaimReading) activityClaimDraft = null }">
        <p class="account-remove-label">{{ currentActivityClaim.role.name }} · {{ currentActivityClaim.role.serverId }}</p>
        <p v-if="currentActivityClaim.scope" class="batch-plan">{{ currentActivityClaim.scope.title }}</p>
        <p v-if="activityClaimReading" role="status">正在读取可领取的活动奖励</p>
        <p v-else-if="currentActivityClaim.error" class="login-error" role="alert">{{ currentActivityClaim.error }}</p>
        <template v-else-if="currentActivityClaim.preview">
          <p v-if="currentActivityClaim.preview.previewOnly" class="batch-plan">只查看，未领取。</p>
          <p v-if="!currentActivityClaim.preview.rows.length">当前没有可领取的活动奖励。</p>
          <ul v-else class="activity-claim-rows">
            <li v-for="row in currentActivityClaim.preview.rows" :key="row.bid">
              {{ row.title }}（{{ row.bid }}） · {{ row.aim == null ? `${row.available} 项` : `档位 ${row.aim}` }}
              <div v-if="row.condition">{{ row.condition }}</div>
              <div v-if="row.rewards?.length">{{ row.rewards.map(item=>`${item.name} × ${item.num.toLocaleString()}`).join('、') }}</div>
            </li>
          </ul>
        </template>
        <div class="account-editor-footer">
          <NButton v-if="activityClaimReading" :key="activityClaimStopId ?? ''" :data-request-id="activityClaimStopId" :disabled="!activityClaimStopId" @click="stopActivityClaimPreview"><template #icon><Square :size="15" /></template>停止预览</NButton>
          <template v-else>
            <NButton @click="activityClaimDraft = null">{{ currentActivityClaim.preview?.token ? '取消' : '关闭' }}</NButton>
            <NButton v-if="currentActivityClaim.preview?.token && !currentActivityClaim.preview.previewOnly" :key="currentActivityClaim.id" :data-preview-id="currentActivityClaim.id" type="primary" :disabled="!canConfirmActivityClaim" @click="confirmActivityClaim"><template #icon><CheckCheck :size="15" /></template>确认领奖</NButton>
          </template>
        </div>
      </NModal>

      <NModal v-if="gemHuntDraft" :show="!!currentGemHunt" preset="card" title="宝石专杀" class="account-editor" @update:show="show => { if (!show) gemHuntDraft = null }">
        <p class="account-remove-label">{{ gemHuntDraft.role.name }} · {{ gemHuntDraft.role.serverId }}</p>
        <div class="account-editor-form">
          <label>精确目标名字<NInput v-model:value="gemHuntDraft.target" :input-props="{ 'aria-label': '精确目标名字' }" /></label>
          <label v-if="gemHuntTarget">目标剩余占坑时间阈值（小时）<NInputNumber v-model:value="gemHuntDraft.hours" :min="0" :max="24" :step="0.5" :input-props="{ 'aria-label': '目标剩余占坑时间阈值（小时）' }" /></label>
        </div>
        <p v-if="!gemHuntTargetValid" class="login-error" role="alert">目标名字不能超过 128 个字符或包含控制字符。</p>
        <p v-else-if="gemHuntTarget && gemHuntCutoff === null" class="login-error" role="alert">截止小时数须大于 0 且不超过 24。</p>
        <div class="account-editor-footer">
          <NButton @click="gemHuntDraft = null">取消</NButton>
          <NButton type="primary" :disabled="!currentGemHunt || !gemHuntTargetValid || gemHuntCutoff === null" @click="confirmGemHunt"><template #icon><Play :size="15" /></template>{{ gemHuntTarget ? '开始专杀' : '开始普通占坑与掠夺' }}</NButton>
        </div>
      </NModal>

      <NDrawer v-if="currentDailyResult" :show="dailyResultsOpen" width="min(480px, 100vw)" @update:show="show => dailyResultsOpen = show">
        <NDrawerContent :title="`日常结果 · ${currentDailyResult.role.name}`" closable>
          <p v-if="currentDailyResult.stopReason" class="login-error" role="alert">{{ currentDailyResult.stopReason }}</p>
          <section v-for="(row,index) in currentDailyResult.results" :key="`${row.task}-${index}`" class="history-outcome"><h2>{{ tasks.find(task => task.key === row.task)?.name || row.task }}</h2><TaskOutcome :outcome="row" manual-daily /></section>
          <p v-if="currentDailyResult.remaining.length" class="history-remaining">未结清：{{ currentDailyResult.remaining.map(key => tasks.find(task => task.key === key)?.name || key).join('、') }}</p>
          <p v-if="currentDailyResult.historyError" class="login-error" role="alert">{{ currentDailyResult.historyError }}</p>
        </NDrawerContent>
      </NDrawer>

      <NDrawer :show="overviewRefreshOpen && !!currentRefreshReport" width="min(480px, 100vw)" @update:show="show => overviewRefreshOpen = show">
        <NDrawerContent v-if="currentRefreshReport" :title="`资源/背包 · ${currentRefreshReport.scope.role.name}`" closable>
          <div class="history-view-switch segmented" aria-label="资源查询结果">
            <button :class="{ selected: overviewRefreshTab === 'resources' }" :aria-pressed="overviewRefreshTab === 'resources'" @click="overviewRefreshTab = 'resources'">资源面板</button>
            <button :class="{ selected: overviewRefreshTab === 'bag' }" :aria-pressed="overviewRefreshTab === 'bag'" @click="overviewRefreshTab = 'bag'">背包道具</button>
          </div>
          <p v-if="currentRefreshReport.error" class="login-error" role="alert">{{ currentRefreshReport.error }}</p>
          <p v-if="currentRefreshReport.batch?.historyError" class="login-error" role="alert">{{ currentRefreshReport.batch.historyError }}</p>
          <template v-if="overviewRefreshTab === 'resources'">
            <TaskResources v-if="refreshedResources" :snapshot="refreshedResources" />
            <NEmpty v-else :description="currentRefreshReport.batch?.remaining.includes('resources') ? '资源面板未执行' : '本次没有可显示的资源结果'" />
          </template>
          <template v-else>
            <TaskInventory v-if="refreshedInventory" :snapshot="refreshedInventory" />
            <NEmpty v-else :description="currentRefreshReport.batch?.remaining.includes('bag') ? '背包未执行' : '本次没有可显示的背包结果'" />
          </template>
        </NDrawerContent>
      </NDrawer>

      <NDrawer :key="detail?.key ?? 'closed'" :show="detail !== null" width="min(420px, 100vw)" placement="right" @update:show="show => { if (!show) detail = null }">
        <NDrawerContent :title="detail?.name" closable>
          <template v-if="detail">
            <NTag :bordered="false" size="small">{{ detail.category }}</NTag>
            <p class="task-description">{{ detail.description || '暂无任务说明' }}</p>
            <dl class="details-list"><div><dt>当前选择</dt><dd>{{ selected.has(detail.key) ? '已选择' : '未选择' }}</dd></div><div><dt>Rust 执行</dt><dd>{{ isRetiredTask(detail.key) ? '已停用' : core?.executableTaskKeys.includes(detail.key) ? '已接入' : '待迁移' }}</dd></div></dl>
            <NCheckbox v-if="!isRetiredTask(detail.key)" :checked="selected.has(detail.key)" @update:checked="value => detail && toggleTask(detail.key, value)">加入当前方案</NCheckbox>
            <TaskResources v-if="detail.key === 'resources' && currentResources" :snapshot="currentResources" />
            <TaskOutcome v-if="detailOutcome" :outcome="detailOutcome" />
            <TaskInventory v-if="detail.key==='bag' && currentInventory" :snapshot="currentInventory" />
            <p v-if="taskError" class="login-error" role="alert">{{ taskError }}</p>
            <NButton v-if="(dungeonDetail || weeklyDetail) && detail.key === 'guildsecret' && settingsState.taskSource === 'local' && core?.executableTaskKeys.includes(detail.key)" secondary
              :disabled="!canOpenGuildsecret || !!manualSpendDraft" @click="openGuildsecret">
              <template #icon><Play :size="15" /></template>开启公会秘境
            </NButton>
            <TaskParameters v-if="!isRetiredTask(detail.key)" :task-key="detail.key" :session="loginState" :editor-owner="page" :migration-blocked="migrationBlocksChanges" :query-blocked="taskBusy || activitiesBusy || batchState.active || batchState.stopping || batchState.holdsSessions || migrationBlocksChanges" @record="appendRecord" @shop-pending="shopEditorPending=$event">
              <template v-if="detail.key === 'blackshop'" #save-action="{ save, writable }">
                <NButton secondary :disabled="!writable || savingAndRunningBlackshop || !canStartBlackshop()" @click="saveAndRunBlackshop(save)"><template #icon><Play :size="15" /></template>保存并执行</NButton>
              </template>
            </TaskParameters>
            <GiftCodePreview v-if="detail.key === 'giftcode'" />
          </template>
          <template #footer>
            <NButton secondary @click="detail && inspectPlan([detail.key])">单项检查</NButton>
            <NButton v-if="taskBusy" @click="stopTask"><template #icon><Square :size="15" /></template>停止</NButton>
            <NButton v-else type="primary" :disabled="!detail || shopEditorPending || !!manualSpendDraft || !(dungeonDetail || weeklyDetail ? canRunDungeon([detail.key]) : canExecute([detail.key]))" @click="detail && (dungeonDetail ? runDungeon([detail.key]) : weeklyDetail ? runWeekly([detail.key]) : requestManualTasks([detail.key]))"><template #icon><Play :size="15" /></template>单独执行</NButton>
          </template>
        </NDrawerContent>
      </NDrawer>
      <ManualSpendingConfirm v-if="manualSpendDraft?.preview" :key="manualSpendDraft.id" :confirmation-id="manualSpendDraft.id"
        :items="manualSpendDraft.preview.items"
        :scope="`${manualSpendDraft.scope.role.name} · ${manualSpendDraft.scope.role.serverId}`"
        @confirm="confirmManualSpending" @cancel="manualSpendDraft = null" />
    </NDialogProvider></NMessageProvider>
  </NConfigProvider>
</template>

<style scoped>
.daily-refresh-option {
  align-self: center;
  white-space: nowrap;
}
</style>
