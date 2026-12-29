//! Exact new recipe boundaries, no fake Step/native authority; UNCOMPILED/UNRUN.
use super::*;
fn effective(original:&Value)->Value{
    let mut value=if original.is_null(){json!({})}else{original.clone()};
    for(key,row)in[("dry_run",json!(false)),("base_id",json!(0)),("num",json!(1)),("times",json!(1)),("one_key",json!(false))]{value[key]=row;}value
}
fn recipe(original:Value)->Value{json!({"schema":1,"task":"equipmake","mode":"DAILY_V8","effective":effective(&original),"original":original})}
fn item(id:u32,bid:u32,count:u32)->Value{json!({"id":id,"base_id":bid,"quantity":count,"bind":0,"pos":0,"expire_type":0,"expire_time":0,"main_attr":[],"enchant":0,"attr":[],"extra_attr":[],"score":0,"all_score":0,"extra":[],"gemstones":[],"holy_eqm_attr":[]})}
fn inventory_quote(original:Value)->StoredQuote{
    let mut quote=super::native_tests::quote(0);quote.options=Some(effective(&original));quote.complete_daily_v8=Some(recipe(original));
    for frame in &mut quote.frames{if frame.sequence>=5{frame.sequence+=1;}}
    for read in quote.reads.iter_mut().skip(3){read.issued_after+=1;read.reply+=1;}
    let frame=super::native_tests::frame(5,10501,json!({"volume":100,"open_times":0,"item_list":[item(1,40101,3)]}));
    quote.frames.insert(3,frame.clone());quote.before_cursor+=1;quote.inventory_v8=Some(InventoryWindow{request_cursor:4,end_cursor:5,frames:vec![frame]});quote
}
#[test]
fn equipment_v8_fixed_python_arguments_keep_opaque_daily_only_false_and_original_unknown_values(){
    let original=json!({"dry_run":true,"base_id":40103,"num":0,"times":0,"one_key":true,"daily_only":false,"future":{"false":false,"zero":0,"empty":[]}});let frozen=original.clone();
    let value=effective(&original);let parsed=Options::complete_daily_v8(&value).unwrap();assert!(!parsed.disabled());assert!(!parsed.dry_run());assert_eq!(parsed.roots(),&ROOTS);assert_eq!(parsed.raw(),Some(&value));assert_eq!(value["daily_only"],false);assert_eq!(value["future"],original["future"]);assert_eq!(original,frozen);
    assert!(Options::parse(Some(&value)).is_err());
    let quote=inventory_quote(original);assert!(quote.validate(&Codec::new(crate::PROTOCOL).unwrap()).is_ok());
}
#[test]
fn equipment_v8_absent_original_row_has_explicit_null_recipe_and_does_not_add_saved_defaults(){
    let quote=inventory_quote(Value::Null);
    assert!(quote.validate(&Codec::new(crate::PROTOCOL).unwrap()).is_ok());assert!(quote.complete_daily_v8.as_ref().unwrap()["original"].is_null());
    let restored:StoredQuote=serde_json::from_value(serde_json::to_value(&quote).unwrap()).unwrap();assert_eq!(restored.complete_daily_v8,quote.complete_daily_v8);assert_eq!(restored.options,quote.options);
}
#[test]
fn equipment_v8_recipe_rejects_changed_derivation_version_task_mode_extra_and_paid_or_bulk_parameters(){
    let codec=Codec::new(crate::PROTOCOL).unwrap();let valid=inventory_quote(json!({}));
    assert!(valid.validate(&codec).is_ok());
    for case in ["version","task","mode","extra","original","effective","count","root"]{
        let mut changed=valid.clone();let row=changed.complete_daily_v8.as_mut().unwrap();match case{
            "version"=>row["schema"]=json!(2),"task"=>row["task"]=json!("donate"),"mode"=>row["mode"]=json!("MANUAL"),"extra"=>row["grantsWire"]=json!(true),
            "original"=>row["original"]=json!({"future":false}),"effective"=>row["effective"]["future"]=json!([]),
            "count"=>{row["effective"]["num"]=json!(0);changed.options=Some(row["effective"].clone());},
            _=>{row["effective"]["base_id"]=json!(40102);changed.options=Some(row["effective"].clone());},
        }assert!(changed.validate(&codec).is_err(),"{case}");
    }
}
#[test]
fn equipment_v8_old_quote_omits_new_recipe_and_preserves_original_normal_parser_and_replay(){
    let quote=super::native_tests::quote(0);let raw=serde_json::to_value(&quote).unwrap();assert!(raw.get("complete_daily_v8").is_none());
    let restored:StoredQuote=serde_json::from_value(raw.clone()).unwrap();assert_eq!(serde_json::to_value(&restored).unwrap(),raw);assert!(restored.validate(&Codec::new(crate::PROTOCOL).unwrap()).is_ok());
    assert!(Options::parse(Some(&json!({"daily_only":false}))).is_err());assert!(Options::parse(Some(&json!({"dry_run":false}))).is_ok());
}
fn inventory_terminal(quote:&StoredQuote,count:u32,material:u32)->StoredTerminal{
    let mut terminal=super::native_tests::terminal(quote,vec![(10305,json!({"assets":[{"label":1,"val":48944}]}))]);
    let after_ack=terminal.ack.sequence;
    for event in &mut terminal.events{if event.sequence>after_ack{event.sequence+=1;}}
    for read in &mut terminal.reads{read.issued_after+=1;read.reply+=1;}
    let frame=super::native_tests::frame(after_ack+1,10501,json!({"volume":100,"open_times":0,"item_list":[item(1,40101,material),item(2,40102,count)]}));
    let at=terminal.events.iter().position(|event|event.sequence==after_ack).unwrap()+1;terminal.events.insert(at,frame.clone());terminal.after_cursor+=1;
    terminal.inventory_v8=Some(InventoryWindow{request_cursor:after_ack,end_cursor:after_ack+1,frames:vec![frame]});terminal
}
#[test]
fn equipment_v8_terminal_requires_exact_original_material_debit_and_single_product_increment(){
    let quote=inventory_quote(json!({}));let terminal=inventory_terminal(&quote,1,0);let evidence=terminal.validate(&quote).unwrap();
    assert_eq!(evidence["confirmedItems"],1);assert_eq!(evidence["productIncrement"],1);assert_eq!(evidence["materialDebit"],3);assert_eq!(evidence["materialQuantityDecreaseConfirmed"],true);assert_eq!(evidence["outputItemIncrementConfirmed"],true);assert_eq!(evidence["materialInstanceAllocationConfirmed"],false);
    for(count,material)in[(0,0),(2,0),(1,1),(1,3)]{assert!(inventory_terminal(&quote,count,material).validate(&quote).is_err(),"product {count} material {material}");}
    let mut changed=terminal.clone();changed.inventory_v8=None;assert!(changed.validate(&quote).is_err());
    let mut changed=quote.clone();changed.inventory_v8=None;assert!(terminal.validate(&changed).is_err());
}
#[test]
fn equipment_v8_inventory_response_rejects_conflicts_changes_and_nonretained_frames(){
    let codec=Codec::new(crate::PROTOCOL).unwrap();let quote=inventory_quote(json!({}));let original=quote.inventory_v8.unwrap();assert!(original.has_material(&codec,40102).unwrap());
    let mut duplicate=original.clone();duplicate.frames.push(super::native_tests::frame(6,10501,json!({"volume":100,"open_times":0,"item_list":[]})));duplicate.end_cursor=6;assert!(duplicate.totals(&codec).is_err());
    let mut conflict=original.clone();conflict.frames.push(super::native_tests::frame(6,10505,json!({"item_list":[item(1,40101,99)]})));conflict.end_cursor=6;assert!(conflict.totals(&codec).is_err());
    let mut changed=original.clone();changed.frames[0].sequence=9;assert!(changed.totals(&codec).is_err());assert!(changed.retained_in(&original.frames).is_err());
    let mut late=original.clone();late.frames.push(super::native_tests::frame(6,1199,json!({"time":1793621877})));late.end_cursor=6;assert!(late.totals(&codec).is_err());
}
