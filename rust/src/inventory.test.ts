import { afterEach, describe, expect, it } from 'vitest'
import { createApp, nextTick, type App } from 'vue'
import TaskInventory from './components/TaskInventory.vue'
import type { InventorySnapshot } from './types'
let app:App|undefined
let root:HTMLDivElement
const snapshot:InventorySnapshot={
  role:{rid:7,serverId:'ns_300',name:'Fixture',level:67},generation:3,epoch:1,
  observedAt:'2026-11-03T00:00:00Z',requestedPages:2,minQuantity:1,
  pages:[{page:1,label:'背包',capacity:999,openTimes:0,instances:3,packets:2},
    {page:2,label:'裝備',capacity:999,openTimes:0,instances:1,packets:1}],
  items:[{page:2,baseId:40102,name:'<script>Fixture</script>',quantity:2,instances:1},
    {page:1,baseId:10004,name:'快速戰鬥道具',quantity:15,instances:2}],
}
function mount() {
  root=document.createElement('div');document.body.append(root)
  app=createApp(TaskInventory,{snapshot});app.mount(root)
}
async function settle() {await nextTick();await Promise.resolve();await nextTick()}
afterEach(()=>{app?.unmount();root?.remove()})
describe('native inventory snapshot',()=>{
  it('renders verified names and quantities while distinguishing selected pages from all four',async()=>{
    mount();await settle()
    expect(root.textContent).toContain('2/4 页')
    expect(root.textContent).toContain('快速戰鬥道具')
    expect(root.textContent).toContain('15')
    expect(root.textContent).toContain('裝備')
    expect(root.querySelector('script')).toBeNull()
    expect(root.textContent).not.toContain('全部完成')
  })
  it('searches by native name or ID without adding consumption actions',async()=>{
    mount();await settle()
    const input=root.querySelector<HTMLInputElement>('input[placeholder="搜索名称或 #道具ID"]')!
    input.value='10004';input.dispatchEvent(new Event('input',{bubbles:true}));await settle()
    expect(root.textContent).toContain('快速戰鬥道具')
    expect(root.textContent).not.toContain('Fixture')
    input.value='快速';input.dispatchEvent(new Event('input',{bubbles:true}));await settle()
    expect(root.textContent).toContain('快速戰鬥道具')
    expect(root.textContent).not.toContain('使用道具')
  })
  it('accepts a legacy #ID substring with surrounding spaces',async()=>{
    mount();await settle()
    const input=root.querySelector<HTMLInputElement>('input[placeholder="搜索名称或 #道具ID"]')!
    input.value=' #0004 ';input.dispatchEvent(new Event('input',{bubbles:true}));await settle()
    expect(root.textContent).toContain('快速戰鬥道具')
    expect(root.textContent).not.toContain('Fixture')
    expect(root.textContent).toContain('1 条')
  })
  it('shows larger numeric quantities first even when they occur later in the snapshot',async()=>{
    mount();await settle()
    expect([...root.querySelectorAll('.inventory-name')].map(node=>node.textContent))
      .toEqual(['快速戰鬥道具','<script>Fixture</script>'])
    expect(snapshot.items[0].quantity).toBe(2)
  })
})
