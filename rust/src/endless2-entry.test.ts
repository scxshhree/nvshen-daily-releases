// Functional DOM/IPC definitions only; UNRUN until root frontend gate.
import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest'
import {createApp,defineComponent,h,nextTick,type App} from 'vue'
import TaskParameters from './components/TaskParameters.vue'
import TaskOutcome from './components/TaskOutcome.vue'
import {applySettings,cloneSettings,settingsLoaded,settingsState,type SettingsSnapshot} from './settings'
import {runnableKeys} from './task-runtime'
import type {CoreStatus,TaskOutcome as Outcome} from './types'
import contract from '../data/settings-contract.json'
import catalog from '../data/tasks.json'
const native=vi.hoisted(()=>({invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({isTauri:()=>true,invoke:native.invoke}))
vi.mock('naive-ui',()=>({
  NButton:defineComponent({props:['disabled','attrType','loading'],setup:(p,{slots,attrs})=>()=>h('button',{...attrs,type:p.attrType||'button',disabled:p.disabled||p.loading},slots.default?.())}),
  NSwitch:defineComponent({props:['value','disabled'],emits:['update:value'],setup:(p,{emit,attrs})=>()=>h('input',{...attrs,type:'checkbox',checked:p.value,disabled:p.disabled,onChange:(e:Event)=>emit('update:value',(e.target as HTMLInputElement).checked)})}),
  NInputNumber:defineComponent({props:['value','disabled'],emits:['update:value'],setup:(p,{emit,attrs})=>()=>h('input',{...attrs,type:'number',value:p.value,disabled:p.disabled,onChange:(e:Event)=>emit('update:value',Number((e.target as HTMLInputElement).value))})}),
  NInput:defineComponent({setup:()=>()=>null}),NSelect:defineComponent({setup:()=>()=>null}),NTag:defineComponent({setup:(_,{slots})=>()=>h('span',slots.default?.())}),
}))
const originalKeys:string[]=["resources", "sign", "mail", "dailygift", "online", "goldtouch", "mainquest", "feat", "7day", "yueka", "actbox", "fund", "vipgift", "gapscan", "bag", "friendenergy", "dramabox", "hallows", "shops", "hangji", "lucky", "eliteclaim", "actdaily", "actchest", "7goal", "7goallev", "vediolike", "pvp", "homepet", "ts", "festival", "orderact", "giftcode", "donate", "tower", "equipmake", "dailytask", "date", "fastcombat", "battlepass", "dispatch", "stonedun", "arena", "usegift", "guildboss", "guildbox"]
const core:CoreStatus={version:'dormant',transport:'fixture',sendProtocols:0,receiveProtocols:0,tasks:86,executableTasks:originalKeys.length,executableTaskKeys:originalKeys,codecVerified:true}
const baseline=cloneSettings(settingsState.value)
let app:App|undefined
let root:HTMLDivElement
async function settle(){await Promise.resolve();await nextTick();await Promise.resolve();await nextTick()}
function parameters(){root=document.createElement('div');document.body.append(root);app=createApp(TaskParameters,{taskKey:'endless2'});app.mount(root)}
function outcome(value:Outcome){root=document.createElement('div');document.body.append(root);app=createApp(TaskOutcome,{outcome:value});app.mount(root)}
beforeEach(()=>{settingsState.value=cloneSettings(baseline);settingsState.value.revision='endless-original';settingsState.value.params.endless2={formation:1,want:5,wait_seconds:0,battle_speed:3,daily_only:true,dry_run:false,resume_only:false,hidden:[false,0],empty:[]};settingsLoaded.value=true;native.invoke.mockReset();native.invoke.mockImplementation((command,args)=>{
  if(command!=='save_task_parameters')return Promise.reject(new Error(`Unexpected IPC ${command}`));const saved=cloneSettings(settingsState.value);saved.revision='endless-saved';saved.params.endless2=cloneSettings(args.patch);return Promise.resolve(saved)
})})
afterEach(()=>{app?.unmount();app=undefined;root?.remove()})
describe('endless2 original participation/full/resume settings',()=>{
  it('keeps dormant keys closed and only admits an exact advertised complete route',()=>{
    expect(runnableKeys(['endless2'],core)).toBe(false);expect(originalKeys.includes('endless2')).toBe(false)
    const qualified={...core,executableTasks:originalKeys.length+1,executableTaskKeys:[...originalKeys,'endless2']}
    expect(runnableKeys(['resources','endless2'],qualified)).toBe(true);for(const keys of [[],['endless2','endless2'],['endless2','element'],['endless2','recruit']])expect(runnableKeys(keys,qualified)).toBe(false)
    expect(catalog.find(t=>t.key==='endless2')?.selectedByDefault).toBe(false)
  })
  it('renders the original six fields and performs no gameplay IPC',async()=>{
    expect(contract.params.endless2.fields.map(f=>[f.name,f.default])).toEqual([['formation',1],['want',5],['wait_seconds',180],['battle_speed',3],['daily_only',true],['dry_run',false]])
    parameters();await settle();expect(root.querySelectorAll('input[type=number]').length).toBe(4);expect([...root.querySelectorAll<HTMLInputElement>('input[type=checkbox]')].map(i=>i.checked)).toEqual([true,false]);expect(native.invoke.mock.calls).toEqual([])
  })
  it('saves explicit false, existing zero, hidden resume and unknown values without normalization',async()=>{
    parameters();await settle();const daily=root.querySelector<HTMLInputElement>('input[type=checkbox]')!;daily.checked=false;daily.dispatchEvent(new Event('change',{bubbles:true}));await settle();root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
    expect(native.invoke.mock.calls).toEqual([['save_task_parameters',{revision:'endless-original',key:'endless2',patch:{formation:1,want:5,wait_seconds:0,battle_speed:3,daily_only:false,dry_run:false,resume_only:false,hidden:[false,0],empty:[]}}]])
  })
  it('keeps the newer source when an earlier save completes',async()=>{
    let finish!:(saved:SettingsSnapshot)=>void;native.invoke.mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve}));parameters();await settle();root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle();const current=cloneSettings(settingsState.value);current.revision='endless-current';current.params.endless2.daily_only=false;applySettings(current);const old=cloneSettings(baseline);old.revision='endless-stale';finish(old);await settle();expect(settingsState.value.revision).toBe('endless-current');expect(settingsState.value.params.endless2.daily_only).toBe(false)
  })
  it('shows a durable confirmed prefix independently of a later unknown battle',async()=>{
    outcome({task:'endless2',kind:'pending',done:1,remainingRewards:1,detail:'日常参与已确认；后续战斗待核实',observations:[]});await settle();expect(root.textContent).toContain('待核实');expect(root.textContent).toContain('已确认 1 项');expect(root.textContent).toContain('未完成 1 项');expect(root.textContent).toContain('日常参与已确认')
  })
})

it('current Boss and Endless pending preserve the same confirmed prefix labels', async()=>{
  for(const task of ['bossrealm','endless2']){
    outcome({task,kind:'pending',done:1,remainingRewards:1,detail:'原确认前缀保留',observations:[]});await settle();
    expect(root.textContent).toContain('待核实');expect(root.textContent).toContain('已确认 1 项');expect(root.textContent).toContain('未完成 1 项');
    app?.unmount();app=undefined;root.remove();
  }
})
