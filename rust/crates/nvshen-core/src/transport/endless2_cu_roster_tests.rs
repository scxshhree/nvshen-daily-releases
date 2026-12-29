//! Original nested 11025 schema and actual saved service / Actor / TCP paths.
use super::*;

#[test]
fn endless_cu_fallback_roster_retains_all_original_nested_fields_and_roundtrip_boundary(){
    let codec=Codec::bundled().unwrap();let ids=[40301,40401,40402];let patch=endless_cu_fallback_roster(&ids);
    let value=data(11025,patch);let fields=&codec.schema.recv["11025"].iter().find(|field|field.name=="partners").unwrap().fields;
    let rows=value["partners"].as_array().unwrap();assert_eq!(rows.len(),3);
    for (index,row) in rows.iter().enumerate(){
        assert_eq!(row.as_object().unwrap().len(),fields.len());
        for field in fields{assert!(row.get(&field.name).is_some());}
        assert_eq!(row["partner_id"],1000+index);assert_eq!(row["bid"],ids[index]);assert_eq!(row["power"],100+index);
    }
    let body=codec::encode_fields(&codec.schema.recv["11025"],&value,0).unwrap();let original=codec.decode(11025,&body).unwrap().data;
    assert_eq!(original,value);
    // Missing a default still violates the original shared helper equality;
    // the repair supplies fields and never weakens that assertion.
    let mut missing=value.clone();missing["partners"][0].as_object_mut().unwrap().remove("break_lev");
    assert_ne!(original,missing);
}
#[tokio::test]
async fn endless_cu_real_empty_team_preview_reads_schema_complete_roster_without_any_mutation_or_attempt(){
    let mut options=endless2_options();options["dry_run"]=json!(true);
    let fixture=endless2_fixture(options,7,None,NOW).await;let source=fs::read(fixture.source.join("task_params.json")).unwrap();
    let mut world=EndlessWorld::new(7,crate::endless2::Mode::Daily);world.team.clear();
    let run=run_endless2(fixture,world,EndlessFault::None).await;
    let result=&run.batch.as_ref().unwrap().results[0];assert_eq!(result.kind,Kind::Queried);assert_eq!(result.done,0);
    assert!(run.trace.commands.contains(&11025));assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.contains(&23901));
    assert!(!run.source.join("diamond_spending.sqlite3").exists());assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),source);
}
