import { afterEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App } from 'vue'
import DesktopUpdates from './components/DesktopUpdates.vue'
import { createDesktopUpdater, type DesktopUpdater, type UpdateInvoke, type UpdatePhase, type UpdateSnapshot } from './update-runtime'

vi.mock('naive-ui', () => ({
  NButton: defineComponent({ props: ['disabled', 'loading'], setup: (props, { slots, attrs }) => () => h('button', { ...attrs, disabled: props.disabled || props.loading }, slots.default?.()) }),
  NSwitch: defineComponent({ props: ['value', 'disabled'], emits: ['update:value'], setup: (props, { emit, attrs }) => () => h('input', { ...attrs, type: 'checkbox', checked: props.value, disabled: props.disabled, onChange: (event: Event) => emit('update:value', (event.target as HTMLInputElement).checked) }) }),
}))
const release = { version: '0.3.0', build: '原生发行', sequence: 20, size: 100, sha256: 'a'.repeat(64), notes: '保留记录并修正功能', architecture: 'x86_64' as const,
  required: false, rollback: false, minimumSequence: 10, allowRollback: false, policyRevision: 4 }
function snap(phase: UpdatePhase = 'available', patch: Partial<UpdateSnapshot> = {}): UpdateSnapshot { return { observation: 1, generation: 5, phase, busy: ['checking', 'downloading'].includes(phase), cancelRequested: false,
  installedSequence: 10, release: { ...release }, downloaded: phase === 'staged' ? 100 : 0, total: 100, error: null, nextCheckAt: null, ...patch } }
let app: App | undefined, root: HTMLDivElement, updater: DesktopUpdater | undefined
async function settle() { for (let i = 0; i < 8; i++) { await Promise.resolve(); await nextTick() } }
async function mount(value: UpdateSnapshot, options: { native?: boolean; install?: (args: unknown) => Promise<void> } = {}) {
  let observation = value.observation, current = value
  const call = vi.fn(async (command: string, args?: Record<string, unknown>): Promise<UpdateSnapshot | void> => {
    if (command === 'update_install_after_exit') { if (options.install) await options.install(args); return }
    if (command === 'update_check_now') current = snap('available', { generation: current.generation + 1 })
    if (command === 'update_cancel') current = { ...current, cancelRequested: true }
    if (command === 'update_set_auto_download_optional') current = { ...current, autoDownloadOptional: args?.enabled === true }
    return { ...current, observation: ++observation }
  })
  updater = createDesktopUpdater({ native: options.native ?? true, invoke: call as UpdateInvoke });
  const migrationBlocked = ref(false)
  const owner = updater
  root = document.createElement('div'); document.body.append(root)
  app = createApp(defineComponent({ setup: () => () => h(DesktopUpdates, { updater: owner, currentVersion: '0.2.0', migrationBlocked: migrationBlocked.value }) }))
  app.mount(root)
  updater.start(); await settle()
  return { call, set(value: UpdateSnapshot) { current = value }, session: updater, migrationBlocked }
}
function button(text: string) { return [...root.querySelectorAll<HTMLButtonElement>('button')].find(node => node.textContent?.trim() === text)! }
afterEach(() => { app?.unmount(); app = undefined; root?.remove(); updater?.dispose(); updater = undefined })

describe('normal desktop update controls use the original native owner', () => {
  it('shows the actual current and release versions notes and optional policy without automatically checking downloading or installing', async () => {
    const { call } = await mount(snap()); expect(root.textContent).toContain('0.2.0'); expect(root.textContent).toContain('0.3.0'); expect(root.textContent).toContain('保留记录并修正功能')
    expect(root.textContent).toContain('可选更新，可稍后处理'); expect(call.mock.calls).toEqual([['update_snapshot']]); expect(button('下载更新').disabled).toBe(false)
    expect(root.textContent).not.toContain(release.sha256); expect(root.textContent).not.toContain('request.json')
  })
  it('keeps mandatory upgrade and signed rollback actionable before any login or account selection', async () => {
    const { call, set, session } = await mount(snap('available', { release: { ...release, required: true, minimumSequence: 20 } }))
    expect(root.textContent).toContain('必须更新后才能继续登录'); expect(button('下载更新').disabled).toBe(false)
    set(snap('available', { installedSequence: 30, release: { ...release, allowRollback: true, required: true, rollback: true } })); await session.reload(); await settle()
    expect(root.textContent).toContain('签名策略指定的回退版本'); expect(button('下载回退版本').disabled).toBe(false)
    expect(call.mock.calls.every(row => row[0] === 'update_snapshot')).toBe(true)
  })
  it('saves the desktop switch without changing a mandatory release or checking again', async () => {
    const { call, session } = await mount(snap('available', { autoDownloadOptional: true,
      release: { ...release, required: true, minimumSequence: 20 } }))
    const control = root.querySelector<HTMLInputElement>('input[aria-label="自动下载可选更新"]')!
    expect(control.checked).toBe(true)
    control.checked = false; control.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    expect(call.mock.calls.filter(row => row[0] !== 'update_snapshot'))
      .toEqual([['update_set_auto_download_optional', { enabled: false, revision: null }]])
    expect(session.state.value.snapshot?.autoDownloadOptional).toBe(false)
    expect(root.textContent).toContain('必须更新后才能继续登录')
    expect(button('下载更新').disabled).toBe(false)
  })
  it('keeps update status readable during migration but does not save the switch or replay it after resume', async () => {
    const { call, session, migrationBlocked } = await mount(snap('available', { autoDownloadOptional: true }))
    const control = root.querySelector<HTMLInputElement>('input[aria-label="自动下载可选更新"]')!
    migrationBlocked.value = true; await settle()
    expect(control.disabled).toBe(true)
    expect(button('检查更新').disabled).toBe(true)
    expect(button('下载更新').disabled).toBe(true)
    expect(button('重新读取更新状态').disabled).toBe(false)
    control.checked = false; control.dispatchEvent(new Event('change', { bubbles: true }))
    await settle()
    expect(session.state.value.snapshot?.autoDownloadOptional).toBe(true)
    migrationBlocked.value = false; await settle()
    expect(control.disabled).toBe(false)
    expect(call.mock.calls.every(([command]) => command === 'update_snapshot')).toBe(true)
  })
  it('renders all twelve original phases without treating helper preparation or process exit as completed installation', async () => {
    const phases: [UpdatePhase, string][] = [['idle', '尚未检查'], ['current', '当前版本可用'], ['checking', '正在检查更新'], ['available', '有可用更新'], ['downloading', '正在下载更新'],
      ['staged', '更新已下载并校验'], ['cancelled', '更新操作已取消'], ['error', '更新未完成'], ['prepared', '正在准备正常退出'], ['shuttingDown', '正在等待任务和连接完成收尾'], ['awaitingExit', '更新助手已就绪，等待程序退出'], ['restartRequired', '请关闭并重新启动原程序后重试']]
    const { set, session } = await mount(snap('idle', { release: null, total: 0 }))
    for (const [phase, label] of phases) {
      set(snap(phase, { release: ['idle', 'current'].includes(phase) ? null : { ...release }, total: ['idle', 'current'].includes(phase) ? 0 : 100 })); await session.reload(); await settle()
      expect(root.textContent).toContain(label); expect(root.textContent).not.toContain('已安装完成')
      if (['prepared', 'shuttingDown', 'awaitingExit', 'restartRequired'].includes(phase)) expect(button('检查更新').disabled).toBe(true)
    }
  })
  it('downloads only after explicit click with exactly the accepted release identity', async () => {
    const { call, session } = await mount(snap()); const before = session.state.value.snapshot!; button('下载更新').click(); await settle()
    expect(call.mock.calls.filter(row => row[0] === 'update_download')).toEqual([['update_download', { generation: before.generation, sequence: before.release!.sequence, sha256: before.release!.sha256 }]])
    expect(call.mock.calls.some(row => row[0] === 'update_install_after_exit')).toBe(false)
  })
  it('shows native progress and waits after one cancel request instead of claiming the worker has stopped', async () => {
    const { call, set, session } = await mount(snap('downloading', { downloaded: 25 })); expect(root.textContent).toContain('25%')
    button('取消更新操作').click(); button('取消更新操作').click(); await settle(); expect(call.mock.calls.filter(row => row[0] === 'update_cancel')).toEqual([['update_cancel']])
    expect(root.textContent).toContain('已请求取消，等待原更新操作停止'); expect(button('取消更新操作').disabled).toBe(true)
    set(snap('cancelled', { cancelRequested: true })); await session.reload(); await settle(); expect(button('重新检查更新').disabled).toBe(false)
  })
  it('requires the staged native package and chosen restart flag and serializes repeated install clicks', async () => {
    let finish!: () => void; const accepted = new Promise<void>(resolve => { finish = resolve })
    const { call } = await mount(snap('staged'), { install: () => accepted }); const control = root.querySelector<HTMLInputElement>('input[aria-label="安装后重新启动"]')!
    expect(control.checked).toBe(true); control.checked = false; control.dispatchEvent(new Event('change', { bubbles: true })); await settle()
    button('退出并安装').click(); button('退出并安装').click(); await settle(); expect(call.mock.calls.filter(row => row[0] === 'update_install_after_exit')).toEqual([['update_install_after_exit', { generation: 5, sequence: 20, sha256: release.sha256, restart: false }]])
    expect(root.textContent).toContain('正常停止任务和连接'); finish(); await settle(); expect(root.textContent).toContain('已提交正常退出安装请求'); expect(root.textContent).not.toContain('已安装完成'); expect(button('退出并安装').disabled).toBe(true)
  })
  it('keeps normal restart selected when the user chooses exit and install without changing that choice', async () => {
    const { call } = await mount(snap('staged')); button('退出并安装').click(); await settle(); expect(call.mock.calls.find(row => row[0] === 'update_install_after_exit')?.[1]).toMatchObject({ restart: true })
  })
  it('preserves native HTTP and source or pending refusal and offers recheck instead of fake completion', async () => {
    const { call, set, session } = await mount(snap('error', { error: 'HTTP 503，版本未确认' })); expect(root.querySelector('[role="alert"]')?.textContent).toContain('HTTP 503')
    button('重新检查更新').click(); await settle(); expect(call.mock.calls.filter(row => row[0] === 'update_check_now')).toEqual([['update_check_now', undefined]])
    expect(session.state.value.snapshot?.generation).toBe(6)
    set(snap('restartRequired', { generation: 7, error: '原生交易待核实，未替换或回退' })); await session.reload(); await settle(); expect(session.state.value.snapshot?.generation).toBe(7)
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('待核实'); expect(button('检查更新').disabled).toBe(true); expect(call.mock.calls.some(row => row[0] === 'update_install_after_exit')).toBe(false)
  })
  it('a prepare-install failure never displays accepted installation and never resubmits automatically', async () => {
    const { call } = await mount(snap('staged'), { install: async () => { throw '发行策略已经变化，请重新检查并下载' } }); button('退出并安装').click(); await settle()
    expect(call.mock.calls.filter(row => row[0] === 'update_install_after_exit')).toHaveLength(1)
    expect(root.textContent).toContain('发行策略已经变化，请重新检查并下载'); expect(root.textContent).not.toContain('已提交正常退出安装请求'); expect(root.textContent).not.toContain('已安装完成'); expect(button('退出并安装').disabled).toBe(true)
  })
  it('non-Tauri controls are visibly unavailable and cannot invoke any command', async () => {
    const { call } = await mount(snap(), { native: false }); expect(root.textContent).toContain('请在桌面程序中检查和安装更新')
    expect(button('检查更新').disabled).toBe(true); expect(button('重新读取更新状态').disabled).toBe(true); button('检查更新').click(); button('重新读取更新状态').click(); await settle(); expect(call).not.toHaveBeenCalled()
  })
  it('invalid data disables actions while retaining an explicit readonly reload path', async () => {
    const { set, session, call } = await mount(snap()); set(snap('staged', { generation: Number.MAX_SAFE_INTEGER + 1, downloaded: 100 })); await session.reload(); await settle()
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('格式未确认'); expect(button('检查更新').disabled).toBe(true); expect(button('下载更新').disabled).toBe(true); expect(button('重新读取更新状态').disabled).toBe(false)
    expect(call.mock.calls.every(row => row[0] === 'update_snapshot')).toBe(true)
  })
})
