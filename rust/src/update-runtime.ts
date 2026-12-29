import { shallowRef, type ShallowRef } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'

export const updatePhases = ['idle', 'current', 'checking', 'available', 'downloading', 'staged', 'cancelled', 'error', 'prepared', 'shuttingDown', 'awaitingExit', 'restartRequired'] as const
export type UpdatePhase = typeof updatePhases[number]
export interface UpdateRelease {
  version: string; build: string; sequence: number; size: number; sha256: string; notes: string
  architecture: 'x86_64' | 'aarch64' | 'x86'; required: boolean; rollback: boolean
  minimumSequence: number; allowRollback: boolean; policyRevision: number | string
  androidVersionCode?: number
}
export interface UpdateSnapshot {
  observation: number; generation: number; phase: UpdatePhase; busy: boolean; cancelRequested: boolean
  installedSequence: number; release: UpdateRelease | null; downloaded: number; total: number
  error: string | null; nextCheckAt: number | null
  autoDownloadOptional?: boolean
  preferenceRevision?: string | null
}
type Pending = 'check' | 'download' | 'install' | null
export interface UpdateView {
  snapshot: UpdateSnapshot | null; pending: Pending; cancelPending: boolean; error: string; installAccepted: boolean
  android: { installed: AndroidPackage | null; updateStatus?: AndroidUpdateStatus } | null
  preferencePending?: boolean; preferenceError?: string
}
interface AndroidPackage { packageName: string; versionName: string | null; versionCode: string; installerPackage: string | null }
type AndroidUpdateStatus = 'settingsOpened' | 'installerOpened'
export type UpdateInvoke = <T>(command: string, args?: Record<string, unknown>) => Promise<T>
export interface DesktopUpdater {
  readonly native: boolean; readonly state: ShallowRef<UpdateView>
  start(): void; reload(): Promise<void>; check(): Promise<void>; download(): Promise<void>
  cancel(): Promise<void>; install(restart: boolean): Promise<void>; dispose(): void
  setAutoDownloadOptional(enabled: boolean): Promise<void>
}
const closed = new Set<UpdatePhase>(['prepared', 'shuttingDown', 'awaitingExit', 'restartRequired'])
const integer = (value: unknown, positive = false): value is number => typeof value === 'number' && Number.isSafeInteger(value) && value >= (positive ? 1 : 0)
const object = (value: unknown): value is Record<string, unknown> => !!value && typeof value === 'object' && !Array.isArray(value)
const policyRevision = (value: unknown) => integer(value, true) ||
  typeof value === 'string' && /^[1-9]\d{0,19}$/.test(value) && BigInt(value) <= 18446744073709551615n
function parseAndroidPackage(value: unknown): AndroidPackage {
  const optional = (field: unknown): field is string | null => field === null || typeof field === 'string' && !!field.trim()
  if (!object(value) || typeof value.packageName !== 'string' || !value.packageName.trim() || !optional(value.versionName)
    || typeof value.versionCode !== 'string' || !/^(0|[1-9]\d{0,18})$/.test(value.versionCode) || !optional(value.installerPackage))
    throw new Error('无法读取已安装的 Android 安装包信息')
  return { packageName: value.packageName, versionName: value.versionName, versionCode: value.versionCode, installerPackage: value.installerPackage }
}

export function parseUpdateSnapshot(value: unknown): UpdateSnapshot {
  if (!object(value) || !integer(value.observation, true) || !integer(value.generation) || !integer(value.installedSequence, true)
    || typeof value.phase !== 'string' || !updatePhases.includes(value.phase as UpdatePhase)
    || typeof value.busy !== 'boolean' || typeof value.cancelRequested !== 'boolean'
    || !integer(value.downloaded) || !integer(value.total) || value.downloaded > value.total
    || (value.autoDownloadOptional !== undefined && typeof value.autoDownloadOptional !== 'boolean')
    || !(value.preferenceRevision == null || typeof value.preferenceRevision === 'string')
    || !(value.error === null || typeof value.error === 'string')
    || !(value.nextCheckAt === null || (typeof value.nextCheckAt === 'number' && Number.isSafeInteger(value.nextCheckAt)))) throw new Error('更新状态格式未确认，请重新读取')
  if (value.release !== null) {
    const release = value.release
    if (!object(release) || typeof release.version !== 'string' || !release.version || typeof release.build !== 'string' || !release.build
      || !integer(release.sequence, true) || !integer(release.size, true) || typeof release.sha256 !== 'string' || !/^[a-f0-9]{64}$/.test(release.sha256)
      || typeof release.notes !== 'string' || !['x86_64', 'aarch64', 'x86'].includes(String(release.architecture))
      || typeof release.required !== 'boolean' || typeof release.rollback !== 'boolean' || typeof release.allowRollback !== 'boolean'
      || !integer(release.minimumSequence) || !policyRevision(release.policyRevision)
      || (release.androidVersionCode !== undefined && (!integer(release.androidVersionCode, true)
        || release.androidVersionCode > 2100000000 || release.architecture !== 'aarch64' || release.allowRollback))
      || release.minimumSequence > release.sequence
      || release.rollback !== (release.sequence < value.installedSequence)
      || (release.rollback && !release.allowRollback)
      || release.required !== (value.installedSequence < release.minimumSequence || release.allowRollback && value.installedSequence !== release.sequence)) throw new Error('更新发行信息未确认，请重新检查')
  }
  return structuredClone(value) as unknown as UpdateSnapshot
}
export function updateActionAllowed(view: UpdateView, action: 'check' | 'download' | 'install' | 'cancel', native = true): boolean {
  if (!native || (view.android && !view.android.installed) || view.error || !view.snapshot) return false
  const snapshot = view.snapshot
  if (action === 'cancel') return snapshot.busy && !snapshot.cancelRequested && !view.cancelPending && !closed.has(snapshot.phase) && !view.installAccepted
  if (view.pending || view.cancelPending || view.installAccepted || snapshot.busy || closed.has(snapshot.phase)) return false
  if (action === 'check') return true
  if (!snapshot.release || snapshot.error) return false
  if (action === 'download') return snapshot.phase === 'available'
  return snapshot.phase === 'staged' && snapshot.total > 0 && snapshot.downloaded === snapshot.total
}
export function updatePreferenceAllowed(view: UpdateView, native = true): boolean {
  return !!(native && !view.android && !view.error && !view.preferencePending && !view.installAccepted
    && view.snapshot && typeof view.snapshot.autoDownloadOptional === 'boolean' && !closed.has(view.snapshot.phase))
}
const errorText = (cause: unknown) => typeof cause === 'string' ? cause : cause instanceof Error ? cause.message : '更新操作未完成，请重新读取状态'

export function createDesktopUpdater(options: { native?: boolean; invoke?: UpdateInvoke; interval?: number; preferenceSaved?: (current: () => boolean) => Promise<void> } = {}): DesktopUpdater {
  const native = options.native ?? isTauri(), call = options.invoke ?? invoke
  const state = shallowRef<UpdateView>({ snapshot: null, android: null, pending: null, cancelPending: false, error: '', installAccepted: false })
  let alive = true, started = false, poll = false, stickyError = false, epoch = 0, mutation = 0, timer: ReturnType<typeof setInterval> | undefined
  let actionErrorAt: { generation: number; observation: number } | null = null
  const set = (patch: Partial<UpdateView>) => { state.value = { ...state.value, ...patch } }
  function accept(raw: unknown, includesPreference = false, explicit = false): boolean {
    const snapshot = parseUpdateSnapshot(raw), previous = state.value.snapshot
    if (snapshot.release) {
      const code = snapshot.release.androidVersionCode, installed = state.value.android?.installed
      if (installed ? code === undefined || BigInt(code) <= BigInt(installed.versionCode) : code !== undefined)
        throw new Error('更新包与当前平台或已安装版本不匹配')
    }
    if (previous && (snapshot.observation <= previous.observation || snapshot.generation < previous.generation)) return false
    if (explicit || actionErrorAt && snapshot.observation > actionErrorAt.observation && snapshot.generation > actionErrorAt.generation
      && (!snapshot.busy || closed.has(snapshot.phase))) { stickyError = false; actionErrorAt = null }
    if (!includesPreference && previous) {
      snapshot.autoDownloadOptional = previous.autoDownloadOptional
      snapshot.preferenceRevision = previous.preferenceRevision
    }
    set({ snapshot, ...(stickyError ? {} : { error: '' }) }); return true
  }
  async function readSnapshot(explicit: boolean) {
    if (!native || !alive || poll) return
    if (explicit && !state.value.preferencePending) set({ preferenceError: '' })
    poll = true; const life = epoch, observed = state.value.snapshot?.observation ?? 0
    try {
      const value = await call<unknown>('update_snapshot')
      if (!alive || life !== epoch) return
      if (object(value) && value.platform === 'android') {
        const hadChannel = state.value.snapshot !== null
        set({ android: { installed: parseAndroidPackage(value.installed), updateStatus: state.value.android?.updateStatus } })
        if (value.snapshot != null) accept(value.snapshot, false, explicit)
        else {
          if (timer) clearInterval(timer)
          timer = undefined
          if (hadChannel) throw new Error('Android 更新渠道已变化，请重新启动程序')
          set({ snapshot: null, ...(!stickyError || explicit ? { error: '' } : {}) })
        }
      } else {
        if (state.value.android) throw new Error('无法读取已安装的 Android 安装包信息')
        accept(value, true, explicit)
      }
    }
    catch (cause) {
      if (alive && life === epoch && (state.value.snapshot?.observation ?? 0) <= observed
        && (!stickyError || explicit))
        set({ error: errorText(cause), ...(state.value.android ? { android: { installed: null }, snapshot: null } : {}) })
    }
    finally { if (alive && life === epoch) poll = false }
  }
  async function action(kind: Exclude<Pending, null>, command: string, args?: Record<string, unknown>) {
    if (!alive || !updateActionAllowed(state.value, kind, native)) return
    const life = epoch, token = ++mutation, observed = state.value.snapshot!.observation, generation = state.value.snapshot!.generation
    const android = state.value.android
    stickyError = false; actionErrorAt = null
    set({ pending: kind, error: '', ...(android ? { android: { installed: android.installed } } : {}) })
    try {
      const value = await call<UpdateSnapshot | AndroidUpdateStatus | void>(command, args)
      if (!alive || life !== epoch || token !== mutation) return
      if (kind !== 'install') accept(value)
      else if (!android) set({ installAccepted: true })
      else if (value === 'settingsOpened' || value === 'installerOpened')
        set({ android: { installed: state.value.android?.installed ?? null, updateStatus: value } })
      else throw new Error('未能确认 Android 系统安装窗口')
    } catch (cause) {
      const current = state.value.snapshot
      // Preparation can advance the native generation even if this same install is refused.
      const superseded = kind !== 'install' && !!current && current.observation > observed
        && current.generation > generation && (!current.busy || closed.has(current.phase))
      if (alive && life === epoch && token === mutation && !superseded) {
        stickyError = true
        actionErrorAt = kind === 'install' ? null : { observation: observed, generation }
        set({ error: errorText(cause) })
      }
    }
    finally { if (alive && life === epoch && token === mutation) { set({ pending: null }); void readSnapshot(false) } }
  }
  return {
    native, state,
    start() { if (!alive || !native || started) return; started = true; if (state.value.android) return; void readSnapshot(false); timer = setInterval(() => { void readSnapshot(false) }, options.interval ?? 1000) },
    reload() { return readSnapshot(true) },
    check() { return action('check', 'update_check_now') },
    download() { const snapshot = state.value.snapshot; return snapshot?.release ? action('download', 'update_download', { generation: snapshot.generation, sequence: snapshot.release.sequence, sha256: snapshot.release.sha256 }) : Promise.resolve() },
    async cancel() {
      if (!alive || !updateActionAllowed(state.value, 'cancel', native)) return
      const life = epoch, observed = state.value.snapshot?.observation ?? 0; set({ cancelPending: true })
      try { const value = await call<UpdateSnapshot>('update_cancel'); if (alive && life === epoch) accept(value) }
      catch (cause) {
        const current = state.value.snapshot
        const superseded = !!current && current.observation > observed && (!current.busy || current.cancelRequested)
        if (alive && life === epoch && !superseded) { stickyError = true; set({ error: errorText(cause) }) }
      }
      finally { if (alive && life === epoch) { set({ cancelPending: false }); void readSnapshot(false) } }
    },
    install(restart: boolean) {
      const snapshot = state.value.snapshot
      if (typeof restart !== 'boolean' || !snapshot?.release) return Promise.resolve()
      const selection = { generation: snapshot.generation, sequence: snapshot.release.sequence, sha256: snapshot.release.sha256 }
      return state.value.android ? action('install', 'update_install_apk', selection)
        : action('install', 'update_install_after_exit', { ...selection, restart })
    },
    async setAutoDownloadOptional(enabled: boolean) {
      if (!alive || !updatePreferenceAllowed(state.value, native) || typeof enabled !== 'boolean'
        || enabled === state.value.snapshot?.autoDownloadOptional) return
      const life = epoch
      set({ preferencePending: true, preferenceError: '' })
      try {
        const value = await call<unknown>('update_set_auto_download_optional', {
          enabled, revision: state.value.snapshot?.preferenceRevision ?? null,
        })
        if (alive && life === epoch) {
          accept(value, true)
          await options.preferenceSaved?.(() => alive && life === epoch)
        }
      } catch (cause) {
        if (alive && life === epoch) set({ preferenceError: errorText(cause) })
      } finally {
        if (alive && life === epoch) { set({ preferencePending: false }); void readSnapshot(false) }
      }
    },
    dispose() { if (!alive) return; alive = false; epoch++; mutation++; if (timer) clearInterval(timer); timer = undefined },
  }
}
