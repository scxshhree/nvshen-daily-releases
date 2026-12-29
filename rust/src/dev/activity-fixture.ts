import type { ActivityDetailSnapshot, ActivitySnapshot, LoginSnapshot } from '../types'
import itemNames from '../../data/item-names.json'

// Development-only visual fixture; never imported by a production build.
export function activityFixture(){
  const name=(bid:number)=>(itemNames as Record<string,string>)[bid] || `道具 ${bid}`
  const now=Math.floor(Date.now()/1000)
  const role={rid:7,serverId:'ns_300',name:'布局检查',level:67}
  const entries=[
    {bid:7,campId:1,panelType:16,cliType:15,title:'累計充值',subtitle:'',rule:'活动期间累计充值达到指定档位后可领取对应奖励。',timeLabel:'',endsAt:now+86400,remainingSeconds:86400,claimable:1,detailRoute:'general' as const},
    {bid:8,campId:2,panelType:167,cliType:55,title:'限時兌換',subtitle:'',rule:'使用活动道具兑换奖励。',timeLabel:'',endsAt:now+172800,remainingSeconds:172800,claimable:0,detailRoute:'exchange' as const},
    {bid:9,campId:3,panelType:111,cliType:544,title:'招募戰令',subtitle:'',rule:'',timeLabel:'',endsAt:now+172800,remainingSeconds:172800,claimable:0,detailRoute:'battlePass' as const},
  ]
  const session:LoginSnapshot={generation:1,phase:'idle',roles:[role],discoveryComplete:true,failedServers:[],selected:role,assets:null,connected:true,activityEpoch:1}
  const catalog:ActivitySnapshot={role,generation:1,epoch:1,observedAt:new Date().toISOString(),serverTime:now,activities:entries,cadenceByBid:{7:'daily',8:'weekly',9:'biweekly'}}
  const details:ActivityDetailSnapshot[]=[
    {role,generation:1,epoch:1,event:entries[0]!,serverTime:now,expiresAt:now+86400,cacheAgeSeconds:0,observedAt:catalog.observedAt,route:'general',finish:7,observations:[],rows:[
      {aim:7,condition:'充值目标：100 H币；当前累计：100 H币',status:'可领取',rewards:[{bid:3,name:name(3),num:300},{bid:10001,name:name(10001),num:10}]},
      {aim:14,condition:'充值目标：200 H币；当前累计：100 H币',status:'未达成',rewards:[{bid:3,name:name(3),num:600}]},
      {aim:28,condition:'充值目标：400 H币；当前累计：100 H币',status:'未达成',rewards:[{bid:3,name:name(3),num:1200}]},
    ]},
    {role,generation:1,epoch:1,event:entries[1]!,serverTime:now,expiresAt:now+172800,cacheAgeSeconds:0,observedAt:catalog.observedAt,route:'exchange',finish:0,observations:[],rows:[
      {aim:1,condition:`消耗 ${name(714703)} × 8,000；剩余次数：1`,status:'有剩余次数',rewards:[{bid:29906,name:name(29906),num:50}]},
    ]},
    {role,generation:1,epoch:1,event:entries[2]!,serverTime:now,expiresAt:now+172800,cacheAgeSeconds:0,observedAt:catalog.observedAt,route:'battlePass',finish:600,observations:[],rows:[
      {aim:1,label:'初級戰令 · 档位 1',condition:`消耗 ${name(3)} × 100 解锁；活躍度：600/60`,status:'已领取',rewards:[{bid:3,name:name(3),num:200}]},
      {aim:1,label:'高級戰令 · 档位 1',condition:'充值 2400 H币 解锁；活躍度：600/60',status:'未解锁',rewards:[{bid:10090,name:name(10090),num:5},{bid:703811,name:name(703811),num:50}]},
      {aim:2,label:'初級戰令 · 档位 2',condition:`消耗 ${name(3)} × 100 解锁；活躍度：600/120`,status:'可领取',rewards:[{bid:10403,name:name(10403),num:1}]},
    ]},
  ]
  return {session,catalog,details}
}
