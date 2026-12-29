import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App } from 'vue'
import LoginPanel from './components/LoginPanel.vue'
import type { AccountStoreSnapshot, LoginSnapshot, RoleSummary, SavedAccount } from './types'
import { activityLane } from './activity-details'
import { accountStore } from './accounts'
import { applySettings, cloneSettings, settingsBusy, settingsLoaded, settingsState, type SettingsSnapshot } from './settings'

const state = vi.hoisted(() => ({ native: false, invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => state.native, invoke: state.invoke }))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({ props: ['disabled', 'attrType'], setup: (props, { attrs, slots }) => () => h('button', { ...attrs, type: props.attrType || 'button', disabled: props.disabled }, slots.default?.()) }),
  NInput: defineComponent({ props: ['value', 'type', 'inputProps', 'placeholder', 'disabled'], emits: ['update:value'], setup: (props, { emit }) => () => h('input', { ...props.inputProps, type: props.type || 'text', value: props.value, disabled: props.disabled, placeholder: props.placeholder, onInput: (event: Event) => emit('update:value', (event.target as HTMLInputElement).value) }) }),
  NSelect: defineComponent({ props: ['value','options','disabled'], emits:['update:value'], setup: (p,{attrs,emit}) => () => h('select',{...attrs,value:p.value,disabled:p.disabled,onChange:(event:Event)=>emit('update:value',(event.target as HTMLSelectElement).value || null)},(p.options || []).map((row:{value:string;label:string})=>h('option',{value:row.value},row.label))) }),
  NDataTable: defineComponent({ props: ['data', 'rowKey'], emits: ['update:checked-row-keys'], setup: (props, { emit }) => () => h('div',
    (props.data as RoleSummary[]).map(role => h('button', { onClick: () => emit('update:checked-row-keys', [props.rowKey(role)]) }, role.name))) }),
  NModal: defineComponent({ props: ['show'], setup: (props, { slots }) => () => props.show ? h('div', { role: 'dialog' }, slots.default?.()) : null }),
  NTag: defineComponent({ setup: (_, { slots }) => () => h('span', slots.default?.()) }),
  NSwitch: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (props, { attrs, emit }) => () =>
    h('input', { ...attrs, type: 'checkbox', checked: props.value, disabled: props.disabled,
      onChange: (event: Event) => emit('update:value', (event.target as HTMLInputElement).checked) }) }),
}))

const idle: LoginSnapshot = { generation: 0, phase: 'idle', roles: [], discoveryComplete: false, failedServers: [], selected: null, assets: null, connected: false }
const originalSettings = cloneSettings(settingsState.value)
let app: App | undefined
let root: HTMLDivElement
let records: unknown[][]
async function settle() { await Promise.resolve(); await nextTick(); await Promise.resolve(); await nextTick() }
function mount(accountRevision?: string) {
  root = document.createElement('div'); document.body.append(root)
  app = createApp(LoginPanel, { accountRevision, onRecord: (...args: unknown[]) => records.push(args) }); return app.mount(root) as unknown as { querySaved: (row: SavedAccount, connectBound?: boolean) => Promise<void> }
}
async function fill(name: string, value: string) {
  const input = root.querySelector<HTMLInputElement>(`input[name="${name}"]`)!
  input.value = value; input.dispatchEvent(new Event('input', { bubbles: true })); await nextTick()
}
function submit() { root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })) }
function button(text: string) { return [...root.querySelectorAll('button')].find(node => node.textContent === text) }

beforeEach(() => { state.native = false; state.invoke.mockReset(); records = []; accountStore.value = {revision:null,accounts:[]}; settingsBusy.value = false; settingsLoaded.value = false; vi.useFakeTimers() })
afterEach(() => { app?.unmount(); app = undefined; root?.remove(); vi.useRealTimers() })

describe('temporary login boundaries', () => {
  it.each([null, { gameName: 'Fixture SDK' }])('imports an explicitly selected channel package without sending login credentials: %j', async result => {
    state.native = true
    state.invoke.mockImplementation((command: string) => Promise.resolve(command === 'import_xigu_sdk' ? result : idle))
    mount(); await settle()
    await fill('temporary-account', 'fixture')
    await fill('temporary-password', 'private-fixture-password')
    const channel = root.querySelector<HTMLSelectElement>('form select')!
    channel.value = 'xigu'; channel.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    button('导入渠道包')!.click(); await settle()
    await vi.waitFor(() => expect(state.invoke.mock.calls.filter(([name]) => name === 'import_xigu_sdk')).toEqual([['import_xigu_sdk']]))
    expect(state.invoke.mock.calls.some(([name]) => name === 'query_login_roles')).toBe(false)
    expect(JSON.stringify(state.invoke.mock.calls)).not.toContain('private-fixture-password')
    expect(accountStore.value.accounts).toEqual([])
    expect(records.some(([name, status]) => name === '渠道包' && status === 'success')).toBe(!!result)
  })

  it('prefills the imported name and default channel without selecting a saved login or querying', async () => {
    state.native = true
    state.invoke.mockResolvedValue(idle)
    const row: SavedAccount = {
      id: 'saved', account: 'legacy-name', channel: 'gjx', note: '', enabled: true, hasPassword: true,
      primaryRole: { rid: 22, serverId: 'ns_2', name: 'Saved role' },
    }
    accountStore.value = { revision: 'r1', accounts: [row] }
    mount('r1'); await settle()
    applySettings({ ...cloneSettings(originalSettings), lastLoginName: 'legacy-name', defaultLoginChannel: 'h365' }); await settle()
    expect(root.querySelector<HTMLInputElement>('input[name="temporary-account"]')?.value).toBe('legacy-name')
    const password = root.querySelector<HTMLInputElement>('input[name="temporary-password"]')!
    expect(password.value).toBe('')
    expect(password.disabled).toBe(false)
    expect(button('查询角色')?.disabled).toBe(true)
    submit(); await settle()
    expect(state.invoke.mock.calls.every(([command]) => command === 'login_snapshot')).toBe(true)
    await fill('temporary-password', 'fixture-secret'); submit(); await settle()
    expect(state.invoke.mock.calls.filter(([command]) => command.startsWith('query_'))).toEqual([
      ['query_login_roles', { account: 'legacy-name', password: 'fixture-secret', channel: 'h365', serverId: null }],
    ])
  })

  it.each([
    ['temporary-account', 'draft-name', 'draft-name'],
    ['temporary-account', '', ''],
    ['temporary-password', 'draft-secret', ''],
  ])('keeps the login draft when the imported name arrives late after editing %s to %s', async (field, draft, expected) => {
    state.native = true
    state.invoke.mockResolvedValue(idle)
    mount(); await settle()
    await fill(field, 'initial-draft')
    await fill(field, draft)
    applySettings({ ...cloneSettings(originalSettings), lastLoginName: 'legacy-name', defaultLoginChannel: 'h365' }); await settle()
    expect(root.querySelector<HTMLInputElement>('input[name="temporary-account"]')?.value).toBe(expected)
    expect(root.querySelector<HTMLSelectElement>('form select')?.value).toBe('gjx')
    expect(state.invoke.mock.calls.every(([command]) => command === 'login_snapshot')).toBe(true)
  })

  it('prefills a channel even if the old settings did not retain a login name', async () => {
    state.native = true
    state.invoke.mockResolvedValue(idle)
    applySettings({ ...cloneSettings(originalSettings), defaultLoginChannel: 'jgg' })
    mount(); await settle()
    expect(root.querySelector<HTMLInputElement>('input[name="temporary-account"]')?.value).toBe('')
    expect(root.querySelector<HTMLSelectElement>('form select')?.value).toBe('jgg')
    expect(state.invoke.mock.calls.every(([command]) => command === 'login_snapshot')).toBe(true)
  })

  it('keeps the current native login instead of prefilling the imported legacy name', async () => {
    state.native = true
    const role = { rid: 7, serverId: 'ns_300', name: 'Current role', level: 40 }
    state.invoke.mockResolvedValue({ ...idle, account: 'current-login', channel: 'h365', connected: true, selected: role, roles: [role] })
    applySettings({ ...cloneSettings(originalSettings), lastLoginName: 'legacy-name', defaultLoginChannel: 'gjx' })
    mount(); await settle()
    expect(root.querySelector<HTMLInputElement>('input[name="temporary-account"]')?.value).toBe('current-login')
    expect(root.querySelector<HTMLSelectElement>('form select')?.value).toBe('h365')
    expect(root.textContent).toContain('已连接：Current role')
    expect(state.invoke.mock.calls.every(([command]) => command === 'login_snapshot')).toBe(true)
  })

  it.each(['confirmed', 'busy', 'superseded'] as const)(
    'keeps successful role entry when the login name save is %s',
    async result => {
      state.native = true
      const role = { rid: 7, serverId: 'ns_300', name: 'Connected role', level: 40 }
      const queried = { ...idle, generation: 5, account: 'used-account', channel: 'h365', roles: [role] }
      const original = { ...cloneSettings(originalSettings), revision: 'settings-1', lastLoginName: 'old-account' }
      const saved = { ...original, revision: 'settings-2', lastLoginName: 'used-account' }
      applySettings(original)
      state.invoke.mockImplementation((command: string) => {
        if (command !== 'enter_login_role') return Promise.resolve(queried)
        if (result === 'superseded') applySettings({ ...original, revision: 'newer-settings', lastLoginName: 'newer-account' })
        return Promise.resolve({
          ...queried, connected: true, selected: role,
          ...result === 'busy' ? {} : { loginNameSaved: { previousRevision: original.revision, settings: saved } },
        })
      })
      mount(); await settle()
      button('Connected role')!.click(); await settle()
      button('连接角色')!.click(); await settle()
      expect(root.textContent).toContain('已连接：Connected role')
      expect(root.querySelector('[role="alert"]')).toBeNull()
      expect(state.invoke.mock.calls.filter(([command]) => command !== 'login_snapshot')).toEqual([
        ['enter_login_role', { generation: 5, rid: 7, serverId: 'ns_300' }],
      ])
      expect(settingsState.value.lastLoginName).toBe(
        result === 'confirmed' ? 'used-account' : result === 'busy' ? 'old-account' : 'newer-account',
      )
    },
  )

  it('rejects login and reconnect while migration is blocked, while the old session can disconnect', async () => {
    state.native = true
    const role = { rid: 7, serverId: 'ns_300', name: 'Old role', level: 40 }
    state.invoke.mockResolvedValue({ ...idle, generation: 1, connected: true, selected: role, roles: [role] })
    root = document.createElement('div'); document.body.append(root)
    app = createApp(LoginPanel, { loginBlocked: true }); app.mount(root); await settle()
    button('Old role')!.click(); await settle()
    expect(button('连接角色')?.disabled).toBe(true)
    expect(button('立即重连')?.disabled).toBe(true)
    button('连接角色')!.click(); button('立即重连')!.click()
    button('断开')!.click(); await settle()
    expect(state.invoke.mock.calls.filter(call => call[0] !== 'login_snapshot')).toEqual([['disconnect_login']])
  })

  it('does not revive a login queued before a pause even if migration resumes before the prefetch finishes', async () => {
    state.native = true
    const blocked = ref(false)
    let release!: () => void
    const warming = activityLane.warm(() => new Promise<void>(resolve => { release = resolve }))
    state.invoke.mockResolvedValue(idle)
    root = document.createElement('div'); document.body.append(root)
    app = createApp(defineComponent({ setup: () => () => h(LoginPanel, { loginBlocked: blocked.value }) }))
    app.mount(root); await settle()
    try {
      await fill('temporary-account', 'fixture'); await fill('temporary-password', 'fixture-secret')
      submit(); await settle()
      blocked.value = true; await settle()
      blocked.value = false; await settle()
      expect(state.invoke.mock.calls.every(call => call[0] === 'login_snapshot')).toBe(true)
    } finally { release(); await warming }
    await vi.waitFor(() => expect(root.querySelector('[role="alert"]')?.textContent).toBe('迁移状态已变化，原操作未启动'))
    expect(state.invoke.mock.calls.every(call => call[0] === 'login_snapshot')).toBe(true)
  })

  it('selects an enabled saved login locally and keeps its original id and revision for explicit query',async()=>{
    state.native=true
    const row:SavedAccount={id:'b',account:'second',channel:'h365',note:'',enabled:true,hasPassword:true,primaryRole:{rid:22,serverId:'ns_2',name:'Second'}}
    accountStore.value={revision:'r1',accounts:[row,{...row,id:'disabled',enabled:false},{...row,id:'missing',hasPassword:false}]}
    const revision=ref('r1')
    const role={rid:11,serverId:'ns_1',name:'Original',level:12}
    const oldSnapshot={...idle,generation:2,account:'first',channel:'gjx',connected:true,roles:[role],selected:role,assets:{gold:987654}}
    state.invoke.mockImplementation((command:string)=>Promise.resolve(command==='login_snapshot'?oldSnapshot:command==='query_saved_account'?{...idle,generation:3,roles:[{...row.primaryRole,level:1}],account:'second',channel:'h365'}:undefined))
    root=document.createElement('div');document.body.append(root)
    app=createApp(defineComponent({setup:()=>()=>h(LoginPanel,{accountRevision:revision.value})}));app.mount(root);await settle()
    const picker=root.querySelector<HTMLSelectElement>('select[aria-label="选择已保存账号"]')!
    expect([...picker.options].map(o=>o.value)).toEqual(['b'])
    function pick(){picker.value='b';picker.dispatchEvent(new Event('change',{bubbles:true}))}
    pick();await settle();await vi.advanceTimersByTimeAsync(1100);await settle()
    expect(root.querySelector<HTMLInputElement>('input[name="temporary-account"]')!.value).toBe('second')
    expect(root.querySelector<HTMLInputElement>('input[name="temporary-password"]')!.value).toBe('')
    expect(root.querySelector<HTMLInputElement>('input[name="temporary-password"]')!.disabled).toBe(true)
    expect(root.textContent).toContain('已连接：Original')
    expect(root.textContent).not.toContain('设为托管角色');expect(root.textContent).not.toContain('987,654')
    expect(state.invoke.mock.calls.every(call=>['login_snapshot','hold_login_recovery'].includes(call[0]))).toBe(true)
    revision.value='r2';await settle();submit();await settle()
    expect(root.textContent).toContain('账号资料已更新');expect(root.querySelector<HTMLButtonElement>('button[type="submit"]')!.disabled).toBe(true)
    expect(state.invoke.mock.calls.some(call=>call[0]==='query_saved_account')).toBe(false)
    pick();await settle();submit();await settle()
    expect(state.invoke.mock.calls.filter(call=>call[0]==='query_saved_account')).toEqual([['query_saved_account',{id:'b',revision:'r2'}]])
    expect(state.invoke.mock.calls.some(call=>/enter|bind|disconnect|query_login_roles/.test(call[0]))).toBe(false)
  })
  it('an outstanding original login snapshot cannot replace a newly queried saved account',async()=>{
    state.native=true
    let resolveOld!:(state:LoginSnapshot)=>void
    const row:SavedAccount={id:'new',account:'second',channel:'gjx',note:'',enabled:true,hasPassword:true,primaryRole:null}
    const role={rid:22,serverId:'ns_2',name:'Second',level:10}
    state.invoke.mockImplementation((command:string)=>command==='login_snapshot'?new Promise(resolve=>resolveOld=resolve):Promise.resolve({...idle,account:'second',channel:'gjx',roles:[role],discoveryComplete:true}))
    const panel=mount('original');await panel.querySaved(row);await settle()
    resolveOld({...idle,account:'first',channel:'h365',connected:true,roles:[{...role,name:'Original'}],selected:{...role,name:'Original'}});await settle()
    expect(root.querySelector<HTMLInputElement>('input[name="temporary-account"]')!.value).toBe('second')
    expect(root.textContent).toContain('1 个已核验角色');expect(root.textContent).not.toContain('Original')
  })
  it('preselects the verified saved binding but waits for explicit entry', async () => {
    state.native = true
    const role = { rid: 7, serverId: 'ns_300', name: 'Bound fixture', level: 23 }
    const row: SavedAccount = { id: 'saved', account: 'fixture', channel: 'gjx', note: '', enabled: true, hasPassword: true, primaryRole: role }
    const queried: LoginSnapshot = { ...idle, generation: 3, account: row.account, channel: row.channel, roles: [role], discoveryComplete: true }
    accountStore.value = { revision: 'r1', accounts: [row] }
    state.invoke.mockImplementation((command: string) => Promise.resolve(command === 'query_saved_account' ? queried
      : command === 'enter_login_role' ? { ...queried, connected: true, selected: role } : idle))
    const panel = mount('r1'); await settle()
    await panel.querySaved(row); await settle()
    expect(button('连接角色')?.disabled).toBe(false)
    expect(state.invoke.mock.calls.some(call => call[0] === 'enter_login_role')).toBe(false)
    button('连接角色')!.click(); await settle()
    expect(state.invoke.mock.calls.filter(call => call[0] === 'enter_login_role')).toEqual([
      ['enter_login_role', { generation: 3, rid: role.rid, serverId: role.serverId }],
    ])
  })

  it.each(['verified', 'different', 'unbound'])('only connects the exact verified saved binding on explicit login: %s', async mode => {
    state.native = true
    const binding = { rid: 7, serverId: 'ns_300', name: 'Bound', level: 23 }
    const role = mode === 'different' ? { ...binding, name: 'Different' } : binding
    const row: SavedAccount = { id: 'saved', account: 'fixture', channel: 'gjx', note: '', enabled: true, hasPassword: true,
      primaryRole: mode === 'unbound' ? null : binding }
    const queried: LoginSnapshot = { ...idle, generation: 3, account: row.account, channel: row.channel, roles: [role], discoveryComplete: true }
    accountStore.value = { revision: 'r1', accounts: [row] }
    state.invoke.mockImplementation((command: string) => Promise.resolve(command === 'query_saved_account' ? queried
      : command === 'enter_login_role' ? { ...queried, connected: true, selected: role } : idle))
    const panel = mount('r1'); await settle()
    await panel.querySaved(row, true); await settle()
    expect(state.invoke.mock.calls.filter(call => call[0] !== 'login_snapshot')).toEqual([
      ['query_saved_account', { id: 'saved', revision: 'r1' }],
      ...(mode === 'verified' ? [['enter_login_role', { generation: 3, rid: 7, serverId: 'ns_300' }]] : []),
    ])
    expect(root.textContent?.includes('已连接：Bound')).toBe(mode === 'verified')
  })

  it('keeps the original role visible and disconnectable when another saved login fails', async () => {
    state.native = true
    const first = { rid: 7, serverId: 'ns_300', name: 'Original', level: 23 }
    const second = { rid: 8, serverId: 'ns_301', name: 'Target', level: 23 }
    const original: LoginSnapshot = { ...idle, generation: 3, account: 'first', channel: 'h365',
      roles: [first], selected: first, connected: true }
    const row: SavedAccount = { id: 'second', account: 'second', channel: 'gjx', note: '', enabled: true,
      hasPassword: true, primaryRole: second }
    accountStore.value = { revision: 'r1', accounts: [row] }
    state.invoke.mockImplementation(async (command: string) => {
      if (command === 'query_saved_account') throw '渠道登录：登录服务连接失败'
      return command === 'login_snapshot' ? original : null
    })
    const panel = mount('r1'); await settle()
    await panel.querySaved(row, true); await settle()
    expect(root.textContent).toContain('渠道登录：登录服务连接失败')
    expect(root.textContent).toContain('已连接：Original')
    expect(button('断开原会话')?.disabled).toBe(false)
    expect(state.invoke.mock.calls.some(([name]) => name === 'enter_login_role')).toBe(false)
  })

  it.each([true, false])('reads the actual session after a rejected role change: still connected = %s', async connected => {
    state.native = true
    const first = { rid: 7, serverId: 'ns_300', name: 'Before', level: 23 }
    const second = { rid: 8, serverId: 'ns_301', name: 'After', level: 23 }
    const original: LoginSnapshot = { ...idle, account: 'fixture', channel: 'gjx', generation: 3, roles: [first, second],
      selected: first, connected: true }
    const rejected = '当前操作还在收尾'
    let attempted = false
    state.invoke.mockImplementation((command: string) => {
      if (command === 'enter_login_role') { attempted = true; return Promise.reject(rejected) }
      return Promise.resolve(attempted && !connected ? { ...original, connected: false, selected: null } : original)
    })
    mount(); await settle()
    button('After')?.click(); await settle()
    button('连接角色')?.click()
    await vi.waitFor(() => expect(root.querySelector('[role="alert"]')?.textContent).toBe(rejected))
    expect(root.textContent?.includes('已连接：Before')).toBe(connected)
    expect(state.invoke.mock.calls.map(([command]) => command)).toEqual(['login_snapshot', 'enter_login_role', 'login_snapshot'])
  })
  it('keeps the newly connected role when an earlier status read finishes late', async () => {
    state.native = true
    const first = { rid: 7, serverId: 'ns_300', name: 'Before', level: 23 }
    const second = { rid: 8, serverId: 'ns_301', name: 'After', level: 23 }
    const original: LoginSnapshot = { ...idle, account: 'fixture', channel: 'gjx', generation: 3,
      roles: [first, second], selected: first, connected: true }
    let polls = 0
    let resolveOld!: (snapshot: LoginSnapshot) => void
    state.invoke.mockImplementation((command: string) => {
      if (command === 'enter_login_role') return Promise.resolve({ ...original, selected: second })
      if (command === 'login_snapshot' && ++polls === 2)
        return new Promise<LoginSnapshot>(resolve => { resolveOld = resolve })
      return Promise.resolve(original)
    })
    mount(); await settle()
    await vi.advanceTimersByTimeAsync(1000)
    expect(resolveOld).toBeTypeOf('function')
    button('After')!.click(); await settle()
    button('连接角色')!.click(); await settle()
    expect(root.textContent).toContain('已连接：After')
    resolveOld(original); await settle()
    expect(root.textContent).toContain('已连接：After')
    expect(root.textContent).not.toContain('已连接：Before')
  })
  it('does not enter an old saved binding if it changes between discovery and queued entry', async () => {
    state.native = true
    const role = { rid: 7, serverId: 'ns_300', name: 'Bound', level: 23 }
    const row: SavedAccount = { id: 'saved', account: 'fixture', channel: 'gjx', note: '', enabled: true, hasPassword: true, primaryRole: role }
    accountStore.value = { revision: 'r1', accounts: [row] }
    let finishDiscovery!: (view: LoginSnapshot) => void
    let finishInterveningWork!: () => void
    let beginInterveningWork!: () => void
    const gate = new Promise<void>(resolve => { finishInterveningWork = resolve })
    const entered = new Promise<void>(resolve => { beginInterveningWork = resolve })
    state.invoke.mockImplementation((command: string) => command === 'query_saved_account'
      ? new Promise<LoginSnapshot>(resolve => { finishDiscovery = resolve })
      : Promise.resolve(idle))
    const panel = mount('r1'); await settle()
    const connect = panel.querySaved(row, true); await settle()
    const intervening = activityLane.foreground(() => { beginInterveningWork(); return gate })
    finishDiscovery({ ...idle, generation: 3, account: row.account, channel: row.channel, roles: [role], discoveryComplete: true })
    try {
      await entered; await settle()
      accountStore.value = { revision: 'r2', accounts: [{ ...row, primaryRole: null }] }
    } finally { finishInterveningWork() }
    await intervening; await connect; await settle()
    expect(state.invoke.mock.calls.some(([command]) => command === 'enter_login_role')).toBe(false)
    expect(root.querySelector('[role="alert"]')?.textContent).toBe('账号绑定已更新，请重新选择角色')
  })
  it('does not preselect a saved binding from a reply superseded during the query', async () => {
    state.native = true
    const role = { rid: 7, serverId: 'ns_300', name: 'Original', level: 23 }
    const row: SavedAccount = { id: 'saved', account: 'fixture', channel: 'gjx', note: '', enabled: true, hasPassword: true, primaryRole: role }
    let resolve!: (snapshot: LoginSnapshot) => void
    state.invoke.mockImplementation((command: string) => command === 'query_saved_account' ?
      new Promise<LoginSnapshot>(done => { resolve = done }) : Promise.resolve(idle))
    accountStore.value = { revision: 'r1', accounts: [row] }
    root = document.createElement('div'); document.body.append(root)
    app = createApp(defineComponent({ setup: () => () => h(LoginPanel, { accountRevision: accountStore.value.revision }) }))
    app.mount(root); await settle()
    const picker = root.querySelector<HTMLSelectElement>('select[aria-label="选择已保存账号"]')!
    picker.value = row.id; picker.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    submit(); await settle()
    accountStore.value = { revision: 'r2', accounts: [{ ...row, primaryRole: null }] }; await settle()
    resolve({ ...idle, generation: 3, account: row.account, channel: row.channel, roles: [role], discoveryComplete: true }); await settle()
    expect(root.querySelector('[role="alert"]')?.textContent).toBe('账号库已更新，请重新选择账号')
    expect(button('连接角色')).toBeUndefined()
    expect(state.invoke.mock.calls.some(call => call[0] === 'enter_login_role')).toBe(false)
  })
  it('clearing a saved choice drops the saved credential and resumes explicit temporary login',async()=>{
    state.native=true
    const row:SavedAccount={id:'saved',account:'original',channel:'h365',note:'',enabled:true,hasPassword:true,primaryRole:null}
    accountStore.value={revision:'r1',accounts:[row]};state.invoke.mockResolvedValue(idle)
    mount('r1');await settle()
    const picker=root.querySelector<HTMLSelectElement>('select[aria-label="选择已保存账号"]')!
    for(const value of ['saved','']){picker.value=value;picker.dispatchEvent(new Event('change',{bubbles:true}));await settle()}
    expect(root.querySelector<HTMLInputElement>('input[name="temporary-account"]')!.value).toBe('')
    expect(root.querySelector<HTMLInputElement>('input[name="temporary-password"]')!.disabled).toBe(false)
    expect(state.invoke.mock.calls.every(call=>call[0]==='login_snapshot')).toBe(true)
    await fill('temporary-account','temporary');await fill('temporary-password','fixture');submit();await settle()
    expect(state.invoke.mock.calls.filter(call=>call[0].startsWith('query_'))).toEqual([['query_login_roles',{account:'temporary',password:'fixture',channel:'gjx',serverId:null}]])
  })
  it('can cancel a login queued behind prefetch without cancelling the owned read or starting login later',async()=>{
    state.native=true
    let release!:()=>void
    const gate=new Promise<void>(resolve=>release=resolve)
    const warming=activityLane.warm(()=>gate)
    state.invoke.mockResolvedValue({...idle,phase:'loadingActivityDetail'})
    mount();await fill('temporary-account','fixture');await fill('temporary-password','fixture-secret')
    submit();await settle()
    expect(state.invoke.mock.calls.some(call=>call[0]==='query_login_roles')).toBe(false)
    const cancel=[...root.querySelectorAll('button')].find(button=>button.textContent==='取消')!
    expect(cancel).toBeDefined();cancel.click();await settle()
    release();await warming;await settle()
    expect(state.invoke.mock.calls.some(call=>call[0]==='query_login_roles')).toBe(false)
    expect(state.invoke.mock.calls.some(call=>call[0]==='cancel_login')).toBe(false)
    expect(JSON.stringify(records)).not.toContain('fixture-secret')
  })

  it('view departure discards a queued login without stopping another owned prefetch',async()=>{
    state.native=true
    let release!:()=>void
    const gate=new Promise<void>(resolve=>release=resolve)
    const warming=activityLane.warm(()=>gate)
    state.invoke.mockResolvedValue(idle)
    mount();await fill('temporary-account','fixture');await fill('temporary-password','fixture-secret')
    submit();await settle()
    app!.unmount();app=undefined;release();await warming;await settle()
    expect(state.invoke.mock.calls.some(call=>/query_login_roles|cancel_login/.test(call[0]))).toBe(false)
    expect(records).toEqual([])
  })
  it('never logs in or persists an account in browser mode', async () => {
    mount(); await fill('temporary-account', 'fixture'); await fill('temporary-password', 'fixture-secret')
    submit(); await settle()
    expect(root.querySelector<HTMLButtonElement>('button[type="submit"]')!.disabled).toBe(true)
    expect(state.invoke).not.toHaveBeenCalled(); expect(records).toEqual([])
  })

  it('clears submitted password and sends one backend-only login command', async () => {
    state.native = true
    let resolve!: (value: LoginSnapshot) => void
    state.invoke.mockImplementation((command: string) => command === 'query_login_roles' ? new Promise<LoginSnapshot>(done => { resolve = done }) : Promise.resolve(idle))
    mount(); await fill('temporary-account', 'fixture'); await fill('temporary-password', 'fixture-secret')
    submit(); await settle()
    expect(root.querySelector<HTMLInputElement>('input[type="password"]')!.value).toBe('')
    expect(state.invoke.mock.calls.filter(call => call[0] === 'query_login_roles')).toHaveLength(1)
    expect(root.textContent).not.toContain('fixture-secret')
    resolve({ ...idle, generation: 1, roles: [{ rid: 7, serverId: 'ns_300', name: 'Fixture', level: 1 }], discoveryComplete: true })
    await settle()
    expect(JSON.stringify(records)).not.toContain('fixture-secret')
    expect(state.invoke.mock.calls.some(call => /save|add|import/.test(call[0]))).toBe(false)
  })

  it('reports backend rejection without claiming a connection', async () => {
    state.native = true
    state.invoke.mockImplementation((command: string) => command === 'query_login_roles' ? Promise.reject('渠道拒绝登录') : Promise.resolve(idle))
    mount(); await fill('temporary-account', 'fixture'); await fill('temporary-password', 'fixture-secret'); submit(); await settle()
    expect(root.querySelector('[role="alert"]')?.textContent).toBe('渠道拒绝登录')
    expect(records.some(record => record[1] === 'success')).toBe(false)
  })

  it('cancels on view departure and ignores a late successful reply', async () => {
    state.native = true
    let resolve!: (value: LoginSnapshot) => void
    state.invoke.mockImplementation((command: string) => command === 'query_login_roles' ? new Promise<LoginSnapshot>(done => { resolve = done }) : Promise.resolve(idle))
    mount(); await fill('temporary-account', 'fixture'); await fill('temporary-password', 'fixture-secret'); submit(); await settle()
    app!.unmount(); app = undefined
    resolve({ ...idle, connected: true }); await settle()
    expect(state.invoke.mock.calls.some(call => call[0] === 'cancel_login')).toBe(true)
    expect(records).toEqual([])
  })

  it('saved login sends only the account id and never fills or retrieves a password', async () => {
    state.native = true
    const queried = { ...idle, generation: 7, roles: [{ rid: 7, serverId: 'ns_300', name: 'Fixture', level: 1 }], discoveryComplete: true }
    state.invoke.mockImplementation((command: string) => Promise.resolve(command === 'query_saved_account' ? queried : idle))
    const panel = mount(); await settle()
    await panel.querySaved({ id: 'saved-id', account: 'fixture', channel: 'gjx', note: '', enabled: true, hasPassword: true, primaryRole: { rid: 7, serverId: 'ns_300', name: 'Fixture' } })
    await settle()
    expect(state.invoke.mock.calls.find(call => call[0] === 'query_saved_account')![1]).toEqual({ id: 'saved-id', revision: null })
    expect(state.invoke.mock.calls.some(call => call[0] === 'query_login_roles')).toBe(false)
    expect(root.querySelector<HTMLInputElement>('input[type="password"]')!.value).toBe('')
  })

  it('forwards the original account revision for saved login without fetching or saving credentials', async () => {
    state.native = true
    const queried = { ...idle, generation: 7, roles: [{ rid: 7, serverId: 'ns_300', name: 'Fixture', level: 1 }], discoveryComplete: true }
    state.invoke.mockImplementation((command: string) => Promise.resolve(command === 'query_saved_account' ? queried : idle))
    const panel = mount('original-account-revision'); await settle()
    await panel.querySaved({ id: 'saved-id', account: 'fixture', channel: 'gjx', note: '', enabled: true, hasPassword: true, primaryRole: { rid: 7, serverId: 'ns_300', name: 'Fixture' } })
    await settle()
    expect(state.invoke.mock.calls.find(call => call[0] === 'query_saved_account')![1]).toEqual({ id: 'saved-id', revision: 'original-account-revision' })
    expect(state.invoke.mock.calls.filter(call => call[0] === 'query_saved_account')).toHaveLength(1)
    expect(state.invoke.mock.calls.some(call => call[0] !== 'query_saved_account' && /query_login_roles|save|add|import/.test(call[0]))).toBe(false)
    expect(root.querySelector<HTMLInputElement>('input[type="password"]')!.value).toBe('')
  })

  it('confirms changes to a saved main role without exposing credentials or reconnecting', async () => {
    state.native = true
    const previous = { rid: 7, serverId: 'ns_300', name: 'Previous', level: 1 }
    const role = { rid: 8, serverId: 'ns_301', name: 'Replacement', level: 5 }
    const row: SavedAccount = { id: 'saved', account: 'fixture', channel: 'gjx', note: '', enabled: true, hasPassword: true, primaryRole: previous }
    accountStore.value = { revision: 'r1', accounts: [row] }
    const queried = { ...idle, generation: 5, account: row.account, channel: row.channel, roles: [previous, role], discoveryComplete: true }
    state.invoke.mockImplementation((command: string) => Promise.resolve(command === 'bind_saved_account'
      ? { revision: 'r2', accounts: [{ ...row, primaryRole: role }] } : queried))
    mount('r1'); await settle()
    button('Previous')!.click(); await settle()
    expect(button('已设为托管角色')?.disabled).toBe(true)
    button('Replacement')!.click(); await settle()
    button('设为托管角色')!.click(); await settle()
    expect(root.querySelector('[role="dialog"]')?.textContent).toContain('原绑定：Previous · ns_300')
    expect(root.querySelector('[role="dialog"]')?.textContent).toContain('新绑定：Replacement · ns_301')
    expect(state.invoke.mock.calls.every(([command]) => command === 'login_snapshot')).toBe(true)
    button('取消')!.click(); await settle()
    expect(button('确认绑定')).toBeUndefined()
    button('设为托管角色')!.click(); await settle()
    const confirm = button('确认绑定')!
    confirm.click(); confirm.click(); await settle()
    expect(state.invoke.mock.calls.filter(([command]) => command !== 'login_snapshot')).toEqual([
      ['bind_saved_account', { revision: 'r1', id: row.id, generation: 5, rid: role.rid, serverId: role.serverId }],
    ])
    expect(records).toEqual([['绑定托管角色', 'success', 'Replacement · ns_301']])
  })

  it('withdraws binding confirmation after the account revision or login generation changes', async () => {
    state.native = true
    const role = { rid: 8, serverId: 'ns_301', name: 'Fixture', level: 5 }
    const row: SavedAccount = { id: 'saved', account: 'fixture', channel: 'gjx', note: '', enabled: true, hasPassword: true, primaryRole: null }
    accountStore.value = { revision: 'r1', accounts: [row] }
    let generation = 5
    const revision = ref('r1')
    state.invoke.mockImplementation(() => Promise.resolve({ ...idle, generation, account: row.account, channel: row.channel, roles: [role], discoveryComplete: true }))
    root = document.createElement('div'); document.body.append(root)
    app = createApp(defineComponent({ setup: () => () => h(LoginPanel, { accountRevision: revision.value }) }))
    app.mount(root); await settle()
    button('Fixture')!.click(); await settle()
    button('设为托管角色')!.click(); await settle()
    expect(button('确认绑定')).toBeDefined()
    revision.value = 'r2'; accountStore.value = { ...accountStore.value, revision: 'r2' }; await settle()
    expect(button('确认绑定')).toBeUndefined()
    button('设为托管角色')!.click(); await settle()
    expect(button('确认绑定')).toBeDefined()
    generation = 6
    await vi.advanceTimersByTimeAsync(1100); await settle()
    expect(button('确认绑定')).toBeUndefined()
    expect(button('设为托管角色')?.disabled).toBe(true)
    expect(state.invoke.mock.calls.every(([command]) => command === 'login_snapshot')).toBe(true)
  })

  it('saving a queried temporary login is explicit and sends no password again', async () => {
    state.native = true
    const queried = { ...idle, generation: 7, roles: [{ rid: 7, serverId: 'ns_300', name: 'Fixture', level: 1 }], discoveryComplete: true }
    state.invoke.mockImplementation((command: string) => Promise.resolve(command === 'query_login_roles' ? queried : command === 'save_current_account' ? { revision: 'saved', accounts: [] } : idle))
    mount(); await fill('temporary-account', 'fixture'); await fill('temporary-password', 'fixture-secret'); submit(); await settle()
    expect(state.invoke.mock.calls.some(call => call[0] === 'save_current_account')).toBe(false)
    const button = [...root.querySelectorAll('button')].find(button => button.textContent === '保存账号')!; button.click(); await settle()
    expect(state.invoke.mock.calls.find(call => call[0] === 'save_current_account')![1]).toEqual({ revision: null, generation: 7 })
  })

  it.each([false, true])('binds the reconnect preference to its source revision (new settings %s)', async stale => {
    state.native = true
    const source = { ...cloneSettings(originalSettings), revision: 'reconnect-source', selected: ['sign'] }
    const newer = { ...source, revision: 'newer-workspace', selected: ['bag'] }
    applySettings(source)
    let finish!: (value: SettingsSnapshot) => void
    state.invoke.mockImplementation(name => name === 'set_auto_reconnect'
      ? new Promise(resolve => { finish = resolve }) : Promise.resolve({ ...idle, autoReconnect: true }))
    mount(); await settle()
    const toggle = root.querySelector<HTMLInputElement>('[aria-label="自动重连"]')!
    toggle.click(); toggle.click(); await settle()
    expect(toggle.disabled).toBe(true)
    expect(state.invoke.mock.calls.filter(([name]) => name === 'set_auto_reconnect'))
      .toEqual([['set_auto_reconnect', { revision: source.revision, enabled: false }]])
    if (stale) applySettings(newer)
    finish({ ...source, revision: 'reconnect-commit', workspace: { ...source.workspace, autoReconnect: false } })
    await vi.waitFor(() => expect(toggle.disabled).toBe(false))
    expect(settingsState.value.selected).toEqual(stale ? ['bag'] : ['sign'])
    expect(settingsState.value.workspace.autoReconnect).toBe(stale)
    if (stale) expect(root.querySelector('[role="alert"]')?.textContent).toBe('设置已更新，已保留当前版本')
  })

  it.each(['new binding', 'leave'] as const)('handles a late temporary account save after %s', async mode => {
    state.native = true
    const role = { rid: 7, serverId: 'ns_300', name: 'Fixture', level: 1 }
    const queried = { ...idle, generation: 7, roles: [role], discoveryComplete: true }
    const row: SavedAccount = { id: 'saved', account: 'fixture', channel: 'gjx', note: '', enabled: true, hasPassword: true, primaryRole: null }
    const saved: AccountStoreSnapshot = { revision: 'save-commit', accounts: [row] }
    const newer: AccountStoreSnapshot = { revision: 'new-binding', accounts: [{ ...row, primaryRole: role }] }
    const received = vi.fn()
    let finish!: (value: AccountStoreSnapshot) => void
    state.invoke.mockImplementation((command: string) => command === 'save_current_account'
      ? new Promise(resolve => { finish = resolve })
      : Promise.resolve(command === 'query_login_roles' ? queried : idle))
    root = document.createElement('div'); document.body.append(root)
    app = createApp(LoginPanel, { onSaved: received, onRecord: (...args: unknown[]) => records.push(args) })
    app.mount(root)
    await fill('temporary-account', 'fixture'); await fill('temporary-password', 'fixture-secret'); submit(); await settle()
    button('保存账号')!.click(); await settle()
    expect(state.invoke.mock.calls.filter(([name]) => name === 'save_current_account'))
      .toEqual([['save_current_account', { revision: null, generation: 7 }]])
    if (mode === 'new binding') accountStore.value = newer
    else { app.unmount(); app = undefined }
    finish(saved)
    await vi.waitFor(() => {
      if (mode === 'new binding') expect(root.querySelector('[role="alert"]')?.textContent).toBe('账号库已更新，已保留当前版本')
      expect(accountStore.value).toEqual(mode === 'new binding' ? newer : saved)
    })
    expect(received).not.toHaveBeenCalled()
    expect(records.some(([name, status]) => name === '保存账号' && status === 'success')).toBe(false)
  })

  it('changing a queried account pauses background recovery for the old role', async () => {
    state.native = true
    state.invoke.mockImplementation((command: string) => Promise.resolve(command === 'query_login_roles' ? { ...idle, generation: 7, roles: [{ rid: 7, serverId: 'ns_300', name: 'Fixture', level: 1 }] } : idle))
    mount(); await fill('temporary-account', 'fixture'); await fill('temporary-password', 'fixture-secret'); submit(); await settle()
    await fill('temporary-account', 'another-fixture'); await settle()
    expect(state.invoke.mock.calls.some(call => call[0] === 'hold_login_recovery')).toBe(true)
    expect(root.textContent).toContain('登录信息已更改')
  })
})
