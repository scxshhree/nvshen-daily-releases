// Authored DOM/IPC definitions only; UNRUN until the root frontend gate.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, type App } from 'vue'
import TaskParameters from './components/TaskParameters.vue'
import TaskOutcome from './components/TaskOutcome.vue'
import { applySettings, cloneSettings, settingsLoaded, settingsState, type SettingsSnapshot } from './settings'
import { runnableKeys } from './task-runtime'
import type { CoreStatus, TaskOutcome as Outcome } from './types'
import contract from '../data/settings-contract.json'
import catalog from '../data/tasks.json'
const native=vi.hoisted(()=>({invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({isTauri:()=>true,invoke:native.invoke}))
vi.mock('naive-ui',()=>({
  NButton:defineComponent({props:['disabled','attrType','loading'],setup:(p,{slots,attrs})=>()=>h('button',{...attrs,type:p.attrType||'button',disabled:p.disabled||p.loading},slots.default?.())}),
  NSwitch:defineComponent({props:['value','disabled'],emits:['update:value'],setup:(p,{emit,attrs})=>()=>h('input',{...attrs,type:'checkbox',checked:p.value,disabled:p.disabled,onChange:(e:Event)=>emit('update:value',(e.target as HTMLInputElement).checked)})}),
  NInputNumber:defineComponent({setup:()=>()=>null}),NInput:defineComponent({setup:()=>()=>null}),NSelect:defineComponent({setup:()=>()=>null}),
  NTag:defineComponent({setup:(_,{slots})=>()=>h('span',slots.default?.())}),
}))
const originalKeys: string[]=["resources", "sign", "mail", "dailygift", "online", "goldtouch", "mainquest", "feat", "7day", "yueka", "actbox", "fund", "vipgift", "gapscan", "bag", "friendenergy", "dramabox", "hallows", "shops", "hangji", "lucky", "eliteclaim", "actdaily", "actchest", "7goal", "7goallev", "vediolike", "pvp", "homepet", "ts", "festival", "orderact", "giftcode", "donate", "tower", "equipmake", "dailytask", "date", "fastcombat", "battlepass", "dispatch", "stonedun", "arena", "usegift", "guildboss", "guildbox"]
const core:CoreStatus={version:'dormant',transport:'fixture',sendProtocols:0,receiveProtocols:0,tasks:86,
  executableTasks:originalKeys.length,executableTaskKeys:originalKeys,codecVerified:true}
const baseline=cloneSettings(settingsState.value)
let app:App|undefined
let root:HTMLDivElement
async function settle(){await Promise.resolve();await nextTick();await Promise.resolve();await nextTick()}
function mountParameters(){root=document.createElement('div');document.body.append(root);app=createApp(TaskParameters,{taskKey:'guildbox'});app.mount(root)}
function mountOutcome(outcome:Outcome){root=document.createElement('div');document.body.append(root);app=createApp(TaskOutcome,{outcome});app.mount(root)}
beforeEach(()=>{
  settingsState.value=cloneSettings(baseline);settingsState.value.revision='guildbox-original-revision'
  settingsState.value.params.guildbox={claim_war:true,claim_voyage:true,add_buff:false,buy_count:false,dry_run:false};settingsLoaded.value=true;native.invoke.mockReset()
  native.invoke.mockImplementation((command,args)=>{
    if(command!=='save_task_parameters')return Promise.reject(new Error(`Unexpected IPC ${command}`))
    const saved=cloneSettings(settingsState.value);saved.revision='guildbox-saved';saved.params.guildbox=cloneSettings(args.patch);return Promise.resolve(saved)
  })
})
afterEach(()=>{app?.unmount();app=undefined;root?.remove()})
describe('complete Guildbox parameters and results before native qualification',()=>{
  it('keeps the dormant advertised route closed and rejects aliases duplicates and unadvertised mixed work',()=>{
    expect(runnableKeys(['guildbox'],core)).toBe(true);expect(originalKeys.includes('guildbox')).toBe(true)
    const qualified=core
    expect(runnableKeys(['resources','guildbox'],qualified)).toBe(true)
    for(const keys of [[],['guildbox','guildbox'],['guildbox','guildrace'],['guildbox','recruit']])expect(runnableKeys(keys,qualified)).toBe(false)
    expect(catalog.find(task=>task.key==='guildbox')?.selectedByDefault).toBe(false)
  })
  it('renders all original five booleans with both claims enabled and both spending branches and preview disabled',async()=>{
    expect(contract.params.guildbox.fields.map(field=>[field.name,field.default])).toEqual([
      ['claim_war',true],['claim_voyage',true],['add_buff',false],['buy_count',false],['dry_run',false]])
    mountParameters();await settle();expect([...root.querySelectorAll<HTMLInputElement>('input[type=checkbox]')].map(input=>input.checked)).toEqual([true,true,false,false,false]);expect(native.invoke.mock.calls).toEqual([])
  })
  it('saves explicit false and exactly the five visible controls using the original revision without gameplay IPC',async()=>{
    mountParameters();await settle();for(const key of ['claim_war','claim_voyage']){const input=root.querySelector<HTMLLabelElement>(`label[for="param-guildbox-${key}"]`)!.parentElement!.querySelector<HTMLInputElement>('input[type=checkbox]')!;input.checked=false;input.dispatchEvent(new Event('change',{bubbles:true}))}
    await settle();root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
    expect(native.invoke.mock.calls).toEqual([['save_task_parameters',{revision:'guildbox-original-revision',key:'guildbox',patch:{claim_war:false,claim_voyage:false,add_buff:false,buy_count:false,dry_run:false}}]])
    expect(settingsState.value.revision).toBe('guildbox-saved');expect(native.invoke.mock.calls.some(call=>/execute|batch|login/.test(call[0]))).toBe(false)
  })
  it('retains the current source revision when an older asynchronous parameter save returns',async()=>{
    let finish!:(saved:SettingsSnapshot)=>void
    native.invoke.mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve}));mountParameters();await settle();root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
    const current=cloneSettings(settingsState.value);current.revision='guildbox-current-source';current.params.guildbox.claim_war=false;applySettings(current)
    const old=cloneSettings(baseline);old.revision='guildbox-obsolete';finish(old);await settle();expect(settingsState.value.revision).toBe('guildbox-current-source');expect(settingsState.value.params.guildbox.claim_war).toBe(false)
    expect(root.textContent).toContain('设置已更新，请重新读取当前参数')
  })
  it('shows unresolved mutations as pending verification while retaining a confirmed prefix and incomplete count',async()=>{
    mountOutcome({task:'guildbox',kind:'pending',done:1,remainingRewards:1,detail:'宝箱已确认，购买待核实',observations:[]});await settle()
    expect(root.textContent).toContain('待核实');expect(root.textContent).toContain('已确认 1 项');expect(root.textContent).toContain('未完成 1 项');expect(root.textContent).toContain('宝箱已确认，购买待核实')
  })
})
