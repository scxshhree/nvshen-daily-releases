import { afterEach, describe, expect, it, vi } from 'vitest'
import { createDesktopUpdater, parseUpdateSnapshot, updateActionAllowed, updatePhases, type DesktopUpdater, type UpdateInvoke, type UpdateSnapshot } from './update-runtime'

const keep: DesktopUpdater[] = []
const release = { version: '0.3.0', build: 'fixture', sequence: 2, size: 100, sha256: 'a'.repeat(64), notes: '更新说明', architecture: 'x86_64' as const,
  required: false, rollback: false, minimumSequence: 1, allowRollback: false, policyRevision: 10 }
function snapshot(patch: Partial<UpdateSnapshot> = {}): UpdateSnapshot { return { observation: 1, generation: 1, phase: 'available', busy: false, cancelRequested: false, installedSequence: 1,
  release: { ...release }, downloaded: 0, total: 100, error: null, nextCheckAt: null, ...patch } }
function deferred<T>() { let resolve!: (value: T) => void, reject!: (value: unknown) => void; const promise = new Promise<T>((a, b) => { resolve = a; reject = b }); return { promise, resolve, reject } }
async function settle() { for (let i = 0; i < 8; i++) await Promise.resolve() }
function make(handler: (command: string, args?: Record<string, unknown>) => Promise<unknown>, native = true) { const value = createDesktopUpdater({ native, invoke: handler as UpdateInvoke, interval: 1000 }); keep.push(value); return value }
afterEach(() => { for (const updater of keep.splice(0)) updater.dispose(); vi.useRealTimers() })

describe('normal native updater snapshot and action ownership', () => {
  it('stops polling Android, never starts a desktop action, discards failed reads and retries only on demand', async () => {
    vi.useFakeTimers()
    const installed = { packageName: 'test.application', versionName: null, versionCode: '9007199254740993', installerPackage: null }
    const view = { platform: 'android', installed }
    const call = vi.fn().mockResolvedValue(view), updater = make(call)
    updater.start(); await settle(); await vi.advanceTimersByTimeAsync(5000)
    expect(updater.state.value.android?.installed).toEqual(installed); expect(updater.state.value.snapshot).toBeNull()
    await updater.check(); await updater.download(); await updater.cancel(); await updater.install(true)
    expect(call.mock.calls).toEqual([['update_snapshot']])
    for (const invalid of [null, { ...installed, versionCode: 12 }, { ...installed, installerPackage: {} }]) {
      call.mockResolvedValueOnce({ ...view, installed: invalid }); await updater.reload()
      expect(updater.state.value.android?.installed).toBeNull(); expect(updater.state.value.error).not.toBe('')
      await vi.advanceTimersByTimeAsync(4000); await updater.reload()
      expect(updater.state.value.android?.installed).toEqual(installed); expect(updater.state.value.error).toBe('')
    }
    call.mockRejectedValueOnce('系统读取失败'); await updater.reload()
    expect(updater.state.value.android?.installed).toBeNull(); expect(updater.state.value.error).toBe('系统读取失败')
    call.mockResolvedValueOnce(snapshot()); await updater.reload(); await updater.check()
    expect(updater.state.value.snapshot).toBeNull(); expect(call.mock.calls).toEqual(Array.from({ length: 9 }, () => ['update_snapshot']))
  })
  it('uses the verified APK through check, download, permission settings and an explicit second install request', async () => {
    const installed = { packageName: 'com.nvshen.workbench.preview', versionName: '0.2.0', versionCode: '2000', installerPackage: null }
    const apk = { ...release, architecture: 'aarch64' as const, androidVersionCode: 2001, policyRevision: '1795270000000000000' }
    let observation = 0, installs = 0
    let current = snapshot({ phase: 'idle', release: null, total: 0 })
    const call = vi.fn(async (command: string, _args?: Record<string, unknown>) => {
      if (command === 'update_snapshot') return { platform: 'android', installed, snapshot: { ...current, observation: ++observation } }
      if (command === 'update_check_now') current = snapshot({ generation: 2, release: apk })
      else if (command === 'update_download') current = snapshot({ generation: 3, release: apk, phase: 'staged', downloaded: 100 })
      else if (command === 'update_install_apk') return ++installs === 1 ? 'settingsOpened' : 'installerOpened'
      else throw new Error('unexpected command')
      return { ...current, observation: ++observation }
    }), updater = make(call)
    await updater.reload(); await updater.check(); await settle(); await updater.download(); await settle()
    expect(updater.state.value.snapshot?.release?.policyRevision).toBe(apk.policyRevision)
    await updater.install(false); await settle()
    expect(updater.state.value.android?.updateStatus).toBe('settingsOpened')
    expect(installs).toBe(1)
    await updater.reload(); await settle(); expect(installs).toBe(1)
    await updater.install(false); await settle()
    expect(updater.state.value.android?.updateStatus).toBe('installerOpened')
    expect(updater.state.value.android?.installed?.versionCode).toBe('2000')
    expect(updater.state.value.installAccepted).toBe(false)
    expect(call.mock.calls.filter(([command]) => command === 'update_install_apk')).toEqual([
      ['update_install_apk', { generation: 3, sequence: 2, sha256: apk.sha256 }],
      ['update_install_apk', { generation: 3, sequence: 2, sha256: apk.sha256 }],
    ])
  })
  it('refuses a desktop package, a nonincreasing version code, or an unsafe policy revision on Android', async () => {
    const installed = { packageName: 'com.nvshen.workbench.preview', versionName: '0.2.0', versionCode: '2000', installerPackage: null }
    for (const bad of [
      release,
      { ...release, architecture: 'aarch64' as const, androidVersionCode: 2000 },
      { ...release, architecture: 'aarch64' as const, androidVersionCode: 2001, policyRevision: '18446744073709551616' },
    ]) {
      const call = vi.fn().mockResolvedValue({ platform: 'android', installed, snapshot: snapshot({ release: bad }) })
      const updater = make(call)
      await updater.reload(); await updater.download(); await updater.install(false)
      expect(updater.state.value.error).not.toBe('')
      expect(call.mock.calls).toEqual([['update_snapshot']])
    }
  })
  it('reads only native snapshots on start and releases the nonreentrant poll and in-flight response on disposal', async () => {
    vi.useFakeTimers(); const first = deferred<UpdateSnapshot>(), call = vi.fn().mockReturnValue(first.promise), updater = make(call)
    updater.start(); updater.start(); await vi.advanceTimersByTimeAsync(3000)
    expect(call.mock.calls).toEqual([['update_snapshot']]); updater.dispose(); first.resolve(snapshot()); await settle(); await vi.advanceTimersByTimeAsync(4000)
    expect(updater.state.value.snapshot).toBeNull(); expect(call).toHaveBeenCalledTimes(1)
  })
  it('saves the optional download preference once and waits for the native acknowledgement', async () => {
    const saved = deferred<UpdateSnapshot>()
    let current = snapshot({ autoDownloadOptional: true, preferenceRevision: 'settings-revision' })
    const call = vi.fn((command: string, _args?: Record<string, unknown>) => command === 'update_snapshot'
      ? Promise.resolve(current) : saved.promise), updater = make(call)
    await updater.reload()
    await updater.setAutoDownloadOptional(true)
    const pending = updater.setAutoDownloadOptional(false)
    await updater.setAutoDownloadOptional(false)
    expect(updater.state.value.snapshot?.autoDownloadOptional).toBe(true)
    expect(updater.state.value.preferencePending).toBe(true)
    expect(call.mock.calls.filter(row => row[0] !== 'update_snapshot'))
      .toEqual([['update_set_auto_download_optional', { enabled: false, revision: 'settings-revision' }]])
    current = snapshot({ observation: 2, autoDownloadOptional: false })
    saved.resolve(current); await pending; await settle()
    expect(updater.state.value.snapshot?.autoDownloadOptional).toBe(false)
    expect(updater.state.value.preferencePending).toBe(false)
  })
  it('never retries a failed preference write or disables a required update because of it', async () => {
    let observation = 0
    const call = vi.fn(async (command: string, _args?: Record<string, unknown>) => {
      if (command === 'update_set_auto_download_optional') throw '更新设置未保存'
      return snapshot({ observation: ++observation, autoDownloadOptional: true,
        release: { ...release, required: true, minimumSequence: 2 } })
    }), updater = make(call)
    await updater.reload(); await updater.setAutoDownloadOptional(false); await settle()
    expect(updater.state.value.snapshot?.autoDownloadOptional).toBe(true)
    expect(updater.state.value.preferenceError).toBe('更新设置未保存')
    expect(updateActionAllowed(updater.state.value, 'download')).toBe(true)
    await updater.download(); await settle()
    expect(call.mock.calls.filter(row => row[0] === 'update_set_auto_download_optional')).toHaveLength(1)
    expect(call.mock.calls.filter(row => row[0] === 'update_download')).toHaveLength(1)
  })
  it('does not apply a delayed saved preference over a newer native observation', async () => {
    const saved = deferred<UpdateSnapshot>()
    let current = snapshot({ autoDownloadOptional: true })
    const call = vi.fn((command: string, _args?: Record<string, unknown>) => command === 'update_snapshot'
      ? Promise.resolve(current) : saved.promise), updater = make(call)
    await updater.reload()
    const pending = updater.setAutoDownloadOptional(false)
    current = snapshot({ observation: 3, generation: 2, autoDownloadOptional: true })
    await updater.reload()
    saved.resolve(snapshot({ observation: 2, autoDownloadOptional: false }))
    await pending; await settle()
    expect(updater.state.value.snapshot).toMatchObject({ observation: 3, autoDownloadOptional: true })
  })
  it('non-Tauri start reload check cancel download and install never send native commands', async () => {
    const call = vi.fn(), updater = make(call, false); updater.start(); await updater.reload(); await updater.check(); await updater.download(); await updater.cancel(); await updater.install(true); await updater.setAutoDownloadOptional(false)
    expect(call).not.toHaveBeenCalled(); expect(updater.state.value.snapshot).toBeNull()
  })
  it('uses all five exact native commands and same-snapshot generation sequence sha with the chosen restart flag', async () => {
    let state = snapshot(), observation = 0
    const call = vi.fn(async (command: string, _args?: Record<string, unknown>) => {
      if (command === 'update_check_now') state = snapshot({ generation: 2 })
      if (command === 'update_download') state = snapshot({ generation: 3, phase: 'staged', downloaded: 100 })
      if (command === 'update_install_after_exit') return undefined
      return { ...state, observation: ++observation }
    }), updater = make(call)
    await updater.reload(); await updater.check(); await settle(); const beforeDownload = updater.state.value.snapshot!
    await updater.download(); await settle(); const beforeInstall = updater.state.value.snapshot!
    await updater.install(false); await settle()
    expect(call.mock.calls.filter(row => row[0] === 'update_download')).toEqual([['update_download', { generation: beforeDownload.generation, sequence: 2, sha256: release.sha256 }]])
    expect(call.mock.calls.filter(row => row[0] === 'update_install_after_exit')).toEqual([['update_install_after_exit', { generation: beforeInstall.generation, sequence: 2, sha256: release.sha256, restart: false }]])
    expect(updater.state.value.installAccepted).toBe(true); expect(updater.state.value.snapshot?.phase).toBe('staged'); expect(updater.state.value.snapshot?.phase).not.toBe('awaitingExit')
    await updater.install(true); expect(call.mock.calls.filter(row => row[0] === 'update_install_after_exit')).toHaveLength(1)
  })
  it('does not let duplicate check or download clicks acquire a second action while the real command is pending', async () => {
    let observation = 1; const check = deferred<UpdateSnapshot>(), download = deferred<UpdateSnapshot>()
    const call = vi.fn((command: string, _args?: Record<string, unknown>) => command === 'update_snapshot' ? Promise.resolve(snapshot({ observation: ++observation })) : command === 'update_check_now' ? check.promise : download.promise), updater = make(call)
    await updater.reload(); const running = updater.check(); await updater.check(); expect(call.mock.calls.filter(row => row[0] === 'update_check_now')).toHaveLength(1)
    check.resolve(snapshot({ observation: 20, generation: 2 })); await running; await settle()
    const loading = updater.download(); await updater.download(); expect(call.mock.calls.filter(row => row[0] === 'update_download')).toHaveLength(1)
    download.resolve(snapshot({ observation: 30, generation: 3, phase: 'staged', downloaded: 100 })); await loading
  })
  it('accepts monotonic native observation within one generation and refuses delayed progress or lower generations', async () => {
    const queue = [snapshot({ observation: 5, generation: 3, phase: 'staged', downloaded: 100 }), snapshot({ observation: 4, generation: 3, phase: 'downloading', busy: true, downloaded: 25 }), snapshot({ observation: 6, generation: 2 })]
    const updater = make(vi.fn(() => Promise.resolve(queue.shift()))); await updater.reload(); await updater.reload(); await updater.reload()
    expect(updater.state.value.snapshot).toMatchObject({ observation: 5, generation: 3, phase: 'staged', downloaded: 100 })
  })
  it('an older snapshot read cannot overwrite a later command result of the same generation', async () => {
    const old = deferred<UpdateSnapshot>(); let reads = 0
    const call = vi.fn((command: string, _args?: Record<string, unknown>) => command === 'update_snapshot' ? ++reads === 1 ? Promise.resolve(snapshot()) : old.promise : Promise.resolve(snapshot({ observation: 10, generation: 2 }))), updater = make(call)
    await updater.reload(); const slow = updater.reload(); await updater.check(); old.resolve(snapshot({ observation: 2, generation: 2, phase: 'checking', busy: true })); await slow
    expect(updater.state.value.snapshot).toMatchObject({ observation: 10, generation: 2, phase: 'available' })
  })
  it('a delayed old snapshot rejection cannot overwrite a newer successfully checked native selection', async () => {
    const old = deferred<UpdateSnapshot>(); let reads = 0
    const call = vi.fn((command: string, _args?: Record<string, unknown>) => command === 'update_snapshot' ? ++reads === 1 ? Promise.resolve(snapshot()) : old.promise : Promise.resolve(snapshot({ observation: 10, generation: 2 }))), updater = make(call)
    await updater.reload(); const stale = updater.reload(); await updater.check(); old.reject('旧读取通道失联'); await stale
    expect(updater.state.value.error).toBe(''); expect(updater.state.value.snapshot).toMatchObject({ observation: 10, generation: 2, phase: 'available' }); expect(updateActionAllowed(updater.state.value, 'download')).toBe(true)
  })
  it('a delayed cancel rejection after a newer native terminal never leaves a stale sticky action error', async () => {
    const cancel = deferred<UpdateSnapshot>(); let observation = 1, value = snapshot({ generation: 2, phase: 'downloading', busy: true, downloaded: 25 })
    const call = vi.fn((command: string, _args?: Record<string, unknown>) => command === 'update_cancel' ? cancel.promise : Promise.resolve({ ...value, observation: ++observation })), updater = make(call)
    await updater.reload(); const pending = updater.cancel(); value = snapshot({ generation: 2, phase: 'cancelled', cancelRequested: true }); await updater.reload(); cancel.reject('旧取消通道失联'); await pending; await settle()
    expect(updater.state.value.error).toBe(''); expect(updater.state.value.snapshot?.phase).toBe('cancelled'); expect(updateActionAllowed(updater.state.value, 'check')).toBe(true)
  })
  it('a delayed user check rejection competing with the native periodic check never overwrites the newer completed release', async () => {
    const check = deferred<UpdateSnapshot>(); let observation = 1, value = snapshot()
    const call = vi.fn((command: string, _args?: Record<string, unknown>) => command === 'update_check_now' ? check.promise : Promise.resolve({ ...value, observation: ++observation })), updater = make(call)
    await updater.reload(); const pending = updater.check(); value = snapshot({ generation: 2 }); await updater.reload(); check.reject('已有更新检查、下载或安装正在处理'); await pending; await settle()
    expect(updater.state.value.snapshot?.generation).toBe(2); expect(updater.state.value.error).toBe(''); expect(updateActionAllowed(updater.state.value, 'download')).toBe(true)
  })
  it('an unsuperseded real action refusal stays visible and blocks mutation until explicitly reread', async () => {
    let observation = 1; const call = vi.fn(async (command: string, _args?: Record<string, unknown>) => { if (command === 'update_check_now') throw '原生来源记录待核实'; return snapshot({ observation: ++observation }) }), updater = make(call)
    await updater.reload(); await updater.check(); await settle(); expect(updater.state.value.error).toBe('原生来源记录待核实'); expect(updateActionAllowed(updater.state.value, 'download')).toBe(false)
    await updater.download(); await updater.install(true); expect(call.mock.calls.some(row => row[0] === 'update_download' || row[0] === 'update_install_after_exit')).toBe(false)
    await updater.reload(); expect(updater.state.value.error).toBe(''); expect(updateActionAllowed(updater.state.value, 'download')).toBe(true)
  })
  it.each([true, false])('keeps the install refusal through background reads (staged snapshot first: %s)', async (snapshotFirst) => {
    vi.useFakeTimers()
    const installing = deferred<void>()
    const refusal = '检查更新期间前台状态已变化，未退出安装'
    let observation = 0, failRead = false, value = snapshot({ phase: 'staged', downloaded: 100 })
    const call = vi.fn(async (command: string, _args?: Record<string, unknown>) => {
      if (command === 'update_install_after_exit') return installing.promise
      if (failRead) throw '后台读取失败'
      return { ...value, observation: ++observation }
    }), updater = make(call)
    updater.start(); await settle()
    const pending = updater.install(true)
    value = snapshot({ generation: 2, phase: 'staged', downloaded: 100 })
    if (snapshotFirst) await vi.advanceTimersByTimeAsync(1000)
    installing.reject(refusal); await pending; await settle()
    expect(updater.state.value.snapshot).toMatchObject({ generation: 2, phase: 'staged', downloaded: 100 })
    expect(updater.state.value.error).toBe(refusal)
    expect(updater.state.value.installAccepted).toBe(false)
    failRead = true; await vi.advanceTimersByTimeAsync(1000)
    expect(updater.state.value.error).toBe(refusal)
    await updater.install(true); await updater.download()
    expect(call.mock.calls.filter(row => row[0] !== 'update_snapshot')).toHaveLength(1)
    failRead = false; await updater.reload()
    expect(updater.state.value.error).toBe('')
    expect(updateActionAllowed(updater.state.value, 'install')).toBe(true)
  })
  it('cancellation is one request and remains busy until the backend original operation reaches cancelled', async () => {
    let value = snapshot({ observation: 1, generation: 2, phase: 'downloading', busy: true, downloaded: 25 }), observation = 1
    const cancel = deferred<UpdateSnapshot>(), call = vi.fn((command: string, _args?: Record<string, unknown>) => command === 'update_cancel' ? cancel.promise : Promise.resolve({ ...value, observation: ++observation })), updater = make(call)
    await updater.reload(); const running = updater.cancel(); await updater.cancel(); expect(call.mock.calls.filter(row => row[0] === 'update_cancel')).toEqual([['update_cancel']])
    cancel.resolve({ ...value, observation: 10, cancelRequested: true }); await running; await settle(); await updater.download(); await updater.install(true)
    expect(updater.state.value.snapshot?.busy).toBe(true); expect(call.mock.calls.some(row => row[0] === 'update_install_after_exit' || row[0] === 'update_download')).toBe(false)
    value = snapshot({ observation: 11, generation: 2, phase: 'cancelled', cancelRequested: true }); observation = 11; await updater.reload()
    expect(updateActionAllowed(updater.state.value, 'check')).toBe(true)
  })
  it('native download failures retain the error and allow only an explicit recheck before another download', async () => {
    let value = snapshot(), observation = 0
    const call = vi.fn(async (command: string, _args?: Record<string, unknown>) => { if (command === 'update_download') value = snapshot({ generation: 2, phase: 'error', error: 'HTTP 503，未下载' }); if (command === 'update_check_now') value = snapshot({ generation: 3 }); return { ...value, observation: ++observation } }), updater = make(call)
    await updater.reload(); await updater.download(); await settle(); expect(updater.state.value.snapshot?.error).toContain('HTTP 503')
    await updater.install(true); await updater.download(); expect(call.mock.calls.filter(row => row[0] === 'update_download')).toHaveLength(1)
    await updater.check(); await settle(); expect(updater.state.value.snapshot?.phase).toBe('available'); expect(updateActionAllowed(updater.state.value, 'download')).toBe(true)
  })
  it('IPC or data-pending errors are visible and do not trigger install or mark update complete', async () => {
    let observation = 0, value = snapshot({ phase: 'staged', downloaded: 100 })
    const call = vi.fn(async (command: string, _args?: Record<string, unknown>) => { if (command === 'update_install_after_exit') throw '原生交易待核实，未替换或回退'; return { ...value, observation: ++observation } }), updater = make(call)
    await updater.reload(); await updater.install(true); value = snapshot({ generation: 2, phase: 'restartRequired', error: '原生交易待核实，未替换或回退' }); await settle(); await updater.reload()
    expect(updater.state.value.installAccepted).toBe(false); expect(updater.state.value.snapshot?.error).toContain('待核实'); expect(updater.state.value.snapshot?.phase).toBe('restartRequired')
    await updater.install(true); await updater.check(); expect(call.mock.calls.filter(row => row[0] === 'update_install_after_exit')).toHaveLength(1)
  })
  it('an accepted install observes actual shutdown and asynchronous helper errors without creating a second install authority', async () => {
    let observation = 0, value = snapshot({ phase: 'staged', downloaded: 100 })
    const call = vi.fn(async (command: string, _args?: Record<string, unknown>) => command === 'update_install_after_exit' ? undefined : { ...value, observation: ++observation }), updater = make(call)
    await updater.reload(); await updater.install(true); await settle()
    expect(call.mock.calls.find(row => row[0] === 'update_install_after_exit')?.[1]).toMatchObject({ restart: true })
    expect(updater.state.value.installAccepted).toBe(true)
    for (const phase of ['prepared', 'shuttingDown', 'awaitingExit', 'restartRequired'] as const) {
      value = snapshot({ generation: 2, phase, downloaded: 100, error: phase === 'restartRequired' ? '助手未准备，请关闭并重启原程序' : null }); await updater.reload()
      await updater.check(); await updater.download(); await updater.cancel(); await updater.install(false)
    }
    expect(updater.state.value.snapshot?.phase).toBe('restartRequired'); expect(call.mock.calls.filter(row => row[0] === 'update_install_after_exit')).toHaveLength(1)
  })
  it('disposal invalidates delayed action responses as well as snapshot polling', async () => {
    const action = deferred<UpdateSnapshot>(), call = vi.fn((command: string, _args?: Record<string, unknown>) => command === 'update_snapshot' ? Promise.resolve(snapshot()) : action.promise), updater = make(call)
    await updater.reload(); const running = updater.check(); updater.dispose(); action.resolve(snapshot({ observation: 100, generation: 5, phase: 'current', release: null, total: 0 })); await running
    expect(updater.state.value.snapshot?.observation).toBe(1); expect(call.mock.calls.filter(row => row[0] === 'update_snapshot')).toHaveLength(1)
  })
  it('allows cancelling the actual install preparation check before a ticket is prepared and does not retry installation', async () => {
    let observation = 1, value = snapshot({ phase: 'staged', downloaded: 100 }); const installing = deferred<void>()
    const call = vi.fn(async (command: string, _args?: Record<string, unknown>) => {
      if (command === 'update_install_after_exit') return installing.promise
      if (command === 'update_cancel') { value = { ...value, cancelRequested: true }; installing.reject('更新安装准备已取消') }
      return { ...value, observation: ++observation }
    }), updater = make(call)
    await updater.reload(); const pending = updater.install(true); value = snapshot({ generation: 2, phase: 'checking', busy: true }); await updater.reload()
    expect(updateActionAllowed(updater.state.value, 'cancel')).toBe(true); await updater.cancel(); await pending; await settle()
    expect(call.mock.calls.filter(row => row[0] === 'update_cancel')).toHaveLength(1); expect(call.mock.calls.filter(row => row[0] === 'update_install_after_exit')).toHaveLength(1)
    expect(updater.state.value.installAccepted).toBe(false); expect(updater.state.value.error).toContain('已取消')
  })
})

describe('native updater display contract and fail-closed selections', () => {
  it('validates the signed policy projections for optional mandatory upgrade and rollback without inventing a path', () => {
    for (const [installedSequence, sequence, minimumSequence, allowRollback, required, rollback] of [[1, 2, 1, false, false, false], [1, 2, 2, false, true, false], [1, 2, 1, true, true, false], [3, 2, 1, true, true, true]] as const) {
      const value = snapshot({ installedSequence, release: { ...release, sequence, minimumSequence, allowRollback, required, rollback } })
      expect(parseUpdateSnapshot(value)).toEqual(value); expect(Object.keys(parseUpdateSnapshot(value).release!)).not.toContain('path')
    }
  })
  it('rejects unsafe u64 identities malformed digests missing policy or contradictory rollback before every mutating command', async () => {
    const corrupt: unknown[] = [snapshot({ generation: Number.MAX_SAFE_INTEGER + 1 }), snapshot({ observation: 0 }), snapshot({ downloaded: 101 }), { ...snapshot(), autoDownloadOptional: 'false' }, snapshot({ release: { ...release, sequence: Number.MAX_SAFE_INTEGER + 1 } }),
      snapshot({ release: { ...release, sha256: 'A'.repeat(64) } }), snapshot({ release: { ...release, required: true } }), snapshot({ release: { ...release, rollback: true } }), { ...snapshot(), release: { ...release, policyRevision: undefined } }]
    for (const value of corrupt) { const call = vi.fn().mockResolvedValue(value), updater = make(call); await updater.reload(); expect(updater.state.value.error).not.toBe(''); await updater.check(); await updater.download(); await updater.cancel(); await updater.install(true); expect(call.mock.calls).toEqual([['update_snapshot']]) }
  })
  it('represents all twelve actual phases and never permits install outside a completed staged selection', () => {
    expect(updatePhases).toHaveLength(12)
    for (const phase of updatePhases) {
      const value = snapshot({ phase, busy: ['checking', 'downloading'].includes(phase), downloaded: phase === 'staged' ? 100 : 0 })
      const view = { snapshot: parseUpdateSnapshot(value), android: null, pending: null, cancelPending: false, error: '', installAccepted: false }
      expect(updateActionAllowed(view, 'install')).toBe(phase === 'staged')
      if (['prepared', 'shuttingDown', 'awaitingExit', 'restartRequired'].includes(phase)) for (const action of ['check', 'download', 'cancel', 'install'] as const) expect(updateActionAllowed(view, action)).toBe(false)
    }
  })
  it('missing release incomplete staged download and a busy prepared operation cannot install', () => {
    for (const value of [snapshot({ phase: 'staged', release: null, downloaded: 100 }), snapshot({ phase: 'staged', downloaded: 99 }), snapshot({ phase: 'staged', downloaded: 100, busy: true }), snapshot({ phase: 'current', release: null, total: 0 })]) {
      expect(updateActionAllowed({ snapshot: value, android: null, pending: null, cancelPending: false, error: '', installAccepted: false }, 'install')).toBe(false)
    }
  })
})
