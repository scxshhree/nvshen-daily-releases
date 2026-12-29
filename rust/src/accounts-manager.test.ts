import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App, type Ref } from 'vue'
import AccountsManager from './components/AccountsManager.vue'
import { accountStore, accountStoreError, refreshAccountStore } from './accounts'
import type { AccountRoleCache, AccountStoreSnapshot } from './types'

const state = vi.hoisted(() => ({ native: true, invoke: vi.fn(), prepareSaved:vi.fn(), querySaved:vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => state.native, invoke: state.invoke }))
vi.mock('./components/LoginPanel.vue', () => ({ default: defineComponent({ setup: (_, { expose }) => { expose({ querySaved:state.querySaved,prepareSaved:state.prepareSaved }); return () => h('div') } }) }))
vi.mock('./components/AccountBatch.vue', () => ({ default: defineComponent({ props:['selected','tasks','enabledTasks'],setup:(_, {slots})=>()=>h('div',slots.default?.()) }) }))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({ props: ['disabled', 'attrType'], setup: (props, { attrs, slots }) => () => h('button', { ...attrs, type: props.attrType || 'button', disabled: props.disabled }, slots.default?.()) }),
  NInput: defineComponent({ props: ['value', 'type', 'placeholder', 'disabled'], emits: ['update:value'], setup: (props, { emit }) => () => h('input', { type: props.type || 'text', placeholder: props.placeholder, value: props.value, disabled: props.disabled, onInput: (event: Event) => emit('update:value', (event.target as HTMLInputElement).value) }) }),
  NSelect: defineComponent({ props: ['value','options','disabled'], emits:['update:value'], setup: (props,{attrs,emit}) => () => h('select',{...attrs,value:props.value,disabled:props.disabled,onChange:(event:Event)=>emit('update:value',(event.target as HTMLSelectElement).value)},(props.options || []).map((row:{value:string;label:string})=>h('option',{value:row.value},row.label))) }),
  NDataTable: defineComponent({ props: ['columns', 'data','rowProps'], setup: props => () => h('div', (props.data || []).map((row: unknown) => h('div', {role:'row',...props.rowProps?.(row)}, (props.columns || []).map((column: { render?: (value: unknown) => unknown }) => column.render?.(row))))) }),
  NTag: defineComponent({ setup: (_, { slots }) => () => h('span', slots.default?.()) }),
  NTooltip: defineComponent({ setup: (_, { slots }) => () => slots.trigger?.() }),
  NModal: defineComponent({ props: ['show', 'title'], setup: (props, { slots }) => () => props.show ? h('section', { role: 'dialog' }, [h('h2', props.title), slots.default?.()]) : null }),
  NSwitch: defineComponent({ setup: () => () => h('div') }),
  NCheckbox: defineComponent({ props: ['checked', 'disabled'], emits: ['update:checked'], setup: (props, { attrs, slots, emit }) => () => h('label', [
    h('input', { ...attrs, type: 'checkbox', checked: props.checked, disabled: props.disabled, onChange: (event: Event) => emit('update:checked', (event.target as HTMLInputElement).checked) }),
    slots.default?.(),
  ]) }),
}))

let app: App | undefined
let root: HTMLDivElement
let records: unknown[][]
let selected: Ref<string[]>
const removalBlocked = ref(false)
const migrationBlocked = ref(false)
const empty: AccountStoreSnapshot = { revision: null, accounts: [] }
const existing: AccountStoreSnapshot = { revision: 'revision-1', accounts: [{ id: 'id-1', account: 'fixture', channel: 'gjx', note: '', enabled: true, primaryRole: null, hasPassword: true }] }
const many: AccountStoreSnapshot = { ...existing, accounts: [
  ...existing.accounts,
  { ...existing.accounts[0]!, id: 'id-2', account: 'other', channel: 'h365', enabled: false,
    primaryRole: { rid: 17, serverId: 'ns_10', name: 'Bound' } },
  { ...existing.accounts[0]!, id: 'id-3', account: 'untouched' },
] }
function mount(ids: string[] = []) {
  selected = ref(ids)
  root = document.createElement('div'); document.body.append(root)
  app = createApp({ render: () => h(AccountsManager, {
    selected: selected.value, tasks: [], enabledTasks: [], bulkRemovalBlocked: removalBlocked.value,
    loginBlocked: migrationBlocked.value,
    onSelection: ids => { selected.value = ids },
    onRecord: (...args: unknown[]) => records.push(args),
  }) })
  app.mount(root)
}
async function settle() { await Promise.resolve(); await nextTick(); await Promise.resolve(); await nextTick() }
async function click(text: string) { const button = [...root.querySelectorAll('button')].find(button => button.textContent === text)!; expect(button).toBeDefined(); button.click(); await settle() }
async function fill(placeholder: string, value: string) { const input = [...root.querySelectorAll('input')].find(input => input.placeholder === placeholder)!; input.value = value; input.dispatchEvent(new Event('input', { bubbles: true })); await nextTick() }
function submit() { root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })) }

beforeEach(() => { state.native = true; state.invoke.mockReset(); state.prepareSaved.mockClear(); state.querySaved.mockClear(); state.invoke.mockResolvedValue(empty); accountStore.value = structuredClone(empty); accountStoreError.value = ''; records = []; removalBlocked.value = false; migrationBlocked.value = false })
afterEach(() => { app?.unmount(); app = undefined; root?.remove() })

describe('explicit account management', () => {
  it('double-click fills the form; only the explicit login button asks to connect the verified binding',async()=>{
    state.invoke.mockResolvedValue(existing);mount();await settle()
    root.querySelector('[role="row"]')!.dispatchEvent(new MouseEvent('dblclick',{bubbles:true}));await settle()
    expect(state.prepareSaved.mock.calls).toEqual([[existing.accounts[0]]]);expect(state.querySaved).not.toHaveBeenCalled()
    root.querySelector<HTMLButtonElement>('button[aria-label="登录fixture"]')!.click();await settle()
    expect(state.querySaved.mock.calls).toEqual([[existing.accounts[0], true]]);expect(state.invoke.mock.calls.map(call=>call[0])).toEqual(['saved_accounts'])
  })
  it('reads metadata on entry and does not save or log in automatically', async () => {
    mount(); await settle(); expect(state.invoke.mock.calls.map(call => call[0])).toEqual(['saved_accounts']); expect(records).toEqual([])
  })
  it('manual add saves the note with the credentials in one command and clears the editor', async () => {
    const note = '  主力账号  '
    const saved:AccountStoreSnapshot = { ...existing, accounts: [{ ...existing.accounts[0]!, note }] }
    state.invoke.mockImplementation(command => Promise.resolve(command === 'add_saved_account' ? saved : empty))
    mount(); await settle(); await click('添加账号'); await fill('账号', 'fixture'); await fill('密码', 'fixture-secret'); await fill('备注', note); submit(); await settle()
    expect(state.invoke.mock.calls.filter(call => call[0] === 'add_saved_account')).toEqual([['add_saved_account', { revision: null, account: 'fixture', password: 'fixture-secret', channel:'gjx', note }]])
    expect(state.invoke.mock.calls.some(call => /query|enter/.test(call[0]))).toBe(false)
    expect(root.querySelector('[role="dialog"]')).toBeNull(); expect(accountStore.value).toEqual(saved)
    expect(JSON.stringify(records)).not.toContain('fixture-secret')
  })
  it('retains pending account editor fields through a migration pause without sending the save', async () => {
    const newAccount = { ...existing.accounts[0]!, id: 'another', account: 'another', note: 'draft-note' }
    const saved = { revision: 'committed', accounts: [...existing.accounts, newAccount] }
    state.invoke.mockImplementation(command => Promise.resolve(command === 'add_saved_account' ? saved : existing))
    mount(); await settle(); await click('添加账号')
    await fill('账号', 'another'); await fill('密码', 'fixture-secret'); await fill('备注', 'draft-note')
    migrationBlocked.value = true; await settle()
    expect(root.querySelector<HTMLButtonElement>('button[type="submit"]')!.disabled).toBe(true)
    submit(); await settle()
    expect(state.invoke.mock.calls.map(([name]) => name)).toEqual(['saved_accounts'])
    expect(root.querySelector<HTMLInputElement>('input[placeholder="备注"]')?.value).toBe('draft-note')
    migrationBlocked.value = false; await settle(); submit(); await settle()
    expect(accountStore.value).toEqual(saved)
    expect(state.invoke.mock.calls.slice(1)).toEqual([['add_saved_account', {
      revision: 'revision-1', account: 'another', channel: 'gjx', password: 'fixture-secret', note: 'draft-note',
    }]])
  })
  it('drops an unconfirmed individual removal on migration pause while keeping offline reads', async () => {
    const cache: AccountRoleCache = { id: 'id-1', revision: existing.revision, state: 'missing', roles: [] }
    state.invoke.mockImplementation(command => Promise.resolve(command === 'saved_account_role_cache' ? cache : existing))
    mount(); await settle()
    root.querySelector<HTMLButtonElement>('button[aria-label="移除fixture"]')!.click(); await settle()
    const confirm = [...root.querySelectorAll<HTMLButtonElement>('[role="dialog"] button')].find(button => button.textContent === '移除')!
    expect(confirm).toBeDefined()
    migrationBlocked.value = true; await settle()
    expect(root.querySelector('[role="dialog"]')).toBeNull()
    for (const label of ['编辑fixture', '移除fixture']) expect(root.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`)!.disabled).toBe(true)
    await click('导入旧账号'); await click('添加账号')
    root.querySelector<HTMLButtonElement>('button[aria-label="查看fixture的角色缓存"]')!.click(); await settle()
    expect(root.querySelector('[role="status"]')?.textContent).toBe('没有角色缓存')
    migrationBlocked.value = false; await settle(); confirm.click(); await settle()
    expect(state.invoke.mock.calls).toEqual([
      ['saved_accounts'], ['saved_account_role_cache', { id: 'id-1', revision: 'revision-1' }],
    ])
  })
  it.each(['value','error'])('keeps the edited account binding when an older refresh returns: %s',async(outcome)=>{
    const bound:AccountStoreSnapshot={revision:'new-binding',accounts:[{...existing.accounts[0]!,primaryRole:{rid:17,serverId:'ns_10',name:'Bound'}}]}
    state.invoke.mockResolvedValueOnce(existing)
    mount();await settle()
    let finish!:()=>void
    state.invoke.mockImplementation(command=>command==='saved_accounts'
      ?new Promise((resolve,reject)=>{finish=()=>outcome==='value'?resolve(existing):reject('旧读取失败')})
      :Promise.resolve(bound))
    const refreshing=refreshAccountStore()
    root.querySelector<HTMLButtonElement>('button[aria-label="编辑fixture"]')!.click();await settle()
    submit();await settle();finish();await refreshing
    expect(accountStore.value).toEqual(bound);expect(accountStoreError.value).toBe('')
  })
  it('editing never retrieves a password and blank preserves the existing password', async () => {
    state.invoke.mockResolvedValue(existing); mount(); await settle()
    root.querySelector<HTMLButtonElement>('button[aria-label="编辑fixture"]')!.click(); await settle()
    expect(root.querySelector<HTMLInputElement>('input[type="password"]')!.value).toBe('')
    submit(); await settle()
    const call = state.invoke.mock.calls.find(call => call[0] === 'edit_saved_account')!
    expect(call[1].edit.password).toBeNull(); expect(call[1].revision).toBe('revision-1')
    expect(state.invoke.mock.calls.some(call => /password|decrypt/.test(call[0]))).toBe(false)
  })
  it.each(['edit', 'add'])('does not apply a delayed %s reply over a freshly loaded binding', async kind => {
    const current: AccountStoreSnapshot = {
      revision: 'newer-binding',
      accounts: [{ ...existing.accounts[0]!, primaryRole: { rid: 17, serverId: 'ns_10', name: 'Bound' } }],
    }
    const command = kind === 'edit' ? 'edit_saved_account' : 'add_saved_account'
    let finish!: (snapshot: AccountStoreSnapshot) => void
    state.invoke.mockImplementation(name => name === command
      ? new Promise(resolve => { finish = resolve })
      : Promise.resolve(existing))
    mount(['id-1']); await settle()
    if (kind === 'edit') {
      root.querySelector<HTMLButtonElement>('button[aria-label="编辑fixture"]')!.click()
      await settle()
    } else {
      await click('添加账号')
      await fill('账号', 'new-fixture')
      await fill('密码', 'fixture-secret')
    }
    submit(); await settle()
    expect(state.invoke.mock.calls.filter(([name]) => name === command)).toHaveLength(1)
    state.invoke.mockResolvedValueOnce(current)
    await refreshAccountStore()
    finish({ ...existing, revision: 'earlier-save' })
    await settle()
    expect(accountStore.value).toEqual(current)
    expect(selected.value).toEqual(['id-1'])
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('已保留当前版本')
    expect(records).toEqual([])
    submit(); await settle()
    expect(state.invoke.mock.calls.filter(([name]) => name === command)).toHaveLength(1)
  })
  it.each([
    { kind: 'edit', newer: false },
    { kind: 'add', newer: false },
    { kind: 'edit', newer: true },
    { kind: 'add', newer: true },
  ])('updates the shared store after leaving a pending $kind unless a newer binding was loaded ($newer)', async ({ kind, newer }) => {
    const original = many.accounts[1]!
    const completed: AccountStoreSnapshot = {
      revision: 'committed-save',
      accounts: kind === 'edit'
        ? many.accounts.map(row => row.id === original.id ? { ...row, note: 'saved after leaving' } : row)
        : [...many.accounts, { ...existing.accounts[0]!, id: 'new-id', account: 'new-fixture' }],
    }
    const advanced: AccountStoreSnapshot = {
      revision: 'newer-binding',
      accounts: completed.accounts.map(row => row.id === original.id
        ? { ...row, primaryRole: { rid: 29, serverId: 'ns_11', name: 'New role' } } : row),
    }
    const command = kind === 'edit' ? 'edit_saved_account' : 'add_saved_account'
    let finish!: (snapshot: AccountStoreSnapshot) => void
    state.invoke.mockImplementation(name => name === command
      ? new Promise(resolve => { finish = resolve })
      : Promise.resolve(many))
    mount(['id-2']); await settle()
    if (kind === 'edit') {
      root.querySelector<HTMLButtonElement>('button[aria-label="编辑other"]')!.click()
      await settle()
      await fill('备注', 'saved after leaving')
    } else {
      await click('添加账号')
      await fill('账号', 'new-fixture')
      await fill('密码', 'fixture-secret')
    }
    submit(); await settle()
    expect(state.invoke.mock.calls.map(([name]) => name)).toEqual(['saved_accounts', command])
    app?.unmount(); app = undefined
    if (newer) {
      state.invoke.mockResolvedValueOnce(advanced)
      await refreshAccountStore()
    }
    finish(completed); await settle()
    expect(accountStore.value).toEqual(newer ? advanced : completed)
    expect(selected.value).toEqual(['id-2'])
    expect(records).toEqual([])
    expect(state.invoke.mock.calls.map(([name]) => name)).toEqual(newer ? ['saved_accounts', command, 'saved_accounts'] : ['saved_accounts', command])
  })
  it('cancelled import and cancelled manual add leave the account list untouched', async () => {
    state.invoke.mockImplementation(command => Promise.resolve(command === 'import_saved_accounts' ? null : existing))
    mount(); await settle(); await click('导入旧账号'); expect(accountStore.value.revision).toBe('revision-1')
    await click('添加账号'); await fill('账号', 'new-fixture'); await fill('密码', 'fixture-secret'); await fill('备注', 'cancelled-note'); await click('取消')
    expect(state.invoke.mock.calls.some(call => call[0] === 'add_saved_account')).toBe(false); expect(accountStore.value.accounts).toHaveLength(1)
    await click('添加账号')
    expect(root.querySelector<HTMLInputElement>('input[placeholder="备注"]')!.value).toBe('')
  })
  it('file import sends the chosen fallback channel without logging in or rewriting explicit rows in the UI', async () => {
    state.invoke.mockImplementation(command => Promise.resolve(command === 'import_saved_accounts' ? null : existing))
    mount();await settle();const picker=root.querySelector<HTMLSelectElement>('select[aria-label="导入默认渠道"]')!;expect(picker).not.toBeNull();picker.value='h365';picker.dispatchEvent(new Event('change',{bubbles:true}));await nextTick();await click('导入旧账号')
    expect(state.invoke.mock.calls.filter(call=>call[0]==='import_saved_accounts')).toEqual([['import_saved_accounts',{revision:'revision-1',defaultChannel:'h365'}]])
    expect(state.invoke.mock.calls.some(call=>/query|enter/.test(call[0]))).toBe(false);expect(accountStore.value).toEqual(existing)
  })
  it.each(['completed', 'newer revision', 'unmounted', 'failed'])(
    'handles a file import response while the chooser or native import is pending: %s',
    async outcome => {
      const imported = { ...many, revision: 'import-revision' }
      const newer = { ...existing, revision: 'newer-revision' }
      let finish!: () => void
      state.invoke.mockImplementation(command => command === 'import_saved_accounts'
        ? new Promise((resolve, reject) => {
          finish = () => outcome === 'failed' ? reject('无法导入该账号文件') : resolve({ kind: 'saved', snapshot: imported, added: 2, restored: 0 })
        })
        : Promise.resolve(existing))
      mount(['id-1']); await settle()
      await click('导入旧账号'); await click('导入旧账号')
      expect(state.invoke.mock.calls.slice(1)).toEqual([['import_saved_accounts', { revision: 'revision-1', defaultChannel: 'gjx' }]])
      if (outcome === 'newer revision') accountStore.value = newer
      if (outcome === 'unmounted') { app?.unmount(); app = undefined }
      finish(); await settle()

      expect(accountStore.value).toEqual(outcome === 'newer revision' ? newer : outcome === 'failed' ? existing : imported)
      expect(selected.value).toEqual(['id-1'])
      expect(records).toEqual(outcome === 'completed' ? [['导入账号', 'success', '新增 2 个账号，补回 0 条角色绑定，原文件未改动']] : [])
      expect(accountStoreError.value).toBe(outcome === 'failed' ? '无法导入该账号文件' : outcome === 'newer revision' ? '账号库已更新，已保留当前版本' : '')
    },
  )
  it('removal uses the revision at confirmation-open time and does not hide failures', async () => {
    state.invoke.mockImplementation(command => command === 'remove_saved_account' ? Promise.reject('账号资料已变化，请刷新后重试') : Promise.resolve(existing))
    mount(); await settle(); root.querySelector<HTMLButtonElement>('button[aria-label="移除fixture"]')!.click(); await settle()
    accountStore.value = { ...existing, revision: 'revision-2' }; await click('移除')
    expect(state.invoke.mock.calls.find(call => call[0] === 'remove_saved_account')![1].revision).toBe('revision-1')
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('资料已变化'); expect(accountStore.value.accounts).toHaveLength(1)
    expect(records.some(record => record[1] === 'success')).toBe(false)
  })
  it('lists all checked targets, even outside the filter, then removes them in one call', async () => {
    const updated: AccountStoreSnapshot = { revision: 'revision-2', accounts: [many.accounts[2]!] }
    state.invoke.mockImplementation(command => Promise.resolve(command === 'remove_saved_accounts' ? updated : many))
    mount(['id-1', 'id-2', 'missing']); await settle()
    await fill('搜索账号、角色或区服', 'fixture')
    expect(root.querySelectorAll('[role="row"]')).toHaveLength(1)
    await click('移除所选')
    const dialog = root.querySelector('[role="dialog"]')!
    expect(dialog.querySelector('h2')?.textContent).toBe('移除 2 个账号')
    expect([...dialog.querySelectorAll('li')].map(row => row.textContent?.trim())).toEqual(['fixture · Plus18', 'other · 绝区女神 · Bound（ns_10）'])
    expect(state.invoke.mock.calls.map(call => call[0])).toEqual(['saved_accounts'])
    await click('移除')
    expect(state.invoke.mock.calls.slice(1)).toEqual([['remove_saved_accounts', { revision: 'revision-1', ids: ['id-1', 'id-2'] }]])
    expect(accountStore.value).toEqual(updated)
    expect(selected.value).toEqual([])
    expect(root.querySelector('[role="dialog"]')).toBeNull()
    expect(records).toEqual([['移除所选账号', 'success', '已移除 2 个账号，旧账号文件未改动']])
  })
  it.each(['revision', 'selection', 'running'])('dismisses bulk confirmation when %s changes', async changed => {
    state.invoke.mockResolvedValue(many); mount(['id-1', 'id-2']); await settle()
    await click('移除所选')
    if (changed === 'revision') accountStore.value = { ...many, revision: 'changed' }
    if (changed === 'selection') selected.value = ['id-1', 'id-3']
    if (changed === 'running') removalBlocked.value = true
    await settle()
    expect(root.querySelector('[role="dialog"]')).toBeNull()
    expect(state.invoke.mock.calls.map(call => call[0])).toEqual(['saved_accounts'])
  })
  it('keeps batch failures visible using the confirmed revision and cancellation is non-mutating', async () => {
    state.invoke.mockImplementation(command => command === 'remove_saved_accounts' ? Promise.reject('账号资料已变化，请刷新后重试') : Promise.resolve(many))
    mount(); await settle()
    expect([...root.querySelectorAll('button')].find(button => button.textContent === '移除所选')?.disabled).toBe(true)
    selected.value = ['id-1', 'id-2']; await nextTick()
    await click('移除所选'); await click('取消')
    expect(state.invoke.mock.calls.map(call => call[0])).toEqual(['saved_accounts'])
    await click('移除所选')
    await click('移除')
    expect(state.invoke.mock.calls.slice(1)).toEqual([['remove_saved_accounts', { revision: 'revision-1', ids: ['id-1', 'id-2'] }]])
    expect(root.querySelector('[role="dialog"] [role="alert"]')?.textContent).toContain('资料已变化')
    expect(accountStore.value).toEqual(many)
    expect(selected.value).toEqual(['id-1', 'id-2'])
    expect(records).toEqual([])
  })
})

describe('legacy account binding import', () => {
  const draft = {
    kind: 'review', token: 'import-token', revision: many.revision, added: 1,
    bindings: [
      { id: 'id-1', account: 'fixture', channel: 'gjx', legacyRole: { rid: 91, serverId: 'ns_1', name: 'Old role' }, currentRole: null },
      { id: 'id-2', account: 'other', channel: 'h365', legacyRole: { rid: 17, serverId: 'ns_2', name: 'Former role' }, currentRole: many.accounts[1]!.primaryRole },
    ],
  }
  const imported = {
    revision: 'imported', accounts: [...many.accounts, { ...many.accounts[0]!, id: 'id-4', account: 'new' }],
  }
  const restored = {
    ...imported, accounts: imported.accounts.map((row, index) => index === 0 ? { ...row, primaryRole: draft.bindings[0]!.legacyRole } : row),
  }
  const importCommand = 'import_saved_accounts'
  const confirmCommand = 'confirm_saved_account_import'
  const discardCommand = 'discard_saved_account_import'
  const token = { token: draft.token }
  const review = () => root.querySelector('[role="dialog"]')
  function mockImport(confirm: () => unknown = () => ({ kind: 'saved', snapshot: imported, added: 1, restored: 0 })) {
    state.invoke.mockImplementation(async command => {
      if (command === importCommand) return draft
      if (command === confirmCommand) return confirm()
      if (command === discardCommand) return
      return many
    })
  }
  it('compares both role identities and sends only a selected missing binding after explicit confirmation', async () => {
    let finish!: () => void
    mockImport(() => new Promise(resolve => { finish = () => resolve({ kind: 'saved', snapshot: restored, added: 1, restored: 1 }) }))
    mount(['id-2']); await settle()
    await click('导入旧账号'); await click('导入旧账号')
    expect(review()?.textContent).toContain('将新增 1 个账号')
    expect(review()?.textContent).toContain('旧版角色：Old role · ns_1 · RID 91')
    expect(review()?.textContent).toContain('新版角色：未绑定')
    expect(review()?.textContent).toContain('旧版角色：Former role · ns_2 · RID 17')
    expect(review()?.textContent).toContain('新版角色：Bound · ns_10 · RID 17')
    expect(review()?.textContent).toContain('保留新版绑定')
    const boxes = review()!.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')
    expect(boxes).toHaveLength(1)
    expect(boxes[0]?.checked).toBe(false)
    expect(state.invoke.mock.calls).toEqual([['saved_accounts'], [importCommand, { revision: many.revision, defaultChannel: 'gjx' }]])
    expect(accountStore.value).toEqual(many)
    boxes[0]?.click(); await settle()
    await click('确认导入'); await click('确认导入'); await click('取消')
    expect(state.invoke.mock.calls.slice(2)).toEqual([[confirmCommand, { ...token, restoreIds: ['id-1'] }]])
    expect(accountStore.value).toEqual(many)
    expect(records).toEqual([])
    finish(); await settle()
    expect(review()).toBeNull()
    expect(accountStore.value).toEqual(restored)
    expect(selected.value).toEqual(['id-2'])
    expect(records).toEqual([['导入账号', 'success', '新增 1 个账号，补回 1 条角色绑定，原文件未改动']])
    expect(state.querySaved).not.toHaveBeenCalled()
  })
  it('imports new accounts without restoring any binding by default', async () => {
    mockImport()
    mount(); await settle(); await click('导入旧账号'); await click('确认导入')
    expect(state.invoke.mock.calls.at(-1)).toEqual([confirmCommand, { ...token, restoreIds: [] }])
    expect(accountStore.value).toEqual(imported)
  })
  it.each(['cancel', 'revision', 'migration', 'unmount'] as const)('discards the open draft on %s without importing', async cause => {
    mockImport()
    mount(); await settle(); await click('导入旧账号')
    const newer = { ...many, revision: 'more-recent' }
    if (cause === 'cancel') await click('取消')
    if (cause === 'revision') {
      state.invoke.mockResolvedValueOnce(newer)
      await refreshAccountStore()
    }
    if (cause === 'migration') migrationBlocked.value = true
    if (cause === 'unmount') { app?.unmount(); app = undefined }
    await settle()
    expect(review()).toBeNull()
    expect(state.invoke.mock.calls.map(([command]) => command)).toEqual(
      cause === 'revision' ? ['saved_accounts', importCommand, 'saved_accounts', discardCommand] : ['saved_accounts', importCommand, discardCommand],
    )
    expect(state.invoke.mock.calls.at(-1)).toEqual([discardCommand, token])
    expect(accountStore.value).toEqual(cause === 'revision' ? newer : many)
    expect(records).toEqual([])
  })
  it.each(['revision', 'migration', 'unmount'] as const)('discards a picker review that returns after %s', async cause => {
    let finish!: (result: typeof draft) => void
    state.invoke.mockImplementation(command => command === importCommand
      ? new Promise(resolve => { finish = resolve }) : Promise.resolve(command === discardCommand ? undefined : many))
    mount(); await settle(); await click('导入旧账号')
    const newer = { ...many, revision: 'more-recent' }
    if (cause === 'revision') accountStore.value = newer
    if (cause === 'migration') migrationBlocked.value = true
    if (cause === 'unmount') { app?.unmount(); app = undefined }
    await settle(); finish(draft); await settle()
    expect(review()).toBeNull()
    expect(state.invoke.mock.calls.slice(2)).toEqual([[discardCommand, token]])
    expect(accountStore.value).toEqual(cause === 'revision' ? newer : many)
    expect(records).toEqual([])
  })
  it.each([false, true])('keeps an in-flight confirmation after navigation without overwriting a newer revision (%s)', async newer => {
    let finish!: () => void
    mockImport(() => new Promise(resolve => { finish = () => resolve({ kind: 'saved', snapshot: imported, added: 1, restored: 0 }) }))
    mount(); await settle(); await click('导入旧账号'); await click('确认导入')
    app?.unmount(); app = undefined
    const current = { ...many, revision: 'more-recent' }
    if (newer) accountStore.value = current
    finish(); await settle()
    expect(state.invoke.mock.calls.slice(2)).toEqual([[confirmCommand, { ...token, restoreIds: [] }]])
    expect(accountStore.value).toEqual(newer ? current : imported)
    expect(records).toEqual([])
  })
  it('closes a failed confirmation and discards the token instead of retrying the write', async () => {
    mockImport(() => Promise.reject('导入确认已过期'))
    mount(); await settle(); await click('导入旧账号'); await click('确认导入')
    expect(review()).toBeNull()
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('导入确认已过期')
    expect(state.invoke.mock.calls.slice(2)).toEqual([[confirmCommand, { ...token, restoreIds: [] }], [discardCommand, token]])
    expect(accountStore.value).toEqual(many)
    expect(records).toEqual([])
  })
})

describe('legacy role cache', () => {
  const result: AccountRoleCache = {
    id: 'id-2', revision: many.revision, state: 'cached', roles: [
      { rid: 17, serverId: 'ns_10', name: 'Bound', level: 0 },
      { rid: 17, serverId: 'ns_11', name: 'SameRid', level: null },
    ],
  }
  async function view(account: string) {
    const button = root.querySelector<HTMLButtonElement>(`button[aria-label="查看${account}的角色缓存"]`)!
    expect(button).toBeDefined(); button.click(); await settle(); return button
  }
  it('reads only the requested offline cache, including for a disabled account, and marks only the original saved binding', async () => {
    state.invoke.mockImplementation(command => Promise.resolve(command === 'saved_account_role_cache' ? result : many))
    mount(['id-1']); await settle()
    expect(state.invoke.mock.calls.map(call => call[0])).toEqual(['saved_accounts'])
    const button = await view('other')
    button.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))
    expect(state.invoke.mock.calls.slice(1)).toEqual([['saved_account_role_cache', { id: 'id-2', revision: many.revision }]])
    const dialog = root.querySelector('[role="dialog"]')!
    expect(dialog.textContent).toContain('other · 绝区女神')
    expect(dialog.querySelectorAll('li')[0]?.textContent).toContain('Bound · ns_10 · RID 17 · 0 级')
    expect(dialog.querySelectorAll('li')[0]?.textContent).toContain('已保存绑定')
    expect(dialog.querySelectorAll('li')[1]?.textContent).toContain('SameRid · ns_11 · RID 17 · 等级未记录')
    expect(dialog.querySelectorAll('li')[1]?.textContent).not.toContain('已保存绑定')
    expect(accountStore.value).toEqual(many); expect(selected.value).toEqual(['id-1'])
    expect(state.querySaved).not.toHaveBeenCalled(); expect(state.prepareSaved).not.toHaveBeenCalled(); expect(records).toEqual([])
  })
  it.each([
    ['missing', '没有角色缓存'],
    ['invalid', '角色缓存无效或与当前账号不匹配'],
    ['cached', '缓存中没有角色'],
  ] as const)('displays a distinct cache result for %s', async (cacheState, label) => {
    state.invoke.mockImplementation(command => Promise.resolve(command === 'saved_account_role_cache' ? { ...result, state: cacheState, roles: [] } : many))
    mount(); await settle(); await view('other')
    expect(root.querySelector('[role="status"]')?.textContent).toBe(label)
    expect(root.querySelectorAll('[role="dialog"] li')).toHaveLength(0)
  })
  it('does not render delayed data after closing or advancing the account revision', async () => {
    let finish!: (result: AccountRoleCache) => void
    state.invoke.mockImplementation(command => command === 'saved_account_role_cache'
      ? new Promise(resolve => { finish = resolve }) : Promise.resolve(many))
    mount(); await settle(); await view('other'); await click('关闭')
    finish(result); await settle()
    expect(root.querySelector('[role="dialog"]')).toBeNull()
    await view('other')
    accountStore.value = { ...many, revision: 'newer' }
    finish(result); await settle()
    expect(root.querySelector('[role="dialog"]')).toBeNull()
  })
  it('rejects a response for another account or revision', async () => {
    state.invoke.mockImplementation(command => Promise.resolve(command === 'saved_account_role_cache' ? { ...result, id: 'id-3' } : many))
    mount(); await settle(); await view('other')
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('返回的缓存与所选账号资料不符')
    expect(root.querySelectorAll('[role="dialog"] li')).toHaveLength(0)
  })
})

describe('batch role lookup', () => {
  const uuid = /^[a-f0-9-]{36}$/
  const updated: AccountStoreSnapshot = { ...many, revision: 'with-fresh-cache' }
  const result = {
    snapshot: updated, cancelled: false,
    rows: [{ id: 'id-1', count: 3, error: null }, { id: 'id-3', count: null, error: '未取得完整的角色列表' }],
  }
  const command = 'query_saved_account_roles'
  const stop = 'stop_foreground_request'

  it('queries selected accounts with one click, including selected rows outside the filter', async () => {
    const freshCache: AccountRoleCache = {
      id: 'id-1', revision: updated.revision, state: 'cached',
      roles: [{ rid: 91, name: 'Fresh', serverId: 'ns_1', level: 17 }],
    }
    state.invoke.mockImplementation(name => Promise.resolve(name === command ? result : name === 'saved_account_role_cache' ? freshCache : many))
    mount(['id-1', 'id-3']); await settle(); await fill('搜索账号、角色或区服', 'fixture')
    await click('批量查角色')
    const dialog = root.querySelector('[role="dialog"]')!
    expect(state.invoke.mock.calls.slice(1)).toEqual([[command, { ids: ['id-1', 'id-3'], revision: many.revision, requestId: expect.stringMatching(uuid) }]])
    expect([...dialog.querySelectorAll('li')].map(row => row.textContent?.trim())).toEqual(['fixture · Plus18：3 个角色', 'untouched · Plus18：未取得完整的角色列表'])
    expect(records).toEqual([['批量查角色', 'warning', '查询结束：成功 1，失败 1；失败账号保留原角色缓存']])
    expect(accountStore.value).toEqual(updated); expect(selected.value).toEqual(['id-1', 'id-3'])
    await click('关闭')
    root.querySelector<HTMLButtonElement>('button[aria-label="查看fixture的角色缓存"]')!.click(); await settle()
    expect(state.invoke.mock.calls.at(-1)).toEqual(['saved_account_role_cache', { id: 'id-1', revision: updated.revision }])
    expect(root.querySelector('[role="dialog"] li')?.textContent).toContain('Fresh · ns_1 · RID 91 · 17 级')
    expect(state.querySaved).not.toHaveBeenCalled()
  })

  it('keeps the original query targets and ignores a stale response after the account store changes', async () => {
    let finish!: (value: typeof result) => void
    state.invoke.mockImplementation(name => name === command ? new Promise(resolve => { finish = resolve }) : Promise.resolve(many))
    mount(['id-1', 'id-3']); await settle(); await click('批量查角色')
    selected.value = ['id-1']
    const newer = { ...many, revision: 'different-revision' }
    accountStore.value = newer
    await settle()
    expect(root.querySelectorAll('[role="dialog"] li')).toHaveLength(2)
    expect(state.invoke.mock.calls.slice(1)).toEqual([[command, { ids: ['id-1', 'id-3'], revision: many.revision, requestId: expect.stringMatching(uuid) }]])
    finish(result); await settle()
    expect(root.querySelector('[role="alert"]')?.textContent).toBe('账号库已更新，已保留当前版本')
    expect(accountStore.value).toEqual(newer)
    expect(selected.value).toEqual(['id-1'])
  })

  it('does not query stopped, unknown or duplicate selections', async () => {
    state.invoke.mockResolvedValue(many)
    mount(['id-1', 'id-2']); await settle()
    const lookup = () => [...root.querySelectorAll('button')].find(button => button.textContent === '批量查角色')!
    expect(lookup().disabled).toBe(true)
    selected.value = ['id-1', 'missing']; await settle()
    expect(lookup().disabled).toBe(true)
    selected.value = ['id-1', 'id-1']; await settle()
    expect(lookup().disabled).toBe(true)
    selected.value = ['id-1']; removalBlocked.value = true; await settle()
    expect(lookup().disabled).toBe(true)
    expect(state.invoke.mock.calls.map(call => call[0])).toEqual(['saved_accounts'])
  })

  it('stops only its own request, blocks double stops, and does not apply a cancelled snapshot', async () => {
    let finish!: (value: typeof result) => void
    state.invoke.mockImplementation(name => name === command ? new Promise(resolve => { finish = resolve })
      : Promise.resolve(name === stop ? true : many))
    mount(['id-1', 'id-3']); await settle(); await click('批量查角色'); await click('批量查角色')
    const requestId = state.invoke.mock.calls[1]![1].requestId
    expect(root.querySelector('[role="status"]')?.textContent).toBe('正在查询 2 个账号…')
    await click('停止查询'); await click('停止查询')
    expect(state.invoke.mock.calls.slice(2)).toEqual([[stop, { requestId }]])
    expect(root.querySelector('[role="status"]')?.textContent).toContain('正在停止查询')
    finish({ ...result, cancelled: true, rows: [] }); await settle()
    expect(root.querySelector('[role="status"]')?.textContent).toBe('查询已停止，未更新角色缓存')
    expect(accountStore.value).toEqual(many); expect(records).toEqual([])
  })

  it('requests cancellation on navigation and does not replace a newer account snapshot', async () => {
    let finish!: (value: typeof result) => void
    state.invoke.mockImplementation(name => name === command ? new Promise(resolve => { finish = resolve })
      : Promise.resolve(name === stop ? false : many))
    mount(['id-1', 'id-3']); await settle(); await click('批量查角色')
    const requestId = state.invoke.mock.calls[1]![1].requestId
    app?.unmount(); app = undefined
    const newer = { ...many, revision: 'different-revision' }
    accountStore.value = newer
    finish(result); await settle()
    expect(state.invoke.mock.calls.slice(2)).toEqual([[stop, { requestId }]])
    expect(accountStore.value).toEqual(newer); expect(records).toEqual([])
  })
})
