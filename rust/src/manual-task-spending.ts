import { invoke } from '@tauri-apps/api/core'
import { guildsecretBoss } from './guildsecret-bosses'

export interface ManualTaskSpendItem {
  key: string; estimatedDiamonds: number | null; guildBossId?: number; guildVitality?: number
}
export interface ManualTaskSpendPreview { items: ManualTaskSpendItem[]; token: string | null }
export interface ManualForegroundSpendInput {
  kind: 'foreground'; keys: string[]; generation: number; rid: number; serverId: string; revision: string | null
  presetKey?: string
}
export interface ManualBatchSpendInput {
  kind: 'batch'; keys: string[]; ids: string[]; accountRevision: string | null; settingsRevision: string | null; concurrency: number
}

export const hasManualSpendCandidate = (keys: string[]) => keys.some(key => key === 'recruit' || key === 'helper')

function validSpendItem(row: ManualTaskSpendItem, input: ManualForegroundSpendInput | ManualBatchSpendInput) {
  if (!row || !input.keys.includes(row.key)) return false
  if (row.key === 'guildsecret' || row.guildBossId !== undefined || row.guildVitality !== undefined) {
    const boss = guildsecretBoss(row.guildBossId)
    return input.kind === 'foreground' && input.keys.length === 1 && row.key === 'guildsecret'
      && !!boss && row.guildVitality === boss.cost && row.estimatedDiamonds === null
  }
  return row.estimatedDiamonds === null || Number.isSafeInteger(row.estimatedDiamonds) && row.estimatedDiamonds > 0
}

export async function previewManualSpending(input: ManualForegroundSpendInput | ManualBatchSpendInput): Promise<ManualTaskSpendPreview> {
  const reply = await invoke<ManualTaskSpendPreview>('preview_manual_task_spending', { input })
  const ordered = input.kind === 'foreground' && !!input.presetKey
  const allowed = new Map<string, number>()
  for (const key of input.keys) allowed.set(key, ordered ? (allowed.get(key) ?? 0) + 1 : 1)
  if (!reply || !Array.isArray(reply.items)
    || (reply.items.length ? typeof reply.token !== 'string' || !reply.token : reply.token !== null)
    || reply.items.some(row => {
      if (!validSpendItem(row, input)) return true
      const remaining = allowed.get(row.key) ?? 0
      allowed.set(row.key, remaining - 1)
      return remaining < 1
    })) {
    throw new Error('Invalid spending preview')
  }
  return reply
}
