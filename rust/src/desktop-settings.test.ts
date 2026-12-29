import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App, type Ref } from 'vue'
import DesktopSettings from './components/DesktopSettings.vue'
import { cloneSettings, settingsState } from './settings'

const host=vi.hoisted(()=>({native:true,invoke:vi.fn(),listen:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({invoke:host.invoke,isTauri:()=>host.native}))
vi.mock('@tauri-apps/api/event',()=>({listen:host.listen}))
vi.mock('naive-ui',()=>({
  NButton:defineComponent({props:['disabled','loading'],setup:(props,{attrs,slots})=>()=>h('button',{...attrs,disabled:props.disabled||props.loading},slots.default?.())}),
  NSwitch:defineComponent({props:['value','disabled'],emits:['update:value'],setup:(props,{attrs,emit})=>()=>h('input',{...attrs,type:'checkbox',checked:props.value,disabled:props.disabled,onChange:(event:Event)=>emit('update:value',(event.target as HTMLInputElement).checked)})}),
}))
interface Preferences { revision:string|null;options:{closeToTray:boolean;preventSleep:boolean} }
const baseline=cloneSettings(settingsState.value)
let app:App|undefined,root:HTMLDivElement,current:Preferences,handler:(event:unknown)=>void,unlisten:Mock<()=>void>
let prefsRead:(()=>Promise<Preferences>)|undefined,saveResult:Promise<Preferences>|undefined,exitResult:Promise<void>|undefined
let phase:string
function copy<T>(value:T):T{return structuredClone(value)}
function deferred<T>(){let resolve!:(value:T)=>void,reject!:(reason:unknown)=>void;const promise=new Promise<T>((yes,no)=>{resolve=yes;reject=no});return{promise,resolve,reject}}
async function settle(){for(let i=0;i<12;i++){await Promise.resolve();await nextTick()}}
function mount(migrationBlocked?:Ref<boolean>){root=document.createElement('div');document.body.append(root);app=createApp(defineComponent({setup:()=>()=>h(DesktopSettings,{migrationBlocked:migrationBlocked?.value})}));app.mount(root)}
function button(text:string){const result=[...root.querySelectorAll('button')].find(row=>row.textContent?.trim()===text);expect(result).toBeDefined();return result!}
async function toggle(label:string,value:boolean){const input=root.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!;expect(input).not.toBeNull();input.checked=value;input.dispatchEvent(new Event('change',{bubbles:true}));await nextTick()}
function changed(){handler({payload:null})}
beforeEach(()=>{
  settingsState.value=cloneSettings(baseline);current={revision:'desktop-1',options:{closeToTray:true,preventSleep:false}}
  phase='running';prefsRead=undefined;saveResult=undefined;exitResult=undefined;host.native=true;host.invoke.mockReset();host.listen.mockReset();unlisten=vi.fn<()=>void>()
  host.listen.mockImplementation(async(_event,callback)=>{handler=callback;return unlisten})
  host.invoke.mockImplementation(async(command:string,args?:Record<string,unknown>)=>{
    if(command==='desktop_lifecycle_snapshot')return{supported:true,trayAvailable:true,powerNotifications:true,phase,sleepHeld:false,error:null,options:copy(current.options)}
    if(command==='desktop_preferences')return prefsRead?prefsRead():copy(current)
    if(command==='save_desktop_preferences')return saveResult??{revision:'saved-2',options:copy(args?.options as Preferences['options'])}
    if(command==='workspace_settings')return{...cloneSettings(baseline),revision:current.revision}
    if(command==='desktop_explicit_exit')return exitResult
    throw new Error(`Unexpected desktop settings IPC ${command}`)
  })
})
afterEach(()=>{app?.unmount();app=undefined;root?.remove();settingsState.value=cloneSettings(baseline)})

describe('desktop settings revision and lifecycle ownership',()=>{
  it.each(['migration','suspended','resuming'])('pauses desktop preference writes for %s while retaining the draft and exit',async(reason)=>{
    const migrationBlocked=ref(false)
    mount(migrationBlocked);await settle();await toggle('关闭到托盘',false)
    if(reason==='migration')migrationBlocked.value=true
    else{phase=reason;changed()}
    await settle()
    expect(button('保存桌面设置').disabled).toBe(true)
    expect(button('重新读取').disabled).toBe(false)
    expect(button('退出程序').disabled).toBe(false)
    expect(root.querySelector<HTMLInputElement>('[aria-label="关闭到托盘"]')?.checked).toBe(false)
    button('保存桌面设置').click();await settle()
    expect(host.invoke.mock.calls.some(([command])=>command==='save_desktop_preferences')).toBe(false)
    migrationBlocked.value=false;phase='running';changed();await settle()
    expect(host.invoke.mock.calls.some(([command])=>command==='save_desktop_preferences')).toBe(false)
    button('保存桌面设置').click();await settle()
    expect(host.invoke).toHaveBeenCalledWith('save_desktop_preferences',{
      revision:'desktop-1',options:{closeToTray:false,preventSleep:false},
    })
  })
  it('an event arriving during the initial read queues a new current revision before save',async()=>{
    const read=deferred<Preferences>();let first=true;prefsRead=()=>{if(first){first=false;return read.promise}return Promise.resolve(copy(current))}
    mount();await settle();current={revision:'tray-2',options:{closeToTray:false,preventSleep:true}};changed()
    read.resolve({revision:'desktop-1',options:{closeToTray:true,preventSleep:false}});await settle()
    button('保存桌面设置').click();await settle()
    expect(host.invoke.mock.calls.find(row=>row[0]==='save_desktop_preferences')?.[1]).toEqual({revision:'tray-2',options:{closeToTray:false,preventSleep:true}})
  })
  it('a tray preference refresh preserves a local edit and updates the untouched switch and revision',async()=>{
    mount();await settle();await toggle('关闭到托盘',false)
    current={revision:'tray-2',options:{closeToTray:true,preventSleep:true}};changed();await settle()
    expect(root.querySelector<HTMLInputElement>('[aria-label="关闭到托盘"]')?.checked).toBe(false)
    expect(root.querySelector<HTMLInputElement>('[aria-label="托管时防止休眠"]')?.checked).toBe(true)
    button('保存桌面设置').click();await settle()
    expect(host.invoke.mock.calls.find(row=>row[0]==='save_desktop_preferences')?.[1]).toEqual({revision:'tray-2',options:{closeToTray:false,preventSleep:true}})
  })
  it('a stale save rereads the latest revision and keeps its error without replaying the save',async()=>{
    mount();await settle();await toggle('关闭到托盘',false)
    current={revision:'external-2',options:{closeToTray:true,preventSleep:true}};saveResult=Promise.reject('设置已被其他操作修改')
    button('保存桌面设置').click();await settle()
    expect(root.textContent).toContain('设置已被其他操作修改');expect(host.invoke.mock.calls.filter(row=>row[0]==='save_desktop_preferences')).toHaveLength(1)
    saveResult=undefined;button('保存桌面设置').click();await settle()
    expect(host.invoke.mock.calls.filter(row=>row[0]==='save_desktop_preferences')[1]?.[1]).toEqual({revision:'external-2',options:{closeToTray:false,preventSleep:true}})
  })
  it('first read and event listener failures remain visible with a reread action',async()=>{
    host.listen.mockRejectedValue(new Error('事件桥不可用'));host.invoke.mockRejectedValue('桌面状态暂不可读')
    mount();await settle()
    expect(root.querySelector('[aria-label="桌面常驻设置"]')).not.toBeNull();expect(root.textContent).toContain('桌面状态暂不可读');expect(root.textContent).toContain('事件桥不可用')
    expect(button('重新读取').disabled).toBe(false);expect(button('保存桌面设置').disabled).toBe(true)
  })
  it('double save clicks share one mutation and double exit clicks share the original shutdown',async()=>{
    mount();await settle();const saved=deferred<Preferences>();saveResult=saved.promise
    button('保存桌面设置').click();button('保存桌面设置').click();await settle()
    expect(host.invoke.mock.calls.filter(row=>row[0]==='save_desktop_preferences')).toHaveLength(1)
    saved.resolve({revision:'saved-2',options:{closeToTray:true,preventSleep:false}});await settle()
    const exiting=deferred<void>();exitResult=exiting.promise;button('退出程序').click();button('退出程序').click();await settle()
    expect(host.invoke.mock.calls.filter(row=>row[0]==='desktop_explicit_exit')).toHaveLength(1)
    exiting.reject('原连接仍在收尾');await settle();expect(root.textContent).toContain('原连接仍在收尾');expect(button('退出程序').disabled).toBe(false)
  })
  it('unmount disposes a late subscription and never applies an unfinished read or sends a save',async()=>{
    const subscribed=deferred<()=>void>(),read=deferred<Preferences>();host.listen.mockReturnValue(subscribed.promise);prefsRead=()=>read.promise
    mount();await settle();app!.unmount();app=undefined;subscribed.resolve(()=>unlisten());read.resolve(copy(current));await settle()
    expect(unlisten).toHaveBeenCalledTimes(1);expect(host.invoke.mock.calls.map(row=>row[0])).toEqual(['desktop_lifecycle_snapshot','desktop_preferences'])
  })
  it('browser previews do not subscribe, read, save or exit',async()=>{
    host.native=false;mount();await settle();expect(host.listen).not.toHaveBeenCalled();expect(host.invoke).not.toHaveBeenCalled();expect(root.textContent).toBe('')
  })
})
