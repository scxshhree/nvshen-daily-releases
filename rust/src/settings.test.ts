import { beforeEach, describe, expect, it, vi } from 'vitest'
import { reactive } from 'vue'
import contract from '../data/settings-contract.json'
import { careSections, readCare, writeCare } from './care-fields'
import { cloneSettings, loadSettings, saveWorkspace, settingsState, settingsError, settingsLoaded, settingsBusy } from './settings'

const native = vi.hoisted(() => ({ value: true, invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => native.value, invoke: native.invoke }))
beforeEach(() => { native.value = true; native.invoke.mockReset(); settingsLoaded.value = false; settingsBusy.value = false; settingsError.value = '' })
describe('protected preferences state', () => {
  it('keeps dispatch editor limits compatible with saved legacy values without changing defaults', () => {
    const fields = contract.params.dispatch.fields
    expect(fields.find(field => field.name === 'max_orders')).toMatchObject({ min: 0, max: 100, default: 3 })
    expect(fields.find(field => field.name === 'refresh_max')).toMatchObject({ min: 0, max: 1000, default: 8 })
  })
  it('clones Vue reactive preferences without retaining mutable references', () => {
    const value = reactive({ nested: { value: true } }); const clone = cloneSettings(value); clone.nested.value = false
    expect(value.nested.value).toBe(true)
  })
  it('every caretaker preference has an editor, excluding role identity and schema', () => {
    const fields = new Set(careSections.flatMap(section => section.fields.map(field => field.path)))
    function check(value: Record<string, unknown>, prefix = '') {
      for (const [key, child] of Object.entries(value)) {
        if (['roles', 'schema'].includes(key)) continue
        const path = prefix ? `${prefix}.${key}` : key
        if (child && typeof child === 'object' && !Array.isArray(child)) check(child as Record<string, unknown>, path)
        else expect(path === 'concurrency' || fields.has(path), path).toBe(true)
      }
    }
    check(contract.careDefaults)
    expect(fields.size).toBe(careSections.reduce((sum, section) => sum + section.fields.length, 0))
  })
  it('changes only the named caretaker field and keeps name-only targets intact', () => {
    const draft = cloneSettings(contract.careDefaults) as Record<string, unknown>
    writeCare(draft, 'gem.assassinate', true); writeCare(draft, 'gem.target_name', 'Fixture')
    expect(readCare(draft, 'gem.target_rid')).toBe(0); expect(readCare(draft, 'gem.target_name')).toBe('Fixture')
    expect(readCare(draft, 'dispatch.unlimited')).toBe(true); expect(contract.careDefaults.gem.assassinate).toBe(false)
  })
  it('failed load never saves a default over an unreadable store', async () => {
    native.invoke.mockRejectedValue('设置文件不可用'); await loadSettings()
    expect(settingsLoaded.value).toBe(false); expect(settingsError.value).toContain('不可用')
    await expect(saveWorkspace({ dense: true, autoReconnect: true }, [])).rejects.toThrow()
    expect(native.invoke.mock.calls.map(call => call[0])).toEqual(['workspace_settings'])
  })
  it('saves preferences with the known revision and leaves source state unchanged on conflict', async () => {
    settingsLoaded.value = true; settingsState.value.revision = 'known-revision'
    const before = cloneSettings(settingsState.value); native.invoke.mockRejectedValue('设置已变化')
    await expect(saveWorkspace({ dense: false, autoReconnect: false }, ['sign'])).rejects.toBe('设置已变化')
    expect(settingsState.value).toEqual(before); expect(settingsBusy.value).toBe(false)
    expect(native.invoke.mock.calls[0]).toEqual(['save_workspace_settings', { revision: 'known-revision', workspace: { dense: false, autoReconnect: false }, selected: ['sign'] }])
  })
  it.each(['value','error'])('ignores an older settings read after a successful save: %s',async(outcome)=>{
    settingsLoaded.value=true
    const old=cloneSettings(settingsState.value), saved={...old,revision:'saved-later',selected:['sign']}
    let finish!:()=>void
    native.invoke.mockImplementation(command=>command==='workspace_settings'
      ?new Promise((resolve,reject)=>{finish=()=>outcome==='value'?resolve(old):reject('旧读取失败')})
      :Promise.resolve(saved))
    const loading=loadSettings()
    await saveWorkspace(saved.workspace,saved.selected)
    finish();await loading
    expect(settingsState.value).toEqual(saved);expect(settingsLoaded.value).toBe(true);expect(settingsError.value).toBe('')
  })
})
