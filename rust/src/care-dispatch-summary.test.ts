import {afterEach,describe,expect,it,vi} from 'vitest'
import {createApp,defineComponent,h,nextTick,reactive,type App} from 'vue'
import CareDispatchSummary from './components/CareDispatchSummary.vue'
const host=vi.hoisted(()=>({invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({invoke:host.invoke,isTauri:()=>true}))
vi.mock('naive-ui',()=>({NButton:defineComponent({props:['disabled','loading'],setup:(p,{slots})=>()=>h('button',{disabled:p.disabled},slots.default?.())})}))
let app:App,root:HTMLDivElement
function mount(){
  const props=reactive({accountId:'one',accountRevision:'a',settingsRevision:'s',rid:7,serverId:'ns_7'})
  root=document.createElement('div');document.body.appendChild(root);app=createApp({setup:()=>()=>h(CareDispatchSummary,props)});app.mount(root);return props
}
async function flush(){for(let i=0;i<4;i++){await Promise.resolve();await nextTick()}}
const stats={orders:2,todayReward:10,reward:15,expected:25,assigned:1,uncertain:1,spent:40,accounted:5,pending:1}
afterEach(()=>{app.unmount();root.remove();host.invoke.mockReset()})
describe('saved role dispatch statistics',()=>{
  it('only reads on demand, shows negative net, and distinguishes no ledger from zero activity',async()=>{
    const props=mount();expect(host.invoke).not.toHaveBeenCalled();host.invoke.mockResolvedValueOnce({...props,day:20775,summary:stats})
    root.querySelector('button')!.click();await flush();expect(host.invoke).toHaveBeenCalledWith('care_dispatch_summary',{query:{accountId:'one',accountRevision:'a',settingsRevision:'s'}})
    expect(root.textContent).toContain('累计 15 钻');expect(root.textContent).toContain('预计净收益 -20 钻');expect(root.textContent).toContain('待核实扣款 1 笔')
    host.invoke.mockResolvedValueOnce({...props,day:20775,summary:null});root.querySelector('button')!.click();await flush();expect(root.textContent).toContain('尚无原派遣账本');expect(root.textContent).not.toContain('预计净收益')
  })
  it('drops late results on a rebind and rejects another role or stale revisions',async()=>{
    const props=mount();let resolve!:(v:unknown)=>void;host.invoke.mockReturnValueOnce(new Promise(r=>resolve=r))
    const old={...props,day:20775,summary:stats};root.querySelector('button')!.click();props.accountRevision='b';props.rid=9;await flush();resolve(old);await flush();expect(root.textContent).not.toContain('已确认领取')
    host.invoke.mockResolvedValueOnce(old);root.querySelector('button')!.click();await flush();expect(root.textContent).toContain('账号绑定或设置已变化');expect(root.textContent).not.toContain('已确认领取')
  })
})
