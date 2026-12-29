import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, onBeforeUnmount, onMounted, ref, type App } from 'vue'
import DataTransfer from './components/DataTransfer.vue'
import { applySettings, cloneSettings, settingsBusy, settingsLoaded, settingsState, type SettingsSnapshot } from './settings'
import type { MigrationStatus } from './types'

const host = vi.hoisted(() => ({ native: true, invoke: vi.fn(), listen: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: host.invoke, isTauri: () => host.native }))
vi.mock('@tauri-apps/api/event', () => ({ listen: host.listen }))
vi.mock('./components/SettingsBackup.vue',()=>({default:defineComponent({props:['blocked'],emits:['busy'],setup:(p,{emit})=>()=>h('button',{'aria-label':'设置备份独占检查',disabled:p.blocked,onClick:()=>emit('busy',true)},'检查备份')})}))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({ props: ['disabled', 'loading'], setup: (p, { attrs, slots }) => () => h('button', { ...attrs, disabled: p.disabled || p.loading }, slots.default?.()) }),
  NInput: defineComponent({ props: ['value', 'disabled', 'type'], emits: ['update:value'], setup: (p, { attrs, emit }) => () => h(p.type === 'textarea' ? 'textarea' : 'input', { ...attrs, value: p.value, disabled: p.disabled, type: p.type, onInput: (e: Event) => emit('update:value', (e.target as HTMLInputElement).value) }) }),
  NSelect: defineComponent({
    props: { value: String, disabled: Boolean, options: { type: Array<{ label: string; value: string }>, default: () => [] } },
    emits: ['update:value'],
    setup: (p, { attrs, emit }) => () => h('select', {
      ...attrs, value: p.value ?? '', disabled: p.disabled,
      onChange: (e: Event) => emit('update:value', (e.target as HTMLSelectElement).value || null),
    }, [h('option', { value: '' }), ...p.options.map(o => h('option', { value: o.value }, o.label))]),
  }),
  NCheckbox: defineComponent({ props: ['checked', 'disabled'], emits: ['update:checked'], setup: (p, { emit, slots }) => () => h('label', [h('input', { type: 'checkbox', checked: p.checked, disabled: p.disabled, onChange: (e: Event) => emit('update:checked', (e.target as HTMLInputElement).checked) }), slots.default?.()]) }),
}))

let app: App | undefined, root: HTMLDivElement
let transferResult: unknown, view: {busy:boolean;paused:boolean;restartRequired:boolean;error:string|null}, changed: () => void
let giftPicker: unknown, giftSaved: SettingsSnapshot | undefined
const defaultSettings = cloneSettings(settingsState.value)
const mutations = () => host.invoke.mock.calls.filter(c => ['export_migration_package','import_migration_package','migration_resume_device'].includes(c[0]))
const records = vi.fn()
const secret = 'temporary-transfer-passphrase'
function deferred<T>() { let resolve!: (v: T) => void, reject!: (r: unknown) => void; const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no }); return { promise, resolve, reject } }
async function settle() { for (let i = 0; i < 8; i++) { await Promise.resolve(); await nextTick() } }
function mount(busyOperations = false) {
  let transfer!: InstanceType<typeof DataTransfer>
  root = document.createElement('div'); document.body.append(root)
  app = createApp(defineComponent({
    setup() {
      const migrationStatus = ref<MigrationStatus | null>(null), statusReady = ref(false), statusError = ref('')
      let alive = true, request = 0, stop: (() => void) | undefined
      const invalidate = () => { statusReady.value = false; statusError.value = ''; return ++request }
      const refreshStatus = async () => {
        if (!alive || !host.native) return
        const token = invalidate()
        try {
          const snapshot = await host.invoke('migration_snapshot') as MigrationStatus
          if (alive && token === request) { migrationStatus.value = snapshot; statusReady.value = true }
        } catch (cause) {
          if (alive && token === request) statusError.value = String(cause)
        }
      }
      onMounted(() => {
        if (!host.native) return
        void refreshStatus()
        void host.listen('migration-transfer-changed', refreshStatus).then((unlisten: () => void) => { if (alive) stop = unlisten; else unlisten() })
      })
      onBeforeUnmount(() => { alive = false; stop?.() })
      return () => h(DataTransfer, {
        ref: (value: unknown) => { if (value) transfer = value as InstanceType<typeof DataTransfer> },
        busyOperations, migrationStatus: migrationStatus.value, statusReady: statusReady.value,
        statusError: statusError.value, refreshStatus, onInvalidateStatus: invalidate, onRecord: records,
      })
    },
  }))
  app.mount(root)
  return transfer
}
function button(label: string) { const b = [...root.querySelectorAll('button')].find(b => b.textContent?.trim() === label); expect(b).toBeDefined(); return b! }
async function enter(label: string, value: string) { const input = root.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!; expect(input).not.toBeNull(); input.value = value; input.dispatchEvent(new Event('input', { bubbles: true })); await nextTick() }
async function stopped() { const input = root.querySelector<HTMLInputElement>('input[type="checkbox"]')!; input.checked = true; input.dispatchEvent(new Event('change', { bubbles: true })); await nextTick() }
async function exportReady() { await settle(); await enter('迁移密码', secret); await enter('确认迁移密码', secret); await stopped() }
function giftSettings() {
  const state = cloneSettings(defaultSettings)
  state.revision = 'legacy-revision'
  state.presets = { original: { name: '旧方案', tasks: ['giftcode', 'sign', 'giftcode'],
    params: { giftcode: { codes_file: 'original-codes.txt', codes: 'EXTRA', dry_run: false } } } }
  applySettings(state)
  return state
}
async function chooseGiftPreset() {
  const choice = root.querySelector<HTMLSelectElement>('select[aria-label="预设外置码表"]')!
  choice.value = 'original'; choice.dispatchEvent(new Event('change', { bubbles: true })); await nextTick()
}
beforeEach(() => {
  host.native = true; host.invoke.mockReset(); host.listen.mockReset(); records.mockReset(); transferResult = null
  applySettings(cloneSettings(defaultSettings)); settingsLoaded.value = false; settingsBusy.value = false
  giftPicker = null; giftSaved = undefined
  view = {busy:false,paused:false,restartRequired:false,error:null}
  host.listen.mockImplementation(async (_name, callback) => { changed = callback; return () => {} })
  host.invoke.mockImplementation(async (command:string) => {
    if (command === 'migration_snapshot') return {...view}
    if (command === 'pick_gift_codes') return giftPicker
    if (command === 'save_gift_preset_codes' && giftSaved) return giftSaved
    if (command === 'migration_resume_device') { view = {...view,paused:false}; return {...view} }
    if (command === 'export_migration_package' || command === 'import_migration_package') {
      const result = await transferResult
      if (result) { const summary = result as {restartRequired:boolean}; view = {...view,paused:true,restartRequired:summary.restartRequired} }
      return result
    }
    throw new Error(`Unexpected transfer IPC ${command}`)
  })
})
afterEach(() => { app?.unmount(); app = undefined; root?.remove() })

describe('encrypted cross-device transfer form', () => {
  it('keeps a picked code file in a draft until the original preset is explicitly saved', async () => {
    const before = giftSettings()
    mount(); await exportReady(); await chooseGiftPreset()
    button('选择预设码表 TXT').click(); await settle()
    expect(root.querySelector('[aria-label="所选文件礼包码"]')).toBeNull()
    expect(host.invoke).not.toHaveBeenCalledWith('save_gift_preset_codes', expect.anything())
    giftPicker = 'PART_ONE\nPART_TWO'
    button('选择预设码表 TXT').click(); await settle()
    expect(button('选择位置并加密导出').disabled).toBe(true)
    expect(root.querySelector<HTMLTextAreaElement>('[aria-label="所选文件礼包码"]')?.value).toBe(giftPicker)
    expect(settingsState.value.presets.original.params.giftcode.codes_file).toBe('original-codes.txt')
    giftSaved = cloneSettings(before)
    giftSaved.revision = 'portable-revision'
    giftSaved.presets.original.params.giftcode.codes_file = ''
    giftSaved.presets.original.params.giftcode.codes = 'PART_ONE\nPART_TWO\nEXTRA'
    button('保存到预设').click(); await settle()
    expect(host.invoke.mock.calls.filter(([command]) => command === 'save_gift_preset_codes')).toEqual([
      ['save_gift_preset_codes', { key: 'original', revision: 'legacy-revision', codes: 'PART_ONE\nPART_TWO' }],
    ])
    expect(settingsState.value.revision).toBe('portable-revision')
    expect(root.textContent).toContain('预设码表已保存为文本')
    expect(button('选择位置并加密导出').disabled).toBe(false)
    expect(mutations()).toEqual([])
  })
  it('discards a late picker reply after the settings revision changes', async () => {
    const before = giftSettings()
    const pending = deferred<string>(); giftPicker = pending.promise
    mount(); await settle(); await chooseGiftPreset()
    button('选择预设码表 TXT').click(); await settle()
    applySettings({ ...before, revision: 'new-owner' })
    pending.resolve('STALE'); await settle()
    expect(root.querySelector('[aria-label="所选文件礼包码"]')).toBeNull()
    expect(host.invoke).not.toHaveBeenCalledWith('save_gift_preset_codes', expect.anything())
  })
  it('focuses the import form without opening a file picker or clearing an existing import draft', async () => {
    const transfer = mount(); await settle()
    transfer.focusImport(); await nextTick()
    expect(document.activeElement).toBe(root.querySelector('[aria-label="跨设备迁移"]'))
    expect(root.querySelector('[aria-label="确认迁移密码"]')).toBeNull()
    expect(button('选择迁移包并导入').disabled).toBe(true)
    await enter('迁移密码', secret)
    transfer.focusImport(); await nextTick()
    expect(root.querySelector<HTMLInputElement>('[aria-label="迁移密码"]')?.value).toBe(secret)
    expect(mutations()).toHaveLength(0)
  })
  it('requires the original-device stop acknowledgement and matching export password before invoking the host', async () => {
    mount(); await enter('迁移密码', secret); await enter('确认迁移密码', secret)
    expect(button('选择位置并加密导出').disabled).toBe(true)
    await stopped(); await enter('确认迁移密码', 'different-passphrase')
    expect(button('选择位置并加密导出').disabled).toBe(true)
    await enter('确认迁移密码', secret); expect(button('选择位置并加密导出').disabled).toBe(false)
    expect(mutations()).toHaveLength(0)
  })
  it('sends one native picker request and clears secrets before the result arrives', async () => {
    const request = deferred<unknown>(); transferResult = request.promise; mount(); await exportReady()
    button('选择位置并加密导出').click(); button('选择位置并加密导出').click(); await settle()
    expect(mutations()).toEqual([['export_migration_package', { input: { password: secret, sourceStopped: true } }]])
    expect([...root.querySelectorAll<HTMLInputElement>('input[type="password"]')].map(i => i.value)).toEqual(['', ''])
    request.resolve({ accounts: 2, files: 9, generationChanged:false, originalDeviceMustRemainStopped:true, restartRequired: false }); await settle()
    expect(root.textContent).toContain('2 个账号、9 个文件'); expect(records).toHaveBeenCalledTimes(1)
    expect(JSON.stringify(records.mock.calls)).not.toContain(secret)
  })
  it('imports with the supplied password and preserves a rejected attempt without an automatic retry', async () => {
    const request = deferred<unknown>(); transferResult = request.promise; mount(); button('导入迁移包').click(); await nextTick()
    expect(root.querySelector('[aria-label="确认迁移密码"]')).toBeNull()
    await enter('迁移密码', secret); await stopped(); button('选择迁移包并导入').click(); await settle()
    request.reject('迁移密码不正确或文件已损坏'); await settle()
    expect(mutations()).toHaveLength(1); expect(root.textContent).toContain('迁移密码不正确或文件已损坏')
    expect(button('选择迁移包并导入').disabled).toBe(true); expect(root.querySelector<HTMLInputElement>('[aria-label="迁移密码"]')?.value).toBe('')
    expect(root.querySelector<HTMLInputElement>('input[type="checkbox"]')?.checked).toBe(false)
  })
  it('cancelled selection reports no success and creates no follow-up request', async () => {
    transferResult = null; mount(); await exportReady(); button('选择位置并加密导出').click(); await settle()
    expect(root.textContent).toContain('已取消文件选择'); expect(records).not.toHaveBeenCalled(); expect(mutations()).toHaveLength(1)
  })
  it('uses the native UTF-8 password bounds for existing Unicode packages', async () => {
    mount(); button('导入迁移包').click(); await nextTick(); await stopped()
    await enter('迁移密码', '迁移用密码'); expect(button('选择迁移包并导入').disabled).toBe(false)
    await enter('迁移密码', '密'.repeat(400)); expect(button('选择迁移包并导入').disabled).toBe(true)
    await enter('迁移密码', 'passphrase-with-\0-null'); expect(button('选择迁移包并导入').disabled).toBe(true)
    expect(mutations()).toHaveLength(0)
  })
  it('a settings-only backup review excludes an overlapping full migration',async()=>{
    mount();await exportReady();expect(button('选择位置并加密导出').disabled).toBe(false)
    root.querySelector<HTMLButtonElement>('[aria-label="设置备份独占检查"]')!.click();await settle()
    expect(button('选择位置并加密导出').disabled).toBe(true);expect(button('导出排错包').disabled).toBe(true);expect(mutations()).toEqual([])
  })
  it('an active diagnostic picker keeps the migration and settings-only pickers unavailable',async()=>{
    const pending=deferred<unknown>();mount();await exportReady()
    host.invoke.mockImplementation(async(command:string)=>command==='export_diagnostic_package'?pending.promise:{revision:'original'})
    button('导出排错包').click();await settle()
    expect(button('选择位置并加密导出').disabled).toBe(true);expect(button('检查备份').disabled).toBe(true)
    pending.resolve({cancelled:true,settings:0,history:0,logs:0,skipped:[]});await settle()
    expect(button('选择位置并加密导出').disabled).toBe(false);expect(button('检查备份').disabled).toBe(false)
  })
  it('a committed import requires restart and never starts or reconnects any role', async () => {
    transferResult = { accounts: 1, files: 5, generationChanged:true, originalDeviceMustRemainStopped:true, restartRequired: true }; mount(); button('导入迁移包').click(); await nextTick()
    await enter('迁移密码', secret); await stopped(); button('选择迁移包并导入').click(); await settle()
    expect(root.textContent).toContain('关闭并重新打开应用'); expect(root.querySelector('input[aria-label="迁移密码"]')).toBeNull();expect(button('导出排错包').disabled).toBe(true)
    expect(button('导出迁移包').disabled).toBe(true); expect(button('导入迁移包').disabled).toBe(true)
    expect(mutations().map(c => c[0])).toEqual(['import_migration_package'])
  })
  it('an unfinished result after unmount does not publish or schedule another operation', async () => {
    const request = deferred<unknown>(); transferResult = request.promise; mount(); await exportReady(); button('选择位置并加密导出').click(); await settle()
    app!.unmount(); app = undefined; request.resolve({ accounts: 1, files: 1, generationChanged:false, originalDeviceMustRemainStopped:true, restartRequired: false }); await settle()
    expect(records).not.toHaveBeenCalled(); expect(mutations()).toHaveLength(1)
  })
  it('reopened source-device pause requires an explicit destination stop acknowledgement before resume', async () => {
    view.paused = true; mount(); await settle()
    expect(root.textContent).toContain('本机处于迁移暂停'); expect(button('恢复本机运行').disabled).toBe(true)
    expect(mutations()).toHaveLength(0); await stopped(); button('恢复本机运行').click(); await settle()
    expect(mutations().map(c => c[0])).toEqual(['migration_resume_device'])
    expect(root.textContent).not.toContain('本机处于迁移暂停'); expect(button('选择位置并加密导出').disabled).toBe(true)
  })
  it('a failed transfer rereads a paused host and keeps both its error and the recovery action', async () => {
    const request = deferred<unknown>(); transferResult = request.promise; mount(); await exportReady()
    button('选择位置并加密导出').click(); await settle(); view.paused = true; request.reject('磁盘写入未完成'); await settle()
    expect(root.textContent).toContain('磁盘写入未完成'); expect(root.textContent).toContain('本机处于迁移暂停')
    expect(button('恢复本机运行').disabled).toBe(true); expect(mutations()).toHaveLength(1)
  })
  it('selects a return package without resuming work and stays paused after cancel or failure', async () => {
    view.paused = true; mount(); await settle()
    expect(button('导出迁移包').disabled).toBe(true)
    button('导入迁移包').click(); await settle()
    for (const reject of [false, true]) {
      const request = deferred<unknown>(); transferResult = request.promise
      await enter('迁移密码', secret); await stopped()
      expect(button('选择迁移包并导入').disabled).toBe(false)
      button('选择迁移包并导入').click(); await settle()
      expect(button('恢复本机运行').disabled).toBe(true)
      if (reject) request.reject('回迁包与上次导出不匹配')
      else request.resolve(null)
      await settle()
      expect(root.textContent).toContain(reject ? '回迁包与上次导出不匹配' : '已取消文件选择')
      expect(root.textContent).toContain('本机处于迁移暂停')
      expect(button('选择迁移包并导入').disabled).toBe(true)
      expect(button('恢复本机运行').disabled).toBe(true)
    }
    expect(mutations().map(c => c[0])).toEqual(['import_migration_package', 'import_migration_package'])
  })
  it('rejects return UI admission for an unreadable hold and requires restart after a valid return', async () => {
    view = {...view,paused:true,error:'暂停标记无法验证'}
    const transfer = mount(); await settle()
    expect(button('导入迁移包').disabled).toBe(true)
    transfer.focusImport(); await settle()
    expect(root.textContent).toContain('暂停标记无法验证')
    view.error = null; changed(); await settle()
    button('导入迁移包').click(); await settle()
    transferResult = { accounts: 1, files: 5, generationChanged:true, originalDeviceMustRemainStopped:true, restartRequired: true }
    await enter('迁移密码', secret); await stopped()
    button('选择迁移包并导入').click(); await settle()
    expect(root.textContent).toContain('关闭并重新打开应用')
    expect(root.textContent).not.toContain('恢复本机运行')
    expect(mutations().map(c => c[0])).toEqual(['import_migration_package'])
  })
  it('unreadable or externally busy host state cannot be bypassed by a complete password form', async () => {
    host.invoke.mockRejectedValue('迁移状态暂不可读'); mount(); await exportReady()
    expect(button('选择位置并加密导出').disabled).toBe(true); expect(root.textContent).toContain('迁移状态暂不可读')
    host.invoke.mockImplementation(async () => ({...view,busy:true})); button('重新读取迁移状态').click(); await settle()
    expect(root.textContent).not.toContain('迁移状态暂不可读'); expect(button('选择位置并加密导出').disabled).toBe(true)
    view.busy = false; host.invoke.mockImplementation(async () => ({...view})); changed(); await settle()
    expect(button('选择位置并加密导出').disabled).toBe(false); expect(mutations()).toHaveLength(0)
  })
  it('local active operations block a valid form, and browser previews perform no native operation', async () => {
    mount(true); await exportReady(); expect(button('选择位置并加密导出').disabled).toBe(true); expect(mutations()).toHaveLength(0)
    app!.unmount(); root.remove(); host.native = false; mount(); await settle(); expect(root.textContent).toBe(''); expect(mutations()).toHaveLength(0)
  })
})
