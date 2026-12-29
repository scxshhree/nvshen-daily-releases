import {afterEach,beforeEach,expect,it,vi} from 'vitest'
import {createApp,defineComponent,h,nextTick,ref,type App} from 'vue'
import SettingsBackup from './components/SettingsBackup.vue'
import {settingsState,settingsBusy,settingsLoaded,cloneSettings,applySettings} from './settings'
const host=vi.hoisted(()=>({native:true,invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({isTauri:()=>host.native,invoke:host.invoke}))
vi.mock('naive-ui',()=>({
 NButton:defineComponent({props:['disabled'],setup:(p,{attrs,slots})=>()=>h('button',{...attrs,disabled:p.disabled},slots.default?.())}),
 NModal:defineComponent({props:['show'],setup:(p,{slots})=>()=>p.show?h('aside',{role:'dialog'},slots.default?.()):null}),
}))
const original=cloneSettings(settingsState.value),blocked=ref(false),events=vi.fn()
let app:App|undefined,root:HTMLDivElement
function mount(){root=document.createElement('div');document.body.append(root);app=createApp(defineComponent({setup:()=>()=>h(SettingsBackup,{blocked:blocked.value,onRecord:events})}));app.mount(root)}
async function settle(){for(let i=0;i<5;i++){await Promise.resolve();await nextTick()}}
function button(label:string){const b=[...root.querySelectorAll('button')].find(n=>n.textContent===label);expect(b).toBeDefined();return b!}
function visibility(v:'hidden'|'visible'){Object.defineProperty(document,'visibilityState',{configurable:true,value:v});document.dispatchEvent(new Event('visibilitychange'))}
const inspected={cancelled:false,files:['task_params.json','whitelist.json'],token:'native-ticket'}
beforeEach(()=>{host.native=true;host.invoke.mockReset();blocked.value=false;events.mockReset();settingsBusy.value=false;settingsLoaded.value=true;applySettings({...cloneSettings(original),revision:'r1'});visibility('visible')})
afterEach(()=>{app?.unmount();app=undefined;root?.remove();Reflect.deleteProperty(document,'visibilityState')})
it('only exports after a click and never sends a path, file contents or credentials',async()=>{
 host.invoke.mockResolvedValue({cancelled:false,files:['desktop_settings.json']})
 mount();await settle();expect(host.invoke).not.toHaveBeenCalled();button('导出设置备份').click();await settle()
 expect(host.invoke.mock.calls).toEqual([['settings_backup_export',{revision:'r1'}]])
 expect(root.textContent).toContain('已导出设置：desktop_settings.json');expect(settingsState.value.revision).toBe('r1')
})
it('lists exactly the inspected files and requires explicit confirmation using only the original ticket and revision',async()=>{
 host.invoke.mockResolvedValueOnce(inspected).mockResolvedValueOnce({...cloneSettings(original),revision:'r2',selected:['sign']});mount()
 button('检查设置备份').click();await settle();expect(host.invoke.mock.calls).toEqual([['settings_backup_inspect',{revision:'r1'}]])
 expect([...root.querySelectorAll('[role="dialog"] code')].map(n=>n.textContent)).toEqual(inspected.files)
 expect(root.textContent).not.toContain(inspected.token);expect(root.textContent).toContain('账号、角色绑定和交易记录不变')
 button('确认恢复所列设置').click();await settle()
 expect(host.invoke.mock.calls[1]).toEqual(['settings_backup_restore',{revision:'r1',token:inspected.token}]);expect(host.invoke).toHaveBeenCalledTimes(2)
 expect(settingsState.value.revision).toBe('r2');expect(settingsState.value.selected).toEqual(['sign']);expect(root.querySelector('[role="dialog"]')).toBeNull()
})
it('shows native restore compatibility errors at inspection without offering confirmation',async()=>{
 const reason='recruit 涉及来源或消费授权，请在原任务设置中修改，本次未恢复'
 host.invoke.mockRejectedValueOnce(reason);mount()
 button('检查设置备份').click();await settle()
 expect(root.querySelector('[role="alert"]')?.textContent).toBe(reason)
 expect(root.querySelector('[role="dialog"]')).toBeNull()
 expect(host.invoke.mock.calls).toEqual([['settings_backup_inspect',{revision:'r1'}]])
 expect(settingsState.value.revision).toBe('r1')
 expect(events).not.toHaveBeenCalled()
})
it.each(['cancel','file-cancel','foreign','duplicate','revision','background','active'])('cannot restore from an invalidated or unconfirmed selection: %s',async(mode)=>{
 const reply=mode==='file-cancel'?{cancelled:true,files:[],token:null}:mode==='foreign'?{...inspected,files:['accounts_saved.json']}:mode==='duplicate'?{...inspected,files:['task_params.json','task_params.json']}:inspected
 host.invoke.mockResolvedValue(reply);mount();button('检查设置备份').click();await settle()
 const old=root.querySelector<HTMLButtonElement>('[data-review]')
 if(mode==='cancel')button('取消恢复').click()
 if(mode==='revision')applySettings({...cloneSettings(original),revision:'new-source'})
 if(mode==='background'){visibility('hidden');await settle();visibility('visible')}
 if(mode==='active'){blocked.value=true;await settle();blocked.value=false}
 await settle();old?.click();await settle()
 expect(root.querySelector('[role="dialog"]')).toBeNull();expect(host.invoke.mock.calls).toEqual([['settings_backup_inspect',{revision:'r1'}],...(mode==='file-cancel'?[]:[['settings_backup_discard',{token:inspected.token}]])])
})
it('a late inspection after unmount discards only its original ticket, not the new review',async()=>{
 let finish!:(v:unknown)=>void
 host.invoke.mockResolvedValue(false).mockImplementationOnce(()=>new Promise(resolve=>finish=resolve));mount();button('检查设置备份').click();await settle()
 app!.unmount();app=undefined;root.remove();mount()
 host.invoke.mockResolvedValueOnce({...inspected,token:'new-ticket'})
 button('检查设置备份').click();await settle();finish({...inspected,token:'old-ticket'});await settle()
 expect(host.invoke.mock.calls.filter(c=>c[0]==='settings_backup_discard')).toEqual([['settings_backup_discard',{token:'old-ticket'}]])
 expect(root.querySelector('[role="dialog"]')).not.toBeNull()
 app!.unmount();app=undefined;await settle()
 expect(host.invoke.mock.calls.filter(c=>c[0]==='settings_backup_discard')).toEqual([['settings_backup_discard',{token:'old-ticket'}],['settings_backup_discard',{token:'new-ticket'}]])
})
it('native mobile picker may return before foreground; restore remains unavailable until user returns',async()=>{
 let done!:(v:unknown)=>void;host.invoke.mockImplementation(()=>new Promise(resolve=>done=resolve));mount()
 button('检查设置备份').click();await settle();visibility('hidden');done(inspected);await settle();expect(root.querySelector('[role="dialog"]')).toBeNull()
 visibility('visible');await settle();expect(root.querySelector('[role="dialog"]')?.textContent).toContain('task_params.json')
 expect(host.invoke).toHaveBeenCalledTimes(1)
})
it.each(['new revision','leave','busy'])('late native restore cannot overwrite a reopened or changed source: %s',async(mode)=>{
 let done!:(value:unknown)=>void;host.invoke.mockResolvedValueOnce(inspected).mockImplementationOnce(()=>new Promise(resolve=>done=resolve));mount()
 button('检查设置备份').click();await settle();button('确认恢复所列设置').click();await settle()
 if(mode==='leave'){app!.unmount();app=undefined}else if(mode==='busy'){blocked.value=true;await settle();blocked.value=false}
 if(mode!=='busy')applySettings({...cloneSettings(original),revision:'new-source'})
 done({...cloneSettings(original),revision:'old-reply'});await settle();expect(settingsState.value.revision).not.toBe('old-reply');expect(events).not.toHaveBeenCalled()
 expect(host.invoke.mock.calls.some(c=>c[0]==='settings_backup_discard')).toBe(false)
})
it.each([false,true])('acknowledges a commit loaded by the native refresh unless blocked meanwhile (%s)',async(interrupted)=>{
 let done!:(value:unknown)=>void
 host.invoke.mockResolvedValueOnce(inspected).mockImplementationOnce(()=>new Promise(resolve=>done=resolve));mount()
 button('检查设置备份').click();await settle();button('确认恢复所列设置').click();await settle()
 const committed={...cloneSettings(original),revision:'committed-r2',selected:['sign'],activityDiscoveryEnabled:false}
 if(interrupted){blocked.value=true;await settle();blocked.value=false;await settle()}
 applySettings(committed);await settle()
 const shared=settingsState.value
 done(cloneSettings(committed));await settle()
 expect(settingsState.value).toBe(shared)
 expect(settingsState.value.activityDiscoveryEnabled).toBe(false)
 expect(root.textContent.includes('已恢复设置：task_params.json、whitelist.json')).toBe(!interrupted)
 expect(events).toHaveBeenCalledTimes(interrupted?0:1)
 expect(host.invoke.mock.calls.map(([name])=>name)).toEqual(['settings_backup_inspect','settings_backup_restore'])
})
it('preview has no native file picker or restore path',async()=>{host.native=false;mount();await settle();expect(root.querySelector('button')).toBeNull();expect(host.invoke).not.toHaveBeenCalled()})
