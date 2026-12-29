import { ref, toRaw } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import type { Channel } from './types'
import contract from '../data/settings-contract.json'
import stonedunLocalPaid from '../data/stonedun-local-paid-field.json'
import guildbossLocalPaid from '../data/guildboss-local-paid-field.json'
import towerLocalPaid from '../data/tower-local-paid-field.json'
import giftCodeDirectory from '../data/giftcode-directory-field.json'
import catalog from '../data/tasks.json'

export interface WorkspaceSettings { dense: boolean; autoReconnect: boolean; fullApproval?: boolean }
export interface TaskField { name: string; label: string; kind: string; default: unknown; min?: number; max?: number; options?: { value: string | number; label: string }[] }
export interface TaskParameterSpec { title: string; fields: TaskField[] }
export interface SettingsSnapshot {
  revision: string | null; workspace: WorkspaceSettings; selected: string[]; params: Record<string, Record<string, unknown>>
  firstLegacyAttach?: boolean
  taskSource?: 'local' | 'legacy'
  activityDiscoveryEnabled?: boolean
  lastLoginName?: string
  defaultLoginChannel?: Channel
  batchConcurrency?: number
  care: Record<string, unknown>; presets: Record<string, { name: string; tasks: string[]; params: Record<string, Record<string, unknown>> }>; issues: string[]
  dailyPresetUndo?: { name: string; changedTasks: number } | null
}
export const parameterSpecs: Record<string, TaskParameterSpec> = {
  ...contract.params as Record<string, TaskParameterSpec>,
  stonedun: { ...contract.params.stonedun, fields: [...contract.params.stonedun.fields, stonedunLocalPaid] },
  guildboss: { ...contract.params.guildboss, fields: [...contract.params.guildboss.fields, guildbossLocalPaid] },
  tower: { ...contract.params.tower, fields: [...contract.params.tower.fields, towerLocalPaid] },
  giftcode: { ...contract.params.giftcode, fields: [...contract.params.giftcode.fields, giftCodeDirectory] },
}
export const isDirectLocalPaidField = (task: string, field: string) =>
  field === 'allow_local_paid' && (task === 'guildboss' || task === 'tower')
export const isRetiredParameter = (task: string, field: string) =>
  task === 'guildrace' || (task === 'guildboss' && field === 'race_sweep')
export const settingsState = ref<SettingsSnapshot>({
  revision: null, workspace: { dense: true, autoReconnect: true },
  batchConcurrency: 12,
  selected: catalog.filter(task => task.selectedByDefault).map(task => task.key),
  params: Object.fromEntries(Object.entries(parameterSpecs).map(([key, spec]) => [key, Object.fromEntries(spec.fields.map(field => [field.name, field.default]))])),
  care: structuredClone(contract.careDefaults), presets: contract.presets, issues: [],
})
export const settingsError = ref('')
export const settingsLoaded = ref(false)
export const settingsBusy = ref(false)
export function normalizeSettings(snapshot: SettingsSnapshot): SettingsSnapshot {
  return {
    ...snapshot,
    workspace: {
      ...snapshot.workspace,
      fullApproval: snapshot.workspace?.fullApproval === true,
    },
  }
}
export function cloneSettings<T>(value: T): T {
  const raw = toRaw(value)
  if (Array.isArray(raw)) return raw.map(item => cloneSettings(item)) as T
  if (raw !== null && typeof raw === 'object' && (Object.getPrototypeOf(raw) === Object.prototype || Object.getPrototypeOf(raw) === null)) {
    return Object.fromEntries(Object.entries(raw).map(([key, item]) => [key, cloneSettings(item)])) as T
  }
  return structuredClone(raw)
}
let readGeneration = 0
export function applySettings(snapshot: SettingsSnapshot) { readGeneration++; settingsState.value = snapshot; settingsError.value = ''; settingsLoaded.value = true }
export function applySavedSettings(snapshot: SettingsSnapshot, sourceRevision: string | null) {
  const current = settingsState.value.revision
  if (current !== sourceRevision && current !== snapshot.revision) throw '设置已更新，已保留当前版本'
  applySettings(snapshot)
}
export async function loadSettings(current = () => true) {
  if (!isTauri()) return
  const token = ++readGeneration
  try {
    const snapshot = await invoke<SettingsSnapshot>('workspace_settings')
    if (token === readGeneration && current()) applySettings(snapshot)
  } catch (cause) {
    if (token !== readGeneration || !current()) return
    settingsError.value = typeof cause === 'string' ? cause : '设置读取失败'; settingsLoaded.value = false
  }
}
export async function saveWorkspace(workspace: WorkspaceSettings, selected: string[]) {
  if (!isTauri() || !settingsLoaded.value || settingsBusy.value) throw new Error('设置尚未就绪')
  settingsBusy.value = true
  const revision = settingsState.value.revision
  const payload = workspace.fullApproval === undefined && settingsState.value.workspace.fullApproval === true
    ? { ...workspace, fullApproval: true }
    : workspace
  try {
    const snapshot = await invoke<SettingsSnapshot>('save_workspace_settings', { revision, workspace: payload, selected })
    applySavedSettings(snapshot, revision)
  } finally { settingsBusy.value = false }
}
export async function setFullApproval(enabled: boolean, revision: string | null): Promise<SettingsSnapshot> {
  if (!isTauri()) throw new Error('当前环境不支持修改完全审批模式')
  if (settingsBusy.value) throw new Error('设置正在保存，请稍候')
  settingsBusy.value = true
  try {
    const snapshot = await invoke<SettingsSnapshot>('set_full_approval', { enabled, revision })
    const normalized = normalizeSettings(snapshot)
    applySavedSettings(normalized, revision)
    return normalizeSettings(settingsState.value)
  } finally { settingsBusy.value = false }
}
export async function saveActivityDiscovery(enabled: boolean) {
  if (!isTauri() || !settingsLoaded.value || settingsBusy.value) throw new Error('设置尚未就绪')
  settingsBusy.value = true
  const revision = settingsState.value.revision
  try {
    const snapshot = await invoke<SettingsSnapshot>('save_activity_discovery_enabled', { revision, enabled })
    if (snapshot?.activityDiscoveryEnabled !== enabled) throw new Error('活动设置未确认')
    applySavedSettings(snapshot, revision)
  } finally { settingsBusy.value = false }
}
