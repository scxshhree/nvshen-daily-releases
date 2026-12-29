//! Real GS and blackshop producers retain role/alias history in both directions.
use super::*;
use super::super::blackshop_native_tests::current_cross as shop;
use crate::transport::helper_current_sql_fixture as sql;
#[tokio::test]
async fn guildsecret_current_blackshop_real_unknown_and_confirmed_prefix_keep_alias_refusal_other_role_complete(){
    for prefix in[false,true]{for rid in[7,9]{
        let(_donor,path)=Box::pin(shop::unknown_donor(prefix)).await;let original=fs::read(&path).unwrap();let image=sql::image(&path,"blackshop_attempts_v1");
        let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);
        let f=fixture_alias(value,rid,None,NOW+86400,"gs-blackshop-current-alias").await;fs::copy(&path,f.source.join("diamond_spending.sqlite3")).unwrap();
        let mut world=World::new(rid);world.now=NOW+86400;world.state["count_time"]=json!(NOW+86400-100);world.state["end_time"]=json!(NOW+86400+86400);
        let run=execute(f,world,Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,usize::from(rid==9));assert_eq!(run.trace.writes.len(),usize::from(rid==9));
        if rid==9{assert_eq!(rows(&run.source.join("diamond_spending.sqlite3")).last().unwrap()["state"],"complete");}
        image.assert_present(&run.source.join("diamond_spending.sqlite3"));assert_eq!(fs::read(path).unwrap(),original);
    }}
}
#[tokio::test]
async fn blackshop_current_guildsecret_real_unknown_and_confirmed_prefix_keep_alias_refusal_other_role_complete(){
    for prefix in[false,true]{let(_donor,path)=Box::pin(super::current_helper::unknown_donor(prefix)).await;for rid in[7,9]{Box::pin(shop::guildsecret_reverse(&path,rid)).await;}}
}
