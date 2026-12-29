import {afterEach,beforeEach,expect,it,vi} from 'vitest'
import {createApp,defineComponent,h,nextTick,type App} from 'vue'
import ApplicationTools from './components/ApplicationTools.vue'
const host=vi.hoisted(()=>({native:true,invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({invoke:host.invoke,isTauri:()=>host.native}))
vi.mock('naive-ui',()=>({NButton:defineComponent({props:['disabled'],setup:(props,{attrs,slots})=>()=>h('button',{...attrs,disabled:props.disabled},slots.default?.())})}))
let root:HTMLDivElement,app:App|undefined
async function settle(){for(let i=0;i<10;i++){await Promise.resolve();await nextTick()}}
function mount(){root=document.createElement('div');document.body.append(root);app=createApp(ApplicationTools);app.mount(root)}
function button(text:string){const value=[...root.querySelectorAll<HTMLButtonElement>('button')].find(row=>row.textContent?.trim()===text);expect(value).toBeDefined();return value!}
beforeEach(()=>{host.native=true;host.invoke.mockReset();host.invoke.mockImplementation(async(command:string)=>{if(command==='application_tools_snapshot')return{supported:true,directory:'C:\\Saved native data'};if(command==='application_open_data_directory')return;throw new Error(command)})})
afterEach(()=>{app?.unmount();app=undefined;root?.remove()})
it('directory display never opens a directory and browser preview makes no native calls',async()=>{
 host.native=false;mount();await settle();expect(host.invoke).not.toHaveBeenCalled();expect(root.textContent).toContain('原生客户端');app!.unmount();app=undefined;root.remove();host.native=true;mount();await settle();expect(host.invoke.mock.calls).toEqual([['application_tools_snapshot']]);expect(root.textContent).toContain('C:\\Saved native data')
})
it('double clicks open once without any browser-supplied path and failures are not replayed by refresh',async()=>{
 let reject!:(error:unknown)=>void;host.invoke.mockImplementation(async(command:string)=>{if(command==='application_tools_snapshot')return{supported:true,directory:'native folder'};return new Promise<void>((_,fail)=>{reject=fail})});mount();await settle();button('打开数据目录').click();button('打开数据目录').click();await settle();expect(host.invoke.mock.calls.filter(call=>call[0]==='application_open_data_directory')).toEqual([['application_open_data_directory']]);reject('目录不可读取');await settle();expect(root.textContent).toContain('目录不可读取');button('重新读取数据目录').click();await settle();expect(host.invoke.mock.calls.filter(call=>call[0]==='application_open_data_directory')).toHaveLength(1)
})
it('mobile private data directs users to transfer without offering desktop folder opening',async()=>{
 host.invoke.mockResolvedValue({supported:false,directory:null});mount();await settle();expect(root.textContent).toContain('数据迁移导出');expect([...root.querySelectorAll('button')].some(row=>row.textContent==='打开数据目录')).toBe(false);expect(host.invoke.mock.calls).toEqual([['application_tools_snapshot']])
})
