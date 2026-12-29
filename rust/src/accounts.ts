import { ref } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import type { AccountStoreSnapshot, SavedAccount } from './types'

export const accountStore = ref<AccountStoreSnapshot>({ revision: null, accounts: [] })
export const accountStoreError = ref('')
export const channelChoices = [
  { label: 'Plus18', value: 'gjx' }, { label: '绝区女神', value: 'h365' }, { label: '老司机', value: 'lsj' },
  { label: 'OP18', value: 'jgg' }, { label: 'GK', value: 'gk' }, { label: 'Erolabs', value: 'erolabs' },
  { label: 'JoysGames', value: 'jsgame' }, { label: 'G18', value: 'g18' }, { label: '女神魅之章', value: 'xigu' },
]
export const channelLabel = (value: string) => channelChoices.find(row => row.value === value)?.label || value
let readGeneration = 0
export function applyAccountSnapshot(snapshot: AccountStoreSnapshot) { readGeneration++; accountStore.value = snapshot; accountStoreError.value = '' }
export async function refreshAccountStore() {
  if (!isTauri()) return
  const token = ++readGeneration
  try {
    const snapshot = await invoke<AccountStoreSnapshot>('saved_accounts')
    if (token === readGeneration) applyAccountSnapshot(snapshot)
  } catch (cause) {
    if (token === readGeneration) accountStoreError.value = typeof cause === 'string' ? cause : '账号库读取失败'
  }
}
export function accountLabel(row: SavedAccount) { return row.primaryRole?.name || row.note || row.account }
