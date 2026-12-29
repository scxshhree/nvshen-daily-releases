use super::*;

const ITEM_ID:u32=95;
const ITEM_BID:u32=10003;

fn item(command:u16,quantity:u32)->Value{
    let codec=Codec::bundled().unwrap();
    let fields=&codec.schema.recv[&command.to_string()].iter().find(|f|f.name=="item_list").unwrap().fields;
    let mut row=defaults(fields);
    row["id"]=json!(ITEM_ID);row["base_id"]=json!(ITEM_BID);row["quantity"]=json!(quantity);row["pos"]=json!(1);
    if command==10512{row["storage"]=json!(1);}
    row
}
pub(super) fn credit_fight_item(world:&mut World)->(Vec<Value>,Vec<u8>){
    assert_eq!(world.items[0]["quantity"],2);
    world.items[0]=item(10500,3);
    (vec![json!({"bid":ITEM_BID,"num":1,"id":ITEM_ID,"is_bind":0})],frame(10512,json!({"item_list":[item(10512,3)]})))
}

async fn pushed_case(mut world:World,fault:Fault,shared:Option<PathBuf>)->Run{
    world.login_push=true;
    let mut f=fixture(options(),7,shared,world.now).await;
    let actor=f.actor.as_mut().unwrap();let peer=f.peer.as_mut().unwrap();
    for (command,value) in [(10301,world.role(Fault::None)),(10302,world.wallet.clone())] {
        peer.write_all(&frame(command,value)).await.unwrap();
        let input=actor.stonedun_reads.input_counter();
        let packet=crate::transport::stonedun_native_read::read_observed_packet(&mut actor.stream,&mut actor.buffer,&actor.codec,&mut actor.sequence,&input).await.unwrap();
        assert_eq!(packet.command,command);actor.remember(packet).unwrap();
    }
    execute(f,world,fault).await
}

fn reopen(run:&Run)->bool{
    let id=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    crate::economic::Journal::for_role(&run.source.join("diamond_spending.sqlite3"),&id,7,"ns_300").unwrap().bossrealm_pending().unwrap()
}
fn check_push_record(record:&Value){
    assert_eq!(record["before"]["schema"],3);assert_eq!(record["state"],"complete");
    for reads in [&record["before"]["reads"],&record["known"]["reads"]] {
        let reads=reads.as_array().unwrap();
        assert_eq!(reads.iter().filter(|read|!read["push"].is_null()).count(),1);
        assert!(reads.last().unwrap()["push"].is_object());
    }
    for name in ["fights","claims","bought","diamondSpent","goldSpent","redGoldSpent"] {
        let fact=&record["known"]["facts"][name];assert!(fact.is_u64());
        if !matches!(name,"fights"|"claims"){assert_eq!(fact,0);}
    }
    assert_eq!(record["known"]["facts"]["nativeSettlement"],true);
}

#[tokio::test]
async fn bossrealm_push107_exhausted_observes_wallet_without_request_or_attempt(){
    let mut w=World::new(7);w.state["num"]=json!(0);
    let run=Box::pin(pushed_case(w,Fault::None,None)).await;
    let row=&run.batch.as_ref().unwrap().results[0];
    assert_eq!(row.kind,Kind::Ready);assert_eq!(row.evidence[0]["opening"]["walletPushVerified"],true);
    assert_eq!(run.trace.commands,vec![1199,31000]);assert!(run.trace.writes.is_empty());
    assert!(rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}

#[tokio::test]
async fn bossrealm_push107_login_pair_two_zero_spend_fights_without_full_refresh_reopens_both(){
    let run=Box::pin(pushed_case(World::new(7),Fault::None,None)).await;
    let result=&run.batch.as_ref().unwrap().results[0];
    assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,2);
    assert!(!run.trace.commands.contains(&10300));
    assert_eq!(run.trace.writes.iter().map(|write|write.0).collect::<Vec<_>>(),[31001,31001]);
    let path=run.source.join("diamond_spending.sqlite3");let recorded=rows(&path);
    assert_eq!(recorded.len(),2);assert_ne!(recorded[0]["before"]["attempt"],recorded[1]["before"]["attempt"]);
    for r in &recorded{check_push_record(r);assert_eq!(r["known"]["facts"]["fights"],1);}
    assert!(!reopen(&run));assert_eq!(rows(&path),recorded);
}

#[tokio::test]
async fn bossrealm_push107_fight_item_and_claim_absolute_coin_diamonds_match_original_receipts(){
    let mut world=World::new(7);world.state["num"]=json!(1);world.state["list"][0]["hp"]=json!(40);
    world.items.push(item(10500,2));
    let run=Box::pin(pushed_case(world,Fault::PushReward,None)).await;
    let result=&run.batch.as_ref().unwrap().results[0];
    assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,2);
    assert_eq!(run.trace.writes.iter().map(|w|w.0).collect::<Vec<_>>(),[31001,31004]);assert!(!run.trace.commands.contains(&10300));
    let recorded=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(recorded.len(),2);
    for r in &recorded{check_push_record(r);assert!(!r["known"]["history"].as_array().unwrap().iter().any(|p|p["command"]==10302));}
    let fight=&recorded[0]["known"];let claim=&recorded[1]["known"];
    assert_eq!(fight["facts"]["rewards"][ITEM_BID.to_string()],1);
    assert!(fight["history"].as_array().unwrap().iter().any(|p|p["command"]==10512));
    assert_eq!(fight["facts"]["after"]["bags"]["10500"]["items"][ITEM_ID.to_string()]["quantity"],3);
    assert_eq!(claim["facts"]["claims"],1);assert_eq!(claim["facts"]["rewards"],json!({"1":1000000,"3":500}));
    assert_eq!(claim["history"].as_array().unwrap().iter().filter(|p|p["command"]==10305).count(),1);
    assert_eq!(claim["facts"]["after"]["assets"]["coin"],1050000);assert_eq!(claim["facts"]["after"]["assets"]["gold"],10500);
    assert!(!reopen(&run));
}

#[tokio::test]
async fn bossrealm_push107_gross_refund_role_level_change_and_lost_ack_do_not_replay(){
    for fault in [Fault::Refund,Fault::PushForeignRole,Fault::PushLevelChange,Fault::MissingAck] {
        let run=Box::pin(pushed_case(World::new(7),fault,None)).await;
        let row=&run.batch.as_ref().unwrap().results[0];
        assert_eq!(row.kind,Kind::Pending,"{fault:?}: {}",row.detail);assert_eq!(row.done,0);
        assert_eq!(run.trace.writes.iter().map(|w|w.0).collect::<Vec<_>>(),[31001]);assert!(!run.trace.commands.contains(&10300));
        let path=run.source.join("diamond_spending.sqlite3");let old=rows(&path);assert_eq!(old.len(),1);
        assert_eq!(old[0]["before"]["schema"],3);assert_ne!(old[0]["state"],"complete");assert!(reopen(&run));
        let mut next=World::new(7);next.now=NOW+86400;
        let retry=Box::pin(pushed_case(next,Fault::None,Some(run.source.clone()))).await;
        assert_eq!(retry.batch.as_ref().unwrap().results[0].kind,Kind::Pending);
        assert!(retry.trace.writes.is_empty());assert_eq!(rows(&path),old,"{fault:?}");
    }
}
