<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NInput, NSelect } from 'naive-ui'
import { ListPlus, Pencil, Search, Trash2 } from '@lucide/vue'
import { useForegroundRequest } from '../foreground-request'
import type { LoginSnapshot } from '../types'
import type { ProfileCurrent } from '../public-profile-types'

type Shop = 'blackshop' | 'exchange'
type Field = 'blackshopItems' | 'exchangeItems' | 'exchangeKeep'
type Kind = 'shelf' | 'evt'
type Identity = { kind: 'item' | Kind; owner: number; id: number }
type Row = Identity & { name: string; amount: string }
type View = { text: string; rows: Row[] }
type Choice = { id: number; name: string }
type Item = Choice & { amount: string }
type Offer = { kind: Kind; owner: number; id: number; rewards: Item[]; currency: Item; left: number | null; locked: boolean; expiry: number }
type Target = { identity: Identity; label: string; origin: 'local' | 'row' | 'offer'; offer?: Offer }
const props = defineProps<{ taskKey: Shop; draft: Record<string, unknown>; revision: string | null; session?: LoginSnapshot | null; disabled: boolean; queryBlocked?: boolean }>()
const emit = defineEmits<{ patch: [value: Record<string, unknown>]; busy: [value:boolean] }>()
const native = isTauri(), active = ref<'items' | 'keep'>('items')
const field = computed<Field>(() => active.value === 'keep' ? 'exchangeKeep' : props.taskKey === 'blackshop' ? 'blackshopItems' : 'exchangeItems')
const raw = computed(() => props.draft[active.value] === undefined ? '' : props.draft[active.value])
const heading = computed(() => field.value === 'exchangeKeep' ? '货币保留额' : field.value === 'exchangeItems' ? '兑换清单' : '黑市购物单')
const local = computed(() => field.value !== 'exchangeItems'), view = shallowRef<View | null>(null)
const keyword = ref(''), choices = shallowRef<Choice[]>([]), choiceId = ref<number | null>(null)
const kind = ref<Kind>('shelf'), offerKey = ref<string | null>(null), target = shallowRef<Target | null>(null), amount = ref('1')
const offers = shallowRef<Offer[] | null>(null), now = ref(0), error = ref(''), catalogError = ref(''), searchError = ref('')
const editing = ref(false), inspecting = ref(false), searching = ref(false), reading = ref(false), pendingCatalog = ref(false)
const foreground = useForegroundRequest(), {stopId} = foreground
let version = 0, querySerial = 0, cancelled = -1, searchSerial = 0, alive = true, timer: ReturnType<typeof setInterval> | undefined
let baseTime = 0, startedAt = 0
const clock = () => baseTime + Math.max(0,Math.ceil((performance.now()-startedAt)/1000))
const u32 = (x: unknown, min = 0): x is number => typeof x === 'number' && Number.isSafeInteger(x) && x >= min && x <= 0xffffffff
const integer = (x: unknown, min = 0): x is number => typeof x === 'number' && Number.isSafeInteger(x) && x >= min
const max64 = '18446744073709551615'
function decimal(x: unknown, min: number, max: string) {
  if (typeof x !== 'string' || !/^\d{1,20}$/u.test(x)) return false
  const n = x.replace(/^0+(?=\d)/u, '')
  return (min === 0 || n !== '0') && (n.length < max.length || n.length === max.length && n <= max)
}
const validAmount = (v: unknown) => field.value === 'exchangeKeep' ? decimal(v, 0, max64) : decimal(v, 1, local.value ? '100' : '50')
const shelfTypes = [4,2,9,16,34,43,92]
const key = (r: Identity) => `${r.kind}:${r.owner}:${r.id}`
const choice = (x: Choice) => x && u32(x.id, 1) && typeof x.name === 'string' && x.name.length > 0
const item = (x: Item) => choice(x) && decimal(x.amount, 0, max64)
function validView(v: View) {
  return v && typeof v.text === 'string' && Array.isArray(v.rows) && v.rows.every(r => choice(r) && validAmount(r.amount)
    && (local.value ? r.kind === 'item' && r.owner === 0 : (r.kind === 'shelf' && shelfTypes.includes(r.owner) || r.kind === 'evt' && u32(r.owner,1))))
    && new Set(v.rows.map(key)).size === v.rows.length
}
function validOffer(o: Offer) {
  return o && u32(o.id,1) && u32(o.owner,1) && (props.taskKey === 'blackshop' ? o.kind === 'shelf' && o.owner === 4
    : o.kind === 'shelf' && shelfTypes.includes(o.owner) || o.kind === 'evt') && Array.isArray(o.rewards) && o.rewards.length > 0
    && o.rewards.every(item) && (props.taskKey !== 'blackshop' || o.rewards.length === 1) && item(o.currency)
    && (o.left === null || u32(o.left)) && typeof o.locked === 'boolean' && integer(o.expiry)
}
const scope = computed<ProfileCurrent | null>(() => {
  const s = props.session
  return s?.connected === true && integer(s.generation,1) && u32(s.selected?.rid, 1) && typeof s.selected?.serverId === 'string' && s.selected.serverId.trim()
    ? {generation:s.generation,rid:s.selected.rid,serverId:s.selected.serverId} : null
})
const same = (a: ProfileCurrent | null | undefined, b: ProfileCurrent | null | undefined) => !!a && !!b && a.rid === b.rid && a.serverId === b.serverId && a.generation === b.generation
const available = computed(() => native && !props.disabled), busy = computed(() => editing.value || inspecting.value || pendingCatalog.value)
watch(busy,v => { if (alive) emit('busy',v) },{flush:'sync'})
const choicesOptions = computed(() => choices.value.map(c => ({label:`${c.name} · ${c.id}`,value:c.id})))
const desc = (o: Offer) => `${o.rewards.map(i => `${i.name} × ${i.amount}`).join('、')}；每份消耗 ${o.currency.name} × ${o.currency.amount}`
const mark = (o: Offer, clock: number) => o.locked ? '未解锁' : o.left === 0 ? '已售罄' : o.expiry > 0 && o.expiry <= clock ? '已到期' : ''
const rowsForKind = computed(() => (offers.value || []).filter(o => props.taskKey === 'blackshop' || o.kind === kind.value))
const offerOptions = computed(() => rowsForKind.value.map(o => {
  const unavailable = mark(o,now.value)
  return {value:key(o),label:`${o.kind === 'evt' ? '活动' : '货架'} ${o.owner}:${o.id} · ${desc(o)}${unavailable ? ` · ${unavailable}` : ''}`,disabled:!!unavailable}
}))
const qtyLabel = computed(() => field.value === 'exchangeKeep' ? '保留数量' : '计划份数')
function clearTarget() { target.value = null; amount.value = '1'; choiceId.value = null; offerKey.value = null }
function resetSearch() { searchSerial++; searching.value = false; choices.value = []; choiceId.value = null; searchError.value = ''; if (target.value?.origin === 'local') clearTarget() }
watch(keyword,resetSearch,{flush:'sync'})
watch(kind,() => { if (target.value?.origin === 'offer') clearTarget(); offerKey.value = null },{flush:'sync'})
function clearCatalog() {
  const old = foreground.stopId.value
  if (old) void foreground.stop(old).catch(() => {})
  querySerial++; foreground.forget(); clearInterval(timer); timer = undefined
  offers.value = null; reading.value = false; offerKey.value = null; catalogError.value = ''
  if (target.value?.origin === 'offer') clearTarget()
}
function reset() {
  const ticket = ++version
  clearTarget(); clearCatalog(); resetSearch(); keyword.value = ''; view.value = null; editing.value = false; inspecting.value = false; error.value = ''
  if (!available.value || !alive) return
  const src = raw.value
  if (typeof src !== 'string') { error.value = '原清单不是文本，已保留原值。'; return }
  inspecting.value = true
  void invoke<View>('shop_plan_edit',{query:{field:field.value,text:src,op:'inspect'}}).then(v => {
    if (ticket !== version || !alive) return
    if (v.text !== src || !validView(v)) throw Error()
    view.value = v
  }).catch(() => {if (ticket === version && alive) error.value = '原清单格式未确认，可在原参数中修正。'})
    .finally(() => { if (ticket === version && alive) inspecting.value = false })
}
watch(() => props.taskKey, () => { active.value = 'items'; kind.value = 'shelf' }, {flush:'sync'})
watch(() => props.draft,reset,{deep:true,flush:'sync'})
watch([active,() => props.taskKey,() => props.revision,() => props.disabled,() => props.queryBlocked,
  () => props.session?.account,() => props.session?.channel,() => props.session?.connected,() => props.session?.generation,
  () => props.session?.selected?.rid,() => props.session?.selected?.serverId,() => props.session?.inventoryEpoch,() => props.session?.activityEpoch],
  reset,{immediate:true,flush:'sync'})
onBeforeUnmount(() => { alive = false; version++; clearCatalog(); resetSearch(); emit('busy',false) })
async function search() {
  if (!available.value || busy.value || !local.value || !view.value || !keyword.value.trim()) return
  resetSearch(); const serial = searchSerial, text = keyword.value.trim(); searching.value = true
  try {
    const found = await invoke<Choice[]>('shop_item_search',{keyword:text})
    if (serial !== searchSerial || !alive) return
    if (!Array.isArray(found) || !found.every(choice) || new Set(found.map(c => c.id)).size !== found.length) throw Error()
    choices.value = found; if (!found.length) searchError.value = '未找到匹配道具。'
  } catch { if (serial === searchSerial && alive) searchError.value = '道具目录读取失败。' }
  finally { if (serial === searchSerial && alive) searching.value = false }
}
async function readOffers() {
  const source = scope.value
  if (!available.value || props.queryBlocked || !source || !view.value || busy.value || field.value === 'exchangeKeep') return
  clearCatalog(); const id = querySerial, shop = props.taskKey, start = performance.now()
  const current = () => alive && id === querySerial && same(source,scope.value) && !props.queryBlocked && available.value
  reading.value = true; pendingCatalog.value = true
  try {
    const result = await foreground.run<{current:ProfileCurrent;sources:{ok:boolean;returned:number}[];shopOffers:Offer[];shopServerTime?:number|null}>('shop_catalog_query',
      {query:{current:source,shop}},current)
    if (!current() || cancelled === id) return
    if (!same(source,result.current) || !Array.isArray(result.sources) || result.sources.length !== 1 || result.sources[0]?.ok !== true
        || !Array.isArray(result.shopOffers) || result.sources[0].returned !== result.shopOffers.length || !result.shopOffers.every(validOffer)
        || new Set(result.shopOffers.map(key)).size !== result.shopOffers.length || result.shopOffers.some(o => o.expiry > 0) && !integer(result.shopServerTime,1)) throw Error()
    baseTime = result.shopServerTime ?? 0; startedAt = start
    offers.value = result.shopOffers; now.value = clock()
    if (offers.value.some(o => o.expiry > 0)) timer = setInterval(() => { now.value = clock() },1000)
  } catch { if (current() && cancelled !== id) catalogError.value = '未取得当前角色的完整货架。' }
  finally { if (alive) { pendingCatalog.value = false; if (current()) reading.value = false } }
}
async function stop() {
  const id = stopId.value, serial = querySerial
  try { if (await foreground.stop(id) && serial === querySerial) { cancelled = serial; catalogError.value = '已请求停止货架查询。' } }
  catch { if (serial === querySerial) catalogError.value = '停止请求未确认。' }
}
function select(t: Target) {
  clearTarget(); target.value = t; amount.value = view.value?.rows.find(r => key(r) === key(t.identity))?.amount ?? '1'
  error.value = ''
}
function pickItem(id: number) {
  const c = choices.value.find(x => x.id === id)
  if (!c || !local.value || busy.value || !available.value) return
  select({origin:'local',identity:{kind:'item',owner:0,id},label:c.name}); choiceId.value = id
}
function pickOffer(k: string) {
  const o = rowsForKind.value.find(x => key(x) === k)
  if (!o || !scope.value || props.queryBlocked || mark(o,clock()) || busy.value || !available.value) return
  select({origin:'offer',identity:props.taskKey === 'blackshop' ? {kind:'item',owner:0,id:o.rewards[0].id} : {kind:o.kind,owner:o.owner,id:o.id},
    label:o.rewards.map(i => i.name).join('、'),offer:o}); offerKey.value = k
}
function selectRow(row: Row) { if (view.value?.rows.includes(row) && available.value && !busy.value) select({origin:'row',identity:row,label:row.name}) }
function quotesFor(row: Identity) {
  return (offers.value || []).filter(o => props.taskKey === 'blackshop' ? o.rewards[0].id === row.id : key(o) === key(row))
}
function allowed(t: Target, qty: string, clock: number) {
  if (!validAmount(qty)) return false
  if (t.origin === 'row' && field.value === 'exchangeItems' && offers.value) {
    const o = quotesFor(t.identity)[0]
    return !!o && !mark(o,clock) && (o.left === null || BigInt(qty) <= BigInt(o.left))
  }
  if (t.origin !== 'offer') return true
  const o = t.offer!
  return !!scope.value && !props.queryBlocked && (offers.value || []).includes(o) && !mark(o,clock) && (o.left === null || BigInt(qty) <= BigInt(o.left))
}
const canPut = computed(() => !!target.value && allowed(target.value,amount.value,now.value))
async function edit(op: 'put' | 'remove', row?: Row) {
  const v = view.value, t = op === 'put' ? target.value : row ? {identity:row,origin:'row' as const,label:row.name} : null
  if (!available.value || busy.value || !v || !t || v.text !== raw.value || op === 'remove' && (!row || !v.rows.includes(row))) return
  const qty = amount.value, canCommit = () => op === 'remove' || allowed(t,qty,clock())
  if (!canCommit()) return
  const scopeVersion = version, dest = active.value, identity = t.identity
  const query = {field:field.value,text:v.text,op,id:identity.id,...(local.value ? {} : {kind:identity.kind,owner:identity.owner}),...(op === 'put' ? {amount:qty} : {})}
  editing.value = true; error.value = ''
  try {
    const result = await invoke<View>('shop_plan_edit',{query})
    if (!alive || version !== scopeVersion || raw.value !== v.text) return
    if (!canCommit()) { error.value = '报价已失效，未修改草稿。'; return }
    if (!validView(result)) throw Error()
    if (v.text !== result.text) emit('patch',{[dest]:result.text})
    clearTarget()
  } catch { if (alive && version === scopeVersion) error.value = '清单修改未通过，已保留原值。' }
  finally { if (alive && version === scopeVersion) editing.value = false }
}
</script>
<template>
  <section v-if="native" class="shop-plan" aria-label="商店清单编辑">
    <div v-if="taskKey === 'exchange'" class="shop-tools">
      <NButton v-for="tab in (['items','keep'] as const)" :key="tab" :aria-pressed="active === tab" :type="active === tab ? 'primary' : 'default'" size="small" @click="active=tab">{{ tab === 'items' ? '兑换清单' : '货币保留额' }}</NButton>
    </div>
    <h3 v-else>{{ heading }}</h3>
    <p v-if="error" role="alert">{{ error }}</p>
    <template v-if="view">
      <ul class="shop-lines" :aria-label="heading">
        <li v-for="row in view.rows" :key="key(row)">
          <div><strong>{{ row.name }}</strong> · {{ row.kind === 'item' ? row.id : `${row.kind === 'evt' ? '活动' : '货架'} ${row.owner}:${row.id}` }} · {{ row.amount }}
            <p v-for="o in quotesFor(row)" :key="key(o)">货位 {{ o.id }} · {{ desc(o) }} <span>{{ mark(o,now) }}</span></p>
            <p v-if="offers && !quotesFor(row).length && field !== 'exchangeKeep'">当前未上架</p>
          </div>
          <div class="shop-tools">
            <NButton size="small" :aria-label="`编辑 ${key(row)}`" :disabled="disabled || busy" @click="selectRow(row)"><template #icon><Pencil :size="14"/></template>编辑</NButton>
            <NButton size="small" :aria-label="`移除 ${key(row)}`" :disabled="disabled || busy" @click="edit('remove',row)"><template #icon><Trash2 :size="14"/></template>移除</NButton>
          </div>
        </li>
      </ul>
      <p v-if="!view.rows.length">清单为空</p>
      <template v-if="local">
        <div class="shop-tools"><NInput v-model:value="keyword" :disabled="disabled || busy" aria-label="搜索道具名称或 ID" placeholder="道具名称或 ID"/>
          <NButton :disabled="disabled || busy || searching || !keyword.trim()" @click="search"><template #icon><Search :size="14"/></template>搜索道具</NButton></div>
        <NSelect v-if="choices.length" aria-label="匹配道具" :value="choiceId" :options="choicesOptions" :disabled="disabled || busy" @update:value="pickItem"/>
        <p v-if="searchError" role="status">{{ searchError }}</p>
      </template>
      <template v-if="field !== 'exchangeKeep'">
        <div class="shop-tools"><NButton :disabled="!scope || disabled || queryBlocked || busy" :loading="reading" @click="readOffers">读取当前角色货架</NButton><NButton v-if="stopId" @click="stop">停止查询</NButton></div>
        <p v-if="catalogError" role="alert">{{ catalogError }}</p>
        <template v-if="offers">
          <div v-if="taskKey === 'exchange'" class="shop-tools"><NButton v-for="k in (['shelf','evt'] as const)" :key="k" size="small" :disabled="busy" :aria-pressed="kind === k" @click="kind=k">{{ k === 'shelf' ? '货架商品' : '活动商品' }}</NButton></div>
          <NSelect v-if="rowsForKind.length" aria-label="当前货架商品" :value="offerKey" :options="offerOptions" :disabled="disabled || busy" @update:value="pickOffer"/>
          <p v-else>当前没有商品</p>
        </template>
      </template>
      <div v-if="target" class="shop-tools"><label>{{ target.label }} · {{ qtyLabel }}<NInput v-model:value="amount" :disabled="disabled || busy" :aria-label="qtyLabel" :input-props="{inputmode:'numeric'}"/></label>
        <NButton :disabled="disabled || busy || !canPut" @click="edit('put')"><template #icon><ListPlus :size="15"/></template>应用到清单</NButton>
      </div>
    </template>
  </section>
</template>
<style scoped>
.shop-plan{margin-block:12px;min-width:0}
.shop-plan h3{font-size:14px}
.shop-tools,.shop-lines li{display:flex;align-items:center;flex-wrap:wrap;gap:8px;margin-block:8px}
.shop-tools>.n-input{flex:1 1 10rem;min-width:0}
.shop-lines{list-style:none;padding:0;margin:0}
.shop-lines li{justify-content:space-between;border-bottom:1px solid var(--ui-divider);overflow-wrap:anywhere}
.shop-plan :deep(.n-base-selection-label){min-width:0}
</style>
