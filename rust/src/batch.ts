import { ref } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import type { AccountBatchSnapshot, AccountBatchStatus, AccountBatchMode, SavedAccount } from './types'

export const batchState = ref<AccountBatchSnapshot>({runId:null,mode:null,active:false,stopping:false,holdsSessions:false,concurrency:12,keys:[],rows:[]})
export const batchError = ref('')
export const batchBusy = ref(false)
export const gemOccupationRunId = ref<string | null>(null)
let revision = 0
let polling = false
export const batchLabels:Record<AccountBatchStatus,string> = {
  queued:'等待中',connecting:'登录中',running:'执行中',connected:'已连接',completed:'已结束',
  incomplete:'有待办',pending:'结果待核实',failed:'失败',cancelled:'已停止',disconnected:'已断开',
}
export const batchPhases:Record<string,string> = {
  checkingPolicy:'检查版本与授权',authenticating:'渠道登录',loadingDirectory:'读取区服目录',
  queryingRoles:'核验绑定角色',enteringRole:'进入角色',runningTask:'执行任务',
}
export function accountBatchIssue(accounts:SavedAccount[], ids:string[]):string {
  if (!ids.length) return '未选择账号'
  if (new Set(ids).size !== ids.length) return '账号选择重复'
  const roles = new Set<string>()
  for (const id of ids) {
    const row = accounts.find(row=>row.id===id)
    if (!row) return '账号已变化'
    const label = row.primaryRole?.name || row.note || row.account
    if (!row.enabled) return `${label}：已停用`
    if (!row.hasPassword) return `${label}：缺少密码`
    if (!row.primaryRole) return `${label}：未绑定托管角色`
    const key = JSON.stringify([row.primaryRole.serverId, row.primaryRole.rid])
    if (roles.has(key)) return `${label}：多个所选账号绑定了同一角色，请只选择一个`
    roles.add(key)
  }
  return ''
}
export function manualDailyAccounts(accounts: SavedAccount[]): SavedAccount[] {
  const seen = new Set<string>()
  return accounts.filter(row => {
    if (!row.enabled || seen.has(row.account)) return false
    seen.add(row.account)
    return true
  })
}
export async function refreshBatch() {
  if (!isTauri() || polling || batchBusy.value) return
  polling = true
  const current = revision
  try {
    const snapshot = await invoke<AccountBatchSnapshot>('account_batch_snapshot')
    if (revision === current) batchState.value = snapshot
  } catch { /* Explicit commands retain their own errors. */ }
  finally { polling = false }
}
async function command(name:string, args:Record<string,unknown>, received?: (value:unknown)=>void) {
  if (!isTauri() || batchBusy.value) return false
  batchBusy.value = true; batchError.value = ''; revision++
  try { const value = await invoke(name,args); received?.(value); return true }
  catch(cause) { batchError.value = typeof cause==='string'?cause:'批次操作未完成'; return false }
  finally {
    const current = revision
    try {
      const snapshot = await invoke<AccountBatchSnapshot>('account_batch_snapshot')
      if (revision === current) batchState.value = snapshot
    } catch { /* The previous snapshot remains until the next successful poll. */ }
    batchBusy.value = false
  }
}
export async function startBatch(ids:string[],accountRevision:string|null,settingsRevision:string|null,mode:AccountBatchMode,concurrency:number,keys:string[],spendToken?:string) {
  await command('start_account_batch',{input:{ids,accountRevision,settingsRevision,mode,concurrency,keys:mode==='tasks'?keys:[],
    ...(mode==='tasks' && spendToken ? { spendToken } : {})}})
}
export async function startManualDailyBatch(input: {
  accountRevision: string | null; settingsRevision: string | null; dispatchRefreshDiamonds: boolean; concurrency: number
}) {
  await command('start_manual_daily_batch', input)
}
export async function startGemOccupationBatch(input: {
  ids: string[]; accountRevision: string | null; settingsRevision: string | null
  dryRun: boolean; vipGate: number; buy: boolean; maxBuy: number
}) {
  let runId: string | null = null
  await command('start_auto_gem_batch', { input }, value => {
    if (typeof value === 'string' && value.length > 0) {
      runId = value
      gemOccupationRunId.value = value
    }
  })
  return runId
}
export function startCareReadRecovery(input: {
  accountId: string; originalBatch: string
  accountRevision: string; settingsRevision: string; runtimeRevision: string
}) {
  return command('start_care_read_recovery', { input })
}
export async function stopBatch() {
  return batchState.value.runId
    ? command('stop_account_batch',{runId:batchState.value.runId})
    : false
}
export async function disconnectBatch() {
  return batchState.value.runId
    ? command('disconnect_account_batch',{runId:batchState.value.runId})
    : false
}
