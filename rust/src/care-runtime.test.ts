// UNRUN definitions: the native producer and project runner are not executed here.
import { afterEach, describe, expect, it, vi } from 'vitest'
import { createCareRuntime, type CareView } from './care-runtime'

function snapshot(observation = 1, owner: CareView['owner'] = null): CareView {
  return { observation, storeReadable: true, readError: null, accountRevision: 'accounts-1', settingsRevision: 'settings-1', runtimeRevision: 'runtime-1',
    globalProfile: { concurrency: 12 }, runtimeEnabled: !!owner, pendingId: null, runtime: { roles: {} },
    roles: [{ account: { id: 'account-a', account: 'fixture', channel: 'gjx', note: '', enabled: true, hasPassword: true, primaryRole: { rid: 7, serverId: 'ns_300', name: '角色' } },
      profileKey: 'role-a', profileScope: 'role', effectiveProfile: { concurrency: 1 }, runtime: null, blockers: [] }],
    owner, blockers: [], dailyNativeKeys: ['arena', 'guildboss'], dailyDeferredKeys: ['sign'], dailyFinalizationAvailable: false }
}
function owner(id = 'owner-a', phase = 'waiting') { return { id, phase, stopping: phase === 'stopRequired', completedRounds: 2, lastRunId: 'batch-a', nextAt: 100, error: null } }
function deferred<T>() { let resolve!: (value: T) => void, reject!: (cause: unknown) => void; const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no }); return { promise, resolve, reject } }
afterEach(() => { vi.useRealTimers() })

describe('native caretaker observation and explicit action ownership', () => {
  it('construction and snapshot never start or resume a saved enabled intent', async () => {
    const call = vi.fn().mockResolvedValue({ ...snapshot(), runtimeEnabled: true })
    const runtime = createCareRuntime(call, () => true)
    expect(call).not.toHaveBeenCalled(); await runtime.refresh()
    expect(call.mock.calls).toEqual([['care_snapshot']]); expect(runtime.view.value?.owner).toBeNull(); expect(runtime.view.value?.runtimeEnabled).toBe(true)
  })
  it('start sends only all three loaded store revisions and never the editor scope or plan', async () => {
    let current = snapshot()
    const call = vi.fn().mockImplementation(async command => { if (command === 'start_care') { current = snapshot(2, owner()); return 'owner-a' } return current })
    const runtime = createCareRuntime(call, () => true); await runtime.refresh(); expect(await runtime.start()).toBe(true)
    expect(call.mock.calls.find(call => call[0] === 'start_care')).toEqual(['start_care', { input: { accountRevision: 'accounts-1', settingsRevision: 'settings-1', runtimeRevision: 'runtime-1' } }])
    expect(runtime.view.value?.owner?.id).toBe('owner-a')
  })
  it('two start clicks share one explicit native action', async () => {
    const pending = deferred<string>(); const call = vi.fn().mockImplementation(command => command === 'start_care' ? pending.promise : Promise.resolve(snapshot()))
    const runtime = createCareRuntime(call, () => true); await runtime.refresh(); const first = runtime.start(); expect(await runtime.start()).toBe(false)
    expect(call.mock.calls.filter(call => call[0] === 'start_care')).toHaveLength(1); pending.resolve('owner-a'); await first
  })
  it('an existing owner blocks new start and stop carries its exact ID', async () => {
    let current = snapshot(1, owner('original'))
    const call = vi.fn().mockImplementation(async command => { if (command === 'stop_care') { current = snapshot(2); return undefined } return current })
    const runtime = createCareRuntime(call, () => true); await runtime.refresh(); expect(await runtime.start()).toBe(false); expect(await runtime.stop()).toBe(true)
    expect(call.mock.calls.find(call => call[0] === 'stop_care')).toEqual(['stop_care', { input: { target: 'owner', id: 'original' } }]); expect(runtime.view.value?.owner).toBeNull()
  })
  it('saved-intent stop is an explicit distinct action with the observed runtime revision', async () => {
    let current: CareView = { ...snapshot(), runtimeEnabled: true }
    const call = vi.fn().mockImplementation(async command => { if (command === 'stop_care') { current = snapshot(2); return undefined } return current })
    const runtime = createCareRuntime(call, () => true); await runtime.refresh(); await runtime.stop()
    expect(call.mock.calls.find(call => call[0] === 'stop_care')).toEqual(['stop_care', { input: { target: 'storedIntent', runtimeRevision: 'runtime-1' } }])
  })
  it('unsupported or pending blocker cannot be turned into a start permission', async () => {
    const call = vi.fn().mockResolvedValue({ ...snapshot(), blockers: ['宝石秘境尚未接入'], pendingId: 'pending-original' })
    const runtime = createCareRuntime(call, () => true); await runtime.refresh(); expect(await runtime.start()).toBe(false)
    expect(call.mock.calls.map(call => call[0])).toEqual(['care_snapshot'])
  })
  it('start failure refreshes the retained stop owner and keeps the actual error', async () => {
    let reads = 0
    const call = vi.fn().mockImplementation(command => command === 'start_care' ? Promise.reject('保存未确认，原owner保留') : Promise.resolve(++reads === 1 ? snapshot() : snapshot(2, owner('retained', 'stopRequired'))))
    const runtime = createCareRuntime(call, () => true); await runtime.refresh(); expect(await runtime.start()).toBe(false)
    expect(runtime.actionError.value).toBe('保存未确认，原owner保留'); expect(runtime.view.value?.owner?.id).toBe('retained')
    expect(call.mock.calls.filter(call => call[0] === 'start_care')).toHaveLength(1)
  })
  it('failed stop retains the original owner ID for a second explicit retry', async () => {
    let reads = 0
    const call = vi.fn().mockImplementation(command => command === 'stop_care' ? Promise.reject('SQL保存未完成') : Promise.resolve(snapshot(++reads, owner('held', 'stopRequired'))))
    const runtime = createCareRuntime(call, () => true); await runtime.refresh(); await runtime.stop(); await runtime.stop()
    expect(runtime.view.value?.owner?.id).toBe('held'); expect(runtime.actionError.value).toBe('SQL保存未完成')
    expect(call.mock.calls.filter(call => call[0] === 'stop_care')).toEqual([['stop_care', { input: { target: 'owner', id: 'held' } }], ['stop_care', { input: { target: 'owner', id: 'held' } }]])
  })
  it('partial store-read failure after failed enable exposes the retained ID and permits original stop', async () => {
    let current = snapshot()
    const call = vi.fn().mockImplementation(command => {
      if (command === 'start_care') {
        current = { ...snapshot(2, owner('retained', 'stopRequired')), storeReadable: false, readError: '账号库暂时不可读', runtimeEnabled: null, globalProfile: null, runtime: null, roles: [], blockers: ['资料不可读'] }
        return Promise.reject('启用保存未确认')
      }
      if (command === 'stop_care') { current = { ...current, observation: 3, owner: null }; return Promise.resolve() }
      return Promise.resolve(current)
    })
    const runtime = createCareRuntime(call, () => true); await runtime.refresh(); await runtime.start()
    expect(runtime.loaded.value).toBe(false); expect(runtime.view.value?.runtimeEnabled).toBeNull(); expect(runtime.view.value?.owner?.id).toBe('retained'); expect(runtime.canStart.value).toBe(false)
    expect(await runtime.stop()).toBe(true); expect(call.mock.calls.find(call => call[0] === 'stop_care')).toEqual(['stop_care', { input: { target: 'owner', id: 'retained' } }])
    expect(runtime.view.value?.owner).toBeNull(); expect(runtime.view.value?.runtimeEnabled).toBeNull()
  })
  it('an earlier snapshot cannot overwrite the fresh owner observed after start', async () => {
    const old = deferred<CareView>(); let reads = 0
    const call = vi.fn().mockImplementation(command => { if (command === 'start_care') return Promise.resolve('new'); if (++reads === 2) return old.promise; return Promise.resolve(reads < 4 ? snapshot(reads) : snapshot(5, owner('new'))) })
    const runtime = createCareRuntime(call, () => true); await runtime.refresh(); const polling = runtime.refresh()
    // A running read blocks start until its completion. Resolve a later observation first.
    await runtime.refresh(); const action = runtime.start(); await action; old.resolve(snapshot(2)); await polling
    expect(call.mock.calls.filter(call => call[0] === 'start_care')).toHaveLength(1); expect(runtime.view.value?.owner?.id).toBe('new')
  })
  it('a late polling error cannot replace a later successful observation', async () => {
    const old = deferred<CareView>(); let reads = 0
    const call = vi.fn().mockImplementation(() => ++reads === 1 ? old.promise : Promise.resolve(snapshot(3, owner())))
    const runtime = createCareRuntime(call, () => true); const first = runtime.refresh(); await runtime.refresh(); old.reject('迟到读取失败'); await first
    expect(runtime.loaded.value).toBe(true); expect(runtime.loadError.value).toBe(''); expect(runtime.view.value?.observation).toBe(3)
  })
  it('lower native observations cannot roll the owner or pending state backward', async () => {
    const call = vi.fn().mockResolvedValueOnce({ ...snapshot(9, owner('current')), pendingId: 'pending-current' }).mockResolvedValueOnce(snapshot(8))
    const runtime = createCareRuntime(call, () => true); await runtime.refresh(); await runtime.refresh()
    expect(runtime.view.value?.owner?.id).toBe('current'); expect(runtime.view.value?.pendingId).toBe('pending-current')
  })
  it('a later native observation from an earlier request does not reopen stale read errors', async () => {
    const first = deferred<CareView>(), middle = deferred<CareView>(), last = deferred<CareView>(); let reads = 0
    const call = vi.fn().mockImplementation(() => [first.promise, middle.promise, last.promise][reads++]!)
    const runtime = createCareRuntime(call, () => true); const a = runtime.refresh(), b = runtime.refresh(), c = runtime.refresh()
    last.resolve(snapshot(8, owner('current'))); await c; first.resolve({ ...snapshot(9, owner('current')), pendingId: 'held-pending' }); await a; middle.reject('过期读取失败'); await b
    expect(runtime.view.value?.observation).toBe(9); expect(runtime.view.value?.owner?.id).toBe('current'); expect(runtime.view.value?.pendingId).toBe('held-pending'); expect(runtime.loaded.value).toBe(true); expect(runtime.loadError.value).toBe('')
  })
  it('load errors disable start while retaining a known owner for stop retry', async () => {
    const call = vi.fn().mockResolvedValueOnce(snapshot(1, owner('known'))).mockRejectedValueOnce('读取失败').mockRejectedValueOnce('停止待重试').mockResolvedValueOnce(snapshot(2, owner('known', 'stopRequired')))
    const runtime = createCareRuntime(call, () => true); await runtime.refresh(); await runtime.refresh(); expect(runtime.canStart.value).toBe(false); await runtime.stop()
    expect(call.mock.calls.find(call => call[0] === 'stop_care')?.[1]).toEqual({ input: { target: 'owner', id: 'known' } })
  })
  it('attach only polls and detach never stops or clears the native owner', async () => {
    vi.useFakeTimers(); let reads = 0
    const call = vi.fn().mockImplementation(() => Promise.resolve(snapshot(++reads, owner('persistent'))))
    const runtime = createCareRuntime(call, () => true); const detach = runtime.attach(); await Promise.resolve(); await vi.advanceTimersByTimeAsync(1500)
    expect(call.mock.calls.length).toBeGreaterThanOrEqual(2); detach(); detach(); const count = call.mock.calls.length; await vi.advanceTimersByTimeAsync(6000)
    expect(call.mock.calls).toHaveLength(count); expect(runtime.view.value?.owner?.id).toBe('persistent'); expect(call.mock.calls.every(call => call[0] === 'care_snapshot')).toBe(true)
    const again = runtime.attach(); await Promise.resolve(); expect(runtime.view.value?.owner?.id).toBe('persistent'); again()
  })
  it('tray on rereads all revisions and shares the existing start action', async () => {
    let current=snapshot(1)
    const call=vi.fn().mockImplementation(async command=>{if(command==='start_care'){current=snapshot(3,owner('tray-original'));return 'tray-original'}return current})
    const runtime=createCareRuntime(call,()=>true);await runtime.refresh();current={...snapshot(2),runtimeRevision:'runtime-fresh'}
    expect(await runtime.requestFromTray(true)).toBe(true)
    expect(call.mock.calls.find(row=>row[0]==='start_care')?.[1]).toEqual({input:{accountRevision:'accounts-1',settingsRevision:'settings-1',runtimeRevision:'runtime-fresh'}})
    expect(runtime.view.value?.owner?.id).toBe('tray-original')
  })
  it('tray off stops the fresh original owner and never adopts the cached owner',async()=>{
    let current=snapshot(1,owner('old'));const call=vi.fn().mockImplementation(async command=>{if(command==='stop_care'){current=snapshot(3);return}return current})
    const runtime=createCareRuntime(call,()=>true);await runtime.refresh();current=snapshot(2,owner('current'))
    expect(await runtime.requestFromTray(false)).toBe(true)
    expect(call.mock.calls.find(row=>row[0]==='stop_care')?.[1]).toEqual({input:{target:'owner',id:'current'}})
    expect(call.mock.calls.some(row=>row[0]==='start_care')).toBe(false)
  })
  it('failed tray start preserves enabled intent and pending records without replay',async()=>{
    let current={...snapshot(1),runtimeEnabled:true};const call=vi.fn().mockImplementation(async command=>{if(command==='start_care'){current={...snapshot(2),runtimeEnabled:true,pendingId:'unknown-original'};throw 'Original reservation unresolved'}return current})
    const runtime=createCareRuntime(call,()=>true)
    expect(await runtime.requestFromTray(true)).toBe(false)
    expect(runtime.view.value?.runtimeEnabled).toBe(true);expect(runtime.view.value?.pendingId).toBe('unknown-original');expect(runtime.actionError.value).toBe('Original reservation unresolved')
    expect(call.mock.calls.filter(row=>row[0]==='start_care')).toHaveLength(1);expect(call.mock.calls.some(row=>row[0]==='stop_care')).toBe(false)
  })
  it('native tray toggle uses fresh persisted enabled intent without an owner and stops by its revision',async()=>{
    let current:CareView={...snapshot(1),runtimeEnabled:true,runtimeRevision:'stored-original',pendingId:'pending-original'}
    const call=vi.fn().mockImplementation(async command=>{if(command==='stop_care'){current={...snapshot(2),pendingId:'pending-original'};return}return current})
    const runtime=createCareRuntime(call,()=>true);expect(await runtime.requestFromTray()).toBe(true)
    expect(call.mock.calls.find(row=>row[0]==='stop_care')?.[1]).toEqual({input:{target:'storedIntent',runtimeRevision:'stored-original'}})
    expect(call.mock.calls.some(row=>row[0]==='start_care')).toBe(false);expect(runtime.view.value?.pendingId).toBe('pending-original')
  })
  it('non-Tauri lifecycle never invokes native commands or claims a loaded state', async () => {
    const call = vi.fn(); const runtime = createCareRuntime(call, () => false); const detach = runtime.attach()
    expect(await runtime.refresh()).toBe(false); expect(await runtime.start()).toBe(false); expect(await runtime.stop()).toBe(false); detach()
    expect(call).not.toHaveBeenCalled(); expect(runtime.loaded.value).toBe(false)
  })
  it('malformed native snapshots cannot enable the start button', async () => {
    const call = vi.fn().mockResolvedValue({ observation: 1, owner: null })
    const runtime = createCareRuntime(call, () => true); await runtime.refresh(); expect(runtime.loaded.value).toBe(false); expect(runtime.canStart.value).toBe(false); expect(runtime.loadError.value).toBe('托管状态读取失败')
  })
})
