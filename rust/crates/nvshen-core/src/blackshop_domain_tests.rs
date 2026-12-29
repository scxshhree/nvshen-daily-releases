use super::*;
fn shelf(rows:Vec<Value>)->Shelf {Shelf::parse(&json!({"type":4,"code":1,"msg":"","count":0,"free_count":5,"num":rows.len(),"refresh_time":0,"item_list":rows})).unwrap()}
fn offer(id:u32,order:u32,currency:u32,price:u32,discount:u32)->Value {json!({"item_id":id,"item_num":1,"order":order,"price":price,"discount":discount,"pay_type":currency,"has_buy":0,"pay_type2":0,"price2":0})}
#[test]
fn blackshop_defaults_null_false_zero_and_raw_unknown_options_match_python(){
 for raw in [None,Some(Value::Null),Some(json!({}))]{let options=Options::parse(raw.as_ref()).unwrap();assert!(options.auto_coin&&options.auto_refresh);assert!(!options.allow_diamonds&&!options.allow_paid&&!options.dry);assert_eq!((options.maximum,options.coin_budget,options.coin_reserve,options.diamond_budget),(5,5_000_000,1_000_000,200));}
 let raw=json!({"auto_coin":false,"auto_refresh":false,"max_refresh":0,"coin_budget":0,"coin_reserve":0,"diamond_budget":0,"items":"","opaque":{"false":false,"zero":0,"null":null}});
 let options=Options::parse(Some(&raw)).unwrap();assert_eq!(options.saved(),&raw);assert!(options.no_query());assert_eq!(options.maximum,0);
 for raw in [json!([]),json!({"max_refresh":true}),json!({"items":null}),json!({"dry_run":1}),json!({"coin_budget":-1}),json!({"max_refresh":31}),json!({"allow_paid":"yes"})]{assert!(Options::parse(Some(&raw)).is_err());}
}
#[test]
fn blackshop_cart_retains_order_fullwidth_comma_and_rejects_ambiguous_tokens(){
 assert_eq!(parse_cart("14001, 10401x2， 10001:3").unwrap(),vec![(14001,1),(10401,2),(10001,3)]);
 for raw in ["0:1","1:0","1:101","4294967296:1","1:1,1:1","1:1,","1:1,bad","1:100,2:1","1X2","1:1:2"]{assert!(parse_cart(raw).is_err(),"{raw}");}
}
#[test]
fn blackshop_candidates_use_actual_currency_not_name_and_two_diamond_permissions_are_separate(){
 let options=Options::parse(Some(&json!({"items":"14001:1,14002:1,14003:1","allow_paid":true}))).unwrap();let progress=Progress::initial(&options);
 let mut two=offer(14004,4,1,100,0);two["price2"]=json!(1);two["pay_type2"]=json!(3);
 let stock=shelf(vec![offer(14001,1,3,100,80),offer(14002,2,10004,2,0),offer(14003,3,15,2,0),two,offer(99999,5,1,100,50)]);
 assert_eq!(stock.candidates(&options,&progress).unwrap().iter().map(|row|row["order"].clone()).collect::<Vec<_>>(),vec![json!(2),json!(5)]);
 let buy=Options::parse(Some(&json!({"auto_coin":false,"items":"14001:1","allow_diamonds":true,"allow_paid":false}))).unwrap();assert!(!buy.allow_paid);assert_eq!(stock.candidates(&buy,&Progress::initial(&buy)).unwrap().len(),1);
}
#[test]
fn blackshop_shelf_rejects_wrong_shop_duplicate_slots_and_expired_refresh(){
 let original=json!({"type":4,"code":1,"msg":"a","count":0,"free_count":5,"num":1,"refresh_time":123,"item_list":[offer(1,1,1,1,0)]});
 let mut other=original.clone();other["msg"]=json!("b");assert_eq!(Shelf::parse(&original).unwrap(),Shelf::parse(&other).unwrap());assert!(Shelf::parse(&original).unwrap().valid_at(123).is_err());
 for key in ["type","code","free_count","count","num"]{let mut raw=original.clone();raw[key]=json!(999);assert!(Shelf::parse(&raw).is_err(),"{key}");}
 let mut raw=original;raw["item_list"].as_array_mut().unwrap().push(offer(2,1,1,1,0));assert!(Shelf::parse(&raw).is_err());
}
#[test]
fn blackshop_progress_rejects_duplicate_terminal_and_keeps_cart_budget_prefix(){
 let options=Options::parse(Some(&json!({"auto_coin":false,"items":"14001:2"}))).unwrap();let progress=Progress::initial(&options);
 let plan=Plan {target:Some(offer(14001,1,3,100,80)),currency:3,amount:80,total:80,cost:BTreeMap::from([("merchant".into(),80)]),progress:progress.clone()};
 let id=uuid::Uuid::new_v4().simple().to_string();let next=progress.advanced(&plan,&id).unwrap();assert_eq!((next.purchases,next.diamond_spent,next.pending[&14001]),(1,80,1));assert!(next.advanced(&plan,&id).is_err());
}
