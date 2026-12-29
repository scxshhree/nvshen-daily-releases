import { beforeEach,afterEach,it,expect,vi } from 'vitest'
import { createApp,defineComponent,h,nextTick,ref,type App } from 'vue'
import HolyRefine from './components/HolyRefine.vue'
import { cloneSettings,settingsState,settingsLoaded } from './settings'
import type { LoginSnapshot } from './types'
const native=vi.hoisted(()=>({invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({isTauri:()=>true,invoke:native.invoke}))
vi.mock('naive-ui',()=>({
 NButton:defineComponent({props:['disabled','loading'],setup:(p,{slots,attrs})=>()=>h('button',{...attrs,disabled:p.disabled||p.loading},slots.default?.())}),
 NSelect:defineComponent({props:['value','options','disabled'],emits:['update:value'],setup:(p,{emit,attrs})=>()=>h('select',{...attrs,disabled:p.disabled,value:p.value,onChange:(e:Event)=>emit('update:value',Number((e.target as HTMLSelectElement).value))},p.options?.map((r:{value:number;label:string})=>h('option',{value:r.value},r.label)))}),
 NInputNumber:defineComponent({props:['value','disabled'],emits:['update:value'],setup:(p,{emit})=>()=>h('input',{type:'number',value:p.value,disabled:p.disabled,onInput:(e:Event)=>emit('update:value',Number((e.target as HTMLInputElement).value))})}),
 NCheckbox:defineComponent({props:['checked','disabled'],emits:['update:checked'],setup:(p,{emit,slots})=>()=>h('label',[h('input',{type:'checkbox',checked:p.checked,disabled:p.disabled,onChange:(e:Event)=>emit('update:checked',(e.target as HTMLInputElement).checked)}),slots.default?.()])}),
 NModal:defineComponent({props:['show','title','positiveText','negativeText'],emits:['positive-click','negative-click','update:show'],setup:(p,{slots,emit})=>()=>p.show?h('div',{role:'dialog'},[h('h3',p.title),slots.default?.(),h('button',{onClick:()=>emit('positive-click')},p.positiveText),h('button',{onClick:()=>emit('negative-click')},p.negativeText)]):null}),
}))
let app:App|undefined,root:HTMLDivElement
const initial=cloneSettings(settingsState.value)
const connected=():LoginSnapshot=>({generation:7,phase:'idle',roles:[],discoveryComplete:true,failedServers:[],selected:{rid:7,serverId:'ns_300',name:'Fixture',level:80},assets:null,connected:true,account:'fixture',channel:'gjx'})
const session=ref<LoginSnapshot|null>(connected())
const original={id:99,base_id:14100204,main_attr:[],holy_eqm_attr:[{pos:1,attr_id:101,attr_val:1},{pos:2,attr_id:104,attr_val:1}],extra:[{extra_k:10,extra_v:36}]}
let intercept:((command:string)=>Promise<unknown>|undefined)|undefined
async function settle(){for(let i=0;i<8;i++){await Promise.resolve();await nextTick()}}
function button(text:string){const b=[...root.querySelectorAll<HTMLButtonElement>('button')].find(b=>b.textContent?.trim()===text);expect(b,text).toBeDefined();return b!}
async function click(text:string){button(text).click();await settle()}
function calls(command:string){return native.invoke.mock.calls.filter(row=>row[0]===command)}
beforeEach(()=>{
 settingsState.value=cloneSettings(initial);settingsState.value.revision='saved-a';settingsLoaded.value=true;session.value=connected();intercept=undefined;native.invoke.mockReset()
 native.invoke.mockImplementation((command:string)=>intercept?.(command)??Promise.resolve(command==='holy_refine_partners'?{partners:[{partnerId:10,star:13,power:100},{partnerId:11,star:12,power:90}],rules:{items:{14100204:{slots:2,group:310,name:'戰體甲',cost:[[1,50000]]}},maximums:{310:{101:1498,104:18217}},names:{101:'攻擊',104:'生命'},lock_gold:{0:0,1:50,2:200}},saved:{revision:'saved-a',options:{desired:[101,104],limit:1,diamonds:200,unlimited:false}}}:command==='holy_refine_equipment'?{partner:10,items:[original]}:command==='holy_refine_execute'?{detail:'原操作待核实，未重发',rolls:0,saves:0,spent:0,item:original,receipts:['original.json'],pending:true,stopped:false,success:false,historyId:'history',historyError:null}:null))
 root=document.createElement('div');document.body.append(root);app=createApp(defineComponent({setup:()=>()=>h(HolyRefine,{session:session.value})}));app.mount(root)
})
afterEach(()=>{app?.unmount();app=undefined;root.remove()})
it('requires a separate explicit confirmation and sends only saved revision plus selected original item',async()=>{
 expect(native.invoke).not.toHaveBeenCalled();await click('读取伙伴与戰體');expect(button('开始洗練').disabled).toBe(false)
 await click('开始洗練');expect(root.querySelector('[role="dialog"]')?.textContent).toContain('最多洗練 1 次');expect(calls('holy_refine_execute')).toHaveLength(0)
 await click('按已保存条件执行');expect(calls('holy_refine_execute')).toEqual([['holy_refine_execute',{generation:7,revision:'saved-a',partner:10,ident:99,original}]])
 expect(root.textContent).toContain('已保留待核实记录');expect(button('开始洗練').disabled).toBe(true)
})
it('invalidates the confirmation when saved criteria revision changes',async()=>{
 await click('读取伙伴与戰體');await click('开始洗練');settingsState.value.revision='saved-b';await settle();expect(root.querySelector('[role="dialog"]')).toBeNull();expect(calls('holy_refine_execute')).toHaveLength(0);expect(button('开始洗練').disabled).toBe(true)
})
it('discards an old body response when the original connection changes and stops its original operation',async()=>{
 let finish!:(value:unknown)=>void;intercept=command=>command==='holy_refine_equipment'?new Promise(resolve=>{finish=resolve}):undefined
 await click('读取伙伴与戰體');session.value={...connected(),generation:8};await settle();finish({partner:10,items:[original]});await settle()
 expect(calls('holy_refine_stop')).toHaveLength(1);expect(calls('holy_refine_execute')).toHaveLength(0);expect(root.textContent).not.toContain('戰體甲')
})
it('removes the old equipment when switching partners and refuses a reply for the previous partner',async()=>{
 await click('读取伙伴与戰體');expect(button('开始洗練').disabled).toBe(false)
 const partner=root.querySelector<HTMLSelectElement>('[aria-label="洗練伙伴"]')!;partner.value='11';partner.dispatchEvent(new Event('change',{bubbles:true}));await settle()
 expect(root.textContent).toContain('戰體回包不属于当前伙伴');expect(root.textContent).not.toContain('已洗練 36 次');expect(calls('holy_refine_execute')).toHaveLength(0)
 expect([...root.querySelectorAll<HTMLButtonElement>('button')].some(b=>b.textContent?.trim()==='开始洗練')).toBe(false)
})
it('cannot reuse the previous partner equipment after a query failure',async()=>{
 await click('读取伙伴与戰體');intercept=command=>command==='holy_refine_equipment'?Promise.reject('读取中断'):undefined
 const partner=root.querySelector<HTMLSelectElement>('[aria-label="洗練伙伴"]')!;partner.value='11';partner.dispatchEvent(new Event('change',{bubbles:true}));await settle()
 expect(root.textContent).toContain('读取中断');expect(root.textContent).not.toContain('已洗練 36 次');expect(calls('holy_refine_execute')).toHaveLength(0)
})
it('discards equipment read under an earlier saved settings revision',async()=>{
 let finish!:(value:unknown)=>void;intercept=command=>command==='holy_refine_equipment'?new Promise(resolve=>{finish=resolve}):undefined
 await click('读取伙伴与戰體');settingsState.value.revision='saved-b';await settle();finish({partner:10,items:[original]});await settle()
 expect(root.textContent).not.toContain('已洗練 36 次');expect(calls('holy_refine_execute')).toHaveLength(0)
})
it('loads the first partner equipment after the snapshot catches up with its completed catalog operation',async()=>{
 let finish!:(value:unknown)=>void;intercept=command=>command==='holy_refine_partners'?new Promise(resolve=>{finish=resolve}):undefined
 button('读取伙伴与戰體').click();await settle();session.value={...connected(),phase:'holyRefine'};await settle()
 finish({partners:[{partnerId:10,star:13,power:100}],rules:{items:{14100204:{slots:2,group:310,name:'戰體甲',cost:[[1,50000]]}},maximums:{310:{101:1498,104:18217}},names:{101:'攻擊',104:'生命'},lock_gold:{0:0,1:50,2:200}},saved:{revision:'saved-a',options:{desired:[101,104],limit:1,diamonds:200,unlimited:false}}});await settle()
 expect(calls('holy_refine_equipment')).toHaveLength(0);session.value=connected();await settle()
 expect(calls('holy_refine_equipment')).toHaveLength(1);expect(button('开始洗練').disabled).toBe(false)
})
