import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App } from 'vue'
import { NConfigProvider, NDialogProvider } from 'naive-ui'
import StarGodEquipment from './components/StarGodEquipment.vue'
import { cloneSettings, settingsLoaded, settingsState } from './settings'

// Naive UI is real: only the native IPC boundary is mocked.
const native = vi.hoisted(() => {
  // The real virtual list captures ResizeObserver when Naive UI is imported.
  // Give jsdom a bounded viewport before that import, then deliver browser
  // resize notifications through the real component/virtual-list handlers.
  if(typeof globalThis.ResizeObserver==='undefined')globalThis.ResizeObserver=class {
    private observed=new Set<Element>()
    constructor(private callback:ResizeObserverCallback){}
    observe(target:Element){this.observed.add(target);queueMicrotask(()=>{
      if(!this.observed.has(target)||!target.isConnected)return
      const actual=target.getBoundingClientRect(),width=actual.width||320,height=actual.height||(target.classList.contains('v-vl')?256:32)
      const contentRect=new DOMRectReadOnly(0,0,width,height),size={inlineSize:width,blockSize:height}
      this.callback([{target,contentRect,borderBoxSize:[size],contentBoxSize:[size],devicePixelContentBoxSize:[size]}],this)
    })}
    unobserve(target:Element){this.observed.delete(target)}
    disconnect(){this.observed.clear()}
  }
  return { invoke: vi.fn(), listen: vi.fn() }
})
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: native.invoke }))
vi.mock('@tauri-apps/api/event', () => ({listen:native.listen}))

interface Deferred<T> { promise: Promise<T>; resolve: (value:T)=>void; reject: (cause:unknown)=>void }
function deferred<T>():Deferred<T> {
  let resolve!:(value:T)=>void, reject!:(cause:unknown)=>void
  return { promise:new Promise<T>((yes,no)=>{resolve=yes;reject=no}), resolve:value=>resolve(value), reject:cause=>reject(cause) }
}
const baseline=cloneSettings(settingsState.value)
const originalScrollTo=Object.getOwnPropertyDescriptor(HTMLElement.prototype,'scrollTo')
let app:App|undefined, root:HTMLDivElement|undefined
const connected=ref(true), disabled=ref(false), scope=ref('fixture-role-7/session-1')
let opens=0, previews=0, receiptStatus='applied'
let androidEpoch:number|undefined,pause:((event:{payload:number})=>void)|undefined
let intercept:((command:string,args:Record<string,unknown>)=>Promise<unknown>|undefined)|undefined
const receiptId='fixture-original.json'
function catalog(){return {
  partners:[{partnerId:10,star:13,power:1000},{partnerId:20,star:13,power:100}],
  fish:[{fishId:38,name:'赤焰屠戮',careerType:3,star:1,capacity:2},{fishId:14,name:'测试星神甲',careerType:3,star:5,capacity:0},{fishId:18,name:'测试星神乙',careerType:3,star:5,capacity:0},{fishId:9,name:'测试星神丙',careerType:3,star:5,capacity:0}],
  equipment:[{partnerId:10,ordinary:[[1,1],[2,2],[3,3]],extension:[]}],
  receipts:[{id:receiptId,status:receiptStatus,partner:10,combination:[[38,8]]}],
}}
function compact(value:string|null|undefined){return (value||'').replace(/\s+/g,'')}
async function settle(){for(let i=0;i<3;i++){await Promise.resolve();await nextTick()} await new Promise(resolve=>setTimeout(resolve,0));await nextTick()}
function calls(command:string){return native.invoke.mock.calls.filter(call=>call[0]===command)}
function button(text:string,within:ParentNode=document):HTMLButtonElement {
  const value=[...within.querySelectorAll<HTMLButtonElement>('button')].find(node=>compact(node.textContent)===compact(text))
  expect(value,`real DOM button: ${text}`).toBeDefined();return value!
}
async function click(text:string,within:ParentNode=document){button(text,within).click();await settle()}
function passwordInput(){return document.querySelector<HTMLInputElement>('.n-modal input[type="password"]')!}
function numbers(){return [...document.querySelectorAll<HTMLInputElement>('.n-modal .n-input-number input')]}
function item(label:string){
  const value=[...document.querySelectorAll<HTMLElement>('.n-modal .n-form-item')].find(node=>compact(node.querySelector('.n-form-item-label__text')?.textContent)===compact(label))
  expect(value,`real Naive UI form item: ${label}`).toBeDefined();return value!
}
async function type(input:HTMLInputElement,text:string){
  expect(input).not.toBeNull();Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value')!.set!.call(input,text)
  input.dispatchEvent(new Event('input',{bubbles:true}));input.dispatchEvent(new Event('change',{bubbles:true}));await settle()
}
async function count(index:number,value:number){
  const input=numbers()[index];await type(input,String(value))
  input.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}));await settle()
}
async function dropdown(index:number){
  const trigger=item(`组合 ${index+1}`).querySelector<HTMLElement>('.n-base-selection')!;expect(trigger).not.toBeNull()
  trigger.dispatchEvent(new MouseEvent('mousedown',{bubbles:true,button:0}));trigger.click();await settle()
}
function options(){return [...document.querySelectorAll<HTMLElement>('.n-base-select-option')].filter(node=>{
  const menu=node.closest<HTMLElement>('.n-base-select-menu')
  return !node.classList.contains('n-base-select-option--disabled')&&!!menu&&!menu.classList.contains('fade-in-scale-up-transition-leave-active')&&getComputedStyle(menu).display!=='none'
})}
async function choose(index:number,name:string){
  await dropdown(index);const option=options().find(node=>compact(node.textContent).startsWith(compact(name)))
  expect(option,`real selectable option: ${name}`).toBeDefined();option!.click();await settle()
}
async function checkRelease(){const checkbox=document.querySelector<HTMLElement>('.n-modal [role="checkbox"]')!;expect(checkbox).not.toBeNull();checkbox.click();await settle()}
async function open(){await click('星神穿戴');await vi.waitFor(()=>expect(passwordInput()).not.toBeNull())}
async function unlock(){await type(passwordInput(),'fixture-password');await click('在线验证本次打开');await vi.waitFor(()=>expect(numbers()).toHaveLength(4))}
async function ready(){await open();await unlock()}
async function preview(){await click('预览组合');await vi.waitFor(()=>expect(button('执行已预览组合').disabled).toBe(false))}
async function dialog(){await vi.waitFor(()=>expect(document.querySelector('.n-dialog')).not.toBeNull());return document.querySelector<HTMLElement>('.n-dialog')!}
async function modalGone(){await vi.waitFor(()=>expect(document.querySelector('.n-modal .n-input-number')).toBeNull())}
function mount(){
  root=document.createElement('div');document.body.append(root)
  app=createApp(defineComponent({setup:()=>()=>h(NConfigProvider,null,{default:()=>h(NDialogProvider,null,{default:()=>h(StarGodEquipment,{connected:connected.value,disabled:disabled.value,sessionScope:scope.value})})})}))
  app.mount(root)
  expect(root.querySelector('.n-button')).not.toBeNull()
}
beforeEach(()=>{
  settingsState.value=cloneSettings(baseline);settingsState.value.revision='settings-fixture-1';settingsLoaded.value=true
  connected.value=true;disabled.value=false;scope.value='fixture-role-7/session-1';opens=0;previews=0;receiptStatus='applied';intercept=undefined
  androidEpoch=undefined;pause=undefined
  native.listen.mockReset();native.listen.mockImplementation(async(name:string,fn:typeof pause)=>{expect(name).toBe('android-foreground-revoked');pause=fn;return ()=>{pause=undefined}})
  if(typeof window.matchMedia!=='function')vi.stubGlobal('matchMedia',(query:string)=>({matches:false,media:query,onchange:null,addListener:()=>{},removeListener:()=>{},addEventListener:()=>{},removeEventListener:()=>{},dispatchEvent:()=>false}))
  if(typeof ResizeObserver==='undefined')vi.stubGlobal('ResizeObserver',class {observe(){}unobserve(){}disconnect(){}})
  if(typeof HTMLElement.prototype.scrollTo!=='function')Object.defineProperty(HTMLElement.prototype,'scrollTo',{configurable:true,value:function(this:HTMLElement,value:ScrollToOptions|number,y?:number){const target=typeof value==='number'?{left:value,top:y}:value||{};if(typeof target.top==='number')this.scrollTop=target.top;if(typeof target.left==='number')this.scrollLeft=target.left;this.dispatchEvent(new Event('scroll'))}})
  native.invoke.mockReset();native.invoke.mockImplementation((command:string,args:Record<string,unknown>={})=>{
    const pending=intercept?.(command,args);if(pending!==undefined)return pending
    switch(command){
      case 'stargod_open':return Promise.resolve({handle:`fixture-handle-${++opens}`,unlocked:false,foregroundEpoch:androidEpoch})
      case 'stargod_unlock':return Promise.resolve()
      case 'stargod_query':return Promise.resolve(catalog())
      case 'stargod_preview':{
        const input=args.input as {partner:number;rows:[number,number][];release:boolean}
        const selected=input.rows.flatMap(([fish,count])=>Array.from({length:count},()=>fish))
        return Promise.resolve({previewId:`fixture-preview-${++previews}`,partner:input.partner,layout:selected.map((fish,index)=>[index+1,fish]),displaced:input.release?[[20,5]]:[],temporary:input.release?[[20,5]]:[]})
      }
      case 'stargod_apply':receiptStatus='applied';return Promise.resolve({receiptId})
      case 'stargod_restore':receiptStatus='restored';return Promise.resolve()
      case 'stargod_close':return Promise.resolve()
      default:return Promise.reject(`Unexpected IPC: ${command}`)
    }
  })
})
afterEach(async()=>{
  app?.unmount();app=undefined;await settle();root?.remove();root=undefined
  document.querySelectorAll('.n-modal-container,.n-dialog-container,.v-binder-follower-container').forEach(node=>node.remove())
  if(originalScrollTo)Object.defineProperty(HTMLElement.prototype,'scrollTo',originalScrollTo);else delete (HTMLElement.prototype as unknown as {scrollTo?:unknown}).scrollTo
  vi.unstubAllGlobals()
})

describe('star-god equipment real Vue and Naive UI controls',()=>{
  it('Android pause revokes only the older confirmation and returning never unlocks or sends',async()=>{
    androidEpoch=8;mount();await ready();await preview();await click('执行已预览组合')
    const oldPositive=button('执行穿戴',await dialog())
    pause!({payload:9});await settle();await modalGone();oldPositive.click();await settle()
    expect(calls('stargod_close')).toEqual([['stargod_close',{handle:'fixture-handle-1'}]])
    expect(calls('stargod_apply')).toHaveLength(0);expect(calls('stargod_restore')).toHaveLength(0)
    expect(calls('stargod_open')).toHaveLength(1);expect(calls('stargod_unlock')).toHaveLength(1)
    androidEpoch=10;await open();pause!({payload:10});pause!({payload:9});await settle()
    expect(passwordInput()).not.toBeNull();expect(passwordInput().value).toBe('');expect(calls('stargod_close')).toHaveLength(1)
    app!.unmount();app=undefined;expect(pause).toBeUndefined()
  })
  it('Android pause preceding a late open response discards its handle without opening the password form',async()=>{
    const pending=deferred<{handle:string;foregroundEpoch:number}>()
    intercept=cmd=>cmd==='stargod_open'?pending.promise:undefined
    mount();await click('星神穿戴');expect(calls('stargod_open')).toHaveLength(1)
    pause!({payload:2});pending.resolve({handle:'old-handle',foregroundEpoch:1});await settle()
    expect(passwordInput()).toBeNull();expect(calls('stargod_close')).toEqual([['stargod_close',{handle:'old-handle'}]])
    expect(calls('stargod_unlock')).toHaveLength(0);expect(calls('stargod_open')).toHaveLength(1)
  })
  it('opens locked, clears password immediately, and defaults to eight copies in exactly four real rows',async()=>{
    mount();expect(native.invoke).not.toHaveBeenCalled();await open()
    expect(calls('stargod_open')).toEqual([['stargod_open',{revision:'settings-fixture-1'}]])
    expect(numbers()).toHaveLength(0);await unlock()
    expect(numbers().map(input=>input.value)).toEqual(['8','0','0','0'])
    expect(calls('stargod_unlock')).toEqual([['stargod_unlock',{handle:'fixture-handle-1',password:'fixture-password'}]])
    expect(calls('stargod_preview')).toHaveLength(0);expect(calls('stargod_apply')).toHaveLength(0)
    expect(document.body.textContent).not.toContain('fixture-password')
  })
  it('submits four distinct fish/count rows through DOM selections and invalidates the preview after any draft edit',async()=>{
    mount();await ready();await count(0,3);await choose(1,'测试星神甲');await count(1,2);await choose(2,'测试星神乙');await count(2,2);await choose(3,'测试星神丙');await count(3,1);await preview()
    expect(calls('stargod_preview').at(-1)).toEqual(['stargod_preview',{handle:'fixture-handle-1',input:{partner:10,rows:[[38,3],[14,2],[18,2],[9,1]],release:false}}])
    expect(document.querySelectorAll('.n-modal .n-table tbody tr')).toHaveLength(9)
    await count(3,0);expect(button('执行已预览组合').disabled).toBe(true);expect(calls('stargod_apply')).toHaveLength(0)
  })
  it('uses real numeric Enter commits, clamps each count, and blocks totals above eight or all zero',async()=>{
    mount();await ready();await count(0,9);expect(numbers()[0].value).toBe('8');await count(0,-1);expect(numbers()[0].value).toBe('0');expect(button('预览组合').disabled).toBe(true)
    await choose(1,'测试星神甲');await count(1,1);await count(0,8);expect(document.body.textContent).toContain('共 9 / 8 份');expect(button('预览组合').disabled).toBe(true)
    button('预览组合').click();await settle();expect(calls('stargod_preview')).toHaveLength(0)
  })
  it('blocks a duplicate species created by re-enabling an inactive row and omits active duplicates from other dropdowns',async()=>{
    mount();await ready();await count(0,0);await choose(1,'赤焰屠戮');await count(1,1);await count(0,1)
    expect(button('预览组合').disabled).toBe(true)
    await dropdown(2);expect(options().some(node=>node.textContent?.includes('赤焰屠戮'))).toBe(false)
    document.body.dispatchEvent(new MouseEvent('mousedown',{bubbles:true}));await settle();await count(0,0)
    expect(button('预览组合').disabled).toBe(false);await preview()
    expect((calls('stargod_preview').at(-1)?.[1].input as {rows:[number,number][]}).rows).toEqual([[38,0],[38,1],[0,0],[0,0]])
  })
  it('keeps quota release explicit and renders the backend temporary-return preview without applying it',async()=>{
    mount();await ready();await preview();expect((calls('stargod_preview').at(-1)?.[1].input as {release:boolean}).release).toBe(false)
    await checkRelease();expect(button('执行已预览组合').disabled).toBe(true);await preview()
    expect((calls('stargod_preview').at(-1)?.[1].input as {release:boolean}).release).toBe(true)
    expect(document.body.textContent).toContain('临时卸下，完成后回穿');expect(calls('stargod_apply')).toHaveLength(0)
  })
  it('keeps a failed unlock locked and never queries or retains the entered password',async()=>{
    intercept=command=>command==='stargod_unlock'?Promise.reject('云端密码不可用或不匹配'):undefined
    mount();await open();await type(passwordInput(),'fixture-rejected-password');await click('在线验证本次打开')
    expect(passwordInput().value).toBe('');expect(numbers()).toHaveLength(0);expect(calls('stargod_query')).toHaveLength(0)
    expect(document.querySelector('[role="alert"]')?.textContent).toContain('不匹配');expect(document.body.textContent).not.toContain('fixture-rejected-password')
  })
  it('cancels an in-flight unlock on close and ignores its later success without querying the game',async()=>{
    const pending=deferred<void>();intercept=command=>command==='stargod_unlock'?pending.promise:undefined
    mount();await open();await type(passwordInput(),'fixture-delayed-password');await click('在线验证本次打开');expect(passwordInput().value).toBe('')
    await click('停止并关闭');pending.resolve();await settle()
    expect(calls('stargod_close')).toContainEqual(['stargod_close',{handle:'fixture-handle-1'}]);expect(calls('stargod_query')).toHaveLength(0)
    expect(document.querySelector('.n-modal .n-input-number')).toBeNull()
  })
  it('closes a late open result after the original role/session changed',async()=>{
    const pending=deferred<{handle:string;unlocked:boolean}>();intercept=command=>command==='stargod_open'?pending.promise:undefined
    mount();await click('星神穿戴');scope.value='fixture-role-8/session-2';await settle();pending.resolve({handle:'late-old-handle',unlocked:false});await settle()
    expect(calls('stargod_close')).toContainEqual(['stargod_close',{handle:'late-old-handle'}]);expect(passwordInput()).toBeNull();expect(calls('stargod_unlock')).toHaveLength(0)
  })
  it('does not let an old unlock query reset a new window draft when that query completes later',async()=>{
    const pending=deferred<ReturnType<typeof catalog>>();let queries=0
    intercept=command=>command==='stargod_query'&&++queries===1?pending.promise:undefined
    mount();await open();await type(passwordInput(),'fixture-first');await click('在线验证本次打开');expect(calls('stargod_query')).toHaveLength(1)
    await click('停止并关闭');await open();await unlock();await count(0,3);expect(numbers()[0].value).toBe('3')
    pending.resolve(catalog());await settle();expect(numbers()[0].value).toBe('3');expect(calls('stargod_apply')).toHaveLength(0)
  })
  it('requires the real confirmation before applying and sends only the opaque preview identifier',async()=>{
    mount();await ready();await preview();await click('执行已预览组合');let modal=await dialog();expect(calls('stargod_apply')).toHaveLength(0)
    await click('取消',modal);await vi.waitFor(()=>expect(document.querySelector('.n-dialog')).toBeNull());await click('执行已预览组合');modal=await dialog();await click('执行穿戴',modal)
    await vi.waitFor(()=>expect(calls('stargod_apply')).toHaveLength(1))
    expect(calls('stargod_apply')[0]).toEqual(['stargod_apply',{handle:'fixture-handle-1',previewId:'fixture-preview-1'}])
    expect(document.body.textContent).toContain('穿戴已独立确认');expect(calls('execute_tasks')).toHaveLength(0)
  })
  it('confirms restoration against the selected receipt and renders its confirmed restored status',async()=>{
    mount();await ready();await click('恢复原方案',document.querySelector('.n-modal .n-table')!);let modal=await dialog();expect(calls('stargod_restore')).toHaveLength(0)
    await click('取消',modal);await vi.waitFor(()=>expect(document.querySelector('.n-dialog')).toBeNull());await click('恢复原方案',document.querySelector('.n-modal .n-table')!);modal=await dialog();await click('恢复原方案',modal)
    await vi.waitFor(()=>expect(calls('stargod_restore')).toHaveLength(1));expect(calls('stargod_restore')[0]).toEqual(['stargod_restore',{handle:'fixture-handle-1',receiptId}])
    await vi.waitFor(()=>expect(button('恢复原方案',document.querySelector('.n-modal .n-table')!).disabled).toBe(true));expect(document.body.textContent).toContain('已恢复')
  })
  it.each(['apply','restore'] as const)('never sends an old %s confirmation to a reopened window handle',async action=>{
    mount();await ready();if(action==='apply'){await preview();await click('执行已预览组合')}else{await click('恢复原方案',document.querySelector('.n-modal .n-table')!)}
    const oldPositive=button(action==='apply'?'执行穿戴':'恢复原方案',await dialog())
    await click('关闭',document.querySelector('.n-modal')!);await modalGone();await open();await unlock();if(action==='apply')await preview()
    oldPositive.click();await settle();expect(calls(action==='apply'?'stargod_apply':'stargod_restore')).toHaveLength(0)
  })
  it('invalidates a pending apply confirmation when its draft changes',async()=>{
    mount();await ready();await preview();await click('执行已预览组合');const oldPositive=button('执行穿戴',await dialog())
    await count(0,3);oldPositive.click();await settle();expect(calls('stargod_apply')).toHaveLength(0);expect(button('执行已预览组合').disabled).toBe(true)
  })
  it('does not report success or retry after the backend returns an unconfirmed apply error',async()=>{
    intercept=command=>command==='stargod_apply'?Promise.reject('原收据保留，未重发'):undefined
    mount();await ready();await preview();await click('执行已预览组合');await click('执行穿戴',await dialog());await settle()
    expect(calls('stargod_apply')).toHaveLength(1);expect(document.querySelector('[role="alert"]')?.textContent).toContain('原收据保留');expect(document.body.textContent).not.toContain('穿戴已独立确认');expect(button('执行已预览组合').disabled).toBe(true)
  })
  it.each(['disconnect','settings'] as const)('revokes an old confirmation and resets the next opening after %s changes',async change=>{
    mount();await ready();await count(0,3);await preview();await click('执行已预览组合');const oldPositive=button('执行穿戴',await dialog())
    if(change==='disconnect')connected.value=false;else settingsState.value={...settingsState.value,revision:'settings-fixture-2'}
    await settle();await modalGone();oldPositive.click();await settle()
    expect(calls('stargod_close')).toContainEqual(['stargod_close',{handle:'fixture-handle-1'}]);expect(calls('stargod_apply')).toHaveLength(0)
    connected.value=true;await settle();await open();expect(passwordInput().value).toBe('');expect(numbers()).toHaveLength(0)
    await unlock();expect(numbers().map(input=>input.value)).toEqual(['8','0','0','0']);expect(button('执行已预览组合').disabled).toBe(true)
    expect(calls('stargod_unlock').at(-1)?.[1].handle).toBe('fixture-handle-2')
  })
  it('closes the real handle on unmount and drops a delayed preview without an apply',async()=>{
    const pending=deferred<{previewId:string;partner:number;layout:[number,number][];displaced:[number,number][];temporary:[number,number][]}>()
    intercept=command=>command==='stargod_preview'?pending.promise:undefined
    mount();await ready();await click('预览组合');expect(calls('stargod_preview')).toHaveLength(1)
    app!.unmount();app=undefined;await settle();expect(calls('stargod_close')).toContainEqual(['stargod_close',{handle:'fixture-handle-1'}])
    pending.resolve({previewId:'late-unmounted-preview',partner:10,layout:[[1,38]],displaced:[],temporary:[]});await settle()
    expect(document.querySelector('.n-modal')).toBeNull();expect(document.querySelector('.n-dialog')).toBeNull();expect(calls('stargod_apply')).toHaveLength(0)
  })
  it('does not reopen a changed role when an earlier open is still waiting for its old handle to close',async()=>{
    const pending=deferred<void>()
    mount();await ready();intercept=command=>command==='stargod_close'?pending.promise:undefined
    await click('星神穿戴');expect(calls('stargod_close')).toHaveLength(1);expect(calls('stargod_open')).toHaveLength(1)
    scope.value='fixture-role-8/session-2';await settle();pending.resolve();await settle();await vi.waitFor(()=>expect(document.querySelector('.n-modal')).toBeNull())
    expect(calls('stargod_open')).toHaveLength(1);expect(passwordInput()).toBeNull();expect(document.querySelector('.n-dialog')).toBeNull()
  })
})
