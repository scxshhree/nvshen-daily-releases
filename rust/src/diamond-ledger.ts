import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { accountStore } from './accounts'
import { settingsState } from './settings'

export const diamondCategories: Record<string, string> = {
  dispatch: '派遣刷新', tower: '通天塔', guildboss: '公会 Boss', labyrinth: '陨落迷宫猜拳',
  pass: '初级战令', merchant: '商店购买', other: '其他付费操作', stargod: '星神副本', quickbattle: '快速作战',
}
export interface LedgerAlias { id: string; account: string; channel: string }
export interface LedgerTotals { spent: number; confirmedSpent: number; accounted: number; income: number; pending: number; pendingCount: number; reservedToday: number }
export interface LedgerEntry { id: string; alias: LedgerAlias | null; day: number; category: string; reserved: number; spent: number | null; income: number; state: 'pending' | 'confirmed' | 'accounted' | 'cancelled'; created: number; updated: number }
export interface RoleLedger { rid: number; serverId: string; name: string; aliases: LedgerAlias[]; totals: LedgerTotals; categories: Record<string, LedgerTotals>; entries: LedgerEntry[]; detailsTruncated: boolean }
export interface DiamondLedgerPage { sourceAvailable: boolean; settingsRevision: string | null; accountRevision: string | null; day: number; observedAt: number; available: boolean; initialized: boolean; rows: RoleLedger[] }
export const unverifiedLedgerState = 'unverified'
type Filters={from:string;to:string;state:string|null;category:string|null}
interface HistoryQuery{settingsRevision:string|null;accountRevision:string|null;rid:number;serverId:string;fromDay:number|null;toDay:number|null;state:string|null;category:string|null;offset:number;limit:number}
interface HistoryPage{settingsRevision:string|null;accountRevision:string|null;rid:number;serverId:string;available:boolean;initialized:boolean;offset:number;limit:number;total:number;entries:LedgerEntry[]}
const allDates=():Filters=>({from:'',to:'',state:null,category:null})
export const historyLimit=25
const object = (value: unknown): value is Record<string, unknown> => value !== null && typeof value === 'object' && !Array.isArray(value)
const amount = (value: unknown): value is number => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0
const text = (value: unknown): value is string => typeof value === 'string' && value.length > 0
const revision = (value: unknown): value is string | null => value === null || typeof value === 'string'
const alias = (value: unknown): value is LedgerAlias => object(value) && text(value.id) && text(value.account) && text(value.channel)
function totals(value: unknown): value is LedgerTotals {
  return object(value) && ['spent', 'confirmedSpent', 'accounted', 'income', 'pending', 'pendingCount', 'reservedToday'].every(key => amount(value[key]))
    && value.spent === Number(value.confirmedSpent) + Number(value.accounted)
}
function entry(value: unknown): value is LedgerEntry {
  return object(value) && text(value.id) && (value.alias === null || alias(value.alias)) && amount(value.day)
    && typeof value.category === 'string' && Object.hasOwn(diamondCategories, value.category)
    && amount(value.reserved) && (value.spent === null || amount(value.spent)) && amount(value.income)
    && ['pending', 'confirmed', 'accounted', 'cancelled'].includes(String(value.state))
    && (!['confirmed', 'accounted'].includes(String(value.state)) || value.spent !== null)
    && amount(value.created) && amount(value.updated) && value.updated >= value.created
}
function matchesAlias(entryAlias: LedgerAlias|null, saved: LedgerAlias[]): boolean {
  return entryAlias === null || saved.some(a => a.id === entryAlias.id && a.account === entryAlias.account && a.channel === entryAlias.channel)
}
function role(value: unknown): value is RoleLedger {
  if (!object(value) || !amount(value.rid) || value.rid === 0 || !text(value.serverId) || !text(value.name)
    || !Array.isArray(value.aliases) || !value.aliases.length || !value.aliases.every(alias) || !totals(value.totals)
    || !object(value.categories) || !Object.keys(diamondCategories).every(key => totals((value.categories as Record<string, unknown>)[key]))
    || !Array.isArray(value.entries) || value.entries.length > 200 || !value.entries.every(entry)
    || typeof value.detailsTruncated !== 'boolean') return false
  const aliases = value.aliases as LedgerAlias[]
  return value.entries.every(row => matchesAlias(row.alias, aliases))
}
export function diamondLedgerPage(value: unknown, settingsRevision: string | null, accountRevision: string | null): DiamondLedgerPage {
  if (!object(value) || value.settingsRevision !== settingsRevision || value.accountRevision !== accountRevision
    || typeof value.sourceAvailable !== 'boolean' || typeof value.available !== 'boolean' || typeof value.initialized !== 'boolean'
    || !amount(value.observedAt) || !amount(value.day) || value.day !== Math.floor((value.observedAt + 28800) / 86400)
    || !Array.isArray(value.rows) || value.rows.length > 1000 || !value.rows.every(role)
    || !value.sourceAvailable && (value.available || value.initialized || value.rows.length > 0)
    || !value.available && value.initialized
    || new Set(value.rows.map(row => `${row.rid}/${row.serverId}`)).size !== value.rows.length) throw new Error('账本回包格式无效')
  return value as unknown as DiamondLedgerPage
}
export function ledgerDate(day: number): string { return new Date(day * 86400_000).toISOString().slice(0, 10) }
function dayFilter(value:string){
  if(!value)return null
  const ms=Date.parse(`${value}T00:00:00Z`)
  if(!/^\d{4}-\d{2}-\d{2}$/.test(value)||!Number.isFinite(ms)||ledgerDate(ms/86400_000)!==value)throw new Error('账本日期无效')
  return ms/86400_000
}
function matchesState(state: LedgerEntry['state'], filter: string | null): boolean {
  return filter === unverifiedLedgerState ? state === 'pending' || state === 'accounted' : !filter || state === filter
}
export function ledgerHistoryPage(v:unknown,q:HistoryQuery,role:RoleLedger):HistoryPage{
  if(!object(v)||v.settingsRevision!==q.settingsRevision||v.accountRevision!==q.accountRevision||v.rid!==q.rid||v.serverId!==q.serverId
    ||v.offset!==q.offset||v.limit!==q.limit||typeof v.available!=='boolean'||typeof v.initialized!=='boolean'||!amount(v.total)
    ||!Array.isArray(v.entries)||v.entries.length!==Math.min(q.limit,Math.max(0,v.total-q.offset))
    ||!v.available&&v.initialized||!v.initialized&&v.total!==0
    ||!v.entries.every((e:unknown)=> entry(e)&&matchesAlias(e.alias,role.aliases)
      &&matchesState(e.state,q.state)&&(!q.category||e.category===q.category)&&(q.fromDay===null||e.day>=q.fromDay)&&(q.toDay===null||e.day<=q.toDay))
    ||new Set(v.entries.map(e=>e.id)).size!==v.entries.length)throw new Error('账本历史回包与所选角色或筛选条件不符')
  return v as unknown as HistoryPage
}

export function useDiamondLedger() {
  const native = isTauri(), page = ref<DiamondLedgerPage | null>(null), busy = ref(false), error = ref('')
  const selected = ref<RoleLedger | null>(null)
  const rows = computed(() => page.value?.available && page.value.initialized ? page.value.rows : [])
  let alive = true, generation = 0
  const history=ref<HistoryPage|null>(null),historyBusy=ref(false),historyError=ref(''),historyIndex=ref(1),filters=ref<Filters>(allDates())
  let detailGeneration=0
  function invalidateHistory(){++detailGeneration;history.value=null;historyError.value='';historyBusy.value=false}
  function closeHistory(){invalidateHistory();selected.value=null}
  function openHistory(row:RoleLedger,state:string|null=null){
    if(!native||busy.value||!rows.value.includes(row))return
    invalidateHistory();selected.value=row;historyIndex.value=1;filters.value={...allDates(),state};void readHistory()
  }
  function filterHistory(change:Partial<Filters>){if(!selected.value)return;filters.value={...filters.value,...change};historyIndex.value=1;void readHistory()}
  function goHistory(index:number){if(!selected.value||!Number.isSafeInteger(index)||index<1)return;historyIndex.value=index;void readHistory()}
  async function readHistory(){
    const owner=selected.value,summary=page.value,token=++detailGeneration
    history.value=null;historyError.value='';historyBusy.value=false
    if(!alive||!native||!owner||!summary||!rows.value.includes(owner))return
    const current=()=>alive&&token===detailGeneration&&selected.value===owner&&page.value===summary
    historyBusy.value=true
    try{
      const f=filters.value,fromDay=dayFilter(f.from),toDay=dayFilter(f.to)
      if(fromDay!==null&&toDay!==null&&fromDay>toDay)throw new Error('开始日期不能晚于结束日期')
      const q:HistoryQuery={settingsRevision:summary.settingsRevision,accountRevision:summary.accountRevision,rid:owner.rid,serverId:owner.serverId,fromDay,toDay,state:f.state,category:f.category,offset:(historyIndex.value-1)*historyLimit,limit:historyLimit}
      while(current()){
        const raw=await invoke<unknown>('diamond_ledger_history',{query:{...q}})
        if(!current())return
        const result=ledgerHistoryPage(raw,q,owner)
        const last=Math.max(1,Math.ceil(result.total/q.limit))
        if(historyIndex.value>last){historyIndex.value=last;if(result.total>0){q.offset=(last-1)*q.limit;continue}}
        history.value=result;return
      }
    }catch(cause){if(current())historyError.value=typeof cause==='string'?cause:cause instanceof Error?cause.message:'钻石历史读取失败'}
    finally{if(current())historyBusy.value=false}
  }
  async function refresh() {
    if (!alive) return
    const token = ++generation
    closeHistory();page.value = null; error.value = ''; busy.value = native
    if (!native) return
    try {
      const [accounts, settings] = await Promise.all([
        invoke<unknown>('saved_accounts'), invoke<unknown>('workspace_settings'),
      ])
      if (!alive || generation !== token) return
      if (!object(accounts) || !revision(accounts.revision) || !object(settings) || !revision(settings.revision)) throw new Error('当前账号或设置读取失败')
      const result = diamondLedgerPage(await invoke<unknown>('today_diamond_ledger', {
        query: { settingsRevision: settings.revision, accountRevision: accounts.revision },
      }), settings.revision, accounts.revision)
      if (!alive || generation !== token) return
      page.value = result
    } catch (cause) {
      if (alive && generation === token) error.value = typeof cause === 'string' ? cause : cause instanceof Error ? cause.message : '钻石账本读取失败'
    } finally { if (alive && generation === token) busy.value = false }
  }
  watch([() => accountStore.value.revision, () => settingsState.value.revision], () => { void refresh() }, { flush: 'sync' })
  onMounted(() => { void refresh() })
  onBeforeUnmount(() => { alive = false; generation++;closeHistory() })
  return { native, page, rows, selected, busy, error, refresh, history,historyBusy,historyError,historyIndex,filters,openHistory,closeHistory,readHistory,filterHistory,goHistory }
}
