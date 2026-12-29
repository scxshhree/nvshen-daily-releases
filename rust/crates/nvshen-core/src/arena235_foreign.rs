//! Child of recruit journal; same old scope checks without recursing into own arena row.
use super::*;
pub(crate) fn foreign_arena235(db:&Connection,journal:&Journal)->Result<(),Error> {
    foreign_arena_for_day(db,journal,None)
}
pub(crate) fn foreign_arena_for_day(db:&Connection,journal:&Journal,day:Option<i64>)->Result<(),Error> {
    super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::guildboss::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::endless2::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::element::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::heaven::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::bossrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    foreign_native_day(db,journal,None,day)
}
pub(crate) fn foreign_arena_completion(db:&Connection,journal:&Journal,own:&crate::transport::arena235::ControlOwner)->Result<(),Error> {
    super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::guildboss::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::endless2::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::element::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::heaven::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::bossrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    own.original().map_err(|_|Error::Proof)?;
    if own.path()!=journal.path||own.identity().map_err(|_|Error::Proof)?!=journal.identity {return Err(Error::Proof);}
    let id=own.attempt().simple().to_string();
    foreign_native_day(db,journal,if own.kind()==crate::arena235_domain::completion::ControlKind::Buy {Some(&id)}else{None},Some(own.day().map_err(|_|Error::Proof)?))
}
pub(crate) fn foreign_guildboss(db:&Connection,journal:&Journal,own:Option<&crate::transport::guildboss::AttemptOwner>,day:i64)->Result<(),Error> {
    super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    let owner=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::arena235::check_role_pending(db,owner)?;
    super::super::bossrealm::check_role_pending(db,owner)?;
    let id=if let Some(own)=own {
        own.original().map_err(|_|Error::Proof)?;
        if own.path()!=journal.path||own.identity().map_err(|_|Error::Proof)?!=journal.identity {return Err(Error::Proof);}
        if own.plan().action==crate::guildboss::Action::PaidSweep {Some(own.attempt().simple().to_string())}else {None}
    }else {None};
    foreign_native_day(db,journal,id.as_deref(),Some(day))
}
fn foreign_arena_completion_in(db:&Connection,journal:&Journal,own_entry:Option<&str>)->Result<(),Error> {
    foreign_arena_completion_scoped(db,journal,own_entry,None)
}
fn foreign_native_day(db:&Connection,journal:&Journal,own_entry:Option<&str>,day:Option<i64>)->Result<(),Error>{
    if let Some(day)=day.filter(|_|crate::spending::is_full_approval_active()){
        let owner=journal.role_owner.as_ref().ok_or(Error::Proof)?;
        super::super::helper::check_role_pending(db,owner)?;
        super::super::blackshop::check_role_pending(db,owner)?;
        foreign_arena_completion_scoped_explorations(db,journal,own_entry,None,None,None,None,None,None,None,Some(day))
    }else{
        foreign_arena_completion_in(db,journal,own_entry)
    }
}
fn foreign_arena_completion_scoped(db:&Connection,journal:&Journal,own_entry:Option<&str>,own_recruit:Option<(&str,&str,&str)>)->Result<(),Error>{
    super::super::helper::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    foreign_arena_completion_scoped_helper(db,journal,own_entry,own_recruit,None)
}
fn foreign_arena_completion_scoped_helper(db:&Connection,journal:&Journal,own_entry:Option<&str>,own_recruit:Option<(&str,&str,&str)>,helper:Option<&crate::transport::helper_native::HelperOwner>)->Result<(),Error>{
    super::super::blackshop::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    foreign_arena_completion_scoped_owned(db,journal,own_entry,own_recruit,helper,None,None)
}
fn foreign_arena_completion_scoped_blackshop(db:&Connection,journal:&Journal,own_entry:Option<&str>,own_recruit:Option<(&str,&str,&str)>,blackshop:Option<&crate::transport::blackshop_native::BlackshopOwner>)->Result<(),Error>{
    super::super::helper::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    foreign_arena_completion_scoped_owned(db,journal,own_entry,own_recruit,None,blackshop,None)
}
fn foreign_arena_completion_scoped_owned(db:&Connection,journal:&Journal,own_entry:Option<&str>,own_recruit:Option<(&str,&str,&str)>,helper:Option<&crate::transport::helper_native::HelperOwner>,blackshop:Option<&crate::transport::blackshop_native::BlackshopOwner>,own_guildsecret:Option<&crate::transport::guildsecret_native::GuildsecretOwner>)->Result<(),Error>{
    foreign_arena_completion_scoped_interstellar(db,journal,own_entry,own_recruit,helper,blackshop,own_guildsecret,None)
}
fn foreign_arena_completion_scoped_interstellar(db:&Connection,journal:&Journal,own_entry:Option<&str>,own_recruit:Option<(&str,&str,&str)>,helper:Option<&crate::transport::helper_native::HelperOwner>,blackshop:Option<&crate::transport::blackshop_native::BlackshopOwner>,own_guildsecret:Option<&crate::transport::guildsecret_native::GuildsecretOwner>,interstellar:Option<&crate::transport::interstellar_native::InterstellarOwner>)->Result<(),Error>{
    foreign_arena_completion_scoped_explorations(db,journal,own_entry,own_recruit,helper,blackshop,own_guildsecret,interstellar,None,None,None)
}
fn foreign_arena_completion_scoped_explorations(db:&Connection,journal:&Journal,own_entry:Option<&str>,own_recruit:Option<(&str,&str,&str)>,helper:Option<&crate::transport::helper_native::HelperOwner>,blackshop:Option<&crate::transport::blackshop_native::BlackshopOwner>,own_guildsecret:Option<&crate::transport::guildsecret_native::GuildsecretOwner>,interstellar:Option<&crate::transport::interstellar_native::InterstellarOwner>,labyrinth:Option<&crate::transport::labyrinth_native::LabyrinthOwner>,free_boss_day:Option<i64>,maze_day:Option<i64>)->Result<(),Error>{
    scoped_daily_checks(db,journal,own_entry,own_recruit,helper,blackshop,own_guildsecret,interstellar,labyrinth,free_boss_day,maze_day,None)
}
fn scoped_daily_checks(db:&Connection,journal:&Journal,own_entry:Option<&str>,own_recruit:Option<(&str,&str,&str)>,helper:Option<&crate::transport::helper_native::HelperOwner>,blackshop:Option<&crate::transport::blackshop_native::BlackshopOwner>,own_guildsecret:Option<&crate::transport::guildsecret_native::GuildsecretOwner>,interstellar:Option<&crate::transport::interstellar_native::InterstellarOwner>,labyrinth:Option<&crate::transport::labyrinth_native::LabyrinthOwner>,free_boss_day:Option<i64>,maze_day:Option<i64>,free_endless_day:Option<i64>)->Result<(),Error>{
    if u8::from(helper.is_some())+u8::from(blackshop.is_some())+u8::from(own_guildsecret.is_some())+u8::from(interstellar.is_some())+u8::from(labyrinth.is_some())>1{return Err(Error::Proof);}
    if let Some(owner)=labyrinth{super::super::labyrinth::check_owned_pending(db,journal,owner).inspect_err(|e|eprintln!("日账检查 labyrinth: {e:?}"))?;}else{super::super::labyrinth::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("日账检查 labyrinth: {e:?}"))?;}
    if let Some(owner)=interstellar{super::super::interstellar::check_owned_pending(db,journal,owner).inspect_err(|e|eprintln!("日账检查 interstellar: {e:?}"))?;}else{super::super::interstellar::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("日账检查 interstellar: {e:?}"))?;}
    let owner=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    if owner.identity()!=journal.identity {return Err(Error::Changed);}
    if let Some(own)=own_guildsecret{super::super::guildsecret::check_owned_pending(db,journal,own).inspect_err(|e|eprintln!("日账检查 guildsecret: {e:?}"))?;}else{super::super::guildsecret::check_role_pending(db,owner).inspect_err(|e|eprintln!("日账检查 guildsecret: {e:?}"))?;}
    Journal::check_foreign_role_reservation297(db,owner)?;
    super::super::equipment_daily_selected::check_foreign_role_reservation297(db,owner).inspect_err(|e|eprintln!("日账检查 equipment_daily_selected: {e:?}"))?;
    let mut free_daily_day=None;
    if let Some((family,attempt,before_hash))=own_recruit {
        let mut found=false;
        for row in scoped_rows(db,Some(owner))? {
            if row.before.attempt==attempt {
                if row.before.family!=family||row.before.identity()?!=journal.identity||row.before.journal!=journal.path||digest(row.before_json.as_bytes())!=before_hash||!row.pending()||found{return Err(Error::Changed);}found=true;
                if (row.before.is_no_diamond_daily() || row.before.is_daily_cleanup() && maze_day==Some(row.before.day))
                    && crate::spending::is_full_approval_active() {
                    free_daily_day=Some(row.before.day);
                }
            }else if row.pending()&&owner.includes(&row.before.identity()?,&row.before.role_key()?){return Err(Error::Pending);}
        }
        if !found{return Err(Error::Changed);}
    }else if let Some(day)=free_endless_day {
        // An older free draw remains unresolved for recruitment. Never consume its receipt.
        for row in scoped_rows(db,Some(owner))? {
            if !row.pending() || !owner.includes(&row.before.identity()?,&row.before.role_key()?) {continue;}
            if row.state!="wire_entered" || row.debit_id.is_some() || !row.before.is_no_diamond_daily()
                || row.before.day.checked_add(1)!=Some(day) {return Err(Error::Pending);}
        }
    }else{check_native_role_reservation235(db,owner).inspect_err(|e|eprintln!("日账检查 recruit: {e:?}"))?;}
    super::super::stonedun::check_native_role_reservation(db,owner).inspect_err(|e|eprintln!("日账检查 stonedun: {e:?}"))?;
    super::super::battlepass::check_foreign_role_reservation274(db,owner).inspect_err(|e|eprintln!("日账检查 battlepass: {e:?}"))?;
    super::super::tower::check_native_role_reservation295(db,owner).inspect_err(|e|eprintln!("日账检查 tower: {e:?}"))?;
    let archived = if let Some(day) = maze_day.or(free_daily_day) {
        let ids = super::super::labyrinth::unrelated_daily_debits(db, &journal.identity, day)?;
        super::super::quickbattle::check_for_labyrinth(db, owner, &ids).inspect_err(|e|eprintln!("日账检查 quickbattle: {e:?}"))?;
        ids
    } else {
        super::super::quickbattle::check_native_role_reservation295(db,owner).inspect_err(|e|eprintln!("日账检查 quickbattle: {e:?}"))?;
        Default::default()
    };
    super::super::tower::sweep::check_spending_reservation(db,&journal.identity)?;
    let tower_day=maze_day.or(free_daily_day).or(free_boss_day).or(free_endless_day)
        .filter(|_|crate::spending::is_full_approval_active());
    if super::super::tower::blocks_recruit(db,&journal.identity,tower_day)?
        || (maze_day.is_none() && super::super::quickbattle::pending_except_archived(db,journal,free_daily_day.or(free_boss_day))?)
        {return Err(Error::Pending);}
    validate_entries(db)?;
    if table_present(db,"entries")? {
        if let Some(helper)=helper {
            let expected=super::super::helper::owned_entry_ids(db,journal,helper)?;
            crate::spending::entry_roles::check_foreign(db,owner,&expected).map_err(|error|if error==crate::spending::Error::Pending{Error::Pending}else{Error::Storage})?;
            let mut query=db.prepare("SELECT id FROM entries WHERE identity=? AND state IN ('pending','accounted')").map_err(|_|Error::Storage)?;
            let ids=query.query_map([&journal.identity],|row|row.get::<_,String>(0)).map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
            if ids.iter().any(|id|!expected.contains(id)) {return Err(Error::Pending);}
        }else if let Some(blackshop)=blackshop {
            let expected=super::super::blackshop::owned_entry_ids(db,journal,blackshop)?;
            crate::spending::entry_roles::check_foreign(db,owner,&expected).map_err(|error|if error==crate::spending::Error::Pending{Error::Pending}else{Error::Storage})?;
            let mut query=db.prepare("SELECT id FROM entries WHERE identity=? AND state IN ('pending','accounted')").map_err(|_|Error::Storage)?;
            let ids=query.query_map([&journal.identity],|row|row.get::<_,String>(0)).map_err(|_|Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_|Error::Storage)?;
            if ids.iter().any(|id|!expected.contains(id)){return Err(Error::Pending);}
        }else if let Some(day)=free_daily_day {
            if own_entry.is_some() || own_recruit.is_none() {return Err(Error::Proof);}
            // The preflight already checked the original, archived quick-battle
            // entry. Exclude only the same identity's verified prior-day IDs.
            crate::spending::entry_roles::check_foreign(db,owner,&archived).map_err(|e|if e==crate::spending::Error::Pending{Error::Pending}else{Error::Storage})?;
            check_foreign_debits(db,&journal.identity,Some(day))?;
        }else if let Some(day)=free_boss_day {
            if own_entry.is_some()||own_recruit.is_some()||own_guildsecret.is_some()||interstellar.is_some()||labyrinth.is_some(){return Err(Error::Proof);}
            // A native reservation (including one made by a saved alias) is never
            // covered by an old Python budget charge.
            crate::spending::entry_roles::check_foreign(db,owner,&Default::default()).map_err(|e|if e==crate::spending::Error::Pending{Error::Pending}else{Error::Storage})?;
            legacy_budget_for_free_boss(db,&journal.identity,day).inspect_err(|e|eprintln!("日账检查 legacy: {e:?}"))?;
        }else {
            let mut covered=archived;
            covered.extend(own_entry.map(str::to_owned));
            crate::spending::entry_roles::check_foreign(db,owner,&covered).map_err(|error|if error==crate::spending::Error::Pending{Error::Pending}else{Error::Storage})?;
            let mut query=db.prepare("SELECT id FROM entries WHERE identity=? AND state IN ('pending','accounted')").map_err(|_|Error::Storage)?;
            let ids=query.query_map([&journal.identity], |r|r.get::<_,String>(0)).map_err(|_|Error::Storage)?;
            for id in ids {if !covered.contains(&id.map_err(|_|Error::Storage)?){return Err(Error::Pending);}}
        }
    }
    Ok(())
}

fn legacy_budget_for_free_boss(db:&Connection,identity:&str,day:i64)->Result<(),Error>{
    let open:i64=db.query_row("SELECT count(*) FROM entries WHERE identity=? AND state IN ('pending','accounted')",[identity],|r|r.get(0)).map_err(|_|Error::Storage)?;
    if open==0{return Ok(())}
    if !table_present(db,"resolution_audit")?{return Err(Error::Pending)}
    let sql:String=db.query_row("SELECT sql FROM sqlite_master WHERE name='resolution_audit'",[],|r|r.get(0)).map_err(|_|Error::Storage)?;
    let original="CREATE TABLE resolution_audit(entry_id TEXT PRIMARY KEY,identity TEXT NOT NULL,original_state TEXT NOT NULL,resolution TEXT NOT NULL,reserved INTEGER NOT NULL,evidence TEXT NOT NULL,created INTEGER NOT NULL)";
    if normalized_sql(&sql)!=normalized_sql(original){return Err(Error::Storage)}
    let covered:i64=db.query_row("SELECT count(*) FROM entries e JOIN resolution_audit a ON a.entry_id=e.id AND a.identity=e.identity
        WHERE e.identity=?1 AND e.state='accounted' AND e.category IN ('quickbattle','stargod','dispatch','pass')
        AND e.day<?2 AND e.reserved>0 AND e.spent=e.reserved AND e.income=0
        AND e.day=(e.created+28800)/86400 AND e.updated>=e.created AND (e.updated+28800)/86400<?2
        AND a.original_state='pending' AND a.resolution='accounted' AND a.reserved=e.reserved AND a.created=e.updated
        AND typeof(a.evidence)='text' AND length(trim(a.evidence))>0",
        params![identity,day],|r|r.get(0)).map_err(|_|Error::Storage)?;
    if covered!=open{return Err(Error::Pending)}
    Ok(())
}

pub(crate) fn foreign_guildbox(db:&Connection,journal:&Journal,own:Option<&crate::transport::guildbox_native::PaidOwner>)->Result<(),Error> {
    super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 super::super::pyramid::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 super::super::element::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;

 super::super::heaven::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 super::super::endless2::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;super::super::arena235::check_native_role_pending235(db,role)?;
 super::super::usegift::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;super::super::guildboss::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
 let own_id=if let Some(owner)=own {owner.original().map_err(|_|Error::Proof)?;if owner.path()!=journal.path||owner.admission().identity().map_err(|_|Error::Proof)?!=journal.identity {return Err(Error::Proof);}
 if owner.plan().cost>0 {Some(owner.attempt().simple().to_string())}else{None}}else{super::super::guildbox::check_role_pending(db,role)?;None};
 foreign_arena_completion_in(db,journal,own_id.as_deref())
}

pub(crate) fn foreign_element(db:&Connection,journal:&Journal,own:Option<&crate::transport::element_native::ElementOwner>,day:i64)->Result<(),Error>{
    super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 super::super::pyramid::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 super::super::bossrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 super::super::guildbox::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 super::super::heaven::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;

 super::super::endless2::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;super::super::arena235::check_native_role_pending235(db,role)?;
 super::super::usegift::check_role_pending(db,role)?;super::super::guildboss::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
 let own_id=if let Some(owner)=own{owner.original().map_err(|_|Error::Proof)?;if owner.path()!=journal.path||owner.admission().identity().map_err(|_|Error::Proof)?!=journal.identity{return Err(Error::Proof);}if owner.plan().cost>0{Some(owner.attempt().simple().to_string())}else{None}}else{super::super::element::check_role_pending(db,role)?;None};foreign_native_day(db,journal,own_id.as_deref(),Some(day))}

pub(crate) fn foreign_heaven(db:&Connection,journal:&Journal,own:Option<&crate::transport::heaven_native::HeavenOwner>,day:i64)->Result<(),Error>{
    super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 super::super::pyramid::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 super::super::bossrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 super::super::element::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;

 super::super::guildbox::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 super::super::endless2::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;super::super::arena235::check_native_role_pending235(db,role)?;
 super::super::usegift::check_role_pending(db,role)?;super::super::guildboss::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
 if let Some(owner)=own{owner.original().map_err(|_|Error::Proof)?;if owner.path()!=journal.path||owner.admission().identity().map_err(|_|Error::Proof)?!=journal.identity||owner.plan().cost!=0{return Err(Error::Proof);}}
 else{super::super::heaven::check_role_pending(db,role)?;}foreign_native_day(db,journal,None,Some(day))
}

fn arena_other_modules(db:&Connection,journal:&Journal)->Result<(),Error>{
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::pyramid::check_role_pending(db,role)?;
    super::super::guildbox::check_role_pending(db,role)?;
    super::super::story_sweep::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;
    Ok(())
}
/// Only the original Arena battle owner may exclude its own attempt.
pub(in crate::economic) fn foreign_owned_arena_battle(db:&Connection,journal:&Journal,owner:&crate::transport::arena235::AttemptOwner235,record:&super::super::arena235::Record235)->Result<super::super::arena235::Record235,Error>{
    owner.original().map_err(|_|Error::Proof)?;
    if owner.path()!=journal.path||owner.identity().map_err(|_|Error::Proof)?!=journal.identity{return Err(Error::Proof);}
    let row=super::super::arena235::check_other_arena_battle(db,journal,owner,record)?;
    arena_other_modules(db,journal)?;foreign_arena_for_day(db,journal,Some(owner.day().map_err(|_|Error::Proof)?))?;
    Ok(row)
}
/// Arena's own typed buy/refresh retains its exact spending-entry exclusion.
pub(crate) fn foreign_owned_arena_control(db:&Connection,journal:&Journal,owner:&crate::transport::arena235::ControlOwner)->Result<(),Error>{
    super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    owner.original().map_err(|_|Error::Proof)?;
    if owner.path()!=journal.path||owner.identity().map_err(|_|Error::Proof)?!=journal.identity{return Err(Error::Proof);}
    super::super::arena235::check_other_arena_control(db,journal,owner)?;
    arena_other_modules(db,journal)?;foreign_arena_completion(db,journal,owner)
}

pub(crate) fn foreign_bossrealm(db:&Connection,journal:&Journal,own:Option<&crate::transport::bossrealm_native::BossrealmOwner>,day:i64)->Result<(),Error>{
    super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;super::super::endless2::check_role_pending(db,role)?;
 super::super::pyramid::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;super::super::heaven::check_role_pending(db,role)?;
 super::super::arena235::check_native_role_pending235(db,role)?;super::super::usegift::check_role_pending(db,role)?;
 super::super::guildboss::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
 if let Some(owner)=own{owner.original().map_err(|_|Error::Proof)?;if owner.path()!=journal.path||owner.admission().identity().map_err(|_|Error::Proof)?!=journal.identity||owner.plan().cost!=0{return Err(Error::Proof);}super::super::bossrealm::check_owned_pending(db,journal,owner)?;}
 else{super::super::bossrealm::check_role_pending(db,role)?;}
 super::super::helper::check_role_pending(db,role)?;
 super::super::blackshop::check_role_pending(db,role)?;
 if crate::spending::is_full_approval_active() {
     foreign_arena_completion_scoped_explorations(db,journal,None,None,None,None,None,None,None,None,Some(day))
 } else {
     foreign_arena_completion_scoped_explorations(db,journal,None,None,None,None,None,None,None,Some(day),None)
 }
}

pub(crate) fn foreign_recruit_socket(db:&Connection,journal:&Journal,owner:&crate::transport::recruit_native_read::action::ActionOwner)->Result<(),Error>{
    owner.check_original().map_err(|_|Error::Proof)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    if journal.path!=owner.journal_path()||!role.matches_role(owner.rid(),owner.server())||crate::spending::identity(owner.account(),owner.channel(),owner.rid(),owner.server()).map_err(|_|Error::Proof)?!=journal.identity{return Err(Error::Proof);}
    super::super::arena235::check_role_pending(db,role)?;super::super::guildboss::check_role_pending(db,role)?;
    let paid=owner.proposal().consumption().paid_total()==Some(220);
    let entry=paid.then(||format!("recruit-{}",owner.attempt_id().simple()));
    let before_hash=owner.original_socket_before_hash().map_err(|_|Error::Proof)?;
    foreign_arena_completion_scoped(db,journal,entry.as_deref(),Some(("draw",&owner.attempt_id().simple().to_string(),before_hash)))
}
pub(crate) fn foreign_cleanup_socket(db:&Connection,journal:&Journal,owner:&crate::transport::recruit_native_read::cleanup::CleanupOwner)->Result<(),Error>{
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;super::super::arena235::check_role_pending(db,role)?;super::super::guildboss::check_role_pending(db,role)?;
    owner.original().map_err(|_|Error::Proof)?;
    if journal.path!=owner.journal_path()||crate::spending::identity(owner.account(),owner.channel(),owner.rid(),owner.server()).map_err(|_|Error::Proof)?!=journal.identity{return Err(Error::Proof);}
    let before_hash=owner.original_socket_before_hash().map_err(|_|Error::Proof)?;
    let day=owner.budget_quote().free_daily_day().map_err(native_error)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    foreign_arena_completion_scoped_explorations(db,journal,None,
        Some(("cleanup",&owner.attempt_id().simple().to_string(),before_hash)),None,None,None,None,None,None,day)
}

pub(crate) fn foreign_endless2(db:&Connection,journal:&Journal,own:Option<&crate::transport::endless2_native::EndlessOwner>,day:i64,zero_cost:bool)->Result<(),Error>{
    super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 crossarena: {e:?}"))?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 crossladder: {e:?}"))?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 elitematch: {e:?}"))?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 gemrealm: {e:?}"))?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 arena_team: {e:?}"))?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 shop_purchase: {e:?}"))?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 guild_modes: {e:?}"))?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 home_progression: {e:?}"))?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 stargod_draw: {e:?}"))?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 trial_training: {e:?}"))?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 practise_primus: {e:?}"))?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 additional_play: {e:?}"))?;
 super::super::element::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 element: {e:?}"))?;
 super::super::pyramid::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 pyramid: {e:?}"))?;
 super::super::heaven::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 heaven: {e:?}"))?;
 super::super::guildbox::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?).inspect_err(|e|eprintln!("无尽试炼复核 guildbox: {e:?}"))?;
 let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;super::super::bossrealm::check_role_pending(db,role).inspect_err(|e|eprintln!("无尽试炼复核 bossrealm: {e:?}"))?;
 if zero_cost && crate::spending::is_full_approval_active() {
     super::super::arena235::check_free_endless_pending(db,role)
 } else {
     super::super::arena235::check_native_role_pending235(db,role)
 }.inspect_err(|e|eprintln!("无尽试炼复核 arena235: {e:?}"))?;
 super::super::usegift::check_role_pending(db,role).inspect_err(|e|eprintln!("无尽试炼复核 usegift: {e:?}"))?;super::super::guildboss::check_role_pending(db,role).inspect_err(|e|eprintln!("无尽试炼复核 guildboss: {e:?}"))?;super::super::story_sweep::check_role_pending(db,role).inspect_err(|e|eprintln!("无尽试炼复核 story_sweep: {e:?}"))?;
 if let Some(owner)=own{owner.original().map_err(|_|Error::Proof)?;if owner.path()!=journal.path||owner.admission().identity().map_err(|_|Error::Proof)?!=journal.identity||owner.plan().cost!=0{return Err(Error::Proof);}
 super::super::endless2::check_other_owned(db,journal,owner).inspect_err(|e|eprintln!("无尽试炼复核 endless2: {e:?}"))?;}
 else{super::super::endless2::check_role_pending(db,role).inspect_err(|e|eprintln!("无尽试炼复核 endless2: {e:?}"))?;}
 if zero_cost && crate::spending::is_full_approval_active() {
    super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    let mut scoped=journal.clone();
    scoped.role_owner=Some(role.with_exploration_review(day));
    return scoped_daily_checks(db,&scoped,None,None,None,None,None,None,None,None,Some(day),Some(day));
 }
 foreign_native_day(db,journal,None,Some(day)).inspect_err(|e|eprintln!("无尽试炼日账复核: {e:?}"))
}

pub(crate) fn foreign_helper(db:&Connection,journal:&Journal,own:Option<&crate::transport::helper_native::HelperOwner>)->Result<(),Error>{
    super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::heaven::check_role_pending(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::element::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;
    if let Some(owner)=own {super::super::helper::owned_entry_ids(db,journal,owner)?;}
    else {super::super::helper::check_role_pending(db,role)?;}
    foreign_arena_completion_scoped_helper(db,journal,None,None,own)
}

pub(crate) fn foreign_blackshop(db:&Connection,journal:&Journal,own:Option<&crate::transport::blackshop_native::BlackshopOwner>)->Result<(),Error>{
    super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::heaven::check_role_pending(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::element::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;
    if let Some(owner)=own{super::super::blackshop::owned_entry_ids(db,journal,owner)?;}else{super::super::blackshop::check_role_pending(db,role)?;}
    foreign_arena_completion_scoped_blackshop(db,journal,None,None,own)
}

/// Guildsecret excludes only its own exact typed Before; every old domain stays foreign.
pub(crate) fn foreign_guildsecret(db:&Connection,journal:&Journal,own:Option<&crate::transport::guildsecret_native::GuildsecretOwner>)->Result<(),Error>{
 super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
 super::super::bossrealm::check_role_pending(db,role)?;super::super::endless2::check_role_pending(db,role)?;
 super::super::pyramid::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;super::super::heaven::check_role_pending(db,role)?;
 super::super::arena235::check_native_role_pending235(db,role)?;super::super::usegift::check_role_pending(db,role)?;
 super::super::guildboss::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
 if let Some(owner)=own{owner.original().map_err(|_|Error::Proof)?;if owner.path()!=journal.path||owner.admission().identity().map_err(|_|Error::Proof)?!=journal.identity||owner.plan().cost!=0{return Err(Error::Proof);}}
 else{super::super::guildsecret::check_role_pending(db,role)?;}
 super::super::helper::check_role_pending(db,role)?;super::super::blackshop::check_role_pending(db,role)?;
 foreign_arena_completion_scoped_owned(db,journal,None,None,None,None,own)
}
pub(crate) fn foreign_interstellar(db:&Connection,journal:&Journal,attempt:&crate::transport::interstellar_native::InterstellarOwner,reserved:bool)->Result<(),Error>{
    let own=reserved.then_some(attempt);
    let day=if crate::spending::is_full_approval_active(){Some(attempt.admission().day().map_err(native_error)?)}else{None};
    super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::heaven::check_role_pending(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::element::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;super::super::guildsecret::check_role_pending(db,role)?;
    if let Some(owner)=own{owner.original().map_err(|_|Error::Proof)?;
        if owner.path()!=journal.path||owner.admission().identity().map_err(|_|Error::Proof)?!=journal.identity{return Err(Error::Proof);}}
    foreign_arena_completion_scoped_explorations(db,journal,None,None,None,None,None,own,None,None,day)
}


pub(crate) fn foreign_crossarena(db:&Connection,journal:&Journal)->Result<(),Error>{
    super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::heaven::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    super::super::guildsecret::check_role_pending(db,role)?;
    foreign_arena_completion_scoped_owned(db,journal,None,None,None,None,None)
}
pub(crate) fn foreign_crossladder(db:&Connection,journal:&Journal)->Result<(),Error>{
    super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;super::super::trial_training::check_role_pending(db,role)?;super::super::practise_primus::check_role_pending(db,role)?;super::super::additional_play::check_role_pending(db,role)?;
    super::super::crossarena::check_role_pending(db,role)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::heaven::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    super::super::guildsecret::check_role_pending(db,role)?;
    foreign_arena_completion_scoped_owned(db,journal,None,None,None,None,None)
}


pub(crate) fn foreign_labyrinth(db:&Connection,journal:&Journal,attempt:&crate::transport::labyrinth_native::LabyrinthOwner,reserved:bool)->Result<(),Error>{
 let own=reserved.then_some(attempt);
 let maze_day=if attempt.admission().full_approval() && !attempt.admission().merchant() {
     Some(attempt.admission().day().map_err(|_|Error::Proof)?)
 }else{None};
 super::super::crossarena::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::crossladder::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::gemrealm::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::arena_team::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::stargod_draw::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::trial_training::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
 let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
 super::super::bossrealm::check_role_pending(db,role)?;super::super::endless2::check_role_pending(db,role)?;super::super::pyramid::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;super::super::heaven::check_role_pending(db,role)?;
 super::super::arena235::check_native_role_pending235(db,role)?;super::super::usegift::check_role_pending(db,role)?;super::super::guildboss::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;super::super::guildsecret::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;super::super::blackshop::check_role_pending(db,role)?;
 let entry=if let Some(owner)=own{owner.original().map_err(|_|Error::Proof)?;if owner.path()!=journal.path||owner.admission().identity().map_err(|_|Error::Proof)?!=journal.identity{return Err(Error::Proof);}if owner.plan().costs_diamonds()>0{Some(owner.attempt().simple().to_string())}else{None}}else{None};
 foreign_arena_completion_scoped_explorations(db,journal,entry.as_deref(),None,None,None,None,None,own,None,maze_day)
}

pub(crate) fn foreign_trial_training(db:&Connection,journal:&Journal)->Result<(),Error>{
    super::super::practise_primus::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::crossarena::check_role_pending(db,role)?;super::super::crossladder::check_role_pending(db,role)?;super::super::elitematch::check_role_pending(db,role)?;super::super::gemrealm::check_role_pending(db,role)?;super::super::arena_team::check_role_pending(db,role)?;super::super::shop_purchase::check_role_pending(db,role)?;super::super::guild_modes::check_role_pending(db,role)?;super::super::home_progression::check_role_pending(db,role)?;super::super::stargod_draw::check_role_pending(db,role)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::heaven::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    super::super::guildsecret::check_role_pending(db,role)?;
    foreign_arena_completion_scoped_owned(db,journal,None,None,None,None,None)
}

pub(crate) fn foreign_stargod_draw(db:&Connection,journal:&Journal,own:Option<&crate::transport::stargod_draw_native::Owner>)->Result<(),Error>{
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;super::super::crossladder::check_role_pending(db,role)?;super::super::elitematch::check_role_pending(db,role)?;super::super::gemrealm::check_role_pending(db,role)?;super::super::arena_team::check_role_pending(db,role)?;super::super::shop_purchase::check_role_pending(db,role)?;super::super::guild_modes::check_role_pending(db,role)?;super::super::home_progression::check_role_pending(db,role)?;super::super::trial_training::check_role_pending(db,role)?;super::super::practise_primus::check_role_pending(db,role)?;super::super::additional_play::check_role_pending(db,role)?;
    super::super::crossarena::check_role_pending(db,role)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::heaven::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    super::super::guildsecret::check_role_pending(db,role)?;
    let entry=if let Some(owner)=own{owner.original().map_err(|_|Error::Proof)?;if owner.path()!=journal.path||owner.admission().identity().map_err(|_|Error::Proof)?!=journal.identity{return Err(Error::Proof);}if owner.plan().cost()>0{Some(format!("{}-wish",owner.id().simple()))}else{None}}else{super::super::stargod_draw::check_role_pending(db,role)?;None};
    foreign_arena_completion_scoped_owned(db,journal,entry.as_deref(),None,None,None,None)
}
pub(crate) fn foreign_shop_purchase(db:&Connection,journal:&Journal,own:Option<&crate::transport::shop_purchase_native::ShopPurchaseOwner>)->Result<(),Error>{
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::crossladder::check_role_pending(db,role)?;super::super::elitematch::check_role_pending(db,role)?;super::super::gemrealm::check_role_pending(db,role)?;super::super::arena_team::check_role_pending(db,role)?;
    super::super::stargod_draw::check_role_pending(db,role)?;
    let entry=if let Some(owner)=own{let ids=super::super::shop_purchase::owned_entry_ids(db,journal,owner)?;if ids.len()>1{return Err(Error::Proof);}ids.into_iter().next()}else{super::super::shop_purchase::check_role_pending(db,role)?;super::super::guild_modes::check_role_pending(db,role)?;super::super::home_progression::check_role_pending(db,role)?;None};super::super::trial_training::check_role_pending(db,role)?;super::super::practise_primus::check_role_pending(db,role)?;super::super::additional_play::check_role_pending(db,role)?;
    super::super::crossarena::check_role_pending(db,role)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::heaven::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    super::super::guildsecret::check_role_pending(db,role)?;
    foreign_arena_completion_scoped_owned(db,journal,entry.as_deref(),None,None,None,None)
}

pub(crate) fn foreign_arena_team(db:&Connection,journal:&Journal)->Result<(),Error>{
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;super::super::trial_training::check_role_pending(db,role)?;super::super::practise_primus::check_role_pending(db,role)?;super::super::additional_play::check_role_pending(db,role)?;
    super::super::crossarena::check_role_pending(db,role)?;super::super::crossladder::check_role_pending(db,role)?;super::super::elitematch::check_role_pending(db,role)?;super::super::gemrealm::check_role_pending(db,role)?;super::super::shop_purchase::check_role_pending(db,role)?;super::super::guild_modes::check_role_pending(db,role)?;super::super::home_progression::check_role_pending(db,role)?;super::super::stargod_draw::check_role_pending(db,role)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::heaven::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    super::super::guildsecret::check_role_pending(db,role)?;
    foreign_arena_completion_scoped_owned(db,journal,None,None,None,None,None)
}
pub(crate) fn foreign_practise_primus(db:&Connection,journal:&Journal,own:Option<&crate::transport::practise_primus_native::Owner>)->Result<(),Error>{
    super::super::additional_play::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::crossladder::check_role_pending(db,role)?;super::super::elitematch::check_role_pending(db,role)?;super::super::gemrealm::check_role_pending(db,role)?;super::super::stargod_draw::check_role_pending(db,role)?;
    super::super::arena_team::check_role_pending(db,role)?;
    let entry=if let Some(owner)=own{super::super::practise_primus::check_owned_pending(db,journal,owner)?;if owner.plan().cost()>0{Some(owner.id().simple().to_string())}else{None}}else{super::super::practise_primus::check_role_pending(db,role)?;super::super::additional_play::check_role_pending(db,role)?;None};
super::super::trial_training::check_role_pending(db,role)?;
    super::super::crossarena::check_role_pending(db,role)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::heaven::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    super::super::guildsecret::check_role_pending(db,role)?;
    foreign_arena_completion_scoped_owned(db,journal,entry.as_deref(),None,None,None,None)
}

pub(crate) fn foreign_gemrealm(db:&Connection,journal:&Journal,own:Option<&crate::transport::gemrealm_native::Owner>)->Result<(),Error>{
    super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::crossladder::check_role_pending(db,role)?;super::super::elitematch::check_role_pending(db,role)?;super::super::stargod_draw::check_role_pending(db,role)?;
    super::super::arena_team::check_role_pending(db,role)?;super::super::practise_primus::check_role_pending(db,role)?;super::super::additional_play::check_role_pending(db,role)?;
    let entry=if let Some(owner)=own{super::super::gemrealm::check_owned_pending(db,journal,owner)?;if owner.plan().cost()>0{Some(owner.id().simple().to_string())}else{None}}else{super::super::gemrealm::check_role_pending(db,role)?;None};
super::super::trial_training::check_role_pending(db,role)?;
    super::super::crossarena::check_role_pending(db,role)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::heaven::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    super::super::guildsecret::check_role_pending(db,role)?;
    foreign_arena_completion_scoped_owned(db,journal,entry.as_deref(),None,None,None,None)
}
pub(crate) fn foreign_elitematch(db:&Connection,journal:&Journal,own:Option<&crate::transport::elitematch_native::Owner>)->Result<(),Error>{
    super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::crossladder::check_role_pending(db,role)?;super::super::stargod_draw::check_role_pending(db,role)?;super::super::arena_team::check_role_pending(db,role)?;super::super::practise_primus::check_role_pending(db,role)?;super::super::additional_play::check_role_pending(db,role)?;
    if let Some(owner)=own{super::super::elitematch::check_owned_pending(db,journal,owner)?;}else{super::super::elitematch::check_role_pending(db,role)?;}
super::super::trial_training::check_role_pending(db,role)?;super::super::practise_primus::check_role_pending(db,role)?;super::super::additional_play::check_role_pending(db,role)?;
    super::super::crossarena::check_role_pending(db,role)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::heaven::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    super::super::guildsecret::check_role_pending(db,role)?;
    foreign_arena_completion_scoped_owned(db,journal,None,None,None,None,None)
}

pub(crate) fn foreign_home_progression(db:&Connection,journal:&Journal,own:Option<&crate::transport::home_progression_native::HomeProgressionOwner>)->Result<(),Error>{
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::shop_purchase::check_role_pending(db,role)?;super::super::guild_modes::check_role_pending(db,role)?;
    super::super::crossladder::check_role_pending(db,role)?;super::super::elitematch::check_role_pending(db,role)?;super::super::gemrealm::check_role_pending(db,role)?;super::super::arena_team::check_role_pending(db,role)?;
    super::super::stargod_draw::check_role_pending(db,role)?;
    let entry=if let Some(owner)=own{let ids=super::super::home_progression::owned_entry_ids(db,journal,owner)?;if ids.len()>1{return Err(Error::Proof);}ids.into_iter().next()}else{super::super::home_progression::check_role_pending(db,role)?;None};super::super::trial_training::check_role_pending(db,role)?;super::super::practise_primus::check_role_pending(db,role)?;super::super::additional_play::check_role_pending(db,role)?;
    super::super::crossarena::check_role_pending(db,role)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::heaven::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    super::super::guildsecret::check_role_pending(db,role)?;
    foreign_arena_completion_scoped_owned(db,journal,entry.as_deref(),None,None,None,None)
}
pub(crate) fn foreign_additional_play(db:&Connection,journal:&Journal,own:Option<&crate::transport::additional_play_native::Owner>)->Result<(),Error>{
    super::super::elitematch::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    super::super::shop_purchase::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::guild_modes::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;super::super::home_progression::check_role_pending(db,journal.role_owner.as_ref().ok_or(Error::Proof)?)?;
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::crossladder::check_role_pending(db,role)?;super::super::stargod_draw::check_role_pending(db,role)?;
    super::super::arena_team::check_role_pending(db,role)?;
    let entry=if let Some(owner)=own{super::super::additional_play::check_owned_pending(db,journal,owner)?;if owner.plan().cost()>0{Some(owner.id().simple().to_string())}else{None}}else{super::super::additional_play::check_role_pending(db,role)?;None};
super::super::trial_training::check_role_pending(db,role)?;super::super::practise_primus::check_role_pending(db,role)?;
    super::super::crossarena::check_role_pending(db,role)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::heaven::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    super::super::guildsecret::check_role_pending(db,role)?;
    foreign_arena_completion_scoped_owned(db,journal,entry.as_deref(),None,None,None,None)
}

pub(crate) fn foreign_guild_modes(db:&Connection,journal:&Journal,own:Option<&crate::transport::guild_modes_native::GuildModesOwner>)->Result<(),Error>{
    let role=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    super::super::shop_purchase::check_role_pending(db,role)?;
    super::super::home_progression::check_role_pending(db,role)?;
    super::super::crossladder::check_role_pending(db,role)?;super::super::elitematch::check_role_pending(db,role)?;super::super::gemrealm::check_role_pending(db,role)?;super::super::arena_team::check_role_pending(db,role)?;
    super::super::stargod_draw::check_role_pending(db,role)?;
    let entry=if let Some(owner)=own{let ids=super::super::guild_modes::owned_entry_ids(db,journal,owner)?;if ids.len()>1{return Err(Error::Proof);}ids.into_iter().next()}else{super::super::guild_modes::check_role_pending(db,role)?;None};super::super::trial_training::check_role_pending(db,role)?;super::super::practise_primus::check_role_pending(db,role)?;super::super::additional_play::check_role_pending(db,role)?;
    super::super::crossarena::check_role_pending(db,role)?;
    super::super::arena235::check_native_role_pending235(db,role)?;
    super::super::guildboss::check_role_pending(db,role)?;super::super::guildbox::check_role_pending(db,role)?;
    super::super::usegift::check_role_pending(db,role)?;super::super::story_sweep::check_role_pending(db,role)?;
    super::super::heaven::check_role_pending(db,role)?;super::super::element::check_role_pending(db,role)?;
    super::super::pyramid::check_role_pending(db,role)?;super::super::bossrealm::check_role_pending(db,role)?;
    super::super::endless2::check_role_pending(db,role)?;super::super::helper::check_role_pending(db,role)?;
    super::super::blackshop::check_role_pending(db,role)?;
    super::super::guildsecret::check_role_pending(db,role)?;
    foreign_arena_completion_scoped_owned(db,journal,entry.as_deref(),None,None,None,None)
}


#[test]
fn prior_daily_budget_needs_exact_audit_and_prior_day() {
    let db=Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE entries(id TEXT PRIMARY KEY,identity TEXT,day INTEGER,category TEXT,reserved INTEGER,spent INTEGER,income INTEGER,state TEXT,created INTEGER,updated INTEGER);
    CREATE TABLE resolution_audit(entry_id TEXT PRIMARY KEY,identity TEXT NOT NULL,original_state TEXT NOT NULL,resolution TEXT NOT NULL,reserved INTEGER NOT NULL,evidence TEXT NOT NULL,created INTEGER NOT NULL);
    INSERT INTO entries VALUES ('a','role',10,'dispatch',50,50,0,'accounted',864000,864001);").unwrap();
    let check=|day|legacy_budget_for_free_boss(&db,"role",day);
    assert_eq!(check(11),Err(Error::Pending));
    db.execute_batch("INSERT INTO resolution_audit VALUES ('a','role','pending','accounted',50,'verified',864001)").unwrap();
    check(11).unwrap();
    assert_eq!(check(10),Err(Error::Pending));
    db.execute_batch("UPDATE entries SET category='pass'").unwrap();
    check(11).unwrap();
    for sql in ["UPDATE resolution_audit SET evidence=''", "UPDATE resolution_audit SET evidence='verified',reserved=51", "UPDATE resolution_audit SET reserved=50; UPDATE entries SET state='pending'", "UPDATE entries SET state='accounted',category='other'"] {
        db.execute_batch(sql).unwrap();
        assert_eq!(check(11),Err(Error::Pending));
    }
}
