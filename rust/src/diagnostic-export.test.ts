import {afterEach,beforeEach,expect,it,vi} from 'vitest'
import {createApp,defineComponent,h,nextTick,ref,type App} from 'vue'
import DiagnosticExport from './components/DiagnosticExport.vue'
import {accountStore} from './accounts'
import {settingsState,settingsBusy} from './settings'
const host=vi.hoisted(()=>({native:true,invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({isTauri:()=>host.native,invoke:host.invoke}))
vi.mock('naive-ui',()=>({
 NButton:defineComponent({props:['disabled','loading'],setup:(p,{slots})=>()=>h('button',{disabled:p.disabled||p.loading},slots.default?.())}),
 NInput:defineComponent({props:['value','disabled'],emits:['update:value'],setup:(p,{attrs,emit})=>()=>h('input',{...attrs,value:p.value,disabled:p.disabled,onInput:(e:Event)=>emit('update:value',(e.target as HTMLInputElement).value)})}),
}))
const blocked=ref(false),record=vi.fn(),busy=vi.fn(),summary={cancelled:false,settings:4,history:2,logs:0,skipped:['unreadable-history']}
let app:App|undefined,root:HTMLDivElement
const fresh=(c:string)=>({revision:c==='saved_accounts'?'accounts-42':'settings-78'})
beforeEach(()=>{host.native=true;host.invoke.mockReset().mockImplementation(async(c:string)=>c==='export_diagnostic_package'?summary:fresh(c));blocked.value=false;settingsBusy.value=false;busy.mockReset();record.mockReset()})
afterEach(()=>{app?.unmount();app=undefined;root?.remove()})
function mount(){root=document.createElement('div');document.body.append(root);app=createApp(defineComponent({setup:()=>()=>h(DiagnosticExport,{blocked:blocked.value,onRecord:record,onBusy:busy})}));app.mount(root)}
async function flush(){for(let i=0;i<6;i++){await Promise.resolve();await nextTick()}}
async function input(label:string,value:string){const el=root.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)!;el.value=value;el.dispatchEvent(new Event('input',{bubbles:true}));await flush()}
function button(){return root.querySelector<HTMLButtonElement>('button')!}
it('reads revisions only after explicit export and sends only filters; actual counts and skips are displayed separately',async()=>{
 mount();await flush();await input('排错包历史标签','  Fixture  ');await input('排错包开始日期','2026-11-02');await input('排错包结束日期','2026-11-18')
 expect(host.invoke).not.toHaveBeenCalled();expect(root.textContent).toContain('按标签导出不包含共享日志')
 button().click();button().click();await flush()
 expect(host.invoke.mock.calls.filter(c=>c[0]==='export_diagnostic_package')).toEqual([['export_diagnostic_package',{query:{settingsRevision:'settings-78',accountRevision:'accounts-42',label:'Fixture',dateFrom:'2026-11-02',dateTo:'2026-11-18'}}]])
 expect(root.textContent).toContain('设置 4 项，运行历史 2 条，共享日志 0 份');expect(root.textContent).toContain('跳过原因 1 类');expect(root.textContent).toContain('unreadable-history')
 expect(record.mock.calls[0]).toEqual(['导出排错包','success',expect.not.stringContaining('Fixture')]);expect(busy.mock.calls).toEqual([[true],[false]])
})
it('blocks reversed dates without opening a picker and publishes neither cancelled counts nor secret host errors',async()=>{
 mount();await input('排错包开始日期','2026-11-18');await input('排错包结束日期','2026-11-01');expect(button().disabled).toBe(true);button().click();expect(host.invoke).not.toHaveBeenCalled()
 await input('排错包开始日期','');host.invoke.mockImplementation(async c=>c==='export_diagnostic_package'?{...summary,cancelled:true,logs:0}:fresh(c))
 button().click();await flush();expect(root.textContent).toContain('已取消排错包导出');expect(root.textContent).not.toContain('unreadable-history');expect(record).not.toHaveBeenCalled()
 host.invoke.mockImplementation(async c=>{if(c==='export_diagnostic_package')throw '/secret/path';return fresh(c)})
 button().click();await flush();expect(root.querySelector('[role="alert"]')).not.toBeNull();expect(root.textContent).not.toContain('/secret/path');expect(JSON.stringify(record.mock.calls)).not.toContain('/secret/path')
})
it.each(['account','settings','active','unmount'])('does not publish late diagnostics from a changed source: %s',async(which)=>{
 let finish!:(v:unknown)=>void
 host.invoke.mockImplementation(c=>c==='export_diagnostic_package'?new Promise(resolve=>finish=resolve):Promise.resolve(fresh(c)))
 mount();button().click();await flush()
 if(which==='account')accountStore.value={...accountStore.value,revision:'changed-account'}
 if(which==='settings')settingsState.value={...settingsState.value,revision:'changed-settings'}
 if(which==='active'){blocked.value=true;await flush();blocked.value=false}
 if(which==='unmount'){app!.unmount();app=undefined}
 finish(summary);await flush();expect(record).not.toHaveBeenCalled();expect(root.textContent).not.toContain('已导出：')
})
it('refuses role-filtered results claiming shared logs; missing source revision cannot dispatch',async()=>{
 host.invoke.mockImplementation(async c=>c==='export_diagnostic_package'?{...summary,logs:1}:fresh(c));mount();await input('排错包历史标签','Role')
 button().click();await flush();expect(root.querySelector('[role="alert"]')).not.toBeNull();expect(root.textContent).not.toContain('已导出：')
 host.invoke.mockReset().mockResolvedValue({});button().click();await flush();expect(host.invoke.mock.calls.some(c=>c[0]==='export_diagnostic_package')).toBe(false)
})
it('browser preview cannot launch export',async()=>{host.native=false;mount();await flush();expect(root.querySelector('button')).toBeNull();expect(host.invoke).not.toHaveBeenCalled()})
