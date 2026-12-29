//! Actual Elfin slot transitions; server clock bounds distinguish natural
//! maturity from collection/restart, and neither observation grants a sender.
use super::*;
#[derive(Default)]
pub(super) struct Research {pub(super) spent:BTreeMap<u32,u64>,pub(super) claimed:Vec<Value>,pub(super) matured:Vec<Value>,pub(super) started:Vec<Value>}
fn duration(bid:u32)->Result<u32> {
    let rules:Value=serde_json::from_str(include_str!("../../../data/helper-research-rules.json")).map_err(|_|bad())?;
    if rules["schema"]!=1||rules["hatchRateSeconds"]!=5||rules["slots"]!=json!([1,2,3,4,5,6]) {return Err(bad());}
    let egg=&rules["eggs"][bid.to_string()];let points=match bid {10601=>1,10602=>2,10603=>3,_=>return Err(bad())};
    if n(egg,"item")?!=bid||n(egg,"points")?!=points||n(egg,"durationSeconds")?!=points*5||n(egg,"dropId")?!=81000+points {return Err(bad());}Ok(points*5)
}
pub(super) fn observe(before:&Snapshot,after:&Snapshot,options:&Options,report:&NativeReport)->Result<Research> {
    let old=if before.egg.is_null(){BTreeMap::new()}else{indexed(&before.egg,"sprite_hatchs","id")?};
    let new=if after.egg.is_null(){BTreeMap::new()}else{indexed(&after.egg,"sprite_hatchs","id")?};
    if old.keys().ne(new.keys())||before.egg["info"]!=after.egg["info"]||after.now<before.now {return Err(bad());}
    let mut result=Research::default();
    for (&id,a) in &old {
        if ![1,2,3,4,5,6].contains(&id) {return Err(bad());}let b=&new[&id];
        let old_state=n(a,"state")?;let new_state=n(b,"state")?;
        if old_state>2||new_state>2||n(a,"is_open")?>2||a["is_open"]!=b["is_open"] {return Err(bad());}
        let original_item=n(a,"do_id")?;let original_end=n(a,"all_end_time")?;
        if old_state==0&&(original_item!=0||original_end!=0) {return Err(bad());}
        if old_state>0 {duration(original_item)?;if original_end==0||old_state==2&&original_end>before.now {return Err(bad());}}
        if a==b {continue;}
        if options.values[7]==0||n(a,"is_open")?!=1 {return Err(bad());}
        let mut original_mature=a.clone();original_mature["state"]=json!(2);
        let natural=old_state==1&&new_state==2&&b==&original_mature;
        if natural {
            let mut expected=a.clone();expected["state"]=json!(2);
            if b!=&expected||after.now<original_end {return Err(bad());}
            result.matured.push(json!({"slot":id,"item":original_item,"originalEndTime":original_end,"beforeClock":before.now,"afterClock":after.now}));continue;
        }
        let collected=old_state==2||old_state==1&&after.now>=original_end;
        if old_state==1&&!collected {return Err(bad());}
        match new_state {
            0 if collected=>{
                if n(b,"do_id")?!=0||n(b,"all_end_time")?!=0 {return Err(bad());}
            },
            1|2 if old_state==0||collected=>{
                let bid=n(b,"do_id")?;let end=n(b,"all_end_time")?;let start=end.checked_sub(duration(bid)?).ok_or_else(bad)?;
                let earliest=if old_state==1 {before.now.max(original_end)}else{before.now};
                if start<earliest||start>after.now||end<=start||new_state==2&&after.now<end {return Err(bad());}
                add(&mut result.spent,bid,1)?;
                result.started.push(json!({"slot":id,"item":bid,"durationSeconds":duration(bid)?,"startTime":start,"endTime":end,
                    "beforeClock":before.now,"afterClock":after.now,"maturedBeforeAfter":new_state==2}));
            },
            _=>return Err(bad()),
        }
        if collected {result.claimed.push(json!({"slot":id,"item":original_item,"originalEndTime":original_end,"beforeClock":before.now,"afterClock":after.now,"restarted":matches!(new_state,1|2)}));}
    }
    // Natural clock drift produces no item award or completed category. A
    // claimed slot must be backed by the actual 10980 category and resources;
    // bag/wallet deltas are independently replayed by the parent settlement.
    if report.categories()[5].productive()!=!result.claimed.is_empty() {return Err(bad());}
    Ok(result)
}
