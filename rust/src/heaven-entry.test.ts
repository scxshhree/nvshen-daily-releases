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
const originalKeys:string[]=["resources", "sign", "mail", "dailygift", "online", "goldtouch", "mainquest", "feat", "7day", "yueka", "actbox", "fund", "vipgift", "gapscan", "bag", "friendenergy", "dramabox", "hallows", "shops", "hangji", "lucky", "eliteclaim", "actdaily", "actchest", "7goal", "7goallev", "vediolike", "pvp", "homepet", "ts", "festival", "orderact", "giftcode", "donate", "tower", "equipmake", "dailytask", "date", "fastcombat", "battlepass", "dispatch", "stonedun", "arena", "usegift", "guildboss"]
const core:CoreStatus={version:'dormant',transport:'fixture',sendProtocols:0,receiveProtocols:0,tasks:86,executableTasks:originalKeys.length,executableTaskKeys:originalKeys,codecVerified:true}
const baseline=cloneSettings(settingsState.value)
let app:App|undefined
let root:HTMLDivElement
async function settle(){await Promise.resolve();await nextTick();await Promise.resolve();await nextTick()}
function parameters(){root=document.createElement('div');document.body.append(root);app=createApp(TaskParameters,{taskKey:'heaven'});app.mount(root)}
function outcome(value:Outcome){root=document.createElement('div');document.body.append(root);app=createApp(TaskOutcome,{outcome:value});app.mount(root)}
beforeEach(()=>{settingsState.value=cloneSettings(baseline);settingsState.value.revision='heaven-original';settingsState.value.params.heaven={do_challenge:false,sweep:false,max_sweep:3,claim:true,claim_progress:true,max_claim:144,free_draw:true,max_draw:2,buy_count:false,dry_run:false};settingsLoaded.value=true;native.invoke.mockReset();native.invoke.mockImplementation((command,args)=>{
  if(command!=='save_task_parameters')return Promise.reject(new Error(`Unexpected IPC ${command}`));const saved=cloneSettings(settingsState.value);saved.revision='heaven-saved';saved.params.heaven=cloneSettings(args.patch);return Promise.resolve(saved)
})})
afterEach(()=>{app?.unmount();app=undefined;root?.remove()})
describe('Heaven original parameters and native result semantics',()=>{
  it('keeps the unqualified route closed and only accepts exact advertised keys',()=>{
    expect(runnableKeys(['heaven'],core)).toBe(false);expect(originalKeys.includes('heaven')).toBe(false)
    const qualified={...core,executableTasks:originalKeys.length+1,executableTaskKeys:[...originalKeys,'heaven']}
    expect(runnableKeys(['resources','heaven'],qualified)).toBe(true);for(const keys of [[],['heaven','heaven'],['heaven','element'],['heaven','recruit']])expect(runnableKeys(keys,qualified)).toBe(false)
    expect(catalog.find(t=>t.key==='heaven')?.selectedByDefault).toBe(false)
  })
  it('renders exact original free branches and caps without any gameplay IPC',async()=>{
    expect(contract.params.heaven.fields.map(f=>[f.name,f.default])).toEqual([['do_challenge',false],['sweep',false],['max_sweep',3],['claim',true],['claim_progress',true],['max_claim',144],['free_draw',true],['max_draw',2],['buy_count',false],['dry_run',false]])
    parameters();await settle();expect([...root.querySelectorAll<HTMLInputElement>('input[type=checkbox]')].map(i=>i.checked)).toEqual([false,false,true,true,true,false,false]);expect(native.invoke.mock.calls).toEqual([])
  })
  it('saves original explicit false and zero using only settings revision and parameter IPC',async()=>{
    parameters();await settle();const claim=root.querySelector<HTMLLabelElement>('label[for="param-heaven-claim"]')!.parentElement!.querySelector<HTMLInputElement>('input[type=checkbox]')!;claim.checked=false;claim.dispatchEvent(new Event('change',{bubbles:true}));const maximum=root.querySelector<HTMLInputElement>('#param-heaven-max_sweep')!;maximum.value='0';maximum.dispatchEvent(new Event('change',{bubbles:true}));await settle();root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
    expect(native.invoke.mock.calls).toEqual([['save_task_parameters',{revision:'heaven-original',key:'heaven',patch:{do_challenge:false,sweep:false,max_sweep:0,claim:false,claim_progress:true,max_claim:144,free_draw:true,max_draw:2,buy_count:false,dry_run:false}}]])
  })
  it('keeps newer source settings when an earlier asynchronous save finishes',async()=>{
    let finish!:(saved:SettingsSnapshot)=>void;native.invoke.mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve}));parameters();await settle();root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle();const current=cloneSettings(settingsState.value);current.revision='heaven-current';current.params.heaven.claim=false;applySettings(current);const old=cloneSettings(baseline);old.revision='heaven-stale';finish(old);await settle();expect(settingsState.value.revision).toBe('heaven-current');expect(settingsState.value.params.heaven.claim).toBe(false)
  })
  it('shows confirmed free reward prefix with an unresolved sweep and remaining count',async()=>{
    outcome({task:'heaven',kind:'pending',done:1,remainingRewards:1,detail:'章节奖已确认，扫荡待核实',observations:[]});await settle();expect(root.textContent).toContain('待核实');expect(root.textContent).toContain('已确认 1 项');expect(root.textContent).toContain('未完成 1 项');expect(root.textContent).toContain('章节奖已确认，扫荡待核实')
  })
})
