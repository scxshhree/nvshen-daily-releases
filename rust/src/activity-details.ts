import type { ActivityCadence, ActivityDetailSnapshot, ActivityEntry, ActivitySnapshot, LoginSnapshot } from './types'
import { sameResourceSession } from './task-runtime'

export class DetailLane {
  private tail:Promise<void> = Promise.resolve()
  private pending = 0
  private epoch = 0
  get busy(){return this.pending>0}
  cancelQueued(){this.epoch++}
  warm(action:()=>Promise<void>):Promise<void>{
    if(this.busy)return Promise.resolve()
    return this.foreground(action)
  }
  foreground<T>(action:()=>Promise<T>):Promise<T>{
    this.pending++
    const epoch=this.epoch
    const result=this.tail.then(()=>{
      if(epoch!==this.epoch)throw '已取消排队操作'
      return action()
    })
    this.tail=result.then(()=>{},()=>{}).finally(()=>{this.pending--})
    return result
  }
}
export const activityLane = new DetailLane()
export function activityScope(event:ActivityEntry,catalog:ActivitySnapshot){
  return [catalog.role.rid,catalog.role.serverId,catalog.epoch,event.bid,event.campId,event.panelType,event.cliType,event.endsAt,event.rewardTitle??'',Math.floor((catalog.serverTime+28800)/86400)].join(':')
}
export const activityCadenceLabels: Record<ActivityCadence, string> = { weekly:'每周',biweekly:'双周',daily:'每日',permanent:'常驻',other:'其他' }
export type ActivityTierClaimTarget = { kind:'tier'; bid:number; aim:number }
export type ActivityClaimTarget = { kind:'cadence'; cadence:ActivityCadence } | { kind:'single'; bid:number } | ActivityTierClaimTarget
function hasTierClaimRoute(event:ActivityEntry){
  return event.campId>0 && (event.detailRoute==='ailiTrial' && event.bid===97006 && event.panelType===112 && event.cliType===15
    || event.detailRoute==='treasureDial' && event.bid===97060 && event.panelType===106 && event.cliType===54)
}
function validActivityAim(aim:number){return Number.isInteger(aim) && aim>0 && aim<=0xffffffff}
export function activityClaimScope(target:ActivityClaimTarget,catalog:ActivitySnapshot|null){
  if(!catalog)return null
  const events=target.kind==='cadence'
    ? catalog.activities.filter(row=>catalog.cadenceByBid?.[row.bid]===target.cadence)
    : catalog.activities.filter(row=>row.bid===target.bid && (target.kind!=='tier' || hasTierClaimRoute(row)))
  if(!events.length || target.kind==='tier' && (events.length!==1 || !validActivityAim(target.aim)))return null
  const bids=[...new Set(events.map(row=>row.bid))].sort((a,b)=>a-b)
  const category=target.kind==='cadence'?target.cadence:target.kind==='tier'?[target.kind,target.aim]:target.kind
  const identity=JSON.stringify([catalog.generation,category,events.map(row=>activityScope(row,catalog)).sort()])
  const title=target.kind==='cadence'?`${activityCadenceLabels[target.cadence]}活动`:events[0]!.title
  return { bids,identity,title }
}
export function activityTierClaimAims(detail:ActivityDetailSnapshot|null|undefined):number[]{
  if(!detail || detail.route!==detail.event.detailRoute || !hasTierClaimRoute(detail.event))return []
  const seen=new Set<number>(), duplicates=new Set<number>()
  for(const row of detail.rows){
    if(seen.has(row.aim))duplicates.add(row.aim)
    seen.add(row.aim)
  }
  return detail.rows.filter(row=>row.status==='可领取' && row.rewards.length && validActivityAim(row.aim) && !duplicates.has(row.aim)).map(row=>row.aim)
}
export function hasActivityClaim(detail:ActivityDetailSnapshot|null|undefined){
  if(!detail)return false
  const {event,route}=detail
  const eligible=route==='general' && (event.panelType===16 && detail.finish>0
    || event.bid===991036 && event.panelType===117 && event.cliType===15 && event.campId>0)
    || route==='festival' && event.bid===93018 && event.panelType===102
  return eligible && detail.rows.some(row=>row.status==='可领取')
}
export function sameActivityDetail(value:ActivityDetailSnapshot,session:LoginSnapshot|null,catalog:ActivitySnapshot|null,ageSeconds:number):boolean{
  if(!catalog || !sameResourceSession(catalog,session) || catalog.epoch!==session?.activityEpoch || !sameResourceSession(value,session) || value.epoch!==session?.activityEpoch || ageSeconds<0 || ageSeconds>=300)return false
  const current=catalog.activities.find(row=>row.bid===value.event.bid)
  if(!current || current.detailRoute!==value.route || value.event.detailRoute!==value.route
    || activityScope(current,catalog)!==activityScope(value.event,catalog))return false
  const now=value.serverTime+ageSeconds
  return (!value.expiresAt || now<value.expiresAt) && Math.floor((now+28800)/86400)===Math.floor((value.serverTime+28800)/86400)
}
