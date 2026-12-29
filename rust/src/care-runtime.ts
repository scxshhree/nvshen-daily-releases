import { computed, readonly, ref } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import type { SavedAccount } from './types'

export interface CareOwner {
  id: string; phase: string; stopping: boolean; completedRounds: number
  lastRunId: string | null; nextAt: number | null; error: string | null
}
export interface CareRole {
  account: SavedAccount; profileKey: string | null; profileScope: 'global' | 'role'
  effectiveProfile: Record<string, unknown> | null; runtime: Record<string, unknown> | null; blockers: string[]
}
export interface CareReadRecoveryRole {
  accountId: string; account: string; channel: SavedAccount['channel']
  role: NonNullable<SavedAccount['primaryRole']>
}
export interface CareReadRecoveryOption extends CareReadRecoveryRole {
  originalBatch: string
}
export const careLegacyKinds = {
  daily: '日常',
  maintenance: '挂机与派遣',
  goldtouch: '免费点金',
  gem: '宝石秘境',
  interstellar: '星际开拓',
  labyrinth: '陨落迷宫',
} as const
export type CareLegacyKind = keyof typeof careLegacyKinds
export interface CareLegacyOption extends CareReadRecoveryRole {
  kinds: CareLegacyKind[]
}
export interface CareReadRecoveryOptions {
  accountRevision: string | null; settingsRevision: string | null; runtimeRevision: string | null
  options: CareReadRecoveryOption[]
  legacyOptions?: CareLegacyOption[]
}
export interface CareView {
  storeReadable: boolean; readError: string | null
  observation: number; accountRevision: string | null; settingsRevision: string | null; runtimeRevision: string | null
  globalProfile: Record<string, unknown> | null; runtimeEnabled: boolean | null; pendingId: string | null
  runtime: Record<string, unknown> | null; roles: CareRole[]; owner: CareOwner | null; blockers: string[]
  dailyNativeKeys: string[]; dailyDeferredKeys: string[]; dailyFinalizationAvailable: boolean
  legacyReconciliationAvailable?: boolean
}
type Call = <T>(command: string, args?: Record<string, unknown>) => Promise<T>

function message(cause: unknown, fallback: string) { return typeof cause === 'string' ? cause : fallback }
function checked(value: CareView): CareView {
  if (!value || !Number.isSafeInteger(value.observation) || value.observation < 1
    || !Array.isArray(value.roles) || !Array.isArray(value.blockers)
    || !Array.isArray(value.dailyNativeKeys) || !Array.isArray(value.dailyDeferredKeys)
    || typeof value.storeReadable !== 'boolean'
    || (value.storeReadable ? typeof value.runtimeEnabled !== 'boolean' : value.runtimeEnabled !== null)
    || !('owner' in value)) throw new Error('invalid caretaker snapshot')
  return value
}

export function createCareRuntime(call: Call = invoke, native: () => boolean = isTauri) {
  const view = ref<CareView | null>(null)
  const loaded = ref(false), busy = ref(false), loading = ref(false)
  const loadError = ref(''), actionError = ref('')
  let trayAction=false
  let epoch = 0, ticket = 0, newestRead = 0, polling = false
  let subscribers = 0, timer: ReturnType<typeof setInterval> | undefined
  const canStart = computed(() => native() && loaded.value && !busy.value && !loading.value
    && !!view.value && !view.value.owner && view.value.roles.length > 0 && view.value.blockers.length === 0)

  async function refresh(): Promise<boolean> {
    if (!native()) { loaded.value = false; return false }
    const observedEpoch = epoch, read = ++ticket
    loading.value = true
    try {
      const result = checked(await call<CareView>('care_snapshot'))
      if (observedEpoch !== epoch) return false
      if (!view.value || result.observation > view.value.observation) {
        view.value = result; loaded.value = result.storeReadable; loadError.value = result.readError || ''; newestRead = Math.max(newestRead, read)
      }
      return true
    } catch (cause) {
      if (observedEpoch === epoch && read >= newestRead) {
        loadError.value = message(cause, '托管状态读取失败'); loaded.value = false; newestRead = read
      }
      return false
    } finally { if (observedEpoch === epoch && read === ticket) loading.value = false }
  }

  async function start(): Promise<boolean> {
    if (!canStart.value || !view.value) return false
    const original = view.value
    const action = ++epoch
    busy.value = true; actionError.value = ''; loading.value = false
    let success = false
    try {
      await call<string>('start_care', { input: {
        accountRevision: original.accountRevision, settingsRevision: original.settingsRevision, runtimeRevision: original.runtimeRevision,
      } })
      success = true
    } catch (cause) {
      if (action === epoch) actionError.value = message(cause, '托管启动未完成，请重新读取状态')
    } finally {
      if (action === epoch) { await refresh(); busy.value = false }
    }
    return success
  }

  async function stop(): Promise<boolean> {
    if (!native() || busy.value || !view.value || (!view.value.owner && !view.value.runtimeEnabled)) return false
    const original = view.value
    const action = ++epoch
    busy.value = true; actionError.value = ''; loading.value = false
    let success = false
    try {
      await call<void>('stop_care', { input: original.owner
        ? { target: 'owner', id: original.owner.id }
        : { target: 'storedIntent', runtimeRevision: original.runtimeRevision } })
      success = true
    } catch (cause) {
      if (action === epoch) actionError.value = message(cause, '托管停止未完成，可按原ID重试')
    } finally {
      if (action === epoch) { await refresh(); busy.value = false }
    }
    return success
  }

  async function requestFromTray(enabled?:boolean):Promise<boolean>{
    if(!native()||trayAction||busy.value)return false
    trayAction=true
    try{
      if(!await refresh())return false
      const desired=enabled??!(view.value?.owner||view.value?.runtimeEnabled)
      if(desired){if(view.value?.owner)return true;return await start()}
      if(!view.value?.owner&&!view.value?.runtimeEnabled)return true
      return await stop()
    }finally{trayAction=false}
  }

  function attach() {
    subscribers++
    if (subscribers === 1 && native()) {
      void refresh()
      timer = setInterval(() => {
        if (!trayAction && !polling && !busy.value && !loading.value) {
          polling = true; void refresh().finally(() => { polling = false })
        }
      }, 1500)
    }
    let attached = true
    return () => {
      if (!attached) return
      attached = false; subscribers--
      if (subscribers === 0 && timer) { clearInterval(timer); timer = undefined }
      // Unmount only releases observation. The native owner and its ID remain intact.
    }
  }
  return { view: readonly(view), loaded: readonly(loaded), busy: readonly(busy), loading: readonly(loading),
    loadError: readonly(loadError), actionError: readonly(actionError), canStart, refresh, start, stop, requestFromTray, attach }
}

export const careRuntime = createCareRuntime()
